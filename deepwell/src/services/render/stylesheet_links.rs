/*
 * services/render/stylesheet_links.rs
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

//! Safe `<link rel="stylesheet">` attachment from wikitext (#3187 / WJ-790).
//!
//! Allows pages to declare external or site-local CSS stylesheets directly
//! via `[[stylesheet href="..." ...]]` or `[[link rel="stylesheet" href="..."]]`
//! instead of `@import` indirection inside `[[module CSS]]`.

use super::literal_regions::LiteralRegionIndex;
use crate::services::render::ascii_search::contains_any_ignore_ascii_case;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::LazyLock;

const MAX_STYLESHEET_LINKS_PER_PAGE: usize = 32;

static STYLESHEET_DIRECTIVE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[(?P<tag>stylesheet|link)[ \t]+(?P<args>[^\r\n\]]+)\]\]")
        .expect("stylesheet directive regex is valid")
});

static ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(?P<key>[a-z][a-z0-9_-]*)\s*=\s*(?:"(?P<dq>[^"]*)"|'(?P<sq>[^']*)'|(?P<bare>[^\s\]]+))"#,
    )
    .expect("stylesheet attr regex is valid")
});

/// A validated `<link rel="stylesheet">` entry attached by a page.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageStylesheetLink {
    pub href: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossorigin: Option<String>,
}

/// Extracts and strips validated `[[stylesheet ...]]` and
/// `[[link rel="stylesheet" ...]]` directives from page wikitext (outside
/// literal regions) and returns the deduplicated list of safe stylesheet links.
pub(in crate::services::render) fn extract_stylesheet_links(
    wikitext: &mut String,
    enable_page_syntax: bool,
) -> Vec<PageStylesheetLink> {
    if !enable_page_syntax {
        return Vec::new();
    }
    if !contains_any_ignore_ascii_case(wikitext, &["[[stylesheet", "[[link"]) {
        return Vec::new();
    }

    let source = wikitext.as_str();
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let mut links: Vec<PageStylesheetLink> = Vec::new();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut changed = false;

    for caps in STYLESHEET_DIRECTIVE_REGEX.captures_iter(source) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let tag = caps.name("tag").map_or("", |m| m.as_str());
        let args = caps.name("args").map_or("", |m| m.as_str());

        let Some(link) = parse_stylesheet_directive(tag, args) else {
            continue;
        };

        output.push_str(&source[cursor..full.start()]);
        cursor = full.end();
        if source[cursor..].starts_with("\r\n") {
            cursor += 2;
        } else if source[cursor..].starts_with('\n') {
            cursor += 1;
        }
        changed = true;

        if links.len() < MAX_STYLESHEET_LINKS_PER_PAGE
            && !links.iter().any(|existing| existing == &link)
        {
            links.push(link);
        }
    }

    if changed {
        output.push_str(&source[cursor..]);
        *wikitext = output;
    }

    links
}

fn parse_stylesheet_directive(tag: &str, args: &str) -> Option<PageStylesheetLink> {
    let mut attrs = BTreeMap::new();
    for cap in ATTR_REGEX.captures_iter(args) {
        let key = cap
            .name("key")
            .map_or("", |m| m.as_str())
            .to_ascii_lowercase();
        let val = cap
            .name("dq")
            .or_else(|| cap.name("sq"))
            .or_else(|| cap.name("bare"))
            .map_or("", |m| m.as_str())
            .trim()
            .to_owned();
        attrs.insert(key, val);
    }

    if tag.eq_ignore_ascii_case("link") {
        let rel = attrs.get("rel").map(String::as_str)?;
        if !rel.eq_ignore_ascii_case("stylesheet") {
            return None;
        }
    }

    let raw_href = attrs.get("href").map(String::as_str).or_else(|| {
        // Allow shorthand `[[stylesheet https://example.com/theme.css]]` or
        // `[[stylesheet /local--code/theme:foo/1]]`.
        let first = args.split_whitespace().next()?;
        (!first.contains('=')).then_some(first)
    })?;

    let href = validate_stylesheet_href(raw_href)?;
    let media = attrs
        .get("media")
        .and_then(|value| validate_media_query(value));
    let integrity = attrs
        .get("integrity")
        .and_then(|value| validate_integrity(value));
    let crossorigin = attrs
        .get("crossorigin")
        .and_then(|value| validate_crossorigin(value));

    Some(PageStylesheetLink {
        href,
        media,
        integrity,
        crossorigin,
    })
}

/// Validates that a stylesheet `href` is either a safe site-local absolute path
/// (`/local--code/...`, `/local--files/...`, `/...`) or an `https://` URL.
/// Rejects `javascript:`, `data:`, `http://`, protocol-relative `//`, and
/// control/markup injection characters.
pub fn validate_stylesheet_href(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return None;
    }
    if trimmed.chars().any(|c| {
        c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '\\')
    }) {
        return None;
    }

    if trimmed.starts_with('/') {
        // Reject protocol-relative `//evil.example/a.css` and path traversal.
        if trimmed.starts_with("//")
            || trimmed.contains("/../")
            || trimmed.ends_with("/..")
        {
            return None;
        }
        return Some(trimmed.to_owned());
    }

    if let Some(rest) = trimmed.strip_prefix("https://")
        && !rest.is_empty()
        && !rest.starts_with('/')
    {
        return Some(trimmed.to_owned());
    }

    None
}

fn validate_media_query(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return None;
    }
    trimmed
        .chars()
        .all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, ' ' | '(' | ')' | ',' | '.' | ':' | '-' | '_')
        })
        .then(|| trimmed.to_owned())
}

fn validate_integrity(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let digest = trimmed
        .strip_prefix("sha256-")
        .or_else(|| trimmed.strip_prefix("sha384-"))
        .or_else(|| trimmed.strip_prefix("sha512-"))?;
    if digest.is_empty() || digest.len() > 128 {
        return None;
    }
    digest
        .bytes()
        .all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_')
        })
        .then(|| trimmed.to_owned())
}

fn validate_crossorigin(raw: &str) -> Option<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "anonymous" => Some("anonymous".to_owned()),
        "use-credentials" => Some("use-credentials".to_owned()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_valid_stylesheet_and_link_directives_and_strips_from_source() {
        let mut wikitext = concat!(
            "[[stylesheet https://cdn.example.com/theme.css media=\"screen\"]]\n",
            "[[link rel=\"stylesheet\" href=\"/local--code/theme:dark/1\" integrity=\"sha256-abc123==\" crossorigin=\"anonymous\"]]\n",
            "Hello world",
        )
        .to_owned();

        let links = extract_stylesheet_links(&mut wikitext, true);
        assert_eq!(wikitext, "Hello world");
        assert_eq!(
            links,
            vec![
                PageStylesheetLink {
                    href: "https://cdn.example.com/theme.css".to_owned(),
                    media: Some("screen".to_owned()),
                    integrity: None,
                    crossorigin: None,
                },
                PageStylesheetLink {
                    href: "/local--code/theme:dark/1".to_owned(),
                    media: None,
                    integrity: Some("sha256-abc123==".to_owned()),
                    crossorigin: Some("anonymous".to_owned()),
                },
            ]
        );
    }

    #[test]
    fn rejects_unsafe_urls_and_ignores_literal_code_blocks() {
        let mut wikitext = concat!(
            "[[stylesheet href=\"javascript:alert(1)\"]]\n",
            "[[stylesheet href=\"data:text/css,body{}\"]]\n",
            "[[stylesheet href=\"//evil.example/a.css\"]]\n",
            "[[stylesheet href=\"http://insecure.example/a.css\"]]\n",
            "[[code]]\n[[stylesheet https://cdn.example.com/in-code.css]]\n[[/code]]\n",
        )
        .to_owned();

        let links = extract_stylesheet_links(&mut wikitext, true);
        assert!(links.is_empty(), "{links:?}");
        assert!(wikitext.contains("in-code.css"));
    }
}
