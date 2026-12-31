/*
 * services/render/compat/color_and_inline_protection.rs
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
#[cfg(test)]
use super::super::service::WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX;
use super::super::service::escape_list_pages_html_attr;
use ftml::settings::WikitextSettings;
use regex::Regex;
use std::sync::LazyLock;
#[cfg(test)]
use uuid::Uuid;

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::services::render) struct ProtectedWikidotCompatHtml {
    pub(in crate::services::render) marker: String,
    pub(in crate::services::render) html: String,
}

static WIKIDOT_COLOR_PAIR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?P<hashes>#{2,})(?P<color>[^|#\n]+)\|(?:[^\n]|\n[^\n])*?##")
        .expect("Wikidot color pair regular expression should compile")
});

/// Links and bare URLs, whose text and target Wikidot takes before it looks for
/// colors, so hashes inside them are literal.
static WIKIDOT_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\[\[\[[^\[\]\n]*\]\]\]",
        r"|\[\*?(?:(?:https?|ftp|gopher|news)://|mailto:|[/#])[^\[\]\n ]* [^\[\]\n]*\]",
        r#"|\b(?:(?:https?|ftp|gopher|news)://|mailto:)[^\s"'|]+"#,
    ))
    .expect("Wikidot link regular expression should compile")
});

/// The pinned FTML leaves `###rrggbb|text##` literal when an inline container
/// is inside or around it. Wikidot gives it the same color as `##rrggbb|`.
pub(in crate::services::render) fn normalize_wikidot_hash_prefixed_hex_colors(
    wikitext: &mut String,
    settings: &WikitextSettings,
) {
    if !settings.enable_page_syntax || !wikitext.contains("###") {
        return;
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_protection(wikitext);
    let mut links = WIKIDOT_LINK_REGEX.find_iter(wikitext).peekable();
    let mut output = String::with_capacity(wikitext.len());
    let mut copied = 0;
    for captures in WIKIDOT_COLOR_PAIR_REGEX.captures_iter(wikitext) {
        let hashes = captures.name("hashes").expect("color pair has hashes");
        let color = captures["color"].trim_end();
        let is_hex = matches!(color.len(), 3 | 6)
            && color.bytes().all(|byte| byte.is_ascii_hexdigit());
        while links.next_if(|link| link.end() <= hashes.start()).is_some() {}
        let in_link = links
            .peek()
            .is_some_and(|link| link.start() <= hashes.start());
        if hashes.len() == 3
            && is_hex
            && !in_link
            && !literal_regions.contains(hashes.start())
        {
            output.push_str(&wikitext[copied..hashes.start()]);
            copied = hashes.start() + 1;
        }
    }
    output.push_str(&wikitext[copied..]);
    *wikitext = output;
}

#[cfg(test)]
pub(in crate::services::render) fn wikidot_compat_html_marker() -> String {
    format!(
        "{WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX}{}X",
        Uuid::new_v4().as_simple(),
    )
}

pub(in crate::services::render) fn substitute_wikidot_protected_inline_dashes_in_html(
    html: &str,
) -> String {
    let mut output = String::with_capacity(html.len());
    let mut rest = html;

    while let Some(tag_start) = rest.find('<') {
        let (before, after_start) = rest.split_at(tag_start);
        output.push_str(&substitute_wikidot_protected_inline_dashes(before));

        let Some(tag_end) = after_start.find('>') else {
            output.push_str(&substitute_wikidot_protected_inline_dashes(after_start));
            return output;
        };
        let (tag, after_tag) = after_start.split_at(tag_end + 1);
        output.push_str(tag);
        rest = after_tag;
    }

    output.push_str(&substitute_wikidot_protected_inline_dashes(rest));
    output
}

pub(in crate::services::render) fn substitute_wikidot_protected_inline_dashes(
    value: &str,
) -> String {
    substitute_wikidot_protected_inline_dashes_with_scan_count(value).0
}

pub(in crate::services::render) fn substitute_wikidot_protected_inline_dashes_with_scan_count(
    value: &str,
) -> (String, usize) {
    let mut output = String::with_capacity(value.len());
    let mut rest = value;
    let mut scanned_bytes = 0;

    while let Some(comment_start) = rest.find("[!--") {
        let (text, from_comment) = rest.split_at(comment_start);
        output.push_str(&substitute_wikidot_protected_inline_dashes_in_text(text));
        scanned_bytes += text.len();

        let Some(comment_end) = from_comment.find("--]") else {
            output.push_str(&substitute_wikidot_protected_inline_dashes_in_text(
                from_comment,
            ));
            scanned_bytes += from_comment.len();
            return (output, scanned_bytes);
        };
        let comment_end = comment_end + "--]".len();
        output.push_str(&from_comment[..comment_end]);
        scanned_bytes += comment_end;
        rest = &from_comment[comment_end..];
    }

    output.push_str(&substitute_wikidot_protected_inline_dashes_in_text(rest));
    scanned_bytes += rest.len();
    (output, scanned_bytes)
}

pub(in crate::services::render) fn substitute_wikidot_protected_inline_dashes_in_text(
    value: &str,
) -> String {
    value.replace("--", "\u{2014}")
}

pub(in crate::services::render) fn decode_numeric_html_entity(
    entity: &str,
) -> Option<char> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        return u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
    }

    let decimal = entity.strip_prefix('#')?;
    decimal.parse::<u32>().ok().and_then(char::from_u32)
}

pub(in crate::services::render) fn sanitize_wikidot_compat_inline_tag(
    tag: &str,
) -> Option<String> {
    match tag {
        "</span>" | "</a>" => return Some(tag.to_owned()),
        "<br>" | "<br/>" | "<br />" => return Some("<br>".to_owned()),
        _ => {}
    }

    let inner = tag.strip_prefix('<')?.strip_suffix('>')?.trim();
    let inner = inner.strip_suffix('/').map_or(inner, str::trim_end);
    let name_end = inner
        .find(|character: char| character.is_ascii_whitespace())
        .unwrap_or(inner.len());
    let name = inner[..name_end].to_ascii_lowercase();
    if !matches!(name.as_str(), "span" | "a" | "img") {
        return None;
    }

    let mut output = String::new();
    output.push('<');
    output.push_str(&name);

    let mut rest = &inner[name_end..];
    while let Some((attr_name, attr_value, after_attr)) =
        parse_wikidot_compat_html_attr(rest)
    {
        rest = after_attr;
        let Some(value) = sanitize_wikidot_compat_inline_attr(
            name.as_str(),
            attr_name.as_str(),
            attr_value.as_str(),
        ) else {
            continue;
        };
        output.push(' ');
        output.push_str(&attr_name.to_ascii_lowercase());
        output.push_str(r#"=""#);
        output.push_str(&escape_list_pages_html_attr(&value));
        output.push('"');
    }

    output.push('>');
    Some(output)
}

pub(in crate::services::render) fn parse_wikidot_compat_html_attr(
    input: &str,
) -> Option<(String, String, &str)> {
    let rest = input.trim_start();
    if rest.is_empty() || rest.starts_with('/') {
        return None;
    }

    let name_end = rest.find(|character: char| {
        character.is_ascii_whitespace() || matches!(character, '=' | '/' | '>')
    })?;
    if name_end == 0 {
        return None;
    }
    let name = &rest[..name_end];
    if !name.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | ':')
    }) {
        return None;
    }

    let rest = rest[name_end..].trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let mut chars = rest.chars();
    let quote = chars.next()?;
    if matches!(quote, '"' | '\'') {
        let value_start = quote.len_utf8();
        let value_rest = &rest[value_start..];
        let value_end = value_rest.find(quote)?;
        let value = &value_rest[..value_end];
        let after = &value_rest[value_end + quote.len_utf8()..];
        return Some((name.to_owned(), value.to_owned(), after));
    }

    let value_end = rest
        .find(|character: char| {
            character.is_ascii_whitespace() || matches!(character, '/' | '>')
        })
        .unwrap_or(rest.len());
    if value_end == 0 {
        return None;
    }
    Some((
        name.to_owned(),
        rest[..value_end].to_owned(),
        &rest[value_end..],
    ))
}

pub(in crate::services::render) fn sanitize_wikidot_compat_inline_attr(
    tag_name: &str,
    attr_name: &str,
    value: &str,
) -> Option<String> {
    let attr_name = attr_name.to_ascii_lowercase();
    if attr_name.starts_with("on") {
        return None;
    }

    match (tag_name, attr_name.as_str()) {
        ("span", "class") | ("a", "class") | ("img", "class") => Some(value.to_owned()),
        ("span", "title") | ("a", "title") | ("img", "title") | ("img", "alt") => {
            Some(value.to_owned())
        }
        ("span", "style") | ("img", "style") => {
            wikidot_compat_safe_inline_style(value).then(|| value.to_owned())
        }
        ("a", "href") => {
            wikidot_compat_safe_inline_url(value, true).then(|| value.to_owned())
        }
        ("a", "rel") => Some(value.to_owned()),
        ("a", "target") if matches!(value, "_blank" | "_self" | "_parent" | "_top") => {
            Some(value.to_owned())
        }
        ("img", "src") => {
            wikidot_compat_safe_inline_url(value, false).then(|| value.to_owned())
        }
        ("img", "width") | ("img", "height") => value
            .chars()
            .all(|character| character.is_ascii_digit() || character == '%')
            .then(|| value.to_owned()),
        _ => None,
    }
}

pub(in crate::services::render) fn wikidot_compat_safe_inline_url(
    value: &str,
    allow_mailto: bool,
) -> bool {
    let value =
        value.trim_start_matches(|character: char| character.is_ascii_whitespace());
    if value.is_empty()
        || value
            .chars()
            .any(|character| matches!(character, '\0'..='\u{1f}' | '\u{7f}'))
    {
        return false;
    }

    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with('/')
        || lower.starts_with('#')
        || (allow_mailto && lower.starts_with("mailto:"))
    {
        return true;
    }

    !lower.contains(':')
}

pub(in crate::services::render) fn wikidot_compat_safe_inline_style(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    !lower.contains("javascript:")
        && !lower.contains("expression")
        && !lower.contains("url(")
        && !lower.contains("behavior")
        && !lower.contains("-moz-binding")
        && !value.chars().any(|character| {
            matches!(
                character,
                '<' | '>' | '"' | '\'' | '\0'..='\u{1f}' | '\u{7f}'
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_tags_keep_only_safe_attributes() {
        for (tag, expected) in [
            ("</span>", "</span>"),
            ("</a>", "</a>"),
            ("<br>", "<br>"),
            ("<br/>", "<br>"),
            ("<br />", "<br>"),
            (
                r#"<SPAN Class="x" style="color: red" onclick="y()" title='t'>"#,
                r#"<span class="x" style="color: red" title="t">"#,
            ),
            (r#"<span style="width: expression(1)">"#, "<span>"),
            (
                r#"<a href="https://example.com/" rel="nofollow" target="_blank">"#,
                r#"<a href="https://example.com/" rel="nofollow" target="_blank">"#,
            ),
            (r#"<a href="javascript:x" target="popup">"#, "<a>"),
            (
                r#"<a href="mailto:editor@example.com">"#,
                r#"<a href="mailto:editor@example.com">"#,
            ),
            (r#"<a href="">"#, "<a>"),
            ("<a href=\"java\tscript:x\">", "<a>"),
            (
                r#"<img src="/a.png" width="50%" height="1em" alt="A" title="T" />"#,
                r#"<img src="/a.png" width="50%" alt="A" title="T">"#,
            ),
            (r#"<img src="mailto:editor@example.com">"#, "<img>"),
            ("<img alt=cat width=10>", r#"<img alt="cat" width="10">"#),
        ] {
            assert_eq!(
                sanitize_wikidot_compat_inline_tag(tag).as_deref(),
                Some(expected),
                "{tag}",
            );
        }
        for tag in ["<script>", "<b>", "</b>", "span"] {
            assert_eq!(sanitize_wikidot_compat_inline_tag(tag), None, "{tag}");
        }
    }

    #[test]
    fn a_malformed_attribute_ends_the_attribute_list() {
        for tag in [
            r#"<span ="x" class="y">"#,
            r#"<span a$b="x" class="y">"#,
            r#"<span class class="y">"#,
            r#"<span class="y>"#,
            "<span class= >",
            "<span title=/x>",
            r#"<span / class="y">"#,
        ] {
            assert_eq!(
                sanitize_wikidot_compat_inline_tag(tag).as_deref(),
                Some("<span>"),
                "{tag}",
            );
        }
    }

    #[test]
    fn double_hyphens_become_dashes_outside_complete_tags() {
        for (html, expected) in [
            ("a -- b", "a \u{2014} b"),
            (
                r#"<i title="--">a--b</i>--"#,
                "<i title=\"--\">a\u{2014}b</i>\u{2014}",
            ),
            ("a -- b <i --", "a \u{2014} b <i \u{2014}"),
        ] {
            assert_eq!(
                substitute_wikidot_protected_inline_dashes_in_html(html),
                expected,
                "{html}",
            );
        }
    }

    #[test]
    fn numeric_entities_decode_to_the_character_they_name() {
        for (entity, expected) in [
            ("#65", Some('A')),
            ("#x41", Some('A')),
            ("#X1F600", Some('\u{1f600}')),
            ("#xD800", None),
            ("#x110000", None),
            ("#x", None),
            ("#", None),
            ("#4a", None),
            ("amp", None),
        ] {
            assert_eq!(decode_numeric_html_entity(entity), expected, "{entity}");
        }
    }
}
