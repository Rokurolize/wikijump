/*
 * services/render/ftml_render.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use super::AuthorizedPageSelector;
use super::compat::link_targets::split_compat_markers_from_emails;
use super::compat::wikidot_embed_video::{
    BibliographyIframeRewrites, enforce_wikidot_embed_iframe_allowlist_on_tree,
    normalize_suppressed_wikidot_embed_videos,
};
use super::compat::wikidot_gallery::extract_wikidot_galleries;
use super::diagnostics::{
    CorpusRenderScope, CorpusRenderStage, CorpusRenderTrace, StageGuard,
};
use super::figure_elements::ImageCaptionBinding;
use super::ftml_user_info::UserInfoSnapshot;
use super::service::{
    CorpusReplayStageTimings, RenderProtectionBundle, RenderService,
    WIKIDOT_LABELED_LINK_REGEX, WIKIDOT_QUADRUPLE_LINK_REGEX,
    WIKIDOT_UNLABELED_LINK_REGEX, native_list_page_link_slug,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_revision;
use crate::services::{LinkService, PageExistenceSnapshot, PageService, ServiceContext};
use crate::types::Reference;
use ftml::data::PageRef;
use ftml::layout::Layout;
use ftml::prelude::{PageInfo, ParseError, WikitextSettings};
use ftml::render::html::{HtmlOutput, HtmlRender};
use ftml::tree::{CodeBlock, Gallery, SyntaxTree};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Default)]
pub(super) struct WikidotCompatLinkTitleMap {
    titles: BTreeMap<String, String>,
    page_existence: Option<(String, PageExistenceSnapshot)>,
}

impl WikidotCompatLinkTitleMap {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn insert(&mut self, slug: String, title: String) -> Option<String> {
        self.titles.insert(slug, title)
    }

    pub(super) fn title(&self, slug: &str) -> Option<&str> {
        self.titles.get(slug).map(String::as_str)
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.titles
            .iter()
            .map(|(slug, title)| (slug.as_str(), title.as_str()))
    }

    pub(super) fn set_page_existence(
        &mut self,
        site_slug: String,
        page_existence: PageExistenceSnapshot,
    ) {
        self.page_existence = Some((site_slug, page_existence));
    }

    pub(super) fn page_is_missing(&self, page_ref: &PageRef) -> bool {
        self.page_existence
            .as_ref()
            .and_then(|(source_site, pages)| {
                pages.known_page_exists(
                    page_ref.site.as_deref().unwrap_or(source_site),
                    &page_ref.page,
                )
            })
            == Some(false)
    }
}

pub(super) fn collect_wikidot_link_references(wikitext: &str) -> Vec<PageRef> {
    WIKIDOT_QUADRUPLE_LINK_REGEX
        .captures_iter(wikitext)
        .chain(WIKIDOT_UNLABELED_LINK_REGEX.captures_iter(wikitext))
        .chain(WIKIDOT_LABELED_LINK_REGEX.captures_iter(wikitext))
        .filter_map(|captures| native_list_page_link_ref(&captures["target"]))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect()
}

impl RenderService {
    pub(in crate::services::render) async fn load_wikidot_compat_fallback_link_titles(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        site_slug: &str,
        wikitext: &str,
        viewer_user_id: Option<i64>,
    ) -> Result<WikidotCompatLinkTitleMap> {
        let page_refs = collect_wikidot_link_references(wikitext);
        let page_existence = LinkService::resolve_page_existence(
            ctx,
            site_id,
            site_slug,
            &page_refs,
            viewer_user_id,
        )
        .await?;
        let mut titles = WikidotCompatLinkTitleMap::new();
        titles.set_page_existence(site_slug.to_owned(), page_existence);

        let slugs = super::service::collect_wikidot_empty_label_link_slugs(wikitext);
        if slugs.is_empty() {
            return Ok(titles);
        }

        let references = slugs
            .iter()
            .map(|slug| Reference::Slug(Cow::Borrowed(slug.as_str())))
            .collect::<Vec<_>>();
        let mut authorized_selector = AuthorizedPageSelector::new(ctx, viewer_user_id);
        let pages = PageService::get_pages(ctx, site_id, &references).await?;
        let mut pages_by_slug = BTreeMap::<String, Vec<_>>::new();
        for page in pages {
            pages_by_slug
                .entry(page.slug.clone())
                .or_default()
                .push(page);
        }

        let mut selected_pages = Vec::with_capacity(pages_by_slug.len());
        for mut pages in pages_by_slug.into_values() {
            if let Some(page) = pages.pop()
                && authorized_selector.check_page_viewability(&page).await?
            {
                selected_pages.push(page);
            }
        }

        let mut viewable_pages = Vec::with_capacity(selected_pages.len());
        for page in selected_pages {
            if page.latest_revision_id.is_some() {
                viewable_pages.push(page);
            }
        }

        let revision_ids = viewable_pages
            .iter()
            .filter_map(|page| page.latest_revision_id)
            .collect::<Vec<_>>();
        let revisions = page_revision::Entity::find()
            .filter(page_revision::Column::RevisionId.is_in(revision_ids))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to batch Wikidot link titles",
                    ErrorType::PageRevision,
                )
            })?
            .into_iter()
            .map(|revision| (revision.revision_id, revision.title))
            .collect::<BTreeMap<_, _>>();

        for page in viewable_pages {
            let Some(title) = page
                .latest_revision_id
                .and_then(|revision_id| revisions.get(&revision_id))
                .map(|title| title.trim())
                .filter(|title| !title.is_empty())
            else {
                continue;
            };
            titles.insert(page.slug, title.to_owned());
        }

        Ok(titles)
    }
}

pub(super) fn native_list_page_link_ref(target: &str) -> Option<PageRef> {
    let target = target.trim();
    if target.starts_with(':') {
        if target.len() > 514
            || target.contains(['?', '&', '=', '#', '/', '|', '<', '>', '"', '\''])
        {
            return None;
        }
        let page_ref = PageRef::parse(target).ok()?;
        let site = page_ref.site.as_deref()?;
        let valid = |value: &str| {
            !value.is_empty()
                && value.chars().all(|character| {
                    character.is_ascii_alphanumeric()
                        || matches!(character, '-' | '_' | ':')
                })
        };
        return (site.len() <= 256
            && page_ref.page.len() <= 256
            && valid(site)
            && valid(&page_ref.page))
        .then_some(page_ref);
    }

    native_list_page_link_slug(target).map(PageRef::page_only)
}

#[derive(Debug)]
pub(super) struct InnerPreparedRenderWikitext {
    pub(super) wikitext: String,
    pub(super) included_pages: Vec<PageRef>,
    pub(super) protection: RenderProtectionBundle,
    pub(super) wikidot_embed_iframes: Vec<String>,
    pub(super) image_captions: Vec<ImageCaptionBinding>,
    pub(super) timings: CorpusReplayStageTimings,
}

#[derive(Debug)]
pub(super) struct ParsedFtmlRender {
    pub(super) prepared: InnerPreparedRenderWikitext,
    pub(super) tree: SyntaxTree<'static>,
    pub(super) errors: Vec<ParseError>,
    pub(super) wikidot_galleries: Vec<(String, Gallery<'static>)>,
}

pub(super) struct ParsedFtmlRenderRestoreParts {
    pub(super) html_block_texts: Vec<String>,
    pub(super) included_pages: Vec<PageRef>,
    pub(super) protection: RenderProtectionBundle,
    pub(super) wikidot_embed_iframes: Vec<String>,
    pub(super) image_captions: Vec<ImageCaptionBinding>,
    pub(super) errors: Vec<ParseError>,
    pub(super) wikidot_galleries: Vec<(String, Gallery<'static>)>,
}

impl ParsedFtmlRender {
    pub(super) fn into_restore_parts(self) -> ParsedFtmlRenderRestoreParts {
        let Self {
            prepared,
            mut tree,
            errors,
            wikidot_galleries,
        } = self;
        let html_block_texts = std::mem::take(&mut tree.html_blocks)
            .into_iter()
            .map(Cow::into_owned)
            .collect();
        drop(tree);

        let InnerPreparedRenderWikitext {
            wikitext,
            included_pages,
            protection,
            wikidot_embed_iframes,
            image_captions,
            timings: _,
        } = prepared;
        drop(wikitext);

        ParsedFtmlRenderRestoreParts {
            html_block_texts,
            included_pages,
            protection,
            wikidot_embed_iframes,
            image_captions,
            errors,
            wikidot_galleries,
        }
    }

    pub(super) fn parse(
        mut prepared: InnerPreparedRenderWikitext,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        trace: Option<(&CorpusRenderTrace, CorpusRenderScope)>,
    ) -> Self {
        if let Some((trace, scope)) = trace {
            trace.add_us(
                scope,
                CorpusRenderStage::InnerProtect,
                prepared.timings.inner_protection_us,
            );
            trace.add_us(
                scope,
                CorpusRenderStage::Preprocess,
                prepared.timings.preprocess_us,
            );
        }
        if settings.layout == Layout::Wikidot
            && let std::borrow::Cow::Owned(normalized) =
                normalize_suppressed_wikidot_embed_videos(&prepared.wikitext)
        {
            prepared.wikitext = normalized;
        }
        let tokens = {
            let _stage = StageGuard::new(trace, CorpusRenderStage::Tokenize);
            ftml::tokenize(&prepared.wikitext)
        };
        let result = {
            let _stage = StageGuard::new(trace, CorpusRenderStage::Parse);
            ftml::parse_owned(tokens, page_info, settings)
        };
        let (tree, errors) = result.into();
        let mut tree = tree.to_owned();
        split_compat_markers_from_emails(
            &mut tree,
            prepared.protection.compat_text(),
            prepared.protection.compat_html(),
        );
        let wikidot_galleries = if settings.layout == Layout::Wikidot {
            enforce_wikidot_embed_iframe_allowlist_on_tree(&mut tree);
            let mut galleries = extract_wikidot_galleries(&mut tree.elements);
            for footnote in &mut tree.footnotes {
                galleries.extend(extract_wikidot_galleries(footnote));
            }
            galleries
        } else {
            Vec::new()
        };

        Self {
            prepared,
            tree,
            errors,
            wikidot_galleries,
        }
    }

    pub(super) fn render(
        &self,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        page_existence: Option<&crate::services::PageExistenceSnapshot>,
        user_info: &UserInfoSnapshot,
        allowed_code_link_names: Option<&HashSet<String>>,
        trace: Option<(&CorpusRenderTrace, CorpusRenderScope)>,
    ) -> HtmlOutput {
        let _stage = StageGuard::new(trace, CorpusRenderStage::HtmlRender);
        let render = |tree: &SyntaxTree<'_>| match page_existence {
            Some(page_existence) => HtmlRender
                .render_with_resolvers_and_code_link_allowlist(
                    tree,
                    page_info,
                    settings,
                    page_existence,
                    user_info,
                    allowed_code_link_names,
                ),
            None => HtmlRender.render_with_user_info_and_code_link_allowlist(
                tree,
                page_info,
                settings,
                user_info,
                allowed_code_link_names,
            ),
        };
        let mut output = if settings.layout == Layout::Wikidot
            && let Some(rewrites) =
                BibliographyIframeRewrites::collect(&self.tree, &self.prepared.wikitext)
        {
            let mut output = render(&rewrites.guarded_tree(&self.tree));
            rewrites.apply(&self.tree, &mut output.body, |entry| render(entry).body);
            output
        } else {
            render(&self.tree)
        };
        output.styles.retain(|style| !style.is_empty());
        output
    }
}

#[derive(Debug)]
pub(super) struct FtmlRenderOutput {
    pub(super) html_output: HtmlOutput,
    pub(super) errors: Vec<ParseError>,
    pub(super) html_block_texts: Vec<String>,
    pub(super) code_blocks: Vec<CodeBlock<'static>>,
    pub(super) wikidot_galleries: Vec<(String, Gallery<'static>)>,
}

#[cfg(test)]
mod tests {
    use super::super::compat::{
        CompatHtmlFragments, text_fragments::CompatTextFragments,
    };
    use super::*;
    use ftml::layout::Layout;
    use ftml::render::Render;
    use ftml::settings::WikitextMode;
    use std::borrow::Cow;

    fn render_wikidot(source: &str) -> String {
        let page_info = PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("test-site"),
            title: Cow::Borrowed("Test page"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut source = source.to_owned();
        ftml::preprocess_for_layout(&mut source, settings.layout);
        let tokenization = ftml::tokenize(&source);
        let (tree, errors) = ftml::parse(&tokenization, &page_info, &settings).into();
        assert!(errors.is_empty(), "{errors:?}");
        HtmlRender.render(&tree, &page_info, &settings).body
    }

    #[test]
    fn pinned_ftml_keeps_newline_after_aligned_image_at_paragraph_break() {
        let html = render_wikidot(
            "[[f>image landscape.jpg]]\n\nEXTERNAL [[image https://example.com/some-image.webp]]",
        );
        assert!(html.contains("</div>\nEXTERNAL "), "{html}");
    }

    #[test]
    fn pinned_ftml_resizes_page_qualified_attachments_on_the_owning_page() {
        let html = render_wikidot("[[image other-page/photo.jpeg]]");
        assert!(
            html.contains("<a href=\"/local--files/other-page/photo.jpeg\">"),
            "{html}"
        );
        assert!(
            html.contains("/local--resized-images/other-page/photo.jpeg/medium.jpg"),
            "{html}"
        );

        let html = render_wikidot("[[image other-page/photo.png]]");
        assert!(
            html.contains("/local--files/other-page/photo.png"),
            "{html}"
        );
        assert!(!html.contains("local--resized-images"), "{html}");

        let html = render_wikidot("[[image photo.jpeg]]");
        assert!(
            html.contains("/local--resized-images/test-page/photo.jpeg/medium.jpg"),
            "{html}"
        );
    }

    #[test]
    fn pinned_ftml_reads_attachment_trees_serialized_before_the_page_field() {
        let source: ftml::tree::ImageSource = serde_json::from_str(
            r#"{"type":"implicit-attachment","data":{"file":"photo.jpeg","alt":"photo.jpeg","size":"medium"}}"#,
        )
        .expect("pre-#744 tree should deserialize");
        assert!(
            matches!(
                source,
                ftml::tree::ImageSource::ImplicitAttachment { page: None, .. }
            ),
            "{source:?}"
        );
    }

    #[test]
    fn wikidot_link_references_keep_local_and_cross_site_targets() {
        let references = collect_wikidot_link_references(
            "[[[local]]]\n[[[:remote:page|label]]]\n[[[https://example.com|web]]]",
        )
        .into_iter()
        .collect::<HashSet<_>>();

        assert_eq!(
            references,
            HashSet::from([
                PageRef::page_only("local"),
                PageRef::page_and_site("remote", "page"),
            ])
        );
    }

    #[test]
    fn into_restore_parts_releases_tree_and_prepared_source() {
        let mut tree = SyntaxTree::default();
        tree.html_blocks
            .push(Cow::Borrowed("<div>html block</div>"));
        let parsed = ParsedFtmlRender {
            prepared: InnerPreparedRenderWikitext {
                wikitext: "prepared source that should be released".to_owned(),
                included_pages: Vec::new(),
                protection: RenderProtectionBundle::new(
                    Vec::new(),
                    CompatHtmlFragments::new(""),
                    CompatTextFragments::new(""),
                    Vec::new(),
                ),
                wikidot_embed_iframes: Vec::new(),
                image_captions: Vec::new(),
                timings: CorpusReplayStageTimings::default(),
            },
            tree,
            errors: Vec::new(),
            wikidot_galleries: Vec::new(),
        };

        let ParsedFtmlRenderRestoreParts {
            html_block_texts,
            protection,
            ..
        } = parsed.into_restore_parts();
        assert_eq!(html_block_texts, ["<div>html block</div>"]);
        let _ = protection.defuse();
    }
}
