/*
 * services/render/url_data.rs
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

use super::literal_regions::LiteralRegionIndex;
use super::percent_encoding::percent_decode_path_segment;
use super::url_arguments::UrlArguments;
use crate::services::render::ascii_search::contains_any_ignore_ascii_case;
use regex::Regex;
use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

const MAX_URL_DATA_LEN: usize = 4096;

static URL_DATA_VAR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)%%url_data(?::(?P<key>[a-z0-9_-]+))?(?:\|(?P<default>[^%\r\n]*))?%%")
        .expect("url_data variable regex is valid")
});

static URL_DATA_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[url_data(?P<args>[ \t]+[^\r\n\]]*)?\]\]")
        .expect("url_data tag regex is valid")
});

static URL_DATA_ARG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?P<name>key|default)\s*=\s*(?:"(?P<dq>[^"]*)"|'(?P<sq>[^']*)'|(?P<bare>[^\s\]]+))"#)
        .expect("url_data argument regex is valid")
});

/// Decodes the `/data/XXX` URL parameter from `UrlArguments`, capping length
/// to `MAX_URL_DATA_LEN` bytes.
pub(crate) fn extract_url_data<'a>(url: UrlArguments<'a>) -> Option<Cow<'a, str>> {
    let raw = url.data.filter(|value| !value.is_empty()).or_else(|| {
        url.path_arguments
            .iter()
            .rfind(|pair| pair.name.eq_ignore_ascii_case("data"))
            .and_then(|pair| pair.value.as_deref())
            .filter(|value| !value.is_empty())
    })?;

    let decoded = percent_decode_path_segment(raw)
        .map(Cow::Owned)
        .unwrap_or(Cow::Borrowed(raw));
    if decoded.len() <= MAX_URL_DATA_LEN {
        Some(decoded)
    } else {
        let mut end = MAX_URL_DATA_LEN;
        while end > 0 && !decoded.is_char_boundary(end) {
            end -= 1;
        }
        Some(Cow::Owned(decoded[..end].to_owned()))
    }
}

/// Looks up a named key inside a structured `/data/k1=v1&k2=v2` (or `;`-delimited)
/// URL payload. If the payload has no `=` delimiters and `key` matches the whole
/// payload, returns `Some("true")`.
pub(crate) fn extract_url_data_param(url: UrlArguments<'_>, key: &str) -> Option<String> {
    let payload = extract_url_data(url)?;
    parse_url_data_param(payload.as_ref(), key)
}

pub(crate) fn parse_url_data_param(payload: &str, key: &str) -> Option<String> {
    if key.is_empty() {
        return Some(payload.to_owned());
    }
    let mut found_kv = false;
    for entry in payload.split(['&', ';']) {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        if let Some((k, v)) = entry.split_once('=') {
            found_kv = true;
            if k.trim().eq_ignore_ascii_case(key) {
                let trimmed = v.trim();
                return Some(
                    percent_decode_path_segment(trimmed)
                        .unwrap_or_else(|| trimmed.to_owned()),
                );
            }
        }
    }
    if !found_kv && payload.eq_ignore_ascii_case(key) {
        return Some("true".to_owned());
    }
    None
}

/// Returns true if `wikitext` contains any executable `%%url_data...%%` or
/// `[[url_data...]]` reference outside literal regions.
pub(crate) fn wikitext_reads_url_data(wikitext: &str) -> bool {
    if !contains_any_ignore_ascii_case(wikitext, &["%%url_data", "[[url_data"]) {
        return false;
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    URL_DATA_VAR_REGEX
        .find_iter(wikitext)
        .chain(URL_DATA_TAG_REGEX.find_iter(wikitext))
        .any(|m| !literal_regions.contains(m.start()))
}

/// Escapes wikitext structural delimiters in untrusted `/data/XXX` payloads so
/// arbitrary URL data cannot inject blocks, modules, or comments.
pub(crate) fn sanitize_url_data_for_wikitext(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '[' => out.push_str("&#91;"),
            ']' => out.push_str("&#93;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Expands `%%url_data%%`, `%%url_data:key%%`, `%%url_data:key|default%%`,
/// `[[url_data]]`, and `[[url_data key="..." default="..."]]` outside literal
/// regions using the active `/data/XXX` URL parameter.
pub(crate) fn expand_url_data_tokens(wikitext: &mut String, url: UrlArguments<'_>) {
    if !contains_any_ignore_ascii_case(wikitext, &["%%url_data", "[[url_data"]) {
        return;
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let raw_data = extract_url_data(url);
    let mut replacements: Vec<(Range<usize>, String)> = Vec::new();

    for captures in URL_DATA_VAR_REGEX.captures_iter(wikitext) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let key = captures.name("key").map(|m| m.as_str());
        let default_val = captures.name("default").map_or("", |m| m.as_str());
        let resolved = resolve_url_data_value(raw_data.as_deref(), key, default_val);
        replacements.push((full.start()..full.end(), resolved));
    }

    for captures in URL_DATA_TAG_REGEX.captures_iter(wikitext) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let mut key: Option<String> = None;
        let mut default_val = String::new();
        if let Some(args) = captures.name("args") {
            for arg_cap in URL_DATA_ARG_REGEX.captures_iter(args.as_str()) {
                let name = arg_cap.name("name").map_or("", |m| m.as_str());
                let val = arg_cap
                    .name("dq")
                    .or_else(|| arg_cap.name("sq"))
                    .or_else(|| arg_cap.name("bare"))
                    .map_or("", |m| m.as_str());
                if name.eq_ignore_ascii_case("key") {
                    key = Some(val.to_owned());
                } else if name.eq_ignore_ascii_case("default") {
                    default_val = val.to_owned();
                }
            }
        }
        let resolved =
            resolve_url_data_value(raw_data.as_deref(), key.as_deref(), &default_val);
        replacements.push((full.start()..full.end(), resolved));
    }

    if replacements.is_empty() {
        return;
    }

    replacements.sort_by_key(|(range, _)| range.start);
    for (range, replacement) in replacements.into_iter().rev() {
        wikitext.replace_range(range, &replacement);
    }
}

fn resolve_url_data_value(
    raw_data: Option<&str>,
    key: Option<&str>,
    default_val: &str,
) -> String {
    let value = match (raw_data, key) {
        (Some(payload), Some(k)) => parse_url_data_param(payload, k),
        (Some(payload), None) => Some(payload.to_owned()),
        (None, _) => None,
    };
    match value {
        Some(v) => sanitize_url_data_for_wikitext(&v),
        None => default_val.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::render::UrlArgumentPair;

    #[test]
    fn expands_raw_and_keyed_url_data_tokens() {
        let pairs = [UrlArgumentPair {
            name: "data".to_owned(),
            value: Some("chapter=2&choice=left%20door".to_owned()),
        }];
        let url = UrlArguments {
            path_arguments: &pairs,
            ..UrlArguments::default()
        };

        let mut text = concat!(
            "Raw: %%url_data%%\n",
            "Chapter: %%url_data:chapter%%\n",
            "Choice: [[url_data key=\"choice\"]]\n",
            "Missing: %%url_data:ending|unknown%% / [[url_data key=\"ending\" default=\"none\"]]\n",
        )
        .to_owned();
        assert!(wikitext_reads_url_data(&text));
        expand_url_data_tokens(&mut text, url);

        assert_eq!(
            text,
            concat!(
                "Raw: chapter=2&choice=left door\n",
                "Chapter: 2\n",
                "Choice: left door\n",
                "Missing: unknown / none\n",
            )
        );
    }

    #[test]
    fn sanitizes_wikitext_injection_and_skips_literals() {
        let url = UrlArguments {
            data: Some("[[module ListPages]]<script>"),
            ..UrlArguments::default()
        };
        let mut text = "Live: %%url_data%%\n[[code]]\n%%url_data%%\n[[/code]]".to_owned();
        expand_url_data_tokens(&mut text, url);

        assert!(text.contains("&#91;&#91;module ListPages&#93;&#93;&lt;script&gt;"));
        assert!(text.contains("[[code]]\n%%url_data%%\n[[/code]]"));
    }

    #[test]
    fn detects_url_data_reads_only_outside_literals() {
        assert!(!wikitext_reads_url_data("[[code]]%%url_data%%[[/code]]"));
        assert!(!wikitext_reads_url_data("[!-- [[url_data]] --]"));
        assert!(wikitext_reads_url_data("Hello [[url_data]]"));
    }
}
