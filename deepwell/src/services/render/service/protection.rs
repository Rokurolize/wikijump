/*
 * services/render/service/protection.rs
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

#[cfg(test)]
use super::constants::GENERATED_COMPAT_TABLE_REGEX;
use super::{
    CompatHtmlFragments, CompatTextFragments, LiteralRegionIndex, PageRef,
    ProtectedWikidotColorSpans, ProtectedWikidotInlineHtml, RenderService,
    WIKIDOT_BOLD_COLOR_SPAN_REGEX, WIKIDOT_BOLD_OUTER_COLOR_SPAN_REGEX,
    WIKIDOT_LOCAL_LINK_REGEX, WikidotCompatLinkTitleMap, WikidotWikipediaLink,
    WikitextSettings, collect_fallback_page_references, native_list_page_link_ref,
    protect_wikidot_color_spans, protect_wikidot_inline_html_spans,
    restore_protected_wikidot_color_spans, restore_protected_wikidot_inline_html,
};
#[cfg(test)]
use super::{
    ProtectedWikidotCompatHtml, find_balanced_ul_end, neutralize_authored_markers,
    protect_css_modules_before_first_list_pages, wikidot_compat_html_marker,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::services::render) struct ProtectedWikidotCompatLink {
    pub(in crate::services::render) anchor: String,
    pub(in crate::services::render) marker: String,
}

#[derive(Debug)]
struct ArmedProtectionGuard;

impl Drop for ArmedProtectionGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        panic!("render protection bundle dropped before restoration");
    }
}

#[must_use = "restore the Wikidot protection bundle before dropping it"]
#[derive(Debug)]
pub(in crate::services::render) struct RenderProtectionBundle {
    pub(in crate::services::render) wikidot_css_modules: Vec<String>,
    pub(in crate::services::render) wikidot_inline_html: Vec<ProtectedWikidotInlineHtml>,
    pub(in crate::services::render) wikidot_color_spans: ProtectedWikidotColorSpans,
    pub(in crate::services::render) wikidot_compat_html: CompatHtmlFragments,
    pub(in crate::services::render) wikidot_compat_text: CompatTextFragments,
    native_list_wikipedia_links: Vec<WikidotWikipediaLink>,
    armed: ArmedProtectionGuard,
}

#[derive(Debug)]
pub(in crate::services::render) struct DefusedRenderProtection;

#[derive(Debug)]
pub(in crate::services::render) struct RenderProtectionParts {
    pub(in crate::services::render) wikidot_css_modules: Vec<String>,
    pub(in crate::services::render) wikidot_compat_html: CompatHtmlFragments,
    pub(in crate::services::render) wikidot_compat_text: CompatTextFragments,
    pub(in crate::services::render) native_list_wikipedia_links:
        Vec<WikidotWikipediaLink>,
}

impl RenderProtectionBundle {
    pub(in crate::services::render) fn new(
        wikidot_css_modules: Vec<String>,
        wikidot_inline_html: Vec<ProtectedWikidotInlineHtml>,
        wikidot_color_spans: ProtectedWikidotColorSpans,
        wikidot_compat_html: CompatHtmlFragments,
        wikidot_compat_text: CompatTextFragments,
        native_list_wikipedia_links: Vec<WikidotWikipediaLink>,
    ) -> Self {
        Self {
            wikidot_css_modules,
            wikidot_inline_html,
            wikidot_color_spans,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
            armed: ArmedProtectionGuard,
        }
    }

    pub(in crate::services::render) fn restore<R>(
        mut self,
        restore: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let result = restore(&mut self);
        self.defuse();
        result
    }

    pub(in crate::services::render) fn defuse(self) -> DefusedRenderProtection {
        let Self { armed, .. } = self;
        std::mem::forget(armed);
        DefusedRenderProtection
    }

    pub(in crate::services::render) fn into_parts(self) -> RenderProtectionParts {
        let Self {
            wikidot_css_modules,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
            armed,
            ..
        } = self;
        std::mem::forget(armed);
        RenderProtectionParts {
            wikidot_css_modules,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
        }
    }

    pub(in crate::services::render) fn take_native_list_wikipedia_links(
        &mut self,
    ) -> Vec<WikidotWikipediaLink> {
        std::mem::take(&mut self.native_list_wikipedia_links)
    }

    pub(in crate::services::render) fn inline_html(
        &self,
    ) -> &[ProtectedWikidotInlineHtml] {
        &self.wikidot_inline_html
    }

    pub(in crate::services::render) fn color_spans(&self) -> &ProtectedWikidotColorSpans {
        &self.wikidot_color_spans
    }

    pub(in crate::services::render) fn compat_html(&self) -> &CompatHtmlFragments {
        &self.wikidot_compat_html
    }

    pub(in crate::services::render) fn compat_text(&self) -> &CompatTextFragments {
        &self.wikidot_compat_text
    }

    pub(in crate::services::render) fn compat_text_mut(
        &mut self,
    ) -> &mut CompatTextFragments {
        &mut self.wikidot_compat_text
    }
}

impl RenderService {
    #[cfg(test)]
    pub(in crate::services::render) fn protect_wikidot_css_modules_before_first_list_pages(
        wikitext: &mut String,
        settings: &WikitextSettings,
    ) -> Option<CompatTextFragments> {
        protect_css_modules_before_first_list_pages(wikitext, settings)
    }

    #[cfg(test)]
    pub(in crate::services::render) fn neutralize_authored_wikidot_compat_markers(
        wikitext: &mut String,
    ) {
        neutralize_authored_markers(wikitext);
    }

    #[cfg(test)]
    pub(in crate::services::render) fn protect_generated_wikidot_compat_html(
        wikitext: &mut String,
        settings: &WikitextSettings,
    ) -> Vec<ProtectedWikidotCompatHtml> {
        if !settings.enable_page_syntax {
            return Vec::new();
        }

        let mut fragments = Vec::new();
        *wikitext =
            Self::protect_generated_wikidot_compat_lists(wikitext, &mut fragments);
        let literal_regions = LiteralRegionIndex::new(wikitext);
        let protected = GENERATED_COMPAT_TABLE_REGEX
            .replace_all(wikitext, |captures: &regex::Captures<'_>| {
                let full_match = captures.get(0).expect("compat fragment capture exists");
                if literal_regions.contains(full_match.start()) {
                    return full_match.as_str().to_owned();
                }
                let marker = wikidot_compat_html_marker();
                let html = captures[0]
                    .replace(r#" data-wikijump-compat-listpages="1""#, "")
                    .replace(r#" data-wikijump-compat-list="1""#, "")
                    .replace(r#" data-wikijump-compat-members="1""#, "")
                    .replace(r#" data-wikijump-compat-backlinks="1""#, "")
                    .replace(r#" data-wikijump-compat-new-page="1""#, "")
                    .replace(r#" data-wikijump-compat-clone="1""#, "")
                    .replace(r#" data-wikijump-compat-date="1""#, "");
                fragments.push(ProtectedWikidotCompatHtml {
                    marker: marker.clone(),
                    html,
                });
                marker
            })
            .into_owned();
        *wikitext = protected;
        fragments
    }

    #[cfg(test)]
    pub(in crate::services::render) fn protect_generated_wikidot_compat_lists(
        wikitext: &str,
        fragments: &mut Vec<ProtectedWikidotCompatHtml>,
    ) -> String {
        let mut output = String::with_capacity(wikitext.len());
        let mut rest = wikitext;
        let mut rest_offset = 0usize;
        let list_start = r#"<ul data-wikijump-compat-list="1">"#;
        let literal_regions = LiteralRegionIndex::new(wikitext);

        while let Some(start) = rest.find(list_start) {
            let (before, from_start) = rest.split_at(start);
            output.push_str(before);
            let absolute_start = rest_offset + start;

            if literal_regions.contains(absolute_start) {
                output.push_str(list_start);
                rest = &from_start[list_start.len()..];
                rest_offset = absolute_start + list_start.len();
                continue;
            }

            if let Some(end) = find_balanced_ul_end(from_start) {
                let fragment = &from_start[..end];
                let marker = wikidot_compat_html_marker();
                fragments.push(ProtectedWikidotCompatHtml {
                    marker: marker.clone(),
                    html: fragment.replace(r#" data-wikijump-compat-list="1""#, ""),
                });
                output.push_str(&marker);
                rest = &from_start[end..];
                rest_offset = absolute_start + end;
            } else {
                output.push_str(list_start);
                rest = &from_start[list_start.len()..];
                rest_offset = absolute_start + list_start.len();
            }
        }

        output.push_str(rest);
        output
    }

    #[cfg(test)]
    pub(in crate::services::render) fn restore_protected_generated_wikidot_compat_html(
        mut html: String,
        fragments: &[ProtectedWikidotCompatHtml],
    ) -> String {
        for fragment in fragments {
            html = html.replace(&fragment.marker, &fragment.html);
        }
        html
    }

    pub(in crate::services::render) fn protect_wikidot_color_spans(
        wikitext: &mut String,
        settings: &WikitextSettings,
    ) -> ProtectedWikidotColorSpans {
        protect_wikidot_color_spans(wikitext, settings)
    }

    pub(in crate::services::render) fn protect_wikidot_inline_html_spans(
        wikitext: &mut String,
        settings: &WikitextSettings,
    ) -> Vec<ProtectedWikidotInlineHtml> {
        protect_wikidot_inline_html_spans(wikitext, settings, None)
    }

    pub(in crate::services::render) fn protect_wikidot_inline_html_spans_with_link_titles(
        wikitext: &mut String,
        settings: &WikitextSettings,
        link_titles: Option<&WikidotCompatLinkTitleMap>,
    ) -> Vec<ProtectedWikidotInlineHtml> {
        protect_wikidot_inline_html_spans(wikitext, settings, link_titles)
    }

    pub(in crate::services::render) fn collect_protected_inline_page_references(
        wikitext: &str,
    ) -> Vec<PageRef> {
        let mut references: Vec<PageRef> = Vec::new();
        for pattern in [
            &WIKIDOT_BOLD_OUTER_COLOR_SPAN_REGEX,
            &WIKIDOT_BOLD_COLOR_SPAN_REGEX,
        ] {
            for captures in pattern.captures_iter(wikitext) {
                let body = &captures["body"];
                if !body.contains("[[[") && !body.contains("[/") {
                    continue;
                }
                for page_ref in collect_fallback_page_references(body) {
                    if !references.contains(&page_ref) {
                        references.push(page_ref);
                    }
                }
                for link in WIKIDOT_LOCAL_LINK_REGEX.captures_iter(body) {
                    if let Some(page_ref) = native_list_page_link_ref(&link["target"])
                        && !references.contains(&page_ref)
                    {
                        references.push(page_ref);
                    }
                }
            }
        }
        references
    }

    pub(in crate::services::render) fn restore_protected_wikidot_color_spans(
        html: String,
        spans: &ProtectedWikidotColorSpans,
    ) -> String {
        restore_protected_wikidot_color_spans(html, spans)
    }

    pub(in crate::services::render) fn restore_protected_wikidot_inline_html(
        html: String,
        spans: &[ProtectedWikidotInlineHtml],
    ) -> String {
        restore_protected_wikidot_inline_html(html, spans)
    }

    pub(in crate::services::render) fn protect_unrendered_wikidot_color_markers(
        wikitext: String,
        settings: &WikitextSettings,
        fragments: &mut CompatTextFragments,
    ) -> String {
        if !settings.enable_page_syntax {
            return wikitext;
        }

        let literal_regions = LiteralRegionIndex::new_wikidot_protection(&wikitext);
        let mut output = String::with_capacity(wikitext.len());
        let mut cursor = 0;
        while let Some(start) =
            wikitext[cursor..].find("##").map(|offset| cursor + offset)
        {
            output.push_str(&wikitext[cursor..start]);
            // A color span with a functional descriptor (var(--x),
            // rgb(...), ...) cannot be claimed by the regex color-span
            // protection, whose descriptor class excludes parentheses,
            // but ftml renders such spans natively. Escaping either of
            // its markers here would leave the whole span as literal
            // text in the output (with the descriptor's -- rewritten by
            // dash handling), so a well-formed functional span keeps
            // both of its markers and is left for ftml. The span check
            // runs before the literal-region check because a span's two
            // markers can fall on opposite sides of a region boundary
            // (an unclosed [[tag in the body shields only the closer);
            // copying the span verbatim is byte-identical inside a
            // literal region too. A ## that continues a longer # run is
            // not a span opener, matching the literal-hash pins.
            let span_end = if start > 0 && wikitext.as_bytes()[start - 1] == b'#' {
                None
            } else {
                wikidot_functional_color_span_end(&wikitext, start)
            };
            if let Some(span_end) = span_end {
                output.push_str(&wikitext[start..span_end]);
                cursor = span_end;
                continue;
            }
            if literal_regions.contains(start) {
                output.push_str("##");
                cursor = start + 2;
                continue;
            }
            output.push_str(&fragments.push("##"));
            cursor = start + 2;
        }
        output.push_str(&wikitext[cursor..]);
        output
    }
}

/// If the `##` at `start` opens a color span with a functional descriptor
/// (e.g. `##var(--c-keyword)|body##`), returns the offset just past the
/// span's closing `##`. Functional descriptors are the forms ftml's
/// Wikidot color rule accepts but the regex color-span protection cannot
/// express, because its descriptor class excludes parentheses: a non-empty
/// descriptor of letters, digits, parentheses, commas, hyphens and spaces
/// that contains a function open, followed by a non-empty body and a
/// closing `##` on the same line.
pub(in crate::services::render) fn wikidot_functional_color_span_end(
    source: &str,
    start: usize,
) -> Option<usize> {
    let rest = &source[start + 2..];
    let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
    let pipe = line.find('|')?;
    let descriptor = &line[..pipe];
    if descriptor.is_empty()
        || !descriptor.contains('(')
        || !descriptor.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b'(' | b')' | b',' | b'-' | b' ' | b'\t')
        })
    {
        return None;
    }
    let body = &line[pipe + 1..];
    let close = body.find("##")?;
    if close == 0 {
        return None;
    }
    Some(start + 2 + pipe + 1 + close + 2)
}
