/*
 * services/view/iframe_sandbox.rs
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

use super::structs::GetPageViewOutput;

/// Default `sandbox` attribute applied to unsandboxed `<iframe>` elements when
/// `/noredirect` is active. Omits top-navigation, popup, and `allow-same-origin`
/// tokens so same-origin HTML-block iframes cannot strip `sandbox` or redirect
/// the host page.
const NOREDIRECT_DEFAULT_IFRAME_SANDBOX: &str = "allow-forms allow-scripts";

const DISALLOWED_SANDBOX_TOKENS: &[&str] = &[
    "allow-top-navigation",
    "allow-top-navigation-by-user-activation",
    "allow-top-navigation-to-custom-protocols",
    "allow-popups",
    "allow-popups-to-escape-sandbox",
    "allow-same-origin",
];

pub(super) fn apply_noredirect_iframe_sandbox(output: &mut GetPageViewOutput) {
    match output {
        GetPageViewOutput::Found {
            options,
            compiled_body_html,
            compiled_top_bar_html,
            compiled_side_bar_html,
            ..
        }
        | GetPageViewOutput::Missing {
            options,
            compiled_body_html,
            compiled_top_bar_html,
            compiled_side_bar_html,
            ..
        }
        | GetPageViewOutput::Permissions {
            options,
            compiled_body_html,
            compiled_top_bar_html,
            compiled_side_bar_html,
            ..
        } => {
            if !options.no_redirect {
                return;
            }

            let body = std::mem::take(compiled_body_html);
            *compiled_body_html = sandbox_iframes_for_noredirect(body);
            if let Some(top_bar) = compiled_top_bar_html.take() {
                *compiled_top_bar_html = Some(sandbox_iframes_for_noredirect(top_bar));
            }
            if let Some(side_bar) = compiled_side_bar_html.take() {
                *compiled_side_bar_html = Some(sandbox_iframes_for_noredirect(side_bar));
            }
        }
    }
}

pub(super) fn sandbox_iframes_for_noredirect(html: String) -> String {
    if !contains_iframe_tag_candidate(&html) {
        return html;
    }

    let bytes = html.as_bytes();
    let mut output = String::with_capacity(html.len() + 64);
    let mut cursor = 0;

    while cursor < bytes.len() {
        let Some(rel_lt) = bytes[cursor..].iter().position(|&b| b == b'<') else {
            output.push_str(&html[cursor..]);
            break;
        };
        let lt = cursor + rel_lt;
        output.push_str(&html[cursor..lt]);

        if bytes[lt..].starts_with(b"<!--") {
            let next = find_subslice(&bytes[lt + 4..], b"-->")
                .map_or(bytes.len(), |end| lt + 4 + end + 3);
            output.push_str(&html[lt..next]);
            cursor = next;
            continue;
        }

        let Some(&after_lt) = bytes.get(lt + 1) else {
            output.push('<');
            break;
        };

        if matches!(after_lt, b'/' | b'!' | b'?') {
            let next = bytes[lt + 2..]
                .iter()
                .position(|&b| b == b'>')
                .map_or(bytes.len(), |end| lt + 2 + end + 1);
            output.push_str(&html[lt..next]);
            cursor = next;
            continue;
        }

        if !after_lt.is_ascii_alphabetic() {
            output.push('<');
            cursor = lt + 1;
            continue;
        }

        let mut name_end = lt + 2;
        while let Some(&b) = bytes.get(name_end) {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b':') {
                name_end += 1;
            } else {
                break;
            }
        }

        let valid_boundary = bytes
            .get(name_end)
            .is_some_and(|&b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>'));
        if !valid_boundary {
            output.push('<');
            cursor = lt + 1;
            continue;
        }

        let Some(tag_end) = scan_tag_end(bytes, name_end) else {
            output.push_str(&html[lt..]);
            break;
        };
        let tag = &html[lt..=tag_end];
        let tag_name = &html[lt + 1..name_end];

        if tag_name.eq_ignore_ascii_case("iframe") {
            output.push_str(&rewrite_iframe_start_tag(tag, name_end - lt));
            cursor = tag_end + 1;
            continue;
        }

        output.push_str(tag);
        cursor = tag_end + 1;

        if is_raw_text_tag(tag_name) {
            let next = find_raw_text_close(bytes, cursor, tag_name);
            output.push_str(&html[cursor..next]);
            cursor = next;
        }
    }

    output
}

fn contains_iframe_tag_candidate(html: &str) -> bool {
    let bytes = html.as_bytes();
    let mut offset = 0;

    while let Some(rel_lt) = bytes[offset..].iter().position(|&b| b == b'<') {
        let start = offset + rel_lt + 1;
        if bytes
            .get(start..start + 6)
            .is_some_and(|slice| slice.eq_ignore_ascii_case(b"iframe"))
            && bytes
                .get(start + 6)
                .is_some_and(|&b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>'))
        {
            return true;
        }
        offset = start;
    }

    false
}

fn is_raw_text_tag(tag_name: &str) -> bool {
    tag_name.eq_ignore_ascii_case("script")
        || tag_name.eq_ignore_ascii_case("style")
        || tag_name.eq_ignore_ascii_case("textarea")
        || tag_name.eq_ignore_ascii_case("title")
        || tag_name.eq_ignore_ascii_case("xmp")
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn find_raw_text_close(bytes: &[u8], start: usize, tag_name: &str) -> usize {
    let needle = tag_name.as_bytes();
    let mut offset = start;

    while offset < bytes.len() {
        let Some(rel_lt) = bytes[offset..].iter().position(|&b| b == b'<') else {
            return bytes.len();
        };
        let lt = offset + rel_lt;
        if bytes.get(lt + 1) == Some(&b'/')
            && bytes
                .get(lt + 2..lt + 2 + needle.len())
                .is_some_and(|slice| slice.eq_ignore_ascii_case(needle))
            && bytes
                .get(lt + 2 + needle.len())
                .is_some_and(|&b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>'))
        {
            return bytes[lt + 2 + needle.len()..]
                .iter()
                .position(|&b| b == b'>')
                .map_or(bytes.len(), |end| lt + 2 + needle.len() + end + 1);
        }
        offset = lt + 1;
    }

    bytes.len()
}

fn scan_tag_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    let mut quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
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

#[derive(Debug)]
enum SandboxEdit {
    Replace {
        start: usize,
        end: usize,
        replacement: String,
    },
    Remove {
        start: usize,
        end: usize,
    },
}

fn rewrite_iframe_start_tag(tag: &str, name_end: usize) -> String {
    let bytes = tag.as_bytes();
    let inner_end = tag.len() - 1;
    let mut i = name_end;
    let mut seen_sandbox = false;
    let mut edits = Vec::new();
    let mut trailing_slash_pos = None;

    while i < inner_end {
        let ws_start = i;
        while i < inner_end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= inner_end {
            break;
        }

        if bytes[i] == b'/' && bytes[i + 1..inner_end].iter().all(u8::is_ascii_whitespace)
        {
            trailing_slash_pos = Some(i);
            break;
        }

        let attr_start = i;
        while i < inner_end
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'=' | b'/')
        {
            i += 1;
        }
        if i == attr_start {
            i += 1;
            continue;
        }
        let attr_name_end = i;
        let attr_name = &tag[attr_start..attr_name_end];

        while i < inner_end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }

        let (value_str, attr_end) = if i < inner_end && bytes[i] == b'=' {
            i += 1;
            while i < inner_end && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= inner_end {
                ("", inner_end)
            } else if matches!(bytes[i], b'"' | b'\'') {
                let quote = bytes[i];
                let val_start = i + 1;
                i = val_start;
                while i < inner_end && bytes[i] != quote {
                    i += 1;
                }
                let val_end = i;
                if i < inner_end && bytes[i] == quote {
                    i += 1;
                }
                (&tag[val_start..val_end], i)
            } else {
                let val_start = i;
                while i < inner_end && !bytes[i].is_ascii_whitespace() {
                    if bytes[i] == b'/'
                        && bytes[i + 1..inner_end].iter().all(u8::is_ascii_whitespace)
                    {
                        break;
                    }
                    i += 1;
                }
                (&tag[val_start..i], i)
            }
        } else {
            ("", attr_name_end)
        };

        if attr_name.eq_ignore_ascii_case("sandbox") {
            if !seen_sandbox {
                seen_sandbox = true;
                let sanitized = sanitize_sandbox_tokens(value_str);
                edits.push(SandboxEdit::Replace {
                    start: attr_start,
                    end: attr_end,
                    replacement: format!(r#"sandbox="{sanitized}""#),
                });
            } else {
                edits.push(SandboxEdit::Remove {
                    start: ws_start,
                    end: attr_end,
                });
            }
        }
    }

    if seen_sandbox {
        let mut rewritten = String::with_capacity(tag.len());
        let mut pos = 0;
        for edit in edits {
            match edit {
                SandboxEdit::Replace {
                    start,
                    end,
                    replacement,
                } => {
                    rewritten.push_str(&tag[pos..start]);
                    rewritten.push_str(&replacement);
                    pos = end;
                }
                SandboxEdit::Remove { start, end } => {
                    rewritten.push_str(&tag[pos..start]);
                    pos = end;
                }
            }
        }
        rewritten.push_str(&tag[pos..]);
        return rewritten;
    }

    let insert_at = trailing_slash_pos.unwrap_or(inner_end);
    let trimmed_prefix =
        tag[..insert_at].trim_end_matches(|c: char| c.is_ascii_whitespace());
    let suffix_ws = &tag[trimmed_prefix.len()..insert_at];
    let mut rewritten =
        String::with_capacity(tag.len() + NOREDIRECT_DEFAULT_IFRAME_SANDBOX.len() + 12);
    rewritten.push_str(trimmed_prefix);
    rewritten.push_str(r#" sandbox=""#);
    rewritten.push_str(NOREDIRECT_DEFAULT_IFRAME_SANDBOX);
    rewritten.push('"');
    rewritten.push_str(suffix_ws);
    rewritten.push_str(&tag[insert_at..]);
    rewritten
}

fn sanitize_sandbox_tokens(raw_value: &str) -> String {
    let mut kept: Vec<String> = Vec::new();

    for token in raw_value.split_ascii_whitespace() {
        if token.is_empty()
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            continue;
        }

        let normalized = token.to_ascii_lowercase();
        if DISALLOWED_SANDBOX_TOKENS.contains(&normalized.as_str()) {
            continue;
        }

        if !kept.iter().any(|existing| existing == &normalized) {
            kept.push(normalized);
        }
    }

    kept.join(" ")
}

#[cfg(test)]
mod tests {
    use super::{
        NOREDIRECT_DEFAULT_IFRAME_SANDBOX, apply_noredirect_iframe_sandbox,
        sandbox_iframes_for_noredirect,
    };
    use crate::services::settings::ThemeSetting;
    use crate::services::view::options::PageOptions;
    use crate::services::view::structs::GetPageViewOutput;

    #[test]
    fn adds_noredirect_sandbox_to_unsandboxed_html_block_iframe() {
        let html = r#"<p><iframe src="/js-redirect/html/1" allowtransparency="true" frameborder="0" class="html-block-iframe"></iframe></p>"#;
        assert_eq!(
            sandbox_iframes_for_noredirect(html.to_owned()),
            format!(
                r#"<p><iframe src="/js-redirect/html/1" allowtransparency="true" frameborder="0" class="html-block-iframe" sandbox="{NOREDIRECT_DEFAULT_IFRAME_SANDBOX}"></iframe></p>"#
            ),
        );
    }

    #[test]
    fn strips_redirect_and_escape_tokens_from_existing_sandbox() {
        let html = r#"<iframe src="https://example.com/widget" sandbox="allow-scripts allow-top-navigation allow-top-navigation-by-user-activation allow-top-navigation-to-custom-protocols allow-same-origin allow-popups allow-popups-to-escape-sandbox allow-forms"></iframe>"#;
        assert_eq!(
            sandbox_iframes_for_noredirect(html.to_owned()),
            r#"<iframe src="https://example.com/widget" sandbox="allow-scripts allow-forms"></iframe>"#,
        );
    }

    #[test]
    fn preserves_fully_restricted_empty_or_boolean_sandbox_without_loosening() {
        assert_eq!(
            sandbox_iframes_for_noredirect(
                r#"<iframe src="https://example.com/" sandbox=""></iframe>"#.to_owned()
            ),
            r#"<iframe src="https://example.com/" sandbox=""></iframe>"#,
        );
        assert_eq!(
            sandbox_iframes_for_noredirect(
                r#"<iframe src="https://example.com/" sandbox></iframe>"#.to_owned()
            ),
            r#"<iframe src="https://example.com/" sandbox=""></iframe>"#,
        );
    }

    #[test]
    fn handles_uppercase_single_quotes_unquoted_and_duplicate_sandbox_attrs() {
        let html = r#"<IFRAME SRC="https://example.com/" SANDBOX='ALLOW-SCRIPTS ALLOW-TOP-NAVIGATION' sandbox=allow-popups></IFRAME>"#;
        assert_eq!(
            sandbox_iframes_for_noredirect(html.to_owned()),
            r#"<IFRAME SRC="https://example.com/" sandbox="allow-scripts"></IFRAME>"#,
        );
    }

    #[test]
    fn handles_bare_self_closing_and_gt_inside_quoted_attributes() {
        assert_eq!(
            sandbox_iframes_for_noredirect("<iframe></iframe>".to_owned()),
            format!(r#"<iframe sandbox="{NOREDIRECT_DEFAULT_IFRAME_SANDBOX}"></iframe>"#),
        );
        assert_eq!(
            sandbox_iframes_for_noredirect(
                r#"<iframe src="https://example.com/" title="a > b"></iframe>"#
                    .to_owned()
            ),
            format!(
                r#"<iframe src="https://example.com/" title="a > b" sandbox="{NOREDIRECT_DEFAULT_IFRAME_SANDBOX}"></iframe>"#
            ),
        );
        assert_eq!(
            sandbox_iframes_for_noredirect(
                r#"<iframe src="https://example.com/" />"#.to_owned()
            ),
            format!(
                r#"<iframe src="https://example.com/" sandbox="{NOREDIRECT_DEFAULT_IFRAME_SANDBOX}" />"#
            ),
        );
    }

    #[test]
    fn skips_comments_raw_text_elements_and_attribute_embedded_markup() {
        let html = concat!(
            r#"<!-- <iframe src="/comment/html/1"></iframe> -->"#,
            r#"<div data-raw="<iframe src='/attr/html/1'></iframe>"></div>"#,
            r#"<textarea><iframe src="/textarea/html/1"></iframe></textarea>"#,
            r#"<script>const x = "<iframe src='/script/html/1'></iframe>";</script>"#,
            r#"<iframe src="/real/html/1"></iframe>"#,
        );
        let expected = concat!(
            r#"<!-- <iframe src="/comment/html/1"></iframe> -->"#,
            r#"<div data-raw="<iframe src='/attr/html/1'></iframe>"></div>"#,
            r#"<textarea><iframe src="/textarea/html/1"></iframe></textarea>"#,
            r#"<script>const x = "<iframe src='/script/html/1'></iframe>";</script>"#,
            r#"<iframe src="/real/html/1" sandbox="allow-forms allow-scripts"></iframe>"#,
        );
        assert_eq!(sandbox_iframes_for_noredirect(html.to_owned()), expected);
    }

    #[test]
    fn strips_entity_smuggled_tokens_and_is_idempotent() {
        let html = r#"<iframe src="/a/html/1" sandbox="allow-scripts allow-&#x74;op-navigation"></iframe>"#;
        let once = sandbox_iframes_for_noredirect(html.to_owned());
        assert_eq!(
            once,
            r#"<iframe src="/a/html/1" sandbox="allow-scripts"></iframe>"#,
        );
        assert_eq!(sandbox_iframes_for_noredirect(once.clone()), once);
    }

    #[test]
    fn leaves_html_without_iframes_untouched() {
        let html = "<p>Hello world</p><div>No frames here</div>".to_owned();
        assert_eq!(sandbox_iframes_for_noredirect(html.clone()), html);
    }

    #[test]
    fn page_view_helper_sandboxes_all_html_slots_only_when_no_redirect_is_set() {
        let frame = |name: &str| format!(r#"<iframe src="/{name}/html/1"></iframe>"#);
        for (extra, bars, sandboxed) in [
            ("", true, false),
            ("/noredirect/true", true, true),
            ("/noredirect/true", false, true),
        ] {
            let mut output = GetPageViewOutput::Permissions {
                options: Box::new(PageOptions::parse(extra)),
                redirect_page: None,
                redirect_kind: None,
                compiled_body_html: frame("p"),
                compiled_body_styles: vec![],
                compiled_top_bar_html: bars.then(|| frame("top")),
                compiled_side_bar_html: bars.then(|| frame("side")),
                theme: ThemeSetting::default(),
                banned: false,
            };
            apply_noredirect_iframe_sandbox(&mut output);

            let json = serde_json::to_value(&output).unwrap();
            let expected_attr =
                format!(r#"sandbox="{NOREDIRECT_DEFAULT_IFRAME_SANDBOX}""#);
            for (slot, present) in [
                ("compiled_body_html", true),
                ("compiled_top_bar_html", bars),
                ("compiled_side_bar_html", bars),
            ] {
                assert_eq!(
                    json["data"][slot]
                        .as_str()
                        .map(|html| html.contains(&expected_attr)),
                    present.then_some(sandboxed),
                    "{extra:?} {slot}",
                );
            }
        }
    }

    #[test]
    fn text_after_a_frame_is_copied_even_when_its_markup_is_broken() {
        for tail in [
            " tail",
            "<",
            "1 < 2",
            "<p_x>",
            "<p class=\"open",
            "<script>open",
            "<script>open<",
        ] {
            assert_eq!(
                sandbox_iframes_for_noredirect(format!("<iframe></iframe>{tail}")),
                format!(
                    r#"<iframe sandbox="{NOREDIRECT_DEFAULT_IFRAME_SANDBOX}"></iframe>{tail}"#
                ),
            );
        }
    }

    #[test]
    fn oddly_written_frame_attributes_still_end_up_with_one_sandbox() {
        for (tag, expected) in [
            (
                "<iframe src=x >",
                r#"<iframe src=x sandbox="allow-forms allow-scripts" >"#,
            ),
            (
                "<iframe src=x/>",
                r#"<iframe src=x sandbox="allow-forms allow-scripts"/>"#,
            ),
            (
                r#"<iframe /src="x">"#,
                r#"<iframe /src="x" sandbox="allow-forms allow-scripts">"#,
            ),
            (
                r#"<iframe a"b='c">"#,
                r#"<iframe a"b='c" sandbox="allow-forms allow-scripts">"#,
            ),
            (
                r#"<iframe sandbox = "allow-forms allow-forms">"#,
                r#"<iframe sandbox="allow-forms">"#,
            ),
            ("<iframe sandbox= >", r#"<iframe sandbox="">"#),
        ] {
            assert_eq!(sandbox_iframes_for_noredirect(tag.to_owned()), expected);
        }
    }
}
