/*
 * services/render/ftml_containers.rs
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

//! FTML container helpers covering `hidden`/`invisible` tag selection and
//! `Layout::Wikijump` fallback output spans.
//!
//! ## Hidden / Invisible Container Decision (WJ-598)
//!
//! Upstream FTML renders `ContainerType::Hidden` and `ContainerType::Invisible`
//! as `<span class="wj-hidden">` and `<span class="wj-invisible">`. In HTML5,
//! `<span>` only permits phrasing content; placing flow/block elements
//! (`<div>`, `<p>`, `<table>`, `<ul>`, `<ol>`, `<blockquote>`, headings, etc.)
//! inside a `<span>` violates the HTML content model and causes browsers to
//! break surrounding `<p>` elements during DOM construction.
//!
//! Conversely, unconditionally emitting `<div>` breaks inline hidden/invisible
//! text inside paragraphs. The context-aware rule encoded here chooses:
//! - `<span>` when all descendant elements are phrasing / paragraph-safe.
//! - `<div>` when any descendant is block-level / flow content.
//!
//! ## Fallback Output Spans (WJ-635)
//!
//! Under `Layout::Wikijump`, fallback text emitted when a parser rule fails
//! can be wrapped in `<span class="wj-fallback">` so clients can highlight
//! failed constructions (for example in orange via `ftml-standard.css`).
//! Under `Layout::Wikidot`, fallback output is left unwrapped to preserve
//! exact Wikidot DOM parity.

#![warn(missing_docs)]

use super::literal_regions::LiteralRegionIndex;
use super::parse_warnings::ParseWarning;
use crate::services::render::ascii_search::contains_ignore_ascii_case;
use ftml::layout::Layout;
use ftml::tree::{Container, ContainerType, Element};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

static HIDDEN_SPAN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<span(?P<attrs>[^>]*\bclass="[^"]*\b(?P<cls>wj-hidden|wj-invisible)\b[^"]*"[^>]*)>(?P<body>.*?)</span>"#,
    )
    .expect("hidden span regex is valid")
});

static BLOCK_ELEMENT_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)<\s*(?:div|p|table|ul|ol|dl|blockquote|pre|hr|h[1-6]|section|article|aside|header|footer|nav|figure)\b"#,
    )
    .expect("block element tag regex is valid")
});

static PARAGRAPH_WRAPPING_HIDDEN_DIV_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<p>\s*(?P<div_block><div[^>]*\bclass="[^"]*\b(?:wj-hidden|wj-invisible)\b[^"]*"[^>]*>.*?</div>)\s*</p>"#,
    )
    .expect("paragraph wrapping hidden div regex is valid")
});

static HIDE_SHORTHAND_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\[\[(?P<close>/)?hide(?P<score>_)?(?P<rest>(?:\s+[^\]]*)?)\]\]"#)
        .expect("hide shorthand tag regex is valid")
});

/// Expands `[[hide]]...[[/hide]]` shorthand blocks into FTML's native
/// `[[hidden]]...[[/hidden]]` container blocks (WJ-555), skipping occurrences
/// inside literal/code/comment regions.
pub fn expand_hide_shorthand_blocks(wikitext: &str) -> String {
    if !contains_ignore_ascii_case(wikitext, "hide") {
        return wikitext.to_owned();
    }
    let literals = LiteralRegionIndex::new_wikidot_conditional_syntax(wikitext);
    let mut out = String::with_capacity(wikitext.len() + 16);
    let mut last = 0usize;
    for caps in HIDE_SHORTHAND_TAG_REGEX.captures_iter(wikitext) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        if literals.contains(full.start()) {
            continue;
        }
        out.push_str(&wikitext[last..full.start()]);
        let close = caps.name("close").map_or("", |m| m.as_str());
        let score = caps.name("score").map_or("", |m| m.as_str());
        let rest = caps.name("rest").map_or("", |m| m.as_str());
        out.push_str("[[");
        out.push_str(close);
        out.push_str("hidden");
        out.push_str(score);
        out.push_str(rest);
        out.push_str("]]");
        last = full.end();
    }
    out.push_str(&wikitext[last..]);
    out
}

/// Recommended HTML wrapper tag for a `wj-hidden` or `wj-invisible` container.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum HiddenContainerTag {
    /// Inline phrasing container (`<span>`).
    Span,
    /// Flow / block container (`<div>`).
    Div,
}

impl HiddenContainerTag {
    /// Returns the lowercase HTML tag name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Span => "span",
            Self::Div => "div",
        }
    }
}

fn element_contains_block_content(element: &Element<'_>) -> bool {
    match element {
        Element::Container(container) => {
            if !container.ctype().paragraph_safe() {
                return true;
            }
            container
                .elements()
                .iter()
                .any(element_contains_block_content)
        }
        Element::Table(_)
        | Element::TabView(_)
        | Element::List { .. }
        | Element::DefinitionList(_)
        | Element::Collapsible(_)
        | Element::Code(_)
        | Element::Math(_)
        | Element::HorizontalRule
        | Element::ClearFloat(_)
        | Element::FootnoteBlock { .. }
        | Element::BibliographyBlock { .. }
        | Element::TableOfContents { .. }
        | Element::Gallery(_)
        | Element::Embed(_)
        | Element::EmbedVideo(_)
        | Element::Html { .. }
        | Element::Iframe { .. }
        | Element::WikidotBlockFrame(_) => true,
        Element::Anchor { elements, .. } => {
            elements.iter().any(element_contains_block_content)
        }
        Element::Color(color) => {
            color.elements.iter().any(element_contains_block_content)
        }
        Element::Include(include) => {
            include.elements.iter().any(element_contains_block_content)
        }
        _ => false,
    }
}

/// Determines whether an FTML `Hidden` or `Invisible` [`Container`] should
/// render as `<span>` (inline phrasing only) or `<div>` (contains block elements).
pub fn recommended_hidden_container_tag(container: &Container<'_>) -> HiddenContainerTag {
    if !matches!(
        container.ctype(),
        ContainerType::Hidden | ContainerType::Invisible
    ) {
        return if container.ctype().paragraph_safe() {
            HiddenContainerTag::Span
        } else {
            HiddenContainerTag::Div
        };
    }

    if container
        .elements()
        .iter()
        .any(element_contains_block_content)
    {
        HiddenContainerTag::Div
    } else {
        HiddenContainerTag::Span
    }
}

/// Promotes `<span class="wj-hidden|wj-invisible">` elements that wrap block
/// HTML tags into `<div ...>` elements and removes invalid `<p><div>...</div></p>`
/// wrappers.
pub fn normalize_hidden_invisible_html(html: &str) -> String {
    if !html.contains("wj-hidden") && !html.contains("wj-invisible") {
        return html.to_owned();
    }

    let promoted = HIDDEN_SPAN_REGEX.replace_all(html, |caps: &regex::Captures<'_>| {
        let attrs = &caps["attrs"];
        let body = &caps["body"];
        if BLOCK_ELEMENT_TAG_REGEX.is_match(body) {
            format!("<div{attrs}>{body}</div>")
        } else {
            caps[0].to_owned()
        }
    });

    PARAGRAPH_WRAPPING_HIDDEN_DIV_REGEX
        .replace_all(&promoted, "$div_block")
        .into_owned()
}

fn escape_html_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Wraps a fallback rule output string in `<span class="wj-fallback">` when
/// `layout` is [`Layout::Wikijump`], or returns escaped plain text for
/// [`Layout::Wikidot`].
pub fn render_fallback_span(text: &str, rule: Option<&str>, layout: Layout) -> String {
    let escaped = escape_html_text(text);
    if layout != Layout::Wikijump {
        return escaped;
    }
    match rule {
        Some(rule_name) if !rule_name.is_empty() => {
            let escaped_rule = escape_html_text(rule_name);
            format!(
                r#"<span class="wj-fallback" data-rule="{escaped_rule}">{escaped}</span>"#
            )
        }
        _ => format!(r#"<span class="wj-fallback">{escaped}</span>"#),
    }
}

/// Wraps literal fallback slices in rendered HTML with `<span class="wj-fallback">`
/// exclusively for [`Layout::Wikijump`].
///
/// Under [`Layout::Wikidot`], returns `html` unchanged.
pub fn wrap_fallback_output_for_wikijump(
    html: &str,
    source: &str,
    warnings: &[ParseWarning],
    layout: Layout,
) -> String {
    if layout != Layout::Wikijump || warnings.is_empty() {
        return html.to_owned();
    }

    let mut result = html.to_owned();
    for warning in warnings {
        let range = warning.range.byte_range();
        let Some(raw_slice) = source.get(range) else {
            continue;
        };
        let trimmed = raw_slice.trim();
        if trimmed.is_empty() {
            continue;
        }
        let escaped = escape_html_text(trimmed);
        let wrapped = render_fallback_span(trimmed, Some(&warning.rule), layout);
        if result.contains(&wrapped) {
            continue;
        }
        if let Some(pos) = result.find(&escaped) {
            result.replace_range(pos..pos + escaped.len(), &wrapped);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::render::parse_warnings::convert_parse_errors_to_warnings;
    use ftml::data::{PageInfo, ScoreValue};
    use ftml::settings::{WikitextMode, WikitextSettings};
    use ftml::tree::AttributeMap;
    use std::borrow::Cow;

    #[test]
    fn hidden_container_uses_span_for_inline_and_div_for_block_children() {
        let inline_container = Container::new(
            ContainerType::Hidden,
            vec![Element::Text(Cow::Borrowed("secret inline"))],
            AttributeMap::new(),
        );
        assert_eq!(
            recommended_hidden_container_tag(&inline_container),
            HiddenContainerTag::Span
        );

        let block_child = Element::Container(Box::new(Container::new(
            ContainerType::Div,
            vec![Element::Text(Cow::Borrowed("block"))],
            AttributeMap::new(),
        )));
        let block_container = Container::new(
            ContainerType::Invisible,
            vec![block_child],
            AttributeMap::new(),
        );
        assert_eq!(
            recommended_hidden_container_tag(&block_container),
            HiddenContainerTag::Div
        );
    }

    #[test]
    fn color_wrapping_block_content_counts_as_block() {
        use ftml::tree::ColorElement;

        let color = Element::Color(Box::new(ColorElement {
            color: Cow::Borrowed("red"),
            background: false,
            elements: vec![Element::Container(Box::new(Container::new(
                ContainerType::Div,
                vec![Element::Text(Cow::Borrowed("block"))],
                AttributeMap::new(),
            )))],
            attributes: AttributeMap::new(),
        }));
        assert!(element_contains_block_content(&color));
    }

    #[test]
    fn normalizes_hidden_spans_containing_block_tags_to_divs() {
        let inline_html = r#"<p><span class="wj-hidden">inline</span></p>"#;
        assert_eq!(normalize_hidden_invisible_html(inline_html), inline_html);

        let block_html =
            r#"<p><span class="wj-hidden"><div>nested block</div></span></p>"#;
        assert_eq!(
            normalize_hidden_invisible_html(block_html),
            r#"<div class="wj-hidden"><div>nested block</div></div>"#
        );
    }

    #[test]
    fn fallback_span_applies_only_to_wikijump_layout() {
        assert_eq!(
            render_fallback_span("[[bad]]", Some("block-bad"), Layout::Wikijump),
            r#"<span class="wj-fallback" data-rule="block-bad">[[bad]]</span>"#
        );
        assert_eq!(
            render_fallback_span("[[bad]]", Some("block-bad"), Layout::Wikidot),
            "[[bad]]"
        );
    }

    #[test]
    fn wraps_fallback_output_from_parse_warnings_in_wikijump_only() {
        let source = "[[collapsible show=\"Open\"]]\nunclosed";
        let tokens = ftml::tokenize(source);
        let page_info = PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("sandbox"),
            title: Cow::Borrowed("Test Page"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let (_, errors) = ftml::parse(&tokens, &page_info, &settings).into();
        let warnings = convert_parse_errors_to_warnings(source, &errors);
        let rendered = "<p>[[collapsible show=&quot;Open&quot;]]</p><p>unclosed</p>";

        let wj = wrap_fallback_output_for_wikijump(
            rendered,
            source,
            &warnings,
            Layout::Wikijump,
        );
        assert!(wj.contains(r#"<span class="wj-fallback""#), "{wj}");

        let wd = wrap_fallback_output_for_wikijump(
            rendered,
            source,
            &warnings,
            Layout::Wikidot,
        );
        assert_eq!(wd, rendered);
    }

    #[test]
    fn expands_hide_shorthand_blocks_outside_code_and_comments_wj555() {
        let src = "Before [[hide]]secret[[/hide]] and [[code]]\n[[hide]]literal[[/hide]]\n[[/code]]";
        let expanded = expand_hide_shorthand_blocks(src);
        assert!(expanded.contains("Before [[hidden]]secret[[/hidden]]"));
        assert!(expanded.contains("[[code]]\n[[hide]]literal[[/hide]]\n[[/code]]"));
    }
}
