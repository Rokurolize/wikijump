/*
 * services/render/source_map.rs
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

//! HTML source-mapping for FTML rendering (WJ-566).
//!
//! Emits 1-based `data-line` and `data-column` attributes on rendered HTML
//! block elements so editor clients such as Sheaf can synchronize preview
//! scroll positions, click-to-source navigation, and inline diagnostics back to
//! the original wikitext.

#![warn(missing_docs)]

use ftml::data::PageInfo;
use ftml::render::Render;
use ftml::render::html::HtmlRender;
use ftml::settings::WikitextSettings;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

static BLOCK_OPEN_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)<(?P<tag>p|h[1-6]|div|blockquote|ul|ol|li|table|pre|hr)(?P<attrs>(?:\s+[^>]*)?)>"#,
    )
    .expect("block open tag regex is valid")
});

/// Options controlling HTML source-map attribute emission.
#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct SourceMapOptions {
    /// Emit 1-based UTF-16 code-unit columns (for JavaScript / Sheaf editors)
    /// instead of Unicode scalar columns.
    #[serde(default)]
    pub enable_utf16_columns: bool,
}

/// 1-based source coordinates for a top-level wikitext block.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct SourcePosition {
    /// 1-based line number in the wikitext source.
    pub line: usize,
    /// 1-based column number (Unicode scalars or UTF-16 code units).
    pub column: usize,
    /// 0-based UTF-8 byte offset in the wikitext source.
    pub byte_offset: usize,
}

/// Computes 1-based `(line, column)` coordinates for `byte_offset` in `source`.
pub fn byte_offset_to_source_position(
    source: &str,
    byte_offset: usize,
    utf16_columns: bool,
) -> SourcePosition {
    let clamped = byte_offset.min(source.len());
    let prefix = &source[..clamped];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map_or(0, |pos| pos + 1);
    let line_slice = &source[line_start..clamped];
    let col_offset = if utf16_columns {
        line_slice.encode_utf16().count()
    } else {
        line_slice.chars().count()
    };
    SourcePosition {
        line,
        column: col_offset + 1,
        byte_offset: clamped,
    }
}

/// Scans `wikitext` and collects the 1-based starting [`SourcePosition`] of
/// each non-empty logical block or list/heading/block line.
pub fn collect_source_block_positions(
    wikitext: &str,
    options: SourceMapOptions,
) -> Vec<SourcePosition> {
    let mut positions = Vec::new();
    let mut offset = 0usize;
    let mut in_paragraph = false;

    for raw_line in wikitext.split_inclusive('\n') {
        let trimmed_end = raw_line.trim_end_matches(['\r', '\n']);
        let trimmed = trimmed_end.trim_start();
        if trimmed.is_empty() {
            in_paragraph = false;
            offset += raw_line.len();
            continue;
        }

        let leading_ws = trimmed_end.len() - trimmed.len();
        let starts_new_block = trimmed.starts_with('+')
            || trimmed.starts_with('*')
            || trimmed.starts_with('#')
            || trimmed.starts_with('>')
            || trimmed.starts_with("[[")
            || trimmed.starts_with("||")
            || trimmed.starts_with("----");

        if starts_new_block || !in_paragraph {
            positions.push(byte_offset_to_source_position(
                wikitext,
                offset + leading_ws,
                options.enable_utf16_columns,
            ));
            in_paragraph = !starts_new_block;
        }

        offset += raw_line.len();
    }

    positions
}

/// Injects `data-line` and `data-column` attributes onto rendered HTML block
/// elements using block positions collected from `wikitext`.
pub fn inject_source_map_attributes(
    wikitext: &str,
    html: &str,
    options: SourceMapOptions,
) -> String {
    let positions = collect_source_block_positions(wikitext, options);
    if positions.is_empty() {
        return html.to_owned();
    }

    let mut out = String::with_capacity(html.len() + positions.len() * 32);
    let mut last = 0usize;
    let mut pos_idx = 0usize;

    for caps in BLOCK_OPEN_TAG_REGEX.captures_iter(html) {
        let full = caps.get_match();
        let tag = caps.name("tag").map_or("", |m| m.as_str());
        let attrs = caps.name("attrs").map_or("", |m| m.as_str());

        out.push_str(&html[last..full.start()]);
        if attrs.contains("data-line=") {
            out.push_str(full.as_str());
        } else {
            let pos = positions[pos_idx.min(positions.len() - 1)];
            if pos_idx + 1 < positions.len() {
                pos_idx += 1;
            }
            let self_closing = attrs.trim_end().ends_with('/');
            let clean_attrs = if self_closing {
                attrs.trim_end().trim_end_matches('/')
            } else {
                attrs
            };
            out.push('<');
            out.push_str(tag);
            out.push_str(clean_attrs);
            out.push_str(&format!(
                " data-line=\"{}\" data-column=\"{}\"",
                pos.line, pos.column
            ));
            if self_closing {
                out.push_str(" /");
            }
            out.push('>');
        }
        last = full.end();
    }
    out.push_str(&html[last..]);
    out
}

/// Parses and renders `wikitext` to HTML with `data-line` and `data-column`
/// source-map attributes attached to emitted block elements.
pub fn render_html_with_source_map(
    wikitext: &str,
    page_info: &PageInfo<'_>,
    settings: &WikitextSettings,
    options: SourceMapOptions,
) -> String {
    let tokens = ftml::tokenize(wikitext);
    let (tree, _) = ftml::parse_owned(tokens, page_info, settings).into();
    let rendered = HtmlRender.render(&tree, page_info, settings);
    inject_source_map_attributes(wikitext, &rendered.body, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftml::data::ScoreValue;
    use ftml::layout::Layout;
    use ftml::settings::WikitextMode;
    use std::borrow::Cow;

    fn page_info() -> PageInfo<'static> {
        PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("default"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        }
    }

    #[test]
    fn renders_html_with_data_line_and_data_column_attributes() {
        let wikitext = "+ Heading\n\nFirst paragraph.\n\nSecond paragraph.";
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let html = render_html_with_source_map(
            wikitext,
            &page_info(),
            &settings,
            SourceMapOptions::default(),
        );
        assert!(html.contains("data-line=\"1\" data-column=\"1\""));
        assert!(html.contains("data-line=\"3\" data-column=\"1\""));
        assert!(html.contains("data-line=\"5\" data-column=\"1\""));
    }

    #[test]
    fn supports_utf16_column_calculation_for_surrogate_pairs() {
        let source = "😀abc";
        let utf8_pos = byte_offset_to_source_position(source, "😀".len(), false);
        let utf16_pos = byte_offset_to_source_position(source, "😀".len(), true);
        assert_eq!(utf8_pos.column, 2);
        assert_eq!(utf16_pos.column, 3);
    }

    #[test]
    fn paragraph_continuation_lines_share_one_position() {
        let positions = collect_source_block_positions(
            "one\ntwo\n\n  three\n* item\n",
            SourceMapOptions::default(),
        );
        assert_eq!(
            positions
                .iter()
                .map(|position| (position.line, position.column, position.byte_offset))
                .collect::<Vec<_>>(),
            [(1, 1, 0), (4, 3, 11), (5, 1, 17)],
        );
    }

    #[test]
    fn annotated_and_self_closing_tags_are_handled_separately() {
        let options = SourceMapOptions::default();
        assert_eq!(
            inject_source_map_attributes(
                "a\n\n----\n\nb",
                r#"<p data-line="9">a</p><hr /><p>b</p>"#,
                options,
            ),
            r#"<p data-line="9">a</p><hr  data-line="1" data-column="1" /><p data-line="3" data-column="1">b</p>"#,
        );
        assert_eq!(
            inject_source_map_attributes(" \n", "<p>a</p>", options),
            "<p>a</p>"
        );
    }
}
