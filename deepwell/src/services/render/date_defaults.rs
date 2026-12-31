/*
 * services/render/date_defaults.rs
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
use super::service::format_wikidot_list_pages_date;
use crate::services::render::ascii_search::contains_ignore_ascii_case;
use ftml::layout::Layout;
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};
use time::OffsetDateTime;

static DATE_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[date(?P<args>[^\r\n\]]*)\]\]").expect("date tag regex is valid")
});

static DATE_KV_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?P<key>[a-z_][a-z0-9_-]*)\s*=\s*(?:"(?P<dq>[^"]*)"|'(?P<sq>[^']*)'|(?P<bare>[^\s\]]+))"#)
        .expect("date kv regex is valid")
});

const DEFAULT_PLAINTEXT_DATE_FORMAT: &str = "%d %b %Y %H:%M";

/// Strips a trailing `|plain`, `|plaintext`, or `|raw` modifier from a date
/// format string and reports whether plaintext output was requested.
pub(crate) fn extract_plaintext_date_format(format: &str) -> Option<&str> {
    let trimmed = format.trim();
    if matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "plain" | "plaintext" | "raw"
    ) {
        return Some("");
    }
    let mut parts = trimmed.rsplitn(2, '|');
    let modifier = parts.next()?.trim();
    let prefix = parts.next()?;
    if matches!(
        modifier.to_ascii_lowercase().as_str(),
        "plain" | "plaintext" | "raw"
    ) {
        Some(prefix)
    } else {
        None
    }
}

/// Expands `[[date ...]]` blocks that request plaintext output (via
/// `format="...|plain"`, `format="...|plaintext"`, `format="...|raw"`,
/// `plain="true"`, or `raw="true"`) directly into formatted plaintext without
/// wrapping them in an HTML `<span class="odate">` / `<time>` element.
pub(crate) fn expand_plaintext_date_blocks(wikitext: &mut String) {
    if !contains_ignore_ascii_case(wikitext, "[[date") {
        return;
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let mut replacements: Vec<(Range<usize>, String)> = Vec::new();

    for captures in DATE_TAG_REGEX.captures_iter(wikitext) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let raw_args = captures.name("args").map_or("", |m| m.as_str());
        if !raw_args.is_empty()
            && !raw_args.chars().next().is_some_and(char::is_whitespace)
        {
            continue;
        }

        let trimmed = raw_args.trim();
        if trimmed.is_empty() {
            continue;
        }

        let mut explicit_plain = false;
        let mut format_value: Option<String> = None;
        for kv in DATE_KV_REGEX.captures_iter(trimmed) {
            let key = kv
                .name("key")
                .map_or("", |m| m.as_str())
                .to_ascii_lowercase();
            let val = kv
                .name("dq")
                .or_else(|| kv.name("sq"))
                .or_else(|| kv.name("bare"))
                .map_or("", |m| m.as_str());
            match key.as_str() {
                "format" => format_value = Some(val.to_owned()),
                "plain" | "plaintext" | "raw" => {
                    explicit_plain = matches!(
                        val.trim().to_ascii_lowercase().as_str(),
                        "true" | "1" | "yes"
                    );
                }
                _ => {}
            }
        }

        let effective_format = if let Some(ref fmt) = format_value {
            if let Some(stripped) = extract_plaintext_date_format(fmt) {
                if stripped.is_empty() {
                    DEFAULT_PLAINTEXT_DATE_FORMAT
                } else {
                    stripped
                }
            } else if explicit_plain {
                fmt.as_str()
            } else {
                continue;
            }
        } else if explicit_plain {
            DEFAULT_PLAINTEXT_DATE_FORMAT
        } else {
            continue;
        };

        let first_token = trimmed.split_whitespace().next().unwrap_or("");
        let timestamp = if first_token.eq_ignore_ascii_case("now") || first_token == "." {
            OffsetDateTime::now_utc()
        } else if let Ok(secs) = first_token.parse::<i64>() {
            match OffsetDateTime::from_unix_timestamp(secs) {
                Ok(dt) => dt,
                Err(_) => continue,
            }
        } else {
            continue;
        };

        let rendered = format_wikidot_list_pages_date(timestamp, effective_format);
        replacements.push((full.start()..full.end(), rendered));
    }

    for (range, replacement) in replacements.into_iter().rev() {
        wikitext.replace_range(range, &replacement);
    }
}

/// Rewrites `[[date]]` blocks that omit a positional timestamp (such as
/// `[[date]]` or `[[date format="%Y-%m-%d"]]`) so they default to `now`.
///
/// Blocks that already supply a positional timestamp (`1700000000`, `now`, `.`,
/// ISO date, etc.) or reside inside literal regions (`[[code]]`, `[!-- --]`,
/// `@@...@@`, `[[html]]`) are left untouched.
pub(crate) fn normalize_empty_date_blocks(wikitext: &mut String, layout: Layout) {
    if !contains_ignore_ascii_case(wikitext, "[[date") {
        return;
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let mut replacements: Vec<(Range<usize>, String)> = Vec::new();
    let default_timestamp = if layout.legacy() {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
            .to_string()
    } else {
        "now".to_owned()
    };

    for captures in DATE_TAG_REGEX.captures_iter(wikitext) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let raw_args = captures.name("args").map_or("", |m| m.as_str());
        // Require either empty args (`[[date]]`) or whitespace after `[[date`.
        if !raw_args.is_empty()
            && !raw_args.chars().next().is_some_and(char::is_whitespace)
        {
            continue;
        }

        let trimmed = raw_args.trim();
        if trimmed.is_empty() {
            replacements.push((
                full.start()..full.end(),
                format!("[[date {default_timestamp}]]"),
            ));
        } else if starts_with_keyword_argument(trimmed) {
            replacements.push((
                full.start()..full.end(),
                format!("[[date {default_timestamp} {trimmed}]]"),
            ));
        }
    }

    if replacements.is_empty() {
        return;
    }

    for (range, replacement) in replacements.into_iter().rev() {
        wikitext.replace_range(range, &replacement);
    }
}

fn starts_with_keyword_argument(trimmed_args: &str) -> bool {
    let mut chars = trimmed_args.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() && first != '_' {
        return false;
    }
    for ch in chars {
        if ch == '=' {
            return true;
        }
        if !ch.is_ascii_alphanumeric() && ch != '_' && ch != '-' {
            return false;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftml::data::{PageInfo, ScoreValue};
    use ftml::layout::Layout;
    use ftml::render::Render;
    use ftml::render::html::HtmlRender;
    use ftml::settings::{WikitextMode, WikitextSettings};
    use std::borrow::Cow;

    #[test]
    fn rewrites_bare_date_and_keyword_only_date_to_now() {
        let mut text = concat!(
            "Bare: [[date]]\n",
            "Spaces: [[date   ]]\n",
            "Format: [[date format=\"%Y-%m-%d\"]]\n",
            "Hover: [[DATE hover=\"true\" format=\"%e %B %Y\"]]\n",
        )
        .to_owned();
        normalize_empty_date_blocks(&mut text, Layout::Wikijump);
        assert_eq!(
            text,
            concat!(
                "Bare: [[date now]]\n",
                "Spaces: [[date now]]\n",
                "Format: [[date now format=\"%Y-%m-%d\"]]\n",
                "Hover: [[date now hover=\"true\" format=\"%e %B %Y\"]]\n",
            )
        );
    }

    #[test]
    fn preserves_explicit_timestamps_and_literal_regions() {
        let original = concat!(
            "Unix: [[date 1700000000]]\n",
            "Unix with format: [[date 1700000000 format=\"%Y\"]]\n",
            "Explicit now: [[date now]]\n",
            "Dot: [[date .]]\n",
            "Code:\n[[code]]\n[[date]]\n[[/code]]\n",
            "Comment: [!-- [[date]] --]\n",
            "Inline literal: @@[[date]]@@\n",
            "Other tag: [[datex]]\n",
        );
        let mut text = original.to_owned();
        normalize_empty_date_blocks(&mut text, Layout::Wikijump);
        assert_eq!(text, original);
    }

    #[test]
    fn normalized_date_renders_via_ftml_without_errors() {
        let mut wikitext =
            "Now: [[date]] and formatted: [[date format=\"%Y-%m-%d\"]]".to_owned();
        normalize_empty_date_blocks(&mut wikitext, Layout::Wikidot);

        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let tokens = ftml::tokenize(&wikitext);
        let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
        assert!(errors.is_empty(), "unexpected parse errors: {errors:?}");
        let html = HtmlRender.render(&tree, &page_info, &settings).body;
        assert_eq!(html.matches("class=\"odate").count(), 2, "{html}");
    }

    #[test]
    fn plaintext_date_modifier_emits_plain_text_without_html() {
        let mut text = concat!(
            "Year: [[date 1700000000 format=\"%Y|raw\"]]\n",
            "Iso: [[date 1700000000 format=\"%Y-%m-%d|plain\"]]\n",
            "Unix: [[date 1700000000 format=\"%s|plaintext\"]]\n",
            "Attr: [[date 1700000000 format=\"%Y-%m\" plain=\"true\"]]\n",
            "Default: [[date 1700000000 raw=\"true\"]]\n",
            "Code:\n[[code]]\n[[date 1700000000 format=\"%Y|raw\"]]\n[[/code]]\n",
            "Regular: [[date 1700000000 format=\"%Y\"]]",
        )
        .to_owned();

        expand_plaintext_date_blocks(&mut text);

        assert_eq!(
            text,
            concat!(
                "Year: 2023\n",
                "Iso: 2023-11-14\n",
                "Unix: 1700000000\n",
                "Attr: 2023-11\n",
                "Default: 14 Nov 2023 22:13\n",
                "Code:\n[[code]]\n[[date 1700000000 format=\"%Y|raw\"]]\n[[/code]]\n",
                "Regular: [[date 1700000000 format=\"%Y\"]]",
            )
        );
    }
}
