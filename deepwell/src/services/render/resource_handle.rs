/*
 * services/render/resource_handle.rs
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

use super::compat::CompatHtmlFragments;
use super::compat::wikidot_embed_video::{
    render_allowlisted_media, render_allowlisted_media_iframe,
};
use super::embedded_html_iframe::{
    EMBEDDED_HTML_IFRAME_SANDBOX, embedded_html_iframe_id, inject_autoresize_script,
};
use super::ftml_user_info::UserInfoSnapshot;
use super::list_pages::render_wikidot_social_module;
use super::runtime_modules::{
    RateModuleContext, render_rate_module, render_unavailable_page_module,
};
use super::service::{
    RenderService, WIKIDOT_TABVIEW_INIT_SCRIPT, escape_list_pages_html_text,
};
use crate::config::Config;
use crate::models::site::Model as SiteModel;
use crate::services::PageExistenceSnapshot;
use deepwell_render::percent_encoding::percent_encode_path_segment;
use ftml::data::{PageInfo, UserInfo};
use ftml::layout::Layout;
use ftml::render::{
    AttachmentPolicyOutcome, DirectIframe, EmbedPolicyOutcome, HtmlBlockOutput,
    HtmlBlockResource, ModuleRenderContext, ModuleRenderOutcome, ModuleRenderer,
    PageExistenceResolver, ResourcePolicyResolver, ResourceUrl, SocialRenderContext,
    UrlPolicyOutcome, UserInfoResolver,
};
use ftml::settings::WikitextSettings;
use ftml::tree::{
    Embed, EmbedCandidate, EmbedFallback, EmbedKind, EmbedVideo, FileSource, ImageSize,
    LinkLocation, Module, SocialButtons,
};
use std::borrow::Cow;
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::sync::Mutex;

pub(super) type SocialIdAllocator = std::sync::Arc<Mutex<HashSet<u32>>>;

pub(super) fn new_social_id_allocator() -> SocialIdAllocator {
    std::sync::Arc::new(Mutex::new(HashSet::new()))
}

const LEGACY_EMBED_NO_MATCH: &str =
    r#"<div class="error-block">Sorry, no match for the embedded content.</div>"#;

pub(super) enum HtmlBlockSource<'a> {
    PreRestored(&'a [String]),
    DelayedFragments {
        delayed: &'a [CompatHtmlFragments],
        compat: &'a CompatHtmlFragments,
    },
}

pub(super) struct DeepwellRenderHandle<'a> {
    page_existence: Option<&'a PageExistenceSnapshot>,
    user_info: Option<&'a UserInfoSnapshot>,
    current_site: Option<&'a SiteModel>,
    config: Option<&'a Config>,
    allow_wikidot_styleframe: bool,
    page_preview: bool,
    html_block_owner_slug: Option<&'a str>,
    html_blocks: HtmlBlockSource<'a>,
    social_ids: SocialIdAllocator,
    current_page_image_names: Option<HashSet<String>>,
    rate_context: Option<RateModuleContext>,
}

impl<'a> DeepwellRenderHandle<'a> {
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        page_existence: Option<&'a PageExistenceSnapshot>,
        user_info: Option<&'a UserInfoSnapshot>,
        current_site: Option<&'a SiteModel>,
        config: Option<&'a Config>,
        allow_wikidot_styleframe: bool,
        page_preview: bool,
        html_block_owner_slug: Option<&'a str>,
        restored_html_blocks: &'a [String],
    ) -> Self {
        Self::new_with_social_ids(
            page_existence,
            user_info,
            current_site,
            config,
            allow_wikidot_styleframe,
            page_preview,
            html_block_owner_slug,
            restored_html_blocks,
            new_social_id_allocator(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn new_with_social_ids(
        page_existence: Option<&'a PageExistenceSnapshot>,
        user_info: Option<&'a UserInfoSnapshot>,
        current_site: Option<&'a SiteModel>,
        config: Option<&'a Config>,
        allow_wikidot_styleframe: bool,
        page_preview: bool,
        html_block_owner_slug: Option<&'a str>,
        restored_html_blocks: &'a [String],
        social_ids: SocialIdAllocator,
    ) -> Self {
        Self {
            page_existence,
            user_info,
            current_site,
            config,
            allow_wikidot_styleframe,
            page_preview,
            html_block_owner_slug,
            html_blocks: HtmlBlockSource::PreRestored(restored_html_blocks),
            social_ids,
            current_page_image_names: page_existence
                .and_then(PageExistenceResolver::current_page_images)
                .map(|names| names.iter().cloned().collect()),
            rate_context: None,
        }
    }

    #[cfg(test)]
    pub(super) fn for_list_pages(
        page_existence: Option<&'a PageExistenceSnapshot>,
        delayed: &'a [CompatHtmlFragments],
        compat: &'a CompatHtmlFragments,
        allow_wikidot_styleframe: bool,
    ) -> Self {
        Self::for_list_pages_with_social_ids(
            page_existence,
            delayed,
            compat,
            compat.current_site(),
            compat.page_preview(),
            allow_wikidot_styleframe,
            new_social_id_allocator(),
        )
    }

    pub(super) fn for_list_pages_with_social_ids(
        page_existence: Option<&'a PageExistenceSnapshot>,
        delayed: &'a [CompatHtmlFragments],
        compat: &'a CompatHtmlFragments,
        current_site: Option<&'a SiteModel>,
        page_preview: bool,
        allow_wikidot_styleframe: bool,
        social_ids: SocialIdAllocator,
    ) -> Self {
        Self {
            page_existence,
            user_info: None,
            current_site,
            config: None,
            allow_wikidot_styleframe,
            page_preview,
            html_block_owner_slug: None,
            html_blocks: HtmlBlockSource::DelayedFragments { delayed, compat },
            social_ids,
            current_page_image_names: page_existence
                .and_then(PageExistenceResolver::current_page_images)
                .map(|names| names.iter().cloned().collect()),
            rate_context: None,
        }
    }

    pub(super) fn with_rate_context(
        mut self,
        rate_context: Option<RateModuleContext>,
    ) -> Self {
        self.rate_context = rate_context;
        self
    }
}

impl PageExistenceResolver for DeepwellRenderHandle<'_> {
    fn current_page_images(&self) -> Option<&[String]> {
        self.page_existence
            .and_then(PageExistenceResolver::current_page_images)
    }

    fn page_exists(&self, site: &str, page: &str) -> bool {
        self.page_existence
            .is_none_or(|snapshot| snapshot.page_exists(site, page))
    }

    fn page_title(&self, site: &str, page: &str) -> Option<String> {
        self.page_existence
            .and_then(|snapshot| snapshot.page_title(site, page))
    }
}

impl UserInfoResolver for DeepwellRenderHandle<'_> {
    fn user_info(&self, name: &str) -> Option<UserInfo<'static>> {
        self.user_info.and_then(|snapshot| snapshot.user_info(name))
    }
}

impl ModuleRenderer for DeepwellRenderHandle<'_> {
    fn render_module(
        &self,
        module: &Module<'_>,
        ctx: &mut ModuleRenderContext<'_>,
    ) -> ModuleRenderOutcome {
        match module {
            Module::Rate { arguments, body } if ctx.inside_footnote() => {
                let mut source = String::from("[[module Rate");
                for argument in arguments {
                    source.push(' ');
                    source.push_str(&argument.name);
                    source.push('=');
                    source.push('"');
                    source.push_str(&argument.value.replace('"', "\\\""));
                    source.push('"');
                }
                source.push_str("]]");
                if let Some(body) = body {
                    source.push('\n');
                    source.push_str(body);
                    source.push_str("\n[[/module]]");
                }
                ModuleRenderOutcome::Html(escape_list_pages_html_text(&source))
            }
            Module::Rate { body, .. } => match self.rate_context {
                Some(context) => ModuleRenderOutcome::Html(render_rate_module(
                    body.as_deref(),
                    ctx.page_info(),
                    &context,
                )),
                None => ModuleRenderOutcome::Empty,
            },
            Module::Runtime { name, .. }
                if ctx.layout().legacy()
                    && Module::is_wikidot_standard_runtime_name(name) =>
            {
                ModuleRenderOutcome::Html(render_unavailable_page_module(name))
            }
            _ => ModuleRenderOutcome::Unhandled,
        }
    }
}

impl ResourcePolicyResolver for DeepwellRenderHandle<'_> {
    fn resolve_url(
        &self,
        request: ResourceUrl<'_>,
        _info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> UrlPolicyOutcome {
        let (Some(site), Some(config)) = (self.current_site, self.config) else {
            return UrlPolicyOutcome::Default;
        };
        match request {
            ResourceUrl::FileLink(_) => UrlPolicyOutcome::Default,
            ResourceUrl::Image(FileSource::Url(raw)) if settings.allow_local_paths => {
                RenderService::localize_single_wikidot_local_file_url(raw, site, config)
                    .into()
            }
            ResourceUrl::Link {
                location: LinkLocation::Url(raw),
                ..
            } => RenderService::localize_single_wikidot_local_file_url(raw, site, config)
                .into(),
            _ => UrlPolicyOutcome::Default,
        }
    }

    fn resolve_attachment_image(
        &self,
        request: ResourceUrl<'_>,
        info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> AttachmentPolicyOutcome {
        let ResourceUrl::AttachmentImage { file, page, size } = request else {
            return AttachmentPolicyOutcome::Default;
        };
        if !settings.layout.legacy() || !settings.allow_local_paths || page.is_some() {
            return AttachmentPolicyOutcome::Default;
        }
        if percent_encode_path_segment(file) == file {
            return AttachmentPolicyOutcome::Default;
        }
        if !self
            .current_page_image_names
            .as_ref()
            .is_some_and(|images| images.contains(file))
        {
            return AttachmentPolicyOutcome::Default;
        }
        let encoded = percent_encode_path_segment(file);
        let owner = match info.category.as_deref() {
            Some(category) if category != "_default" => {
                format!("{category}:{}", info.page)
            }
            _ => info.page.to_string(),
        };
        let size_file = match size.unwrap_or(ImageSize::Medium) {
            ImageSize::Square => "square.jpg",
            ImageSize::Thumbnail => "thumbnail.jpg",
            ImageSize::Small => "small.jpg",
            ImageSize::Medium => "medium.jpg",
        };
        AttachmentPolicyOutcome::Replace {
            display: format!("/local--resized-images/{owner}/{encoded}/{size_file}"),
            original: format!("/local--files/{owner}/{encoded}"),
        }
    }

    fn resolve_html_block(
        &self,
        block: HtmlBlockResource<'_>,
        info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> HtmlBlockOutput {
        if !settings.enable_html_blocks {
            return HtmlBlockOutput::Default;
        }
        let raw_html: Cow<'_, str> = match self.html_blocks {
            HtmlBlockSource::PreRestored(blocks) => block
                .index
                .and_then(|idx| blocks.get(idx.get() - 1))
                .map_or(Cow::Borrowed(block.contents), |s| Cow::Borrowed(s.as_str())),
            HtmlBlockSource::DelayedFragments { delayed, compat } => {
                Cow::Owned(compat.restore(&CompatHtmlFragments::restore_in_order(
                    delayed,
                    block.contents,
                )))
            }
        };
        let index = block.index.map_or(1, NonZeroUsize::get);
        match settings.layout {
            Layout::Wikidot => {
                let full_slug = RenderService::page_info_full_slug(info);
                let full_slug = if full_slug.is_empty() {
                    "search:site"
                } else {
                    full_slug.as_str()
                };
                let hosted_slug = self.html_block_owner_slug.unwrap_or(full_slug);
                if let Some(frame) =
                    RenderService::wikidot_html_block_interwiki_direct_iframe(
                        &raw_html,
                        full_slug,
                        info.language.as_ref(),
                    )
                    .or_else(|| RenderService::wikidot_direct_html_iframe_spec(&raw_html))
                {
                    HtmlBlockOutput::Direct(frame)
                } else {
                    HtmlBlockOutput::Hosted(format!("/{hosted_slug}/html/{index}"))
                }
            }
            Layout::Wikijump => {
                if !matches!(self.html_blocks, HtmlBlockSource::PreRestored(_)) {
                    return HtmlBlockOutput::Default;
                }
                let full_slug = RenderService::page_info_full_slug(info);
                let frame_id = embedded_html_iframe_id(&full_slug, index, &raw_html);
                let srcdoc = inject_autoresize_script(&frame_id, &raw_html);
                HtmlBlockOutput::Direct(DirectIframe {
                    src: None,
                    attributes: vec![
                        ("id".to_owned(), Some(frame_id)),
                        ("srcdoc".to_owned(), Some(srcdoc)),
                        (
                            "sandbox".to_owned(),
                            Some(EMBEDDED_HTML_IFRAME_SANDBOX.to_owned()),
                        ),
                        (
                            "style".to_owned(),
                            Some("width: 100%; height: 0".to_owned()),
                        ),
                        ("class".to_owned(), Some("w-iframe-autoresize".to_owned())),
                        ("frameborder".to_owned(), Some("0".to_owned())),
                        ("allowtransparency".to_owned(), Some("true".to_owned())),
                    ],
                })
            }
        }
    }

    fn resolve_embed_candidate(
        &self,
        candidate: &EmbedCandidate<'_>,
        _info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> EmbedPolicyOutcome {
        if !settings.layout.legacy() {
            return EmbedPolicyOutcome::Default;
        }
        match candidate.kind {
            EmbedKind::Embed => {
                let body = candidate.body.trim();
                if !self.allow_wikidot_styleframe
                    && RenderService::is_wikidot_styleframe_embed_iframe(body)
                {
                    return reject_legacy_embed(candidate.fallback);
                }
                if RenderService::is_wikidot_embed_script_scheme_iframe_body(body) {
                    return EmbedPolicyOutcome::Suppress;
                }
                RenderService::allowed_wikidot_embed_iframe(body).map_or_else(
                    || reject_legacy_embed(candidate.fallback),
                    EmbedPolicyOutcome::AllowHtml,
                )
            }
            EmbedKind::Audio => reject_legacy_embed(candidate.fallback),
            EmbedKind::Video => {
                if candidate.fallback == EmbedFallback::Iframe {
                    render_allowlisted_media_iframe(&candidate.body).map_or_else(
                        || reject_legacy_embed(candidate.fallback),
                        EmbedPolicyOutcome::AllowHtml,
                    )
                } else {
                    reject_legacy_embed(candidate.fallback)
                }
            }
        }
    }

    fn resolve_embed(
        &self,
        embed: &Embed<'_>,
        _info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> EmbedPolicyOutcome {
        if !settings.layout.legacy() {
            return EmbedPolicyOutcome::Default;
        }
        match embed {
            Embed::Iframe { html, .. } => render_allowlisted_media_iframe(html)
                .map_or(EmbedPolicyOutcome::NoMatch, EmbedPolicyOutcome::AllowHtml),
            _ => EmbedPolicyOutcome::Default,
        }
    }

    fn resolve_embed_video(
        &self,
        video: &EmbedVideo<'_>,
        _info: &PageInfo<'_>,
        _settings: &WikitextSettings,
    ) -> EmbedPolicyOutcome {
        render_allowlisted_media(video.payload())
            .map_or(EmbedPolicyOutcome::NoMatch, EmbedPolicyOutcome::AllowHtml)
    }

    fn render_social_with_context(
        &self,
        social: &SocialButtons,
        context: SocialRenderContext<'_>,
        info: &PageInfo<'_>,
        _settings: &WikitextSettings,
    ) -> Option<String> {
        let endpoint = if self.page_preview || info.page.is_empty() {
            format!("http://{}.wikidot.com/ajax-module-connector.php", info.site)
        } else {
            let full_slug = RenderService::page_info_full_slug(info);
            format!("http://{}.wikidot.com/{full_slug}", info.site)
        };
        let site_name = self.current_site.map_or("", |site| site.name.as_str());
        let mut used = self
            .social_ids
            .lock()
            .expect("social id mutex is not poisoned");
        let social_id = next_social_id(context.id, &mut used);
        Some(render_wikidot_social_module(
            social, &endpoint, site_name, &social_id,
        ))
    }

    fn wikidot_tabview_init_script(&self) -> Option<&str> {
        Some(WIKIDOT_TABVIEW_INIT_SCRIPT)
    }
}

fn reject_legacy_embed(fallback: EmbedFallback) -> EmbedPolicyOutcome {
    match fallback {
        EmbedFallback::Iframe | EmbedFallback::SuppressedInline => {
            EmbedPolicyOutcome::AllowHtml(LEGACY_EMBED_NO_MATCH.to_owned())
        }
        EmbedFallback::ErrorBlock | EmbedFallback::SuppressedBlock => {
            EmbedPolicyOutcome::NoMatch
        }
    }
}

fn next_social_id(requirement_id: &str, used: &mut HashSet<u32>) -> String {
    let mut hash = requirement_id.bytes().fold(5381_u32, |hash, byte| {
        hash.wrapping_mul(33).wrapping_add(u32::from(byte))
    });
    loop {
        let nonce = 10_000 + hash % 90_000;
        if used.insert(nonce) {
            return format!("social{nonce}");
        }
        hash = hash.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::render::wikidot_site;
    use crate::services::settings::PageRatingType;
    use ftml::data::ScoreValue;
    use ftml::render::html::HtmlRender;
    use ftml::settings::WikitextMode;
    use ftml::tree::{Bibliography, Element, SyntaxTree};
    use sha2::{Digest, Sha256};

    const NO_MATCH: &str =
        r#"<div class="error-block">Sorry, no match for the embedded content.</div>"#;

    fn expect_direct_iframe(output: HtmlBlockOutput) -> DirectIframe {
        let HtmlBlockOutput::Direct(frame) = output else {
            panic!("expected sandboxed direct iframe for Wikijump: {output:?}");
        };
        frame
    }

    #[test]
    #[should_panic(expected = "expected sandboxed direct iframe")]
    fn expect_direct_iframe_rejects_non_direct_html_block_output() {
        let _ = expect_direct_iframe(HtmlBlockOutput::Default);
    }

    fn fallback_test_page_info(
        page: &'static str,
        title: &'static str,
    ) -> PageInfo<'static> {
        PageInfo {
            page: Cow::Borrowed(page),
            category: None,
            site: Cow::Borrowed("scp-wiki"),
            title: Cow::Borrowed(title),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        }
    }

    fn render_wikidot_with_handle(
        source: &str,
        page_info: &PageInfo<'_>,
        handle: &DeepwellRenderHandle<'_>,
    ) -> ftml::render::html::HtmlOutput {
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let tokens = ftml::tokenize(source);
        let (tree, errors) = ftml::parse(&tokens, page_info, &settings).into();
        assert!(errors.is_empty(), "{errors:#?}");
        HtmlRender.render_with_handle(&tree, page_info, &settings, handle)
    }

    #[test]
    fn page_existence_and_user_info_forward_or_default_open() {
        let empty =
            DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[]);
        assert!(empty.page_exists("scp-wiki", "missing"));
        assert_eq!(empty.page_title("scp-wiki", "missing"), None);
        assert_eq!(empty.current_page_images(), None);
        assert_eq!(empty.user_info("someone"), None);

        let mut existence = PageExistenceSnapshot::from_pages([(
            ("scp-wiki".to_owned(), "existing".to_owned()),
            true,
        )]);
        existence.set_current_page_images(vec!["photo#1.png".to_owned()]);
        let user_info = UserInfoSnapshot::from_observed(vec![UserInfo {
            user_id: 7,
            user_name: Cow::Borrowed("Tester"),
            user_slug: Cow::Borrowed("tester"),
            user_karma: ftml::data::KarmaLevel::Zero,
            user_avatar_data: Cow::Borrowed(""),
            user_profile_url: Cow::Borrowed("https://example.test/u/tester"),
        }]);
        let handle = DeepwellRenderHandle::new(
            Some(&existence),
            Some(&user_info),
            None,
            None,
            true,
            false,
            None,
            &[],
        );
        assert!(handle.page_exists("scp-wiki", "existing"));
        assert!(!handle.page_exists("scp-wiki", "missing"));
        assert_eq!(handle.page_title("scp-wiki", "existing"), None);
        assert_eq!(
            handle.current_page_images(),
            Some(&["photo#1.png".to_owned()][..]),
        );
        assert_eq!(handle.user_info("tester").map(|info| info.user_id), Some(7),);
        assert!(handle.mailto_enabled());
    }

    #[test]
    fn list_pages_handle_indexes_current_page_images() {
        let mut existence = PageExistenceSnapshot::from_pages([]);
        existence.set_current_page_images(vec!["photo.png".to_owned()]);
        let compat = CompatHtmlFragments::new("");
        let handle =
            DeepwellRenderHandle::for_list_pages(Some(&existence), &[], &compat, true);
        assert_eq!(
            handle.current_page_images(),
            Some(&["photo.png".to_owned()][..])
        );
    }

    #[test]
    fn resolve_url_localizes_matching_absolute_urls_and_keeps_file_links_relative() {
        let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
        let mut config = Config::integration_testing();
        config.files_domain = ".wjfiles.localhost".to_owned();
        config.files_domain_no_dot = "wjfiles.localhost".to_owned();
        let page_info = fallback_test_page_info("scp-9506", "SCP-9506");
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let handle = DeepwellRenderHandle::new(
            None,
            None,
            Some(&site),
            Some(&config),
            true,
            false,
            None,
            &[],
        );

        let image_source = FileSource::Url(Cow::Borrowed(
            "http://scp-wiki.wikidot.com/local--files/scp-9506/pic.png",
        ));
        assert_eq!(
            handle.resolve_url(ResourceUrl::Image(&image_source), &page_info, &settings),
            UrlPolicyOutcome::Replace(
                "https://scp-wiki-en-corpus.wjfiles.localhost/local--files/scp-9506/pic.png"
                    .to_owned(),
            ),
        );
        let mut no_local = settings.clone();
        no_local.allow_local_paths = false;
        assert_eq!(
            handle.resolve_url(ResourceUrl::Image(&image_source), &page_info, &no_local),
            UrlPolicyOutcome::Default,
        );

        let link = LinkLocation::Url(Cow::Borrowed(
            "https://scp-wiki.wdfiles.com/local--files/scp-9506/data.tsv",
        ));
        assert_eq!(
            handle.resolve_url(
                ResourceUrl::Link {
                    location: &link,
                    kind: ftml::tree::LinkType::Direct,
                },
                &page_info,
                &settings,
            ),
            UrlPolicyOutcome::Replace(
                "https://scp-wiki-en-corpus.wjfiles.localhost/local--files/scp-9506/data.tsv"
                    .to_owned(),
            ),
        );
        assert_eq!(
            handle.resolve_url(
                ResourceUrl::FileLink("elements.tsv"),
                &page_info,
                &settings
            ),
            UrlPolicyOutcome::Default,
        );
        assert_eq!(
            handle.resolve_url(
                ResourceUrl::Image(&FileSource::File1 {
                    file: Cow::Borrowed("pic.png"),
                }),
                &page_info,
                &settings,
            ),
            UrlPolicyOutcome::Default,
        );
    }

    #[test]
    fn resolve_attachment_image_encodes_first_attachment_urls_and_preserves_raw_alt() {
        let mut existence = PageExistenceSnapshot::from_pages([]);
        existence.set_current_page_images(vec![
            "photo#1.jpeg".to_owned(),
            "plain.png".to_owned(),
        ]);
        let handle = DeepwellRenderHandle::new(
            Some(&existence),
            None,
            None,
            None,
            true,
            false,
            None,
            &[],
        );
        let mut page_info = fallback_test_page_info("sample", "Sample");
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

        let html =
            render_wikidot_with_handle("[[image :first]]", &page_info, &handle).body;
        assert!(html.contains(r#"alt="photo#1.jpeg""#), "{html}");
        assert!(
            html.contains("/local--files/sample/photo%231.jpeg"),
            "{html}"
        );
        assert!(
            html.contains("/local--resized-images/sample/photo%231.jpeg/medium.jpg"),
            "{html}",
        );

        page_info.category = Some(Cow::Borrowed("log"));
        for (size, suffix) in [
            (Some(ImageSize::Square), "square.jpg"),
            (Some(ImageSize::Thumbnail), "thumbnail.jpg"),
            (Some(ImageSize::Small), "small.jpg"),
            (Some(ImageSize::Medium), "medium.jpg"),
            (None, "medium.jpg"),
        ] {
            assert_eq!(
                handle.resolve_attachment_image(
                    ResourceUrl::AttachmentImage {
                        file: "photo#1.jpeg",
                        page: None,
                        size,
                    },
                    &page_info,
                    &settings,
                ),
                AttachmentPolicyOutcome::Replace {
                    display: format!(
                        "/local--resized-images/log:sample/photo%231.jpeg/{suffix}"
                    ),
                    original: "/local--files/log:sample/photo%231.jpeg".to_owned(),
                },
            );
        }
        assert_eq!(
            handle.resolve_attachment_image(
                ResourceUrl::AttachmentImage {
                    file: "plain.png",
                    page: None,
                    size: None,
                },
                &page_info,
                &settings,
            ),
            AttachmentPolicyOutcome::Default,
        );
        assert_eq!(
            handle.resolve_attachment_image(
                ResourceUrl::AttachmentImage {
                    file: "photo#1.jpeg",
                    page: Some("other"),
                    size: None,
                },
                &page_info,
                &settings,
            ),
            AttachmentPolicyOutcome::Default,
        );
        assert_eq!(
            handle.resolve_attachment_image(
                ResourceUrl::AttachmentImage {
                    file: "missing#1.png",
                    page: None,
                    size: None,
                },
                &page_info,
                &settings,
            ),
            AttachmentPolicyOutcome::Default,
        );
        assert_eq!(
            handle.resolve_attachment_image(
                ResourceUrl::FileLink("photo#1.jpeg"),
                &page_info,
                &settings,
            ),
            AttachmentPolicyOutcome::Default,
        );
    }

    #[test]
    fn page_body_and_list_page_rows_share_social_dom_id_allocator() {
        let page_info = fallback_test_page_info("sample", "Sample");
        let compat = CompatHtmlFragments::new("");
        let body = DeepwellRenderHandle::new_with_social_ids(
            None,
            None,
            None,
            None,
            true,
            false,
            None,
            &[],
            compat.social_id_allocator(),
        );
        let row = DeepwellRenderHandle::for_list_pages_with_social_ids(
            None,
            &[],
            &compat,
            compat.current_site(),
            compat.page_preview(),
            true,
            compat.social_id_allocator(),
        );

        let body_html =
            render_wikidot_with_handle("[[social reddit]]", &page_info, &body).body;
        let row_html =
            render_wikidot_with_handle("[[social reddit]]", &page_info, &row).body;
        let body_id = body_html
            .split("id=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .expect("body social DOM id");
        let row_id = row_html
            .split("id=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .expect("ListPages row social DOM id");
        assert_ne!(body_id, row_id, "{body_html}\n{row_html}");
        assert!(
            body_html.contains(&format!("var socialspan = $j(\"#{body_id}\")[0];")),
            "{body_html}",
        );
        assert!(
            row_html.contains(&format!("var socialspan = $j(\"#{row_id}\")[0];")),
            "{row_html}",
        );
    }

    #[test]
    fn list_page_social_render_uses_the_enclosing_site_and_preview_context() {
        let mut site = wikidot_site("scp-wiki", None);
        site.name = "Test Site".to_owned();
        let page_info = fallback_test_page_info("sample", "Sample");

        let saved_html = {
            let mut compat = CompatHtmlFragments::new("");
            compat.set_page_context(Some(site.clone()), false);
            let handle = DeepwellRenderHandle::for_list_pages_with_social_ids(
                None,
                &[],
                &compat,
                compat.current_site(),
                compat.page_preview(),
                true,
                compat.social_id_allocator(),
            );
            render_wikidot_with_handle("[[social fark]]", &page_info, &handle).body
        };
        assert!(saved_html.contains("new_comment=Test+Site"), "{saved_html}");
        assert!(
            saved_html.contains("scp-wiki.wikidot.com%2Fsample"),
            "{saved_html}"
        );

        let preview_html = {
            let mut compat = CompatHtmlFragments::new("");
            compat.set_page_context(Some(site), true);
            let handle = DeepwellRenderHandle::for_list_pages_with_social_ids(
                None,
                &[],
                &compat,
                compat.current_site(),
                compat.page_preview(),
                true,
                compat.social_id_allocator(),
            );
            render_wikidot_with_handle("[[social fark]]", &page_info, &handle).body
        };
        assert!(
            preview_html.contains("ajax-module-connector.php"),
            "{preview_html}"
        );
        assert!(
            preview_html.contains("new_comment=Test+Site"),
            "{preview_html}"
        );
        assert!(!preview_html.contains("%2Fsample"), "{preview_html}");
    }

    #[test]
    fn attachment_name_index_resolves_large_page_attachment_sets() {
        let mut existence = PageExistenceSnapshot::from_pages([]);
        existence.set_current_page_images(
            (0..10_000)
                .map(|index| format!("image-{index}#1.png"))
                .collect(),
        );
        let handle = DeepwellRenderHandle::new(
            Some(&existence),
            None,
            None,
            None,
            true,
            false,
            None,
            &[],
        );
        let page_info = fallback_test_page_info("sample", "Sample");
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

        for index in 0..10_000 {
            let file = format!("image-{index}#1.png");
            assert!(matches!(
                handle.resolve_attachment_image(
                    ResourceUrl::AttachmentImage {
                        file: &file,
                        page: None,
                        size: None,
                    },
                    &page_info,
                    &settings,
                ),
                AttachmentPolicyOutcome::Replace { .. },
            ));
        }
        assert!(matches!(
            handle.resolve_attachment_image(
                ResourceUrl::AttachmentImage {
                    file: "plain.png",
                    page: None,
                    size: None,
                },
                &page_info,
                &settings,
            ),
            AttachmentPolicyOutcome::Default,
        ));
    }

    #[test]
    fn resolve_html_block_handles_wikidot_wikijump_disabled_and_delayed_fragments() {
        let mut settings =
            WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let page_info = PageInfo {
            page: Cow::Borrowed(""),
            category: None,
            site: Cow::Borrowed("scp-wiki"),
            title: Cow::Borrowed(""),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let blocks = ["<p>hosted</p>".to_owned()];
        let handle =
            DeepwellRenderHandle::new(None, None, None, None, true, false, None, &blocks);
        let attributes = ftml::tree::AttributeMap::new();
        let resource = HtmlBlockResource {
            index: NonZeroUsize::new(1),
            contents: "<p>placeholder</p>",
            attributes: &attributes,
            code_placeholder_offsets: &[],
        };
        settings.enable_html_blocks = false;
        assert_eq!(
            handle.resolve_html_block(resource, &page_info, &settings),
            HtmlBlockOutput::Default,
        );

        settings.enable_html_blocks = true;
        assert_eq!(
            handle.resolve_html_block(resource, &page_info, &settings),
            HtmlBlockOutput::Hosted("/search:site/html/1".to_owned()),
        );

        let wj_settings =
            WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let wj_info = fallback_test_page_info("scp-173", "SCP-173");
        let frame = expect_direct_iframe(handle.resolve_html_block(
            resource,
            &wj_info,
            &wj_settings,
        ));
        assert_eq!(frame.src, None);
        assert!(frame.attributes.iter().any(|(name, value)| {
            name == "sandbox" && value.as_deref() == Some(EMBEDDED_HTML_IFRAME_SANDBOX)
        }));
        assert!(frame.attributes.iter().any(|(name, value)| {
            name == "class" && value.as_deref() == Some("w-iframe-autoresize")
        }));
        assert!(frame.attributes.iter().any(|(name, value)| {
            name == "srcdoc"
                && value.as_deref().is_some_and(|doc| {
                    doc.contains("<p>hosted</p>") && doc.contains("wj-iframe-resize")
                })
        }));

        let mut delayed = CompatHtmlFragments::new("");
        let marker = delayed
            .push_html(r#"<iframe src="https://example.com/a"></iframe>"#.to_owned());
        let compat = CompatHtmlFragments::new("");
        let delayed_slice = [delayed];
        let delayed_handle =
            DeepwellRenderHandle::for_list_pages(None, &delayed_slice, &compat, true);
        let delayed_resource = HtmlBlockResource {
            index: NonZeroUsize::new(1),
            contents: &marker,
            attributes: &attributes,
            code_placeholder_offsets: &[],
        };
        assert_eq!(
            delayed_handle.resolve_html_block(delayed_resource, &wj_info, &settings),
            HtmlBlockOutput::Direct(DirectIframe {
                src: None,
                attributes: vec![(
                    "src".to_owned(),
                    Some("https://example.com/a".to_owned())
                )],
            }),
        );
        assert_eq!(
            delayed_handle.resolve_html_block(delayed_resource, &wj_info, &wj_settings),
            HtmlBlockOutput::Default,
        );
    }

    #[test]
    fn resolve_embed_variants_and_layout_defaults() {
        let page_info = fallback_test_page_info("embed", "Embed");
        let wikidot = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let wikijump = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let handle =
            DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[]);

        let candidate = EmbedCandidate {
            kind: EmbedKind::Embed,
            attributes: ftml::tree::AttributeMap::new(),
            source: Cow::Borrowed(""),
            body: Cow::Borrowed(r#"<iframe src="https://example.com/x"></iframe>"#),
            fallback: EmbedFallback::Iframe,
            error_spacing: ftml::tree::EmbedErrorSpacing::default(),
        };
        assert_eq!(
            handle.resolve_embed_candidate(&candidate, &page_info, &wikijump),
            EmbedPolicyOutcome::Default,
        );

        let allowed_html = concat!(
            r#"<iframe src="https://player.vimeo.com/video/1" width="640" height="360""#,
            r#" frameborder="0"></iframe>"#,
        );
        let allowed_iframe = Embed::Iframe {
            url: Cow::Borrowed("https://player.vimeo.com/video/1"),
            html: Cow::Borrowed(allowed_html),
        };
        let blocked_iframe = Embed::Iframe {
            url: Cow::Borrowed("https://evil.example/embed"),
            html: Cow::Borrowed(r#"<iframe src="https://evil.example/embed"></iframe>"#),
        };
        let youtube = Embed::Youtube {
            video_id: Cow::Borrowed("abc"),
        };
        assert_eq!(
            handle.resolve_embed(&allowed_iframe, &page_info, &wikijump),
            EmbedPolicyOutcome::Default,
        );
        assert_eq!(
            handle.resolve_embed(&allowed_iframe, &page_info, &wikidot),
            EmbedPolicyOutcome::AllowHtml(
                render_allowlisted_media_iframe(allowed_html)
                    .expect("allowlisted vimeo iframe"),
            ),
        );
        assert_eq!(
            handle.resolve_embed(&blocked_iframe, &page_info, &wikidot),
            EmbedPolicyOutcome::NoMatch,
        );
        assert_eq!(
            handle.resolve_embed(&youtube, &page_info, &wikidot),
            EmbedPolicyOutcome::Default,
        );

        let payload = concat!(
            r#"<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ" width="560""#,
            r#" height="315" frameborder="0" allowfullscreen></iframe>"#,
        );
        let source = format!("[[embedvideo]]{payload}[[/embedvideo]]");
        let video: EmbedVideo<'static> = serde_json::from_value(serde_json::json!({
            "source": source,
            "payload": payload,
            "source-sha256": hex::encode(Sha256::digest(source.as_bytes())),
        }))
        .unwrap();
        let rendered = render_allowlisted_media(payload).expect("allowlisted youtube");
        assert_eq!(
            handle.resolve_embed_video(&video, &page_info, &wikidot),
            EmbedPolicyOutcome::AllowHtml(rendered),
        );
        assert_eq!(
            reject_legacy_embed(EmbedFallback::Iframe),
            EmbedPolicyOutcome::AllowHtml(NO_MATCH.to_owned()),
        );
        assert_eq!(
            reject_legacy_embed(EmbedFallback::SuppressedInline),
            EmbedPolicyOutcome::AllowHtml(NO_MATCH.to_owned()),
        );
        assert_eq!(
            reject_legacy_embed(EmbedFallback::ErrorBlock),
            EmbedPolicyOutcome::NoMatch,
        );
        assert_eq!(
            reject_legacy_embed(EmbedFallback::SuppressedBlock),
            EmbedPolicyOutcome::NoMatch,
        );
        let bad_source = "[[embedvideo]]nope[[/embedvideo]]";
        let bad_video: EmbedVideo<'static> = serde_json::from_value(serde_json::json!({
            "source": bad_source,
            "payload": "nope",
            "source-sha256": hex::encode(Sha256::digest(bad_source.as_bytes())),
        }))
        .unwrap();
        assert_eq!(
            handle.resolve_embed_video(&bad_video, &page_info, &wikidot),
            EmbedPolicyOutcome::NoMatch,
        );
    }

    #[test]
    fn list_pages_rejects_styleframe_when_lifecycle_disallows_it() {
        let page_info = fallback_test_page_info("standalone", "Standalone");
        let mut settings =
            WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        settings.enable_page_syntax = true;
        let compat = CompatHtmlFragments::new("");
        for (body, expected_allowed) in [
            (
                r#"<iframe src="//interwiki.scp-jp.org/styleFrame.html?bhl" name="typeFrame"></iframe>"#,
                r#"<iframe src="/-/wikidot-interwiki/styleFrame.html?bhl" name="typeFrame"></iframe>"#,
            ),
            (
                r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/styleFrame.html?bhl" name="typeFrame"></iframe>"#,
                r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/styleFrame.html?bhl" name="typeFrame"></iframe>"#,
            ),
            (
                r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/styleFrame.html?%40import%20url(%22https%3A%2F%2Fscp-wiki-cn.wdfiles.com%2Flocal--code%2Ftheme%253Ablack-rain%2F2%22)%3B" name="styleFrame"></iframe>"#,
                r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/styleFrame.html?%40import%20url(%22https%3A%2F%2Fscp-wiki-cn.wdfiles.com%2Flocal--code%2Ftheme%253Ablack-rain%2F2%22)%3B" name="styleFrame"></iframe>"#,
            ),
        ] {
            let candidate = EmbedCandidate {
                kind: EmbedKind::Embed,
                attributes: ftml::tree::AttributeMap::new(),
                source: Cow::Borrowed(""),
                body: Cow::Borrowed(body),
                fallback: EmbedFallback::Iframe,
                error_spacing: ftml::tree::EmbedErrorSpacing::default(),
            };
            let blocked = DeepwellRenderHandle::for_list_pages(None, &[], &compat, false);
            assert_eq!(
                blocked.resolve_embed_candidate(&candidate, &page_info, &settings),
                EmbedPolicyOutcome::AllowHtml(NO_MATCH.to_owned()),
                "{body}",
            );
            let allowed = DeepwellRenderHandle::for_list_pages(None, &[], &compat, true);
            assert_eq!(
                allowed.resolve_embed_candidate(&candidate, &page_info, &settings),
                EmbedPolicyOutcome::AllowHtml(expected_allowed.to_owned()),
                "{body}",
            );
        }
    }

    #[test]
    fn bibliography_embeds_enforce_allowlist_and_preserve_ordinary_iframes() {
        let ordinary =
            r#"[[iframe https://example.com bogus=bare width="41" height="42"]]"#;
        let rendered_ordinary = concat!(
            r#"<iframe src="https://example.com" align="" frameborder="" "#,
            r#"height="42" scrolling="" width="" class="" style=""></iframe>"#,
        );
        let blocked_video = format!("[[embedvideo]]{rendered_ordinary}[[/embedvideo]]");
        let allowed_vimeo = concat!(
            r#"<iframe src="https://player.vimeo.com/video/1" width="640" height="360""#,
            r#" frameborder="0" allowfullscreen></iframe>"#,
        );
        let allowed_entity = concat!(
            r#"<iframe src="https://player.vimeo.com/video/1" width="640" height="360""#,
            r#" frameborder="0" title='a &#150; b'></iframe>"#,
        );
        let page_info = fallback_test_page_info("bib", "Bib");
        let handle =
            DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[]);

        let source = format!(
            "[[bibliography]]\n+ Title\n{ordinary}\n\n{blocked_video}\n\n[[embedvideo]]{allowed_vimeo}[[/embedvideo]]\n\n[[embedvideo]]{allowed_entity}[[/embedvideo]]\n[[/bibliography]]\n\n{ordinary}",
        );
        let html = render_wikidot_with_handle(&source, &page_info, &handle).body;
        assert_eq!(html.matches(rendered_ordinary).count(), 2, "{html}");
        assert!(html.contains(NO_MATCH), "{html}");
        assert!(
            html.contains(r#"allowfullscreen="allowfullscreen""#),
            "{html}"
        );
        assert!(html.contains(r#"title="a – b""#), "{html}");

        let mut tree = SyntaxTree {
            elements: vec![Element::BibliographyBlock {
                index: 0,
                title: None,
                hide: false,
            }],
            ..SyntaxTree::default()
        };
        let mut bib = Bibliography::new();
        bib.add(
            Cow::Borrowed("ref"),
            vec![Element::Embed(Box::new(Embed::Iframe {
                url: Cow::Borrowed("https://evil.example/embed"),
                html: Cow::Borrowed(
                    r#"<iframe src="https://evil.example/embed"></iframe>"#,
                ),
            }))],
        );
        tree.bibliographies.push(bib);
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let rendered = HtmlRender
            .render_with_handle(&tree, &page_info, &settings, &handle)
            .body;
        assert!(!rendered.contains("evil.example"), "{rendered}");
        assert!(rendered.contains(NO_MATCH), "{rendered}");
    }

    #[test]
    fn social_buttons_render_live_shape_with_unique_legacy_ids() {
        let mut used = HashSet::new();
        let first =
            next_social_id("wj-social-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", &mut used);
        let second =
            next_social_id("wj-social-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", &mut used);
        assert!(first.starts_with("social") && first.len() == 11);
        assert!(first[6..].bytes().all(|byte| byte.is_ascii_digit()));
        assert_ne!(first, second);

        let mut colliding = HashSet::new();
        let num = |id: String| id.strip_prefix("social").unwrap().parse::<u32>().unwrap();
        assert_eq!(
            (
                num(next_social_id("", &mut colliding)),
                num(next_social_id("", &mut colliding))
            ),
            (15_381, 15_382),
        );

        let page_info = fallback_test_page_info("scp-123", "SCP-123");
        let preview_handle =
            DeepwellRenderHandle::new(None, None, None, None, true, true, None, &[]);
        let preview = render_wikidot_with_handle(
            "[[social reddit,FACEBOOK,facebook]]",
            &page_info,
            &preview_handle,
        );
        assert!(preview.resource_requirements.is_empty(), "{preview:?}");
        assert!(!preview.body.contains("wj-social"));
        assert!(preview.body.contains(r#"title="Reddit""#));
        assert!(preview.body.contains(r#"title="Facebook""#));
        assert!(!preview.body.contains(r#"title="BlinkList""#));
        assert!(
            preview.body.contains(
                "http%3A%2F%2Fscp-wiki.wikidot.com%2Fajax-module-connector.php"
            ) || preview.body.contains("ajax-module-connector.php"),
            "{}",
            preview.body,
        );

        let saved_handle =
            DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[]);
        let saved =
            render_wikidot_with_handle("[[social reddit]]", &page_info, &saved_handle);
        assert!(saved.body.contains("scp-123"), "{}", saved.body);
        assert!(!saved.body.contains("ajax-module-connector.php"));

        let invalid = render_wikidot_with_handle(
            "[[social Reddit,FACEBOOK]]",
            &page_info,
            &preview_handle,
        );
        assert_eq!(invalid.body.matches(r#"<a href="""#).count(), 2);

        let anchored = render_wikidot_with_handle(
            r#"[[a href="/A"]]x[[social]]y[[/a]]"#,
            &page_info,
            &preview_handle,
        );
        assert!(anchored.body.contains(r#"title="BlinkList""#));
        assert!(anchored.body.contains(r#"<a href="/A">x"#));
        assert!(anchored.body.contains("y</a>"));
    }

    #[test]
    fn rate_module_inside_footnote_preserves_arguments_and_body_as_text() {
        let source = concat!(
            "[[footnote]]\n",
            "[[module Rate show=\"stars\"]]\n",
            "Body %%rating%%\n",
            "[[/module]]\n",
            "[[/footnote]]",
        );
        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut prepared = source.to_owned();
        ftml::preprocess_for_layout(&mut prepared, Layout::Wikidot);
        let tokens = ftml::tokenize(&prepared);
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        let handle =
            DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[])
                .with_rate_context(Some(RateModuleContext {
                    rating_type: PageRatingType::PlusMinus,
                    score: ScoreValue::Integer(0),
                    rating_votes: None,
                    nice_score_easter_egg: false,
                }));
        let rendered = HtmlRender
            .render_with_handle(&tree, &page_info, &settings, &handle)
            .body;

        assert!(
            rendered.contains("[[module Rate show=&quot;stars&quot;]]"),
            "{rendered}"
        );
        assert!(rendered.contains("Body %%rating%%"), "{rendered}");
        assert!(!rendered.contains("page-rate-widget-box"), "{rendered}");
    }

    #[test]
    fn rate_module_without_context_renders_empty() {
        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut prepared = "[[module Rate]]\n".to_owned();
        ftml::preprocess_for_layout(&mut prepared, Layout::Wikidot);
        let tokens = ftml::tokenize(&prepared);
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        let handle =
            DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[]);
        let rendered = HtmlRender
            .render_with_handle(&tree, &page_info, &settings, &handle)
            .body;

        assert!(rendered.is_empty(), "{rendered}");
    }

    #[test]
    fn typed_rate_module_inside_footnote_preserves_arguments_and_body_as_text() {
        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let tree = SyntaxTree {
            elements: vec![Element::FootnoteBlock {
                title: None,
                hide: false,
                wikidot_wrappers: Box::default(),
                wikidot_inline_suffix: false,
                wikidot_inline_prefix: false,
                wikidot_tail_attached: false,
                wikidot_head_attached: false,
            }],
            footnotes: vec![vec![Element::Module(Box::new(Module::Rate {
                arguments: vec![ftml::tree::RawModuleArgument {
                    name: Cow::Borrowed("show"),
                    value: Cow::Borrowed("stars"),
                }],
                body: Some(Cow::Borrowed("Body %%rating%%")),
            }))]],
            ..SyntaxTree::default()
        };
        let handle =
            DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[]);
        let rendered = HtmlRender
            .render_with_handle(&tree, &page_info, &settings, &handle)
            .body;

        assert!(
            rendered.contains("[[module Rate show=\"stars\"]]"),
            "{rendered}"
        );
        assert!(rendered.contains("Body %%rating%%"), "{rendered}");
        assert!(!rendered.contains("page-rate-widget-box"), "{rendered}");
    }
}
