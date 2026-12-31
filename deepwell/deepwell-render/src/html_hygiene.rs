/*
 * services/render/html_hygiene.rs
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

use std::fmt::Write;

pub const WJ_BODY_OPEN: &str = r#"<div class="wj-body">"#;
pub const WJ_BODY_CLOSE: &str = "</div>";

/// Wrap FTML-generated HTML inside a single `<div class="wj-body">` container.
///
/// Already-wrapped content is returned unchanged so repeated calls remain idempotent.
pub fn wrap_ftml_body(html: &str) -> String {
    let trimmed = html.trim();
    if is_wrapped_in_wj_body(trimmed) {
        return html.to_owned();
    }
    let mut out =
        String::with_capacity(html.len() + WJ_BODY_OPEN.len() + WJ_BODY_CLOSE.len());
    out.push_str(WJ_BODY_OPEN);
    out.push_str(html);
    out.push_str(WJ_BODY_CLOSE);
    out
}

pub fn is_wrapped_in_wj_body(html: &str) -> bool {
    let trimmed = html.trim();
    if !trimmed.starts_with(WJ_BODY_OPEN) || !trimmed.ends_with(WJ_BODY_CLOSE) {
        return false;
    }
    let inner = &trimmed[WJ_BODY_OPEN.len()..trimmed.len() - WJ_BODY_CLOSE.len()];
    let mut depth: i32 = 0;
    for token in tokenize_html(inner) {
        match token {
            HtmlToken::OpenTag {
                name, self_closing, ..
            } if !self_closing && name.eq_ignore_ascii_case("div") => {
                depth += 1;
            }
            HtmlToken::CloseTag { name, .. } if name.eq_ignore_ascii_case("div") => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticHtmlMode {
    Compat,
    Semantic,
}

/// Transition Wikidot-compatibility `<div>` landmarks into semantic HTML5 elements.
///
/// In `SemanticHtmlMode::Compat` the input is returned verbatim so Wikidot
/// theme selectors remain unaffected until a site opts into semantic markup.
pub fn transition_to_semantic_html(html: &str, mode: SemanticHtmlMode) -> String {
    if mode == SemanticHtmlMode::Compat {
        return html.to_owned();
    }

    let mut out = String::with_capacity(html.len());
    let mut stack: Vec<(String, String)> = Vec::new();

    for token in tokenize_html(html) {
        match token {
            HtmlToken::OpenTag {
                raw,
                name,
                attrs,
                self_closing,
            } => {
                if !self_closing && name.eq_ignore_ascii_case("div") {
                    if let Some(semantic_tag) = semantic_tag_for_div(&attrs) {
                        let _ = write!(out, "<{semantic_tag}{attrs}>");
                        stack.push((name.to_ascii_lowercase(), semantic_tag.to_owned()));
                        continue;
                    }
                    stack.push((name.to_ascii_lowercase(), str!("div")));
                }
                out.push_str(&raw);
            }
            HtmlToken::CloseTag { raw, name } => {
                if name.eq_ignore_ascii_case("div")
                    && let Some((_, mapped)) = stack.pop()
                {
                    let _ = write!(out, "</{mapped}>");
                    continue;
                }
                out.push_str(&raw);
            }
            HtmlToken::Text(raw) | HtmlToken::Raw(raw) => out.push_str(&raw),
        }
    }

    out
}

fn semantic_tag_for_div(attrs: &str) -> Option<&'static str> {
    let id = extract_attr_value(attrs, "id");
    match id.as_deref() {
        Some("header") => return Some("header"),
        Some("top-bar" | "side-bar") => return Some("nav"),
        Some("main-content") => return Some("main"),
        Some("page-content") => return Some("article"),
        Some("footer") => return Some("footer"),
        _ => {}
    }

    let class_attr = extract_attr_value(attrs, "class")?;
    for class_name in class_attr.split_ascii_whitespace() {
        match class_name {
            "wj-body" => return Some("article"),
            "wj-header" => return Some("header"),
            "wj-footer" => return Some("footer"),
            "wj-nav" => return Some("nav"),
            "wj-aside" | "footnotes-footer" => return Some("aside"),
            _ => {}
        }
    }
    None
}

/// Distribute phrasing containers around nested non-phrasing (block) elements.
///
/// Example:
/// `<span class="a">Apple <div>Banana</div> Cherry</span>`
/// becomes:
/// `<span class="a">Apple </span><div>Banana</div><span class="a"> Cherry</span>`
pub fn spread_non_phrasing_in_phrasing(html: &str) -> String {
    #[derive(Debug, Clone)]
    struct OpenPhrasing {
        tag: String,
        open_raw: String,
        reopen_raw: String,
        emitted_open: bool,
    }

    let mut out = String::with_capacity(html.len());
    let mut phrasing_stack: Vec<OpenPhrasing> = Vec::new();
    let mut suspended_stack: Vec<Vec<OpenPhrasing>> = Vec::new();
    let mut block_depth_stack: Vec<usize> = Vec::new();

    let flush_pending_opens = |stack: &mut [OpenPhrasing], target: &mut String| {
        for entry in stack.iter_mut() {
            if !entry.emitted_open {
                target.push_str(&entry.open_raw);
                entry.emitted_open = true;
            }
        }
    };

    for token in tokenize_html(html) {
        match token {
            HtmlToken::OpenTag {
                raw,
                name,
                attrs,
                self_closing,
            } => {
                let lower = name.to_ascii_lowercase();
                if !self_closing && is_phrasing_container(&lower) {
                    let reopen_attrs = strip_id_attribute(&attrs);
                    let reopen_raw = format!("<{name}{reopen_attrs}>");
                    phrasing_stack.push(OpenPhrasing {
                        tag: lower,
                        open_raw: raw,
                        reopen_raw,
                        emitted_open: false,
                    });
                    continue;
                }

                if is_non_phrasing_block(&lower) {
                    if !phrasing_stack.is_empty() {
                        for entry in phrasing_stack.iter().rev() {
                            if entry.emitted_open {
                                let _ = write!(out, "</{}>", entry.tag);
                            }
                        }
                        let suspended: Vec<OpenPhrasing> = phrasing_stack
                            .drain(..)
                            .map(|entry| OpenPhrasing {
                                tag: entry.tag,
                                open_raw: entry.reopen_raw.clone(),
                                reopen_raw: entry.reopen_raw,
                                emitted_open: false,
                            })
                            .collect();
                        out.push_str(&raw);
                        if self_closing || is_void_element(&lower) {
                            phrasing_stack = suspended;
                        } else {
                            suspended_stack.push(suspended);
                            block_depth_stack.push(1);
                        }
                        continue;
                    }

                    if !self_closing
                        && !is_void_element(&lower)
                        && let Some(depth) = block_depth_stack.last_mut()
                    {
                        *depth += 1;
                    }
                    out.push_str(&raw);
                    continue;
                }

                flush_pending_opens(&mut phrasing_stack, &mut out);
                out.push_str(&raw);
            }
            HtmlToken::CloseTag { raw, name } => {
                let lower = name.to_ascii_lowercase();
                if is_phrasing_container(&lower)
                    && let Some(pos) =
                        phrasing_stack.iter().rposition(|entry| entry.tag == lower)
                {
                    let entry = phrasing_stack.remove(pos);
                    if entry.emitted_open {
                        out.push_str(&raw);
                    }
                    continue;
                }

                if is_non_phrasing_block(&lower)
                    && let Some(depth) = block_depth_stack.last_mut()
                {
                    out.push_str(&raw);
                    *depth -= 1;
                    if *depth == 0 {
                        block_depth_stack.pop();
                        phrasing_stack.extend(suspended_stack.pop().unwrap_or_default());
                    }
                    continue;
                }

                out.push_str(&raw);
            }
            HtmlToken::Text(raw) => {
                flush_pending_opens(&mut phrasing_stack, &mut out);
                out.push_str(&raw);
            }
            HtmlToken::Raw(raw) => {
                out.push_str(&raw);
            }
        }
    }

    for entry in phrasing_stack.into_iter().rev() {
        if entry.emitted_open {
            let _ = write!(out, "</{}>", entry.tag);
        }
    }

    out
}

fn is_phrasing_container(tag: &str) -> bool {
    matches!(
        tag,
        "span"
            | "a"
            | "em"
            | "strong"
            | "b"
            | "i"
            | "u"
            | "s"
            | "small"
            | "sub"
            | "sup"
            | "mark"
            | "del"
            | "ins"
            | "code"
            | "abbr"
            | "cite"
            | "q"
            | "time"
            | "tt"
            | "kbd"
            | "samp"
            | "var"
    )
}

fn is_non_phrasing_block(tag: &str) -> bool {
    matches!(
        tag,
        "div"
            | "p"
            | "blockquote"
            | "pre"
            | "ul"
            | "ol"
            | "li"
            | "dl"
            | "dt"
            | "dd"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "th"
            | "td"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "hr"
            | "section"
            | "article"
            | "aside"
            | "header"
            | "footer"
            | "nav"
            | "main"
            | "figure"
            | "figcaption"
            | "form"
            | "fieldset"
            | "details"
            | "summary"
            | "address"
    )
}

fn is_void_element(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn strip_id_attribute(attrs: &str) -> String {
    let bytes = attrs.as_bytes();
    let mut out = String::with_capacity(attrs.len());
    let mut i = 0;

    while i < bytes.len() {
        let ws_start = i;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            out.push_str(&attrs[ws_start..]);
            break;
        }

        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name = &attrs[name_start..i];

        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
            }
        }

        if !name.eq_ignore_ascii_case("id") {
            out.push_str(&attrs[ws_start..i]);
        }
    }

    out
}

fn extract_attr_value(attrs: &str, target: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let name = &attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let value = if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                let val = &attrs[val_start..i];
                if i < bytes.len() {
                    i += 1;
                }
                val
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                &attrs[val_start..i]
            };
            if name.eq_ignore_ascii_case(target) {
                return Some(value.to_owned());
            }
        }
    }
    None
}

#[derive(Debug)]
enum HtmlToken {
    OpenTag {
        raw: String,
        name: String,
        attrs: String,
        self_closing: bool,
    },
    CloseTag {
        raw: String,
        name: String,
    },
    Text(String),
    Raw(String),
}

fn tokenize_html(input: &str) -> Vec<HtmlToken> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] != b'<' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'<' {
                i += 1;
            }
            tokens.push(HtmlToken::Text(input[start..i].to_owned()));
            continue;
        }

        if input[i..].starts_with("<!--") {
            let end = input[i + 4..]
                .find("-->")
                .map(|offset| i + 4 + offset + 3)
                .unwrap_or(bytes.len());
            tokens.push(HtmlToken::Raw(input[i..end].to_owned()));
            i = end;
            continue;
        }

        let tag_start = i;
        i += 1;
        let mut quote: Option<u8> = None;
        while i < bytes.len() {
            let byte = bytes[i];
            if let Some(active) = quote {
                if byte == active {
                    quote = None;
                }
            } else if byte == b'"' || byte == b'\'' {
                quote = Some(byte);
            } else if byte == b'>' {
                i += 1;
                break;
            }
            i += 1;
        }

        let raw = &input[tag_start..i];
        if !raw.ends_with('>') || raw.len() < 3 {
            tokens.push(HtmlToken::Text(raw.to_owned()));
            continue;
        }

        let inner = &raw[1..raw.len() - 1];
        if inner.starts_with('!') || inner.starts_with('?') {
            tokens.push(HtmlToken::Raw(raw.to_owned()));
            continue;
        }

        if let Some(rest) = inner.strip_prefix('/') {
            let name = rest.trim().to_owned();
            tokens.push(HtmlToken::CloseTag {
                raw: raw.to_owned(),
                name,
            });
            continue;
        }

        let self_closing = inner.trim_end().ends_with('/');
        let trimmed_inner = if self_closing {
            inner.trim_end().trim_end_matches('/').trim_end()
        } else {
            inner
        };
        let name_end = trimmed_inner
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(trimmed_inner.len());
        let name = trimmed_inner[..name_end].to_owned();
        let attrs = trimmed_inner[name_end..].to_owned();

        if matches!(name.to_ascii_lowercase().as_str(), "script" | "style")
            && !self_closing
        {
            let close_needle = format!("</{}>", name.to_ascii_lowercase());
            let lower_rest = input[i..].to_ascii_lowercase();
            if let Some(offset) = lower_rest.find(&close_needle) {
                let end = i + offset + close_needle.len();
                tokens.push(HtmlToken::Raw(input[tag_start..end].to_owned()));
                i = end;
                continue;
            }
        }

        tokens.push(HtmlToken::OpenTag {
            raw: raw.to_owned(),
            name,
            attrs,
            self_closing,
        });
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_ftml_body_wraps_and_is_idempotent() {
        let wrapped = wrap_ftml_body("<p>Hello</p>");
        assert_eq!(wrapped, r#"<div class="wj-body"><p>Hello</p></div>"#);
        assert_eq!(wrap_ftml_body(&wrapped), wrapped);
    }

    #[test]
    fn wrap_ftml_body_detects_sibling_divs_not_single_wrapper() {
        let siblings = r#"<div class="wj-body">A</div><div class="other">B</div>"#;
        assert!(!is_wrapped_in_wj_body(siblings));
        assert_eq!(
            wrap_ftml_body(siblings),
            format!(r#"<div class="wj-body">{siblings}</div>"#)
        );
    }

    #[test]
    fn spread_non_phrasing_matches_issue_example() {
        let input = r#"<span class="a">Apple <div>Banana</div> Cherry</span>"#;
        let expected = r#"<span class="a">Apple </span><div>Banana</div><span class="a"> Cherry</span>"#;
        assert_eq!(spread_non_phrasing_in_phrasing(input), expected);
    }

    #[test]
    fn spread_non_phrasing_handles_nested_phrasing_and_strips_duplicate_ids() {
        let input = r#"<span id="lead" class="a"><strong>One <div>Two</div> Three</strong></span>"#;
        let expected = r#"<span id="lead" class="a"><strong>One </strong></span><div>Two</div><span class="a"><strong> Three</strong></span>"#;
        assert_eq!(spread_non_phrasing_in_phrasing(input), expected);
    }

    #[test]
    fn spread_non_phrasing_omits_empty_edge_spans() {
        let input = r#"<span class="a"><div>Only</div></span>"#;
        assert_eq!(spread_non_phrasing_in_phrasing(input), "<div>Only</div>");
    }

    #[test]
    fn spread_non_phrasing_preserves_valid_inline_html() {
        let input = r#"<p><span class="a">Hello <em>world</em></span></p>"#;
        assert_eq!(spread_non_phrasing_in_phrasing(input), input);
    }

    #[test]
    fn semantic_html_compat_mode_is_passthrough() {
        let input = r#"<div id="header">Top</div><div id="page-content">Body</div>"#;
        assert_eq!(
            transition_to_semantic_html(input, SemanticHtmlMode::Compat),
            input
        );
    }

    #[test]
    fn semantic_html_rewrites_landmarks_and_matching_closing_tags() {
        let input = concat!(
            r#"<div id="header"><div class="inner">Site</div></div>"#,
            r#"<div id="top-bar">Menu</div>"#,
            r#"<div id="main-content"><div id="page-content"><p>Article</p></div></div>"#,
            r#"<div id="footer">Legal</div>"#,
        );
        let expected = concat!(
            r#"<header id="header"><div class="inner">Site</div></header>"#,
            r#"<nav id="top-bar">Menu</nav>"#,
            r#"<main id="main-content"><article id="page-content"><p>Article</p></article></main>"#,
            r#"<footer id="footer">Legal</footer>"#,
        );
        assert_eq!(
            transition_to_semantic_html(input, SemanticHtmlMode::Semantic),
            expected
        );
    }

    #[test]
    fn semantic_html_upgrades_wj_body_to_article() {
        let input = r#"<div class="wj-body"><p>Hello</p></div>"#;
        assert_eq!(
            transition_to_semantic_html(input, SemanticHtmlMode::Semantic),
            r#"<article class="wj-body"><p>Hello</p></article>"#
        );
    }

    #[test]
    fn body_wrapping_is_idempotent_only_for_one_balanced_wrapper() {
        for wrapped in [
            r#"<div class="wj-body">x</div>"#,
            r#" <div class="wj-body"><DIV>x</div><div/></div> "#,
        ] {
            assert!(is_wrapped_in_wj_body(wrapped), "{wrapped}");
            assert_eq!(wrap_ftml_body(wrapped), wrapped);
        }
        for unwrapped in [
            "x",
            r#"<div class="wj-body">x</div><div>y</div>"#,
            r#"<div class="wj-body"><div>x</div>"#,
        ] {
            assert!(!is_wrapped_in_wj_body(unwrapped), "{unwrapped}");
            assert_eq!(
                wrap_ftml_body(unwrapped),
                format!(r#"<div class="wj-body">{unwrapped}</div>"#),
            );
        }
    }

    #[test]
    fn semantic_landmarks_follow_identifiers_and_classes() {
        for (attributes, tag) in [
            (r#" id="header""#, "header"),
            (" id='top-bar'", "nav"),
            (" id=side-bar", "nav"),
            (r#" ID = "main-content""#, "main"),
            (r#" class="x" id="page-content""#, "article"),
            (r#" id="footer""#, "footer"),
            (r#" class="wj-body""#, "article"),
            (r#" class="x wj-header""#, "header"),
            (r#" class="wj-footer""#, "footer"),
            (r#" class="wj-nav""#, "nav"),
            (r#" class="wj-aside""#, "aside"),
            (r#" class="footnotes-footer""#, "aside"),
            (r#" hidden class="other""#, "div"),
            (r#" id="other" "#, "div"),
            ("", "div"),
        ] {
            assert_eq!(
                transition_to_semantic_html(
                    &format!("<div{attributes}>x</div>"),
                    SemanticHtmlMode::Semantic,
                ),
                format!("<{tag}{attributes}>x</{tag}>"),
            );
        }
    }

    #[test]
    fn semantic_transition_leaves_unrelated_markup_untouched() {
        let html = concat!(
            "<!-- <div id=\"header\"> --><!doctype html><?pi?>",
            "<script>'<div id=\"header\">'</script><STYLE>a>b{}</STYLE>",
            "<style>never closed<div id=\"header\"/></div><span id=\"header\">a < b</span><>",
        );
        assert_eq!(
            transition_to_semantic_html(html, SemanticHtmlMode::Semantic),
            html,
        );
        let unterminated = "x<!-- <div id=\"header\">";
        assert_eq!(
            transition_to_semantic_html(unterminated, SemanticHtmlMode::Semantic),
            unterminated,
        );
    }

    #[test]
    fn phrasing_is_spread_around_void_and_nested_blocks() {
        for (html, expected) in [
            ("<b>a<hr>c</b>", "<b>a</b><hr><b>c</b>"),
            ("<b>a<hr/>c</b>", "<b>a</b><hr/><b>c</b>"),
            (
                "<b>a<div>b<div>c</div></div>d</b>",
                "<b>a</b><div>b<div>c</div></div><b>d</b>",
            ),
            (
                "<b><i>a<div>b</div>c</i></b>",
                "<b><i>a</i></b><div>b</div><b><i>c</i></b>",
            ),
            ("<b>a<br>b<img src=x></b>", "<b>a<br>b<img src=x></b>"),
            ("<b>a<!-- c --></b>", "<b>a<!-- c --></b>"),
            ("<b>a<i>open", "<b>a<i>open</i></b>"),
            ("a</b></div>", "a</b></div>"),
        ] {
            assert_eq!(spread_non_phrasing_in_phrasing(html), expected, "{html}");
        }
    }

    #[test]
    fn repeated_phrasing_loses_only_its_identifier() {
        for (attributes, reopened) in [
            (r#" class="x" id="y" title='z'"#, r#" class="x" title='z'"#),
            (" id=y class=x", " class=x"),
            (r#" ID = "y" hidden "#, " hidden "),
            (r#" data-id="y""#, r#" data-id="y""#),
        ] {
            assert_eq!(
                spread_non_phrasing_in_phrasing(&format!(
                    "<span{attributes}>a<p>b</p>c</span>",
                )),
                format!("<span{attributes}>a</span><p>b</p><span{reopened}>c</span>"),
            );
        }
    }

    #[test]
    fn an_unclosed_span_is_not_reopened_after_its_block() {
        assert_eq!(
            spread_non_phrasing_in_phrasing("<span>a<div>b</div>"),
            "<span>a</span><div>b</div>"
        );
    }

    #[test]
    fn attribute_scanners_accept_trailing_space_and_unterminated_quotes() {
        assert_eq!(
            strip_id_attribute(" id=\"a\" class=\"b\" "),
            " class=\"b\" "
        );
        assert_eq!(
            strip_id_attribute(" class='b id=\"a\""),
            " class='b id=\"a\""
        );
        assert_eq!(
            extract_attr_value("class=\"a b", "class"),
            Some("a b".to_owned())
        );
    }
}
