/*
 * services/render/compat/wikitext_syntax_compat.rs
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

use super::super::literal_regions::LiteralRegionIndex;
use super::text_fragments::CompatTextFragments;

/// Applies Wikijump/Wikidot wikitext syntax compatibility normalizations before
/// FTML tokenization:
/// - Balanced nested double quotes inside block arguments (#4644 / WJ-1053)
/// - Strict space requirement for blockquotes so `>text` renders visibly (#4645 / WJ-1094)
/// - Bracket handling in non-cell block attributes vs `[[cell]]` syntax (#4649 / WJ-1227)
pub(in crate::services::render) fn normalize_wikitext_syntax_compat(
    wikitext: &mut String,
    compat_text: &mut CompatTextFragments,
    require_blockquote_space: bool,
) {
    if wikitext.contains("[[") {
        normalize_block_arguments_and_brackets(wikitext, compat_text);
    }
    if require_blockquote_space && wikitext.contains('>') {
        enforce_blockquote_space_requirement(wikitext, compat_text);
    }
}

/// Normalizes balanced nested double quotes inside block arguments (#4644) and
/// protects `]` / `]]` inside quoted non-cell block attributes while matching
/// Wikidot's `[[cell]]` premature-close behavior for `]]` (#4649).
pub(in crate::services::render) fn normalize_block_arguments_and_brackets(
    wikitext: &mut String,
    compat_text: &mut CompatTextFragments,
) {
    let source = wikitext.as_str();
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let bytes = source.as_bytes();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut changed = false;

    while let Some(rel) = source[cursor..].find("[[") {
        let open = cursor + rel;
        if literal_regions.contains(open) {
            output.push_str(&source[cursor..open + 2]);
            cursor = open + 2;
            continue;
        }

        // Skip closing tags `[[/...]]`, comments, and links `[[[...]]]`.
        let after_open = open + 2;
        if matches!(bytes.get(after_open), Some(b'/' | b'[' | b'!')) {
            output.push_str(&source[cursor..after_open]);
            cursor = after_open;
            continue;
        }

        // Scan block name.
        let mut name_end = after_open;
        while let Some(&b) = bytes.get(name_end) {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'<' | b'>' | b'=')
            {
                name_end += 1;
            } else {
                break;
            }
        }
        let block_name = &source[after_open..name_end];
        if block_name.is_empty()
            || !bytes.get(name_end).is_some_and(|b| b.is_ascii_whitespace())
        {
            output.push_str(&source[cursor..after_open]);
            cursor = after_open;
            continue;
        }

        // Scan up to line end for single-line opening block tags.
        let line_end = source[name_end..]
            .find('\n')
            .map_or(source.len(), |r| name_end + r);
        let is_cell = block_name.eq_ignore_ascii_case("cell");

        if is_cell {
            if let Some((rewritten, consumed_end)) =
                rewrite_cell_premature_double_bracket(source, open, name_end, line_end)
            {
                output.push_str(&source[cursor..open]);
                output.push_str(&rewritten);
                cursor = consumed_end;
                changed = true;
                continue;
            }
            output.push_str(&source[cursor..name_end]);
            cursor = name_end;
            continue;
        }

        let Some((close_start, rewritten_args)) =
            rewrite_non_cell_block_args(&source[name_end..line_end], compat_text)
        else {
            output.push_str(&source[cursor..name_end]);
            cursor = name_end;
            continue;
        };

        let close_end = name_end + close_start + 2;
        if let Some(new_args) = rewritten_args {
            output.push_str(&source[cursor..name_end]);
            output.push_str(&new_args);
            output.push_str("]]");
            cursor = close_end;
            changed = true;
        } else {
            output.push_str(&source[cursor..close_end]);
            cursor = close_end;
        }
    }

    if changed {
        output.push_str(&source[cursor..]);
        *wikitext = output;
    }
}

/// Wikidot `[[cell]]` behavior (#4649):
/// - `[[cell style="]"]]` has a single `]` inside quotes -> stays invalid/literal.
/// - `[[cell style="]]"]]foo[[/cell]]` sees the first `]]` inside the attribute
///   as the closing bound of `[[cell]]`, producing `<td>"]]foo</td>`.
fn rewrite_cell_premature_double_bracket(
    source: &str,
    open: usize,
    name_end: usize,
    line_end: usize,
) -> Option<(String, usize)> {
    let args_slice = &source[name_end..line_end];
    let first_double_close = args_slice.find("]]")?;
    let before_close = &args_slice[..first_double_close];

    // Only trigger when the first `]]` occurs inside an unclosed double-quoted
    // attribute value (odd number of `"` before `]]`).
    let quote_count = before_close.bytes().filter(|&b| b == b'"').count();
    if quote_count % 2 == 0 {
        return None;
    }

    let last_quote = before_close.rfind('"')?;
    let prefix_before_broken_attr = before_close[..last_quote]
        .rfind(|c: char| c.is_ascii_whitespace())
        .map_or("", |ws| &before_close[..ws]);

    let tag_prefix = &source[open..name_end];
    let consumed_end = name_end + first_double_close + 2;
    Some((
        format!("{tag_prefix}{prefix_before_broken_attr}]]"),
        consumed_end,
    ))
}

/// Scans a non-cell block's argument slice up to its closing `]]`.
/// Returns `Some((close_offset, Some(rewritten_args)))` if any nested balanced
/// double quotes (#4644) or brackets inside quoted values (#4649) were
/// normalized, or `Some((close_offset, None))` if the block was clean.
fn rewrite_non_cell_block_args(
    args_line: &str,
    compat_text: &mut CompatTextFragments,
) -> Option<(usize, Option<String>)> {
    let bytes = args_line.as_bytes();
    let mut i = 0usize;
    let mut out = String::with_capacity(args_line.len() + 16);
    let mut modified = false;

    while i < bytes.len() {
        if bytes[i] == b']' && bytes.get(i + 1) == Some(&b']') {
            return Some((i, modified.then_some(out)));
        }

        if bytes[i] == b'=' {
            out.push('=');
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                out.push(bytes[i] as char);
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'"' {
                let (val_end, rewritten_val, val_modified) =
                    scan_double_quoted_attr(args_line, i, compat_text)?;
                out.push('"');
                out.push_str(&rewritten_val);
                out.push('"');
                modified |= val_modified;
                i = val_end + 1;
                continue;
            }
            if i < bytes.len() && bytes[i] == b'\'' {
                let (val_end, rewritten_val, val_modified) =
                    scan_single_quoted_attr(args_line, i, compat_text)?;
                out.push('\'');
                out.push_str(&rewritten_val);
                out.push('\'');
                modified |= val_modified;
                i = val_end + 1;
                continue;
            }
            continue;
        }

        let ch = args_line[i..].chars().next()?;
        out.push(ch);
        i += ch.len_utf8();
    }

    None
}

/// Scans a double-quoted attribute value starting at `open_quote`, handling:
/// - C-style backslash escapes (`\"`)
/// - Balanced nested double quotes (`style="font-family: "Times New Roman";"`) (#4644)
/// - Literal `]` characters inside the attribute value (#4649)
fn scan_double_quoted_attr(
    args_line: &str,
    open_quote: usize,
    compat_text: &mut CompatTextFragments,
) -> Option<(usize, String, bool)> {
    let bytes = args_line.as_bytes();
    let mut quote_positions = Vec::new();
    let mut idx = open_quote + 1;
    while idx < bytes.len() {
        if bytes[idx] == b'\\' && idx + 1 < bytes.len() {
            idx += 2;
            continue;
        }
        if bytes[idx] == b'"' {
            quote_positions.push(idx);
        }
        idx += 1;
    }
    if quote_positions.is_empty() {
        return None;
    }

    let close_quote = quote_positions
        .iter()
        .enumerate()
        .find_map(|(count_before, &pos)| {
            if count_before % 2 != 0 {
                return None;
            }
            if is_valid_attr_end(args_line, pos + 1) {
                Some(pos)
            } else {
                None
            }
        })
        .unwrap_or(quote_positions[0]);

    let raw_inner = &args_line[open_quote + 1..close_quote];
    let protect_brackets =
        !raw_inner.contains("WIKIJUMPWIKIDOTCOMPAT") && !raw_inner.contains("[[");
    let mut rewritten = String::with_capacity(raw_inner.len() + 8);
    let mut modified = false;
    let mut j = 0usize;
    let inner_bytes = raw_inner.as_bytes();

    while j < inner_bytes.len() {
        if inner_bytes[j] == b'\\' && j + 1 < inner_bytes.len() {
            let next_ch = raw_inner[j + 1..].chars().next()?;
            if next_ch == ']' && protect_brackets {
                rewritten.push_str(&compat_text.push("]"));
                modified = true;
            } else {
                rewritten.push('\\');
                rewritten.push(next_ch);
            }
            j += 1 + next_ch.len_utf8();
            continue;
        }
        match inner_bytes[j] {
            b'"' => {
                rewritten.push_str(&compat_text.push("&quot;"));
                modified = true;
                j += 1;
            }
            b']' if protect_brackets => {
                rewritten.push_str(&compat_text.push("]"));
                modified = true;
                j += 1;
            }
            _ => {
                let ch = raw_inner[j..].chars().next()?;
                rewritten.push(ch);
                j += ch.len_utf8();
            }
        }
    }

    Some((close_quote, rewritten, modified))
}

fn scan_single_quoted_attr(
    args_line: &str,
    open_quote: usize,
    compat_text: &mut CompatTextFragments,
) -> Option<(usize, String, bool)> {
    let rest = &args_line[open_quote + 1..];
    let rel_close = rest.find('\'')?;
    let raw_inner = &rest[..rel_close];
    if !raw_inner.contains(']')
        || raw_inner.contains("WIKIJUMPWIKIDOTCOMPAT")
        || raw_inner.contains("[[")
    {
        return Some((open_quote + 1 + rel_close, raw_inner.to_owned(), false));
    }
    let mut rewritten = String::with_capacity(raw_inner.len() + 16);
    for ch in raw_inner.chars() {
        if ch == ']' {
            rewritten.push_str(&compat_text.push("]"));
        } else {
            rewritten.push(ch);
        }
    }
    Some((open_quote + 1 + rel_close, rewritten, true))
}

fn is_valid_attr_end(args_line: &str, after_quote: usize) -> bool {
    let rest = args_line[after_quote..].trim_start();
    if rest.starts_with("]]") {
        return true;
    }
    if args_line[after_quote..]
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_whitespace())
    {
        let mut chars = rest.chars().peekable();
        if chars
            .peek()
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_')
        {
            while chars
                .peek()
                .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(*c, '-' | '_'))
            {
                chars.next();
            }
            while chars.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                chars.next();
            }
            return chars.peek() == Some(&'=');
        }
    }
    false
}

/// Enforces that blockquotes require a space after `>` (#4645 / WJ-1094).
///
/// Lines starting with one or more `>` immediately followed by a non-space,
/// non-`>`, non-newline character (e.g. `>text`) have their leading `>` run
/// protected via `CompatTextFragments` so FTML renders them visibly as literal
/// `&gt;text` rather than silently dropping them or treating them as quotes.
pub(in crate::services::render) fn enforce_blockquote_space_requirement(
    wikitext: &mut String,
    compat_text: &mut CompatTextFragments,
) {
    let source = wikitext.as_str();
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut line_start = 0usize;
    let mut changed = false;

    while line_start < source.len() {
        let line_end = source[line_start..]
            .find('\n')
            .map_or(source.len(), |r| line_start + r + 1);
        let line = &source[line_start..line_end];

        if !literal_regions.contains(line_start) && line.starts_with('>') {
            let gt_len = line.bytes().take_while(|&b| b == b'>').count();
            let after_gt = &line[gt_len..];
            let starts_with_non_space = after_gt
                .bytes()
                .next()
                .is_some_and(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'));

            if starts_with_non_space {
                output.push_str(&source[cursor..line_start]);
                output.push_str(&compat_text.push(&"&gt;".repeat(gt_len)));
                cursor = line_start + gt_len;
                changed = true;
            }
        }

        line_start = line_end;
    }

    if changed {
        output.push_str(&source[cursor..]);
        *wikitext = output;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftml::data::PageInfo;
    use ftml::layout::Layout;
    use ftml::render::{Render, html::HtmlRender};
    use ftml::settings::{WikitextMode, WikitextSettings};
    use std::borrow::Cow;

    fn render_with_syntax_compat(source: &str, layout: Layout) -> String {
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
        let settings = WikitextSettings::from_mode(WikitextMode::Page, layout);
        let mut wikitext = source.to_owned();
        let mut compat_text = CompatTextFragments::new(&wikitext);
        normalize_wikitext_syntax_compat(&mut wikitext, &mut compat_text, true);
        ftml::preprocess_for_layout(&mut wikitext, settings.layout);
        let tokens = ftml::tokenize(&wikitext);
        let (tree, _errors) = ftml::parse(&tokens, &page_info, &settings).into();
        let html = HtmlRender.render(&tree, &page_info, &settings).body;
        compat_text.restore(&html)
    }

    #[test]
    fn issue_4644_balanced_double_quotes_in_block_args_parse_cleanly() {
        let html = render_with_syntax_compat(
            "[[div style=\"font-family: \"Times New Roman\";\"]]\nhello\n[[/div]]",
            Layout::Wikidot,
        );
        assert!(html.contains("<div"), "{html}");
        assert!(html.contains("Times New Roman"), "{html}");
        assert!(html.contains("&quot;Times New Roman&quot;"), "{html}");
        assert!(html.contains("hello"), "{html}");
        assert!(!html.contains("[[div"), "{html}");
    }

    #[test]
    fn issue_4645_blockquote_without_space_renders_literally_while_spaced_quotes_work() {
        let html_no_space = render_with_syntax_compat(">text", Layout::Wikidot);
        assert!(html_no_space.contains("&gt;text"), "{html_no_space}");
        assert!(!html_no_space.contains("<blockquote>"), "{html_no_space}");

        let html_with_space = render_with_syntax_compat("> text", Layout::Wikidot);
        assert!(
            html_with_space.contains("<blockquote>"),
            "{html_with_space}"
        );
        assert!(html_with_space.contains("text"), "{html_with_space}");
    }

    #[test]
    fn issue_4649_brackets_in_div_and_cell_syntax() {
        let div_single = render_with_syntax_compat(
            "[[div style=\"]\"]]\nhi\n[[/div]]",
            Layout::Wikidot,
        );
        assert!(div_single.contains(r#"<div style="]">"#), "{div_single}");
        assert!(div_single.contains("hi"), "{div_single}");

        let div_double = render_with_syntax_compat(
            "[[div style=\"]]\"]]\nhi\n[[/div]]",
            Layout::Wikidot,
        );
        assert!(div_double.contains(r#"<div style="]]">"#), "{div_double}");

        let cell_single = render_with_syntax_compat(
            "[[table]]\n[[row]]\n[[cell style=\"]\"]]\nfoo\n[[/cell]]\n[[/row]]\n[[/table]]",
            Layout::Wikidot,
        );
        assert!(cell_single.contains("[[cell"), "{cell_single}");

        let cell_double = render_with_syntax_compat(
            "[[table]]\n[[row]]\n[[cell style=\"]]\"]]foo\n[[/cell]]\n[[/row]]\n[[/table]]",
            Layout::Wikidot,
        );
        assert!(cell_double.contains("<td>"), "{cell_double}");
        assert!(cell_double.contains("&quot;]]foo"), "{cell_double}");
    }
}
