/*
 * services/render/render_substitutions.rs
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

//! Render-time typography substitution engine (#3314 / WJ-1096).
//!
//! Applies Wikidot/Wikijump typographic substitutions at render time on HTML
//! text nodes rather than mutating source wikitext in place during
//! preprocessing. This preserves source offsets for editors (Sheaf), prevents
//! comment corruption such as `[!-- comment --]`, and supports paired
//! container quotes (`,,...''`) spanning multiple inline elements.

/// Configuration controlling which render-time typography substitutions run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderSubstitutionConfig {
    pub ellipsis: bool,
    pub em_dash: bool,
    pub guillemets: bool,
    pub low_high_quotes: bool,
}

impl Default for RenderSubstitutionConfig {
    fn default() -> Self {
        Self {
            ellipsis: true,
            em_dash: true,
            guillemets: true,
            low_high_quotes: true,
        }
    }
}

/// Applies the default set of render-time typography substitutions to rendered
/// HTML text nodes while leaving tags, attributes, comments, and raw/code
/// elements untouched.
pub fn apply_render_time_substitutions(html: &str) -> String {
    apply_render_time_substitutions_with_config(html, RenderSubstitutionConfig::default())
}

/// Applies configured render-time typography substitutions to rendered HTML.
pub fn apply_render_time_substitutions_with_config(
    html: &str,
    config: RenderSubstitutionConfig,
) -> String {
    if html.is_empty()
        || (!config.ellipsis
            && !config.em_dash
            && !config.guillemets
            && !config.low_high_quotes)
    {
        return html.to_owned();
    }

    let tokens = tokenize_html_nodes(html);
    let mut text_segments: Vec<String> = Vec::new();
    let mut is_eligible: Vec<bool> = Vec::new();

    let mut skip_depth = 0usize;
    for tok in &tokens {
        match tok {
            HtmlToken::Tag { raw, kind } => {
                match kind {
                    TagKind::SkipOpen => skip_depth += 1,
                    TagKind::SkipClose => skip_depth = skip_depth.saturating_sub(1),
                    TagKind::Other => {}
                }
                text_segments.push((*raw).to_owned());
                is_eligible.push(false);
            }
            HtmlToken::Comment(raw) => {
                text_segments.push((*raw).to_owned());
                is_eligible.push(false);
            }
            HtmlToken::Text(raw) => {
                text_segments.push((*raw).to_owned());
                is_eligible.push(skip_depth == 0);
            }
        }
    }

    if config.low_high_quotes {
        apply_paired_low_high_quotes(&mut text_segments, &is_eligible);
    }

    for (seg, &eligible) in text_segments.iter_mut().zip(is_eligible.iter()) {
        if !eligible {
            continue;
        }
        *seg = apply_isolated_substitutions(seg, config);
    }

    text_segments.concat()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagKind {
    SkipOpen,
    SkipClose,
    Other,
}

enum HtmlToken<'a> {
    Tag { raw: &'a str, kind: TagKind },
    Comment(&'a str),
    Text(&'a str),
}

fn is_skipped_tag_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("code")
        || name.eq_ignore_ascii_case("pre")
        || name.eq_ignore_ascii_case("script")
        || name.eq_ignore_ascii_case("style")
        || name.eq_ignore_ascii_case("textarea")
        || name.eq_ignore_ascii_case("kbd")
        || name.eq_ignore_ascii_case("samp")
}

fn tokenize_html_nodes(html: &str) -> Vec<HtmlToken<'_>> {
    let bytes = html.as_bytes();
    let mut tokens = Vec::new();
    let mut cursor = 0usize;

    while cursor < bytes.len() {
        let Some(rel_lt) = bytes[cursor..].iter().position(|&b| b == b'<') else {
            tokens.push(HtmlToken::Text(&html[cursor..]));
            break;
        };
        let lt = cursor + rel_lt;
        if lt > cursor {
            tokens.push(HtmlToken::Text(&html[cursor..lt]));
        }

        if bytes[lt..].starts_with(b"<!--") {
            let end = html[lt + 4..]
                .find("-->")
                .map_or(bytes.len(), |r| lt + 4 + r + 3);
            tokens.push(HtmlToken::Comment(&html[lt..end]));
            cursor = end;
            continue;
        }

        let Some(tag_end) = scan_html_tag_end(bytes, lt + 1) else {
            tokens.push(HtmlToken::Text(&html[lt..]));
            break;
        };
        let raw = &html[lt..=tag_end];
        let kind = classify_tag(raw);
        tokens.push(HtmlToken::Tag { raw, kind });
        cursor = tag_end + 1;
    }

    tokens
}

fn scan_html_tag_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'>' => return Some(i),
                _ => {}
            },
        }
        i += 1;
    }
    None
}

fn classify_tag(raw: &str) -> TagKind {
    let inner = raw.trim_start_matches('<').trim_end_matches('>').trim();
    if inner.starts_with('!') || inner.starts_with('?') {
        return TagKind::Other;
    }
    let is_close = inner.starts_with('/');
    let is_self_closing = inner.ends_with('/');
    let name_start = if is_close { 1 } else { 0 };
    let name = inner[name_start..]
        .split(|c: char| c.is_ascii_whitespace() || c == '/')
        .next()
        .unwrap_or("");
    if !is_skipped_tag_name(name) {
        return TagKind::Other;
    }
    if is_close {
        TagKind::SkipClose
    } else if is_self_closing {
        TagKind::Other
    } else {
        TagKind::SkipOpen
    }
}

/// Replaces paired `,,...''` container quotes across eligible text segments,
/// leaving unmatched `,,` or `''` untouched.
fn apply_paired_low_high_quotes(segments: &mut [String], eligible: &[bool]) {
    let mut open_pos: Option<(usize, usize)> = None;
    let mut edits: Vec<(usize, usize, &'static str)> = Vec::new();

    for seg_idx in 0..segments.len() {
        if !eligible[seg_idx] {
            if is_block_boundary_tag(&segments[seg_idx]) {
                open_pos = None;
            }
            continue;
        }
        let seg = &segments[seg_idx];
        let bytes = seg.as_bytes();
        let mut i = 0usize;
        while i + 1 < bytes.len() {
            if open_pos.is_none() && bytes[i] == b',' && bytes[i + 1] == b',' {
                open_pos = Some((seg_idx, i));
                i += 2;
                continue;
            }
            if let Some((o_seg, o_off)) = open_pos
                && bytes[i] == b'\''
                && bytes[i + 1] == b'\''
            {
                edits.push((o_seg, o_off, "„"));
                edits.push((seg_idx, i, "“"));
                open_pos = None;
                i += 2;
                continue;
            }
            i += 1;
        }
    }

    edits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (seg_idx, offset, replacement) in edits {
        segments[seg_idx].replace_range(offset..offset + 2, replacement);
    }
}

fn is_block_boundary_tag(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    matches!(
        lower
            .trim_start_matches("</")
            .trim_start_matches('<')
            .split(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
            .next()
            .unwrap_or(""),
        "p" | "div"
            | "li"
            | "td"
            | "th"
            | "tr"
            | "blockquote"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "section"
            | "article"
            | "figure"
            | "figcaption"
    )
}

fn apply_isolated_substitutions(text: &str, config: RenderSubstitutionConfig) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if config.ellipsis && bytes[i..].starts_with(b"...") {
            out.push('…');
            i += 3;
            continue;
        }
        if config.em_dash && bytes[i..].starts_with(b"--") {
            let run_len = bytes[i..].iter().take_while(|&&b| b == b'-').count();
            if run_len == 2 {
                out.push('—');
                i += 2;
                continue;
            }
            out.push_str(&text[i..i + run_len]);
            i += run_len;
            continue;
        }
        if config.guillemets {
            if bytes[i..].starts_with(b"&lt;&lt;") {
                out.push('«');
                i += 8;
                continue;
            }
            if bytes[i..].starts_with(b"&gt;&gt;") {
                out.push('»');
                i += 8;
                continue;
            }
            if bytes[i..].starts_with(b"<<") {
                out.push('«');
                i += 2;
                continue;
            }
            if bytes[i..].starts_with(b">>") {
                out.push('»');
                i += 2;
                continue;
            }
        }
        let ch = text[i..].chars().next().expect("valid UTF-8 char");
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutes_typography_in_text_nodes_only() {
        let html = concat!(
            r#"<p data-attr="a--b...c">Wait... -- really &lt;&lt;yes&gt;&gt;!</p>"#,
            "<!-- comment -- keep ... -->",
            "<code>-- ... &lt;&lt;raw&gt;&gt;</code>",
            "<pre>,,not quoted'' --</pre>",
        );
        let rendered = apply_render_time_substitutions(html);
        assert!(
            rendered.contains(r#"<p data-attr="a--b...c">Wait… — really «yes»!</p>"#),
            "{rendered}"
        );
        assert!(
            rendered.contains("<!-- comment -- keep ... -->"),
            "{rendered}"
        );
        assert!(
            rendered.contains("<code>-- ... &lt;&lt;raw&gt;&gt;</code>"),
            "{rendered}"
        );
        assert!(
            rendered.contains("<pre>,,not quoted'' --</pre>"),
            "{rendered}"
        );
    }

    #[test]
    fn substitutes_paired_container_quotes_across_inline_elements() {
        let html = "<p>She said ,,hello <em>bold</em> world'' today.</p>";
        let rendered = apply_render_time_substitutions(html);
        assert_eq!(
            rendered,
            "<p>She said „hello <em>bold</em> world“ today.</p>"
        );
    }

    #[test]
    fn leaves_unmatched_quotes_and_triple_hyphens_intact() {
        let html = "<p>Unmatched ,,quote only and --- rule</p>";
        let rendered = apply_render_time_substitutions(html);
        assert_eq!(rendered, "<p>Unmatched ,,quote only and --- rule</p>");
    }

    #[test]
    fn disabled_substitutions_return_the_input() {
        let none = RenderSubstitutionConfig {
            ellipsis: false,
            em_dash: false,
            guillemets: false,
            low_high_quotes: false,
        };
        let html = "a... b -- c &lt;&lt; ,,d''";
        assert_eq!(
            apply_render_time_substitutions_with_config(html, none),
            html
        );
        assert_eq!(
            apply_render_time_substitutions_with_config(
                html,
                RenderSubstitutionConfig {
                    ellipsis: true,
                    ..none
                },
            ),
            "a… b -- c &lt;&lt; ,,d''",
        );
        assert_eq!(
            apply_render_time_substitutions_with_config(
                html,
                RenderSubstitutionConfig {
                    guillemets: true,
                    ..none
                },
            ),
            "a... b -- c « ,,d''",
        );
    }

    #[test]
    fn malformed_and_special_markup_is_kept() {
        for (html, expected) in [
            ("<!doctype html>a...", "<!doctype html>a…"),
            (
                "<code/>a... <code>b...</code>",
                "<code/>a… <code>b...</code>",
            ),
            ("a...<b title='open...", "a…<b title='open…"),
            ("x << y", "x « y"),
            ("x >> y", "x » y"),
            ("a < b", "a < b"),
            ("<!-- a... ", "<!-- a... "),
        ] {
            assert_eq!(apply_render_time_substitutions(html), expected, "{html}");
        }
    }
}
