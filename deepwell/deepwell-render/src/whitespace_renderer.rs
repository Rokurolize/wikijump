/*
 * services/render/whitespace_renderer.rs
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

//! Position-preserving whitespace renderer for FTML / Wikidot wikitext.
//!
//! Replaces all non-pure-text wikitext syntax with ASCII spaces (`' '`) while
//! preserving `\n`, `\r`, and exact character indices between input and output
//! so spell-checkers and editor linters can map diagnostics 1-to-1 back to the
//! original wikitext source.

#![warn(missing_docs)]

/// Position-preserving whitespace renderer for wikitext spell-checking.
#[derive(Debug, Default, Clone, Copy)]
pub struct WhitespaceRenderer;

impl WhitespaceRenderer {
    /// Renders `wikitext` by replacing markup tokens with spaces while keeping
    /// every pure-text character and line break at its original character index.
    pub fn render(&self, wikitext: &str) -> String {
        render_whitespace(wikitext)
    }
}

fn blank_range_preserving_newlines(chars: &mut [char], start: usize, end: usize) {
    let clamped_end = end.min(chars.len());
    for ch in chars.iter_mut().take(clamped_end).skip(start) {
        if *ch != '\n' && *ch != '\r' {
            *ch = ' ';
        }
    }
}

fn starts_with_str(chars: &[char], idx: usize, pat: &str) -> bool {
    let pat_len = pat.chars().count();
    if idx + pat_len > chars.len() {
        return false;
    }
    pat.chars()
        .enumerate()
        .all(|(offset, expected)| chars[idx + offset] == expected)
}

fn find_str(chars: &[char], from: usize, pat: &str) -> Option<usize> {
    let pat_len = pat.chars().count();
    if pat_len == 0 || from + pat_len > chars.len() {
        return None;
    }
    (from..=chars.len() - pat_len).find(|&pos| starts_with_str(chars, pos, pat))
}

fn starts_with_ascii_ci(chars: &[char], idx: usize, pat: &str) -> bool {
    let pat_len = pat.chars().count();
    if idx + pat_len > chars.len() {
        return false;
    }
    pat.chars()
        .enumerate()
        .all(|(offset, expected)| chars[idx + offset].eq_ignore_ascii_case(&expected))
}

/// Blanks include directive scaffolding (`[[include page`, `param=`, `|`, `]]`)
/// while preserving all include parameter values at their exact original
/// character indices (WJ-672).
fn blank_include_block(source: &[char], out: &mut [char], start: usize, close: usize) {
    let mut cursor = start + 2;
    while cursor < close && source[cursor].is_whitespace() {
        cursor += 1;
    }
    cursor += "include".len();
    while cursor < close && (source[cursor] == ' ' || source[cursor] == '\t') {
        cursor += 1;
    }
    while cursor < close && !source[cursor].is_whitespace() && source[cursor] != '|' {
        cursor += 1;
    }
    blank_range_preserving_newlines(out, start, cursor);

    let mut seg_start = cursor;
    while seg_start < close {
        let mut seg_end = seg_start;
        let mut nested_brackets = 0usize;
        while seg_end < close {
            if starts_with_str(source, seg_end, "[[") {
                nested_brackets += 1;
                seg_end += 2;
                continue;
            }
            if starts_with_str(source, seg_end, "]]") && nested_brackets > 0 {
                nested_brackets -= 1;
                seg_end += 2;
                continue;
            }
            if source[seg_end] == '|' && nested_brackets == 0 {
                break;
            }
            seg_end += 1;
        }

        let mut eq_pos = None;
        let mut p = seg_start;
        while p < seg_end && source[p].is_whitespace() {
            p += 1;
        }
        let key_start = p;
        while p < seg_end && source[p] != '=' && source[p] != '\n' && source[p] != '\r' {
            p += 1;
        }
        if p < seg_end && source[p] == '=' && p > key_start {
            let key_ok = source[key_start..p]
                .iter()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ' | '\t'));
            if key_ok {
                eq_pos = Some(p);
            }
        }

        if let Some(eq) = eq_pos {
            blank_range_preserving_newlines(out, seg_start, eq + 1);
            if seg_end < close && source[seg_end] == '|' {
                blank_range_preserving_newlines(out, seg_end, seg_end + 1);
            }
        } else if seg_end < close && source[seg_end] == '|' {
            blank_range_preserving_newlines(out, seg_end, seg_end + 1);
        }

        seg_start = if seg_end < close { seg_end + 1 } else { close };
    }

    blank_range_preserving_newlines(out, close, close + 2);
}

fn find_include_close(source: &[char], from: usize) -> Option<usize> {
    let mut open_links = Vec::new();
    let mut cursor = from;
    while cursor < source.len() {
        if starts_with_str(source, cursor, "[[[") {
            open_links.push("]]]");
            cursor += 3;
        } else if starts_with_str(source, cursor, "[[") {
            open_links.push("]]");
            cursor += 2;
        } else if let Some(close) = open_links.last().copied()
            && starts_with_str(source, cursor, close)
        {
            open_links.pop();
            cursor += close.len();
        } else if open_links.is_empty() && starts_with_str(source, cursor, "]]") {
            return Some(cursor);
        } else {
            cursor += 1;
        }
    }
    find_str(source, from, "]]")
}

fn is_include_block_start(source: &[char], idx: usize) -> bool {
    if !starts_with_str(source, idx, "[[") || starts_with_str(source, idx, "[[[") {
        return false;
    }
    let mut p = idx + 2;
    while p < source.len() && (source[p] == ' ' || source[p] == '\t') {
        p += 1;
    }
    starts_with_ascii_ci(source, p, "include")
        && p + 7 < source.len()
        && source[p + 7].is_whitespace()
}

/// Strips wikitext syntax into spaces while preserving exact character indices
/// and line breaks (`\n` / `\r`).
pub fn render_whitespace(wikitext: &str) -> String {
    let source: Vec<char> = wikitext.chars().collect();
    let mut out = source.clone();
    let len = source.len();
    let mut i = 0;

    while i < len {
        if starts_with_str(&source, i, "[!--") {
            let end = find_str(&source, i + 4, "--]").map_or(len, |pos| pos + 3);
            blank_range_preserving_newlines(&mut out, i, end);
            i = end;
            continue;
        }

        if starts_with_str(&source, i, "[[[")
            && let Some(close) = find_str(&source, i + 3, "]]]")
        {
            let pipe = (i + 3..close).find(|&pos| source[pos] == '|');
            if let Some(pipe_pos) = pipe {
                blank_range_preserving_newlines(&mut out, i, pipe_pos + 1);
            } else {
                blank_range_preserving_newlines(&mut out, i, i + 3);
            }
            blank_range_preserving_newlines(&mut out, close, close + 3);
            i = close + 3;
            continue;
        }

        if is_include_block_start(&source, i)
            && let Some(close) = find_include_close(&source, i + 2)
        {
            blank_include_block(&source, &mut out, i, close);
            i = close + 2;
            continue;
        }

        if starts_with_str(&source, i, "[[")
            && let Some(close) = find_str(&source, i + 2, "]]")
        {
            blank_range_preserving_newlines(&mut out, i, close + 2);
            i = close + 2;
            continue;
        }

        if starts_with_str(&source, i, "{$")
            && let Some(close) = find_str(&source, i + 2, "}")
        {
            blank_range_preserving_newlines(&mut out, i, close + 1);
            i = close + 1;
            continue;
        }

        let at_line_start = i == 0 || source[i - 1] == '\n';
        if at_line_start {
            let mut j = i;
            while j < len && source[j] == ' ' {
                j += 1;
            }
            if j < len {
                match source[j] {
                    '+' | '*' | '#' | '>' => {
                        let marker = source[j];
                        let mut k = j;
                        while k < len && source[k] == marker {
                            k += 1;
                        }
                        if k < len && source[k] == ' ' {
                            blank_range_preserving_newlines(&mut out, j, k);
                            i = k;
                            continue;
                        }
                    }
                    '-' if starts_with_str(&source, j, "----") => {
                        let mut k = j;
                        while k < len && source[k] == '-' {
                            k += 1;
                        }
                        if k == len || source[k] == '\n' || source[k] == '\r' {
                            blank_range_preserving_newlines(&mut out, j, k);
                            i = k;
                            continue;
                        }
                    }
                    _ => {}
                }
            }
        }

        if starts_with_str(&source, i, "##") {
            if let Some(pipe) = (i + 2..len)
                .take_while(|&p| source[p] != '\n' && source[p] != '\r')
                .find(|&p| source[p] == '|')
            {
                blank_range_preserving_newlines(&mut out, i, pipe + 1);
                i = pipe + 1;
                continue;
            }
            blank_range_preserving_newlines(&mut out, i, i + 2);
            i += 2;
            continue;
        }

        let two_char_tokens = [
            "**", "//", "__", "--", "^^", ",,", "{{", "}}", "@@", "||", "~~",
        ];
        if two_char_tokens
            .iter()
            .any(|tok| starts_with_str(&source, i, tok))
        {
            blank_range_preserving_newlines(&mut out, i, i + 2);
            i += 2;
            continue;
        }

        if source[i] == '['
            && (starts_with_str(&source, i + 1, "http://")
                || starts_with_str(&source, i + 1, "https://")
                || starts_with_str(&source, i + 1, "/"))
            && let Some(close) = (i + 1..len)
                .take_while(|&p| source[p] != '\n' && source[p] != '\r')
                .find(|&p| source[p] == ']')
            && let Some(space) = (i + 1..close).find(|&p| source[p] == ' ')
        {
            blank_range_preserving_newlines(&mut out, i, space + 1);
            blank_range_preserving_newlines(&mut out, close, close + 1);
            i = close + 1;
            continue;
        }

        i += 1;
    }

    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_wj670_reference_example_and_preserves_char_indices() {
        let input = "**Test ^^here!^^**\n\n[[div class=\"fruit\"]]\n* Apple\n* Banana\n* Cherry\n[[/div]]";
        let expected = "  Test   here!    \n\n                     \n  Apple\n  Banana\n  Cherry\n        ";
        let actual = WhitespaceRenderer.render(input);
        assert_eq!(actual.chars().count(), input.chars().count());
        assert_eq!(actual, expected);
    }

    #[test]
    fn strips_comments_links_variables_and_preserves_unicode_offsets() {
        let input = "[!-- secret --]\n+ 見出し\n[[[scp-173|彫刻]]] {$var}";
        let actual = render_whitespace(input);
        assert_eq!(actual.chars().count(), input.chars().count());
        assert!(!actual.contains("secret"));
        assert!(!actual.contains("scp-173"));
        assert!(!actual.contains("$var"));
        assert_eq!(actual.find("見出し"), input.find("見出し"));
        assert_eq!(actual.find("彫刻"), input.find("彫刻"));
    }

    #[test]
    fn strips_include_arguments_while_preserving_values_and_indices_wj672() {
        let input = "\
[[include component:info-ayers
    lang=en |
    page=scp-xxxx |
    authorPage=https://scp-wiki.wikidot.com/authors-pages |
    comments=
**SCP-XXXX:** My wonderful SCP!
**Author:** aismallard
]]";
        let actual = WhitespaceRenderer.render(input);
        assert_eq!(actual.chars().count(), input.chars().count());
        assert!(!actual.contains("[[include"));
        assert!(!actual.contains("component:info-ayers"));
        assert!(!actual.contains("lang="));
        assert!(!actual.contains("authorPage="));
        assert!(!actual.contains('|'));
        assert!(!actual.contains("]]"));
        assert_eq!(
            actual.find("en"),
            input.find("lang=en").map(|i| i + "lang=".len())
        );
        assert_eq!(actual.find("scp-xxxx"), input.find("scp-xxxx"));
        assert_eq!(
            actual.find("https://scp-wiki.wikidot.com/authors-pages"),
            input.find("https://scp-wiki.wikidot.com/authors-pages")
        );
        assert_eq!(
            actual.find("My wonderful SCP!"),
            input.find("My wonderful SCP!")
        );
    }

    #[test]
    fn include_heads_allow_spacing_and_positional_segments() {
        for (input, expected) in [
            ("[[ include page|k=v]]", "                  v  "),
            ("[[include page|plain|k=v]]", "               plain   v  "),
            (
                "[[include page|k=[[[a|b]]]]]",
                "                 [[[a|b]]]  ",
            ),
            (
                "[[include page|k=[[b]]|n=1]]",
                "                 [[b]]   1  ",
            ),
            ("[[include page|k=[[b]]", "                 [[b  "),
            ("[[include page]]", "                "),
            ("[[includes page]]", "                 "),
            ("[[include page|a\nb=c]]", "               a\nb=c  "),
            ("[[include page|a.b=c]]", "               a.b=c  "),
        ] {
            assert_eq!(render_whitespace(input), expected, "{input}");
        }
    }

    #[test]
    fn unterminated_markup_is_blanked_only_as_far_as_it_reaches() {
        for (input, expected) in [
            ("a [!-- open", "a          "),
            ("[!--", "    "),
            ("[[[open", "[[[open"),
            ("[[include open", "[[include open"),
            ("[[div open", "[[div open"),
            ("{$open", "{$open"),
        ] {
            assert_eq!(render_whitespace(input), expected, "{input}");
        }
    }

    #[test]
    fn links_and_colors_keep_only_their_visible_text() {
        for (input, expected) in [
            ("[[[page]]]", "   page   "),
            ("##red|text##", "      text  "),
            ("##red\n|", "  red\n|"),
            ("[http://a.example text]", "                  text "),
            ("[https://a.example text]", "                   text "),
            ("[/page text]", "       text "),
            ("[/page]", "[/page]"),
            ("[/page\ntext]", "[/page\ntext]"),
            ("[note text]", "[note text]"),
        ] {
            assert_eq!(render_whitespace(input), expected, "{input}");
        }
    }

    #[test]
    fn line_markers_need_their_own_line_position_and_spacing() {
        for (input, expected) in [
            ("  * item", "    item"),
            ("> quote", "  quote"),
            ("*item", "*item"),
            ("a * b", "a * b"),
            ("------", "      "),
            ("-----\r\nx", "     \r\nx"),
            ("  -----", "       "),
            ("*** item", "    item"),
            ("## item | x", "   item | x"),
            ("---- x", "     x"),
            ("   ", "   "),
            ("plain", "plain"),
        ] {
            assert_eq!(render_whitespace(input), expected, "{input}");
        }
    }
}
