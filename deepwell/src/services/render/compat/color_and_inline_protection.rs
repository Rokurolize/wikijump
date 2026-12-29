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
use super::super::service::{
    WIKIDOT_ESCAPED_NBSP_REGEX, WIKIDOT_INLINE_HTML_SENTINEL_PREFIX,
    escape_list_pages_html_attr,
};
use super::CompatHtmlFragments;
use aho_corasick::AhoCorasick;
use ftml::settings::WikitextSettings;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;
use uuid::Uuid;

#[derive(Debug)]
pub(in crate::services::render) struct ProtectedWikidotColorSpans {
    pub(in crate::services::render) fragments: CompatHtmlFragments,
}

impl ProtectedWikidotColorSpans {
    pub(in crate::services::render) fn new(source: &str) -> Self {
        Self {
            fragments: CompatHtmlFragments::new(source),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::services::render) struct ProtectedWikidotInlineHtml {
    pub(in crate::services::render) marker: String,
    pub(in crate::services::render) html: String,
}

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
    let mut output = String::with_capacity(wikitext.len());
    let mut copied = 0;
    for captures in WIKIDOT_COLOR_PAIR_REGEX.captures_iter(wikitext) {
        let hashes = captures.name("hashes").expect("color pair has hashes");
        let color = captures["color"].trim_end();
        let is_hex = matches!(color.len(), 3 | 6)
            && color.bytes().all(|byte| byte.is_ascii_hexdigit());
        if hashes.len() == 3 && is_hex && !literal_regions.contains(hashes.start()) {
            output.push_str(&wikitext[copied..hashes.start()]);
            copied = hashes.start() + 1;
        }
    }
    output.push_str(&wikitext[copied..]);
    *wikitext = output;
}

fn replace_active_inline_matches(
    source: &str,
    pattern: &regex::Regex,
    mut render: impl FnMut(&regex::Captures<'_>) -> String,
) -> String {
    let mut literals: Option<LiteralRegionIndex> = None;
    pattern
        .replace_all(source, |captures: &regex::Captures<'_>| {
            let matched = captures.get(0).expect("inline match should exist");
            let owner = literals
                .get_or_insert_with(|| {
                    LiteralRegionIndex::new_wikidot_inline_protection(source)
                })
                .containing_range(matched.start());
            let owned_by_enclosing_literal = owner.is_some_and(|owner| {
                !matched.as_str().starts_with("@<")
                    || !source[owner.start..matched.start()]
                        .replace(matched.as_str(), "")
                        .is_empty()
            });
            if owned_by_enclosing_literal {
                matched.as_str().to_owned()
            } else {
                render(captures)
            }
        })
        .into_owned()
}

pub(in crate::services::render) fn protect_wikidot_inline_html_spans(
    wikitext: &mut String,
    settings: &WikitextSettings,
) -> Vec<ProtectedWikidotInlineHtml> {
    if !settings.enable_page_syntax {
        return Vec::new();
    }

    let mut spans = Vec::new();
    let protected = replace_active_inline_matches(
        wikitext,
        &WIKIDOT_ESCAPED_NBSP_REGEX,
        |captures| {
            let marker = wikidot_inline_html_marker();
            spans.push(ProtectedWikidotInlineHtml {
                marker: marker.clone(),
                html: captures["html"].to_owned(),
            });
            marker
        },
    );
    *wikitext = protected;
    spans
}

pub(in crate::services::render) fn restore_protected_wikidot_color_spans(
    html: String,
    spans: &ProtectedWikidotColorSpans,
) -> String {
    spans.fragments.restore_outside_block_html_literals(&html)
}

pub(in crate::services::render) fn restore_protected_wikidot_inline_html(
    mut html: String,
    spans: &[ProtectedWikidotInlineHtml],
) -> String {
    if spans.is_empty() {
        return html;
    }

    let all_prefixed = spans
        .iter()
        .all(|span| span.marker.starts_with(WIKIDOT_INLINE_HTML_SENTINEL_PREFIX));
    if all_prefixed && !html.contains(WIKIDOT_INLINE_HTML_SENTINEL_PREFIX) {
        return html;
    }

    let first_marker_len = spans[0].marker.len();
    let mut distinct_markers = HashSet::with_capacity(spans.len());
    let independent_markers = all_prefixed
        && spans.iter().all(|span| {
            !span.marker.is_empty()
                && span.marker.len() == first_marker_len
                && !span.html.contains(WIKIDOT_INLINE_HTML_SENTINEL_PREFIX)
                && distinct_markers.insert(span.marker.as_str())
        });

    if independent_markers {
        let patterns = spans
            .iter()
            .map(|span| span.marker.as_str())
            .collect::<Vec<_>>();
        let matcher =
            AhoCorasick::new(patterns).expect("inline HTML markers are non-empty");
        let mut restored = String::with_capacity(html.len());
        let mut copied = 0;
        for found in matcher.find_iter(&html) {
            restored.push_str(&html[copied..found.start()]);
            restored.push_str(&spans[found.pattern().as_usize()].html);
            copied = found.end();
        }
        restored.push_str(&html[copied..]);
        return restored;
    }

    for span in spans {
        html = html.replace(&span.marker, &span.html);
    }
    html
}

#[cfg(test)]
pub(in crate::services::render) fn wikidot_compat_html_marker() -> String {
    format!(
        "{WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX}{}X",
        Uuid::new_v4().as_simple(),
    )
}

pub(in crate::services::render) fn wikidot_inline_html_marker() -> String {
    format!(
        "{WIKIDOT_INLINE_HTML_SENTINEL_PREFIX}{}X",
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
