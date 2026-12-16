/*
 * services/render/service/nav_syntax.rs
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

use super::{
    CompatHtmlFragments, CompatTextFragments, CorpusRenderScope, CorpusRenderTrace,
    InnerPreparedRenderWikitext, OuterPreparedRenderWikitext, PageInfo, ParseError,
    ParsedFtmlRender, RenderService, WikitextSettings,
};
use ftml::tree::{Gallery, SyntaxTree};
use std::sync::{Arc, Mutex, OnceLock};

const MAX_NAV_SOURCES: usize = 16;
const MAX_NAV_BYTES: usize = 32 * 1024;

#[derive(Debug, Default)]
pub(crate) struct NavSyntaxCache {
    text: OnceLock<CompatTextFragments>,
    html: OnceLock<CompatHtmlFragments>,
    entries: Mutex<Vec<Arc<NavSyntax>>>,
}

#[derive(Debug)]
struct NavSyntax {
    site_id: i64,
    source: String,
    settings: WikitextSettings,
    preprocessed: String,
    embed_iframes: Vec<String>,
    tree: SyntaxTree<'static>,
    errors: Vec<ParseError>,
    galleries: Vec<(String, Gallery<'static>)>,
}

fn cacheable_syntax(source: &str) -> bool {
    if source.len() > MAX_NAV_BYTES {
        return false;
    }
    let lower = source.to_ascii_lowercase();
    !lower.contains("iftags") && !lower.contains("ifcategory")
}

impl NavSyntaxCache {
    pub(super) fn text_fragments(&self, source: &str) -> CompatTextFragments {
        self.text
            .get_or_init(|| CompatTextFragments::new(""))
            .empty_for_source(source)
    }

    pub(super) fn html_fragments(&self, source: &str) -> CompatHtmlFragments {
        self.html
            .get_or_init(|| CompatHtmlFragments::new(""))
            .empty_for_source(source)
    }

    pub(super) fn parse(
        &self,
        site_id: i64,
        outer: OuterPreparedRenderWikitext,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        trace: Option<(&CorpusRenderTrace, CorpusRenderScope)>,
    ) -> ParsedFtmlRender {
        let cached = self.entries.lock().ok().and_then(|entries| {
            entries
                .iter()
                .find(|entry| {
                    entry.site_id == site_id
                        && entry.source == outer.wikitext
                        && entry.settings == *settings
                })
                .cloned()
        });
        if let Some(cached) = cached {
            return ParsedFtmlRender {
                prepared: InnerPreparedRenderWikitext {
                    wikitext: cached.preprocessed.clone(),
                    included_pages: outer.included_pages,
                    protection: outer.protection,
                    wikidot_embed_iframes: cached.embed_iframes.clone(),
                    image_captions: Vec::new(),
                    timings: outer.timings,
                },
                tree: cached.tree.clone(),
                errors: cached.errors.clone(),
                explicit_galleries: cached.galleries.clone(),
            };
        }
        let source =
            (outer.wikitext.len() <= MAX_NAV_BYTES).then(|| outer.wikitext.clone());
        let prepared = RenderService::prepare_inner_render_wikitext(outer, settings);
        let parsed = ParsedFtmlRender::parse(prepared, page_info, settings, trace);
        if let Some(source) = source
            && cacheable_syntax(&parsed.prepared.wikitext)
            && let Ok(mut entries) = self.entries.lock()
            && entries.len() < MAX_NAV_SOURCES
            && !entries.iter().any(|entry| {
                entry.site_id == site_id
                    && entry.source == source
                    && entry.settings == *settings
            })
        {
            entries.push(Arc::new(NavSyntax {
                site_id,
                source,
                settings: settings.clone(),
                preprocessed: parsed.prepared.wikitext.clone(),
                embed_iframes: parsed.prepared.wikidot_embed_iframes.clone(),
                tree: parsed.tree.clone(),
                errors: parsed.errors.clone(),
                galleries: parsed.explicit_galleries.clone(),
            }));
        }
        parsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_syntax_retains_separate_registries_and_avoids_authored_collisions() {
        let cache = NavSyntaxCache::default();
        let mut first = cache.text_fragments("abc");
        let mut second = cache.text_fragments("def");
        let marker = first.push("one");
        assert_eq!(marker, second.push("two"));
        assert_ne!(marker, cache.text_fragments(&marker).push("three"));
        let mut left = cache.html_fragments("abc");
        let mut right = cache.html_fragments("def");
        let marker = left.push_html("left".into());
        assert_eq!(marker, right.push_html("right".into()));
        assert_ne!(
            marker,
            cache.html_fragments(&marker).push_html("other".into())
        );
        assert_eq!(left.restore(&marker), "left");
        assert_eq!(right.restore(&marker), "right");
    }

    #[test]
    fn page_conditionals_and_large_inputs_bypass_nav_syntax_reuse() {
        assert!(!cacheable_syntax("[[ifTags +one]]hi[[/iftags]]"));
        assert!(!cacheable_syntax("[[IFCATEGORY system]]hi[[/IFCATEGORY]]"));
        assert!(!cacheable_syntax(&"x".repeat(MAX_NAV_BYTES + 1)));
        assert!(cacheable_syntax("[[[news]]]"));
    }
}
