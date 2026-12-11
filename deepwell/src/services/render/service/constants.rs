/*
 * services/render/service/constants.rs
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

use super::{DEFAULT_EXPANDED_OUTPUT_BYTE_BUDGET, LazyLock, Regex};

pub(in crate::services::render) const MAX_INCLUDE_EXPANSION_DEPTH: usize = 10;
pub(in crate::services::render) const DEFAULT_LISTPAGES_PER_PAGE: u64 = 20;
pub(in crate::services::render) const MAX_LISTPAGES_RENDER_LIMIT: u64 = 250;
pub(in crate::services::render) const MAX_LISTPAGES_CONTENT_ROWS_PER_RENDER: usize =
    MAX_LISTPAGES_RENDER_LIMIT as usize;
// Content-backed ListPages modules each trigger a page query, permission
// filtering, and revision loading for their selected rows. The total work is
// bounded by MAX_LISTPAGES_CONTENT_ROWS_PER_RENDER (250 rows across the whole
// render), the generated-output byte budget, and the overall module budget,
// so this count only mirrors that overall module budget: real Wikidot pages
// run more than three content modules in one render (theme:nebulae runs
// four variant modules), and preserving the excess as literal source text is
// never Wikidot behavior.
pub(in crate::services::render) const MAX_LISTPAGES_CONTENT_MODULES_PER_RENDER: usize =
    512;
pub(in crate::services::render) const MAX_LISTPAGES_RENDER_SCAN_ROWS: u32 = 50_000;
pub(in crate::services::render) const MAX_WIKIDOT_AJAX_MODULE_BODY_BYTES: usize = 65_536;
pub(in crate::services::render) const MAX_WIKIDOT_AJAX_MODULE_PARAMETERS: usize = 64;
pub(in crate::services::render) const MAX_WIKIDOT_AJAX_MODULE_PARAMETER_BYTES: usize =
    4_096;
pub(in crate::services::render) const MAX_FTML_COMPAT_PARSE_BYTES: usize =
    DEFAULT_EXPANDED_OUTPUT_BYTE_BUDGET + 1024 * 1024;
pub(in crate::services::render) const MIN_LARGE_FTML_COMPAT_PARSE_BYTES: usize = 768_000;
pub(in crate::services::render) const MAX_FTML_COMPAT_DENSE_PARSE_SCORE: usize = 180_000;
pub(in crate::services::render) const MIN_FTML_COMPAT_TABBED_RENDER_BYTES: usize =
    100_000;
pub(in crate::services::render) const MIN_FTML_COMPAT_TABBED_MARKERS: usize = 10;
pub(in crate::services::render) const MIN_DENSE_FTML_COMPAT_RENDER_TIMEOUT_SECS: u64 =
    150;
pub(in crate::services::render) const MIN_URL_OFFSET_LISTPAGES_CONTENT_BYTES: usize =
    100_000;
pub(in crate::services::render) const MIN_URL_OFFSET_LISTPAGES_RENDER_TIMEOUT_SECS: u64 =
    10;
pub(in crate::services::render) const INCLUDE_VARIABLE_OPEN_SENTINEL: &str =
    "__WIKIJUMP_INCLUDE_VAR_OPEN__";
pub(in crate::services::render) const INCLUDE_VARIABLE_CLOSE_SENTINEL: &str =
    "__WIKIJUMP_INCLUDE_VAR_CLOSE__";
pub(in crate::services::render) const WIKIDOT_LITERAL_INCLUDE_SENTINEL: &str =
    "__WIKIJUMP_LITERAL_INCLUDE__";
pub(in crate::services::render) const WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL: &str =
    "\u{1f}WIKIJUMP_UNEXPANDED_INCLUDE_9f4ac2d851f24f6d\u{1f}";
pub(in crate::services::render) const WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX: &str =
    "WIKIJUMPWIKIDOTCOMPATHTML";
pub(in crate::services::render) const WIKIDOT_COMPAT_LINK_SENTINEL_PREFIX: &str =
    "WIKIJUMPWIKIDOTCOMPATLINK";
pub(in crate::services::render) const WIKIDOT_WIKIPEDIA_LINK_SENTINEL_PREFIX: &str =
    "WIKIJUMPWIKIDOTWIKIPEDIALINK";
pub(in crate::services::render) const WIKIDOT_WIKIPEDIA_LINK_SENTINEL_NONCE_LEN: usize =
    32;
#[cfg(test)]
pub(in crate::services::render) const WIKIDOT_COLOR_SPAN_SENTINEL_PREFIX: &str =
    "WIKIJUMPWIKIDOTCOLORSPAN";
pub(in crate::services::render) const WIKIDOT_INLINE_HTML_SENTINEL_PREFIX: &str =
    "WIKIJUMPWIKIDOTINLINEHTML";
pub(in crate::services::render) const WIKIDOT_RATE_ANCHOR_SENTINEL_PREFIX: &str =
    "WIKIJUMPWIKIDOTRATEANCHOR";
pub(in crate::services::render) const WIKIDOT_TABVIEW_SCRIPT: &str = "";
pub(in crate::services::render) const WIKIDOT_TABVIEW_INIT_SCRIPT: &str = r#"<script type="text/javascript" src="/wikidot/scripts/tabview-compat.js"></script>"#;
pub(in crate::services::render) const MAX_WIKIDOT_COMPAT_FALLBACK_TITLE_LINKS: usize =
    128;

pub(in crate::services::render) static INCLUDE_VARIABLE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\$(?P<name>[a-zA-Z0-9_\-]+)\}").unwrap());
pub(in crate::services::render) static COUNTPAGES_MODULE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
        r#"(?is)\[\[module\s+CountPages(?P<head>(?:"[^"]*"|'[^']*'|[^\]])*)\]\](?:(?P<body>.*?)\[\[/module\]\])?"#,
    )
    .unwrap()
    });
pub(in crate::services::render) static RATE_MODULE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"(?is)\[\[module\s+Rate(?P<head>(?:\s[^\]]*)?)\]\]").unwrap()
    });
pub(in crate::services::render) static WIKIDOT_RATE_ANCHOR_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
        r#"\[\[a href="javascript:;" onclick="(?P<onclick>WIKIDOT\.modules\.PageRateWidgetModule\.listeners\.(?:rate\(event, -?1\)|cancelVote\(event\)))" title="(?P<title>[^"]*)"\]\](?P<label>[^\[]*)\[\[/a\]\]"#,
    )
    .unwrap()
    });
pub(in crate::services::render) static TAGCLOUD_MODULE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"(?is)\[\[module\s+TagCloud(?P<head>[^\]]*)\]\]").unwrap()
    });
pub(in crate::services::render) static RATEDPAGES_MODULE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
        r"(?im)^(?P<module>\[\[module[\t ]+RatedPages(?P<head>(?:[\t ]+[^\]\r\n]*)?)\]\])[\t ]*\r?$",
    )
    .unwrap()
    });
pub(in crate::services::render) static PAGECALENDAR_MODULE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"(?is)\[\[module\s+PageCalendar(?P<head>[^\]]*)\]\]").unwrap()
    });
pub(in crate::services::render) static REGISTRY_MODULE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
        r#"(?is)\[\[module\s+(?P<name>NewPage|Clone|Join)\b(?P<head>(?:[^\]"]+|"[^"]*")*)\]\]"#,
    )
    .unwrap()
    });
pub(in crate::services::render) static GENERATED_LISTPAGES_HTML_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
        r#"(?is)<table class="wiki-content-table" data-wikijump-compat-listpages="1">.*?</table>|<ol data-wikijump-compat-listpages="1">.*?</ol>|<div class="feedinfo" data-wikijump-compat-listpages-feed="1">.*?</div>|<span class="odate time_-?[0-9]+ format_[A-Za-z0-9%_.-]+" data-wikijump-compat-date="1">[^<>]*</span>|<span class="printuser avatarhover" data-wikijump-compat-listpages-user="1">.*?</span>|<span class="page-rate-list-pages-start" data-rating="[^"]*" data-wikijump-compat-listpages-rating="1">[^<>]*</span>|<span data-wikijump-compat-listpages-preview="1" style="white-space: pre-wrap;">[^<>]*</span>"#,
    )
    .unwrap()
    });

#[cfg(test)]
pub(in crate::services::render) static GENERATED_COMPAT_TABLE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
        r#"(?is)<table class="wiki-content-table" data-wikijump-compat-listpages="1">.*?</table>|<ol data-wikijump-compat-listpages="1">.*?</ol>|<div class="feedinfo" data-wikijump-compat-listpages-feed="1">.*?</div>|<div id="ml-[0-9]+" data-wikijump-compat-members="1"[^>]*>.*?</div>|<div class="backlinks-module-box" data-wikijump-compat-backlinks="1"[^>]*>.*?</div>|<div class="new-page-box" data-wikijump-compat-new-page="1"[^>]*>.*?</div>|<a class="button" data-wikijump-compat-clone="1"[^>]*>.*?</a>|<span class="odate time_-?[0-9]+ format_[A-Za-z0-9%_.-]+" data-wikijump-compat-date="1">[^<>]*</span>|<span class="page-rate-list-pages-start" data-rating="[^"]*" data-wikijump-compat-listpages-rating="1">[^<>]*</span>|<span data-wikijump-compat-listpages-preview="1" style="white-space: pre-wrap;">[^<>]*</span>"#,
    )
    .unwrap()
    });
pub(in crate::services::render) static WIKIDOT_RESIDUAL_DIV_PARAGRAPH_REGEX: LazyLock<
    Regex,
> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<p>\s*(?:(?P<open>\[\[div[^\]]*\]\])|(?P<close>\[\[/div\]\]))\s*</p>"#,
    )
    .unwrap()
});
pub(in crate::services::render) static WIKIDOT_USER_INLINE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[\*user\s+(?P<name>[^\]]+)\]\]").unwrap());
pub(in crate::services::render) static WIKIDOT_CURRENT_PAGE_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"\[#(?:(?P<fragment>[^\s\]\n]+))?\s+(?P<label>[^\]\n]+)\]").unwrap()
    });
pub(in crate::services::render) static WIKIDOT_LABELED_EMAIL_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
            r"\[(?P<email>[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+)\s+(?P<label>[^\]\n]+)\]",
        )
        .unwrap()
    });
pub(in crate::services::render) static WIKIDOT_STAR_LOCAL_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"\[\*/(?P<target>[^\s\]\n]+)\s+(?P<label>[^\]\n]+)\]").unwrap()
    });
pub(in crate::services::render) static WIKIDOT_LABELED_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"\[\[\[(?P<target>[^\]|\n]+)\|(?P<label>[^\]\n]*)\]\]\]").unwrap()
    });
pub(in crate::services::render) static WIKIDOT_MULTILINE_LABELED_LINK_REGEX: LazyLock<
    Regex,
> = LazyLock::new(|| {
    Regex::new(r"(?s)\[\[\[(?P<target>[^\]|\n]+)\|(?P<label>[^\]]*\n[^\]]*)\]\]\]")
        .unwrap()
});
pub(in crate::services::render) static WIKIDOT_QUADRUPLE_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[\[\[(?P<target>[^\]\n]+)\]\]\]\]").unwrap());
pub(in crate::services::render) static WIKIDOT_UNLABELED_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[\[(?P<target>[^\]\n]+)\]\]\]").unwrap());
pub(in crate::services::render) static WIKIDOT_LOCAL_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"\[/(?P<target>[^\s\]\n]+)\s+(?P<label>[^\]\n]+)\]").unwrap()
    });
pub(in crate::services::render) static WIKIDOT_EXTERNAL_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"\[\*?(?P<url>https?://[^\s\]]+)\s+(?P<label>[^\]]+)\]").unwrap()
    });
pub(in crate::services::render) static WIKIDOT_WIKIPEDIA_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"\[wikipedia:(?P<target>[^\s\]\n]+)(?:\s+(?P<label>[^\]\n]+))?\]")
            .unwrap()
    });
pub(in crate::services::render) static WIKIDOT_COLOR_SPAN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"(?P<hashes>#{2,})(?P<color>[A-Za-z0-9_-]+)\s*\|(?P<body>.*?)##")
            .unwrap()
    });
pub(in crate::services::render) static WIKIDOT_BOLD_UNDERLINE_SPAN_REGEX: LazyLock<
    Regex,
> = LazyLock::new(|| Regex::new(r"\*\*__(?P<body>[^\n]*?)(?:__\*\*|\*\*__)").unwrap());
pub(in crate::services::render) static WIKIDOT_BOLD_OUTER_COLOR_SPAN_REGEX: LazyLock<
    Regex,
> = LazyLock::new(|| {
    Regex::new(
        r"\*\*(?P<hashes>#{2,})(?P<color>[A-Za-z0-9_-]+)\s*\|(?P<body>[^\n]*?)##\*\*",
    )
    .unwrap()
});
pub(in crate::services::render) static WIKIDOT_BOLD_COLOR_SPAN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
            r"\*\*(?P<hashes>#{2,})(?P<color>[A-Za-z0-9_-]+)\s*\|(?P<body>[^\n]*?)\*\*##",
        )
        .unwrap()
    });
pub(in crate::services::render) static WIKIDOT_ESCAPED_NBSP_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"@<(?P<html>&nbsp;)>@").unwrap());
pub(in crate::services::render) static WIKIDOT_IMAGE_BLOCK_INCLUDE_START_REGEX: LazyLock<
    Regex,
> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?is)\[\[include(?:[ \t\r\n]+|\[!--.*?--\])+"#,
        r#"(?::(?P<site>[A-Za-z0-9_.-]+):)?component:image-block"#,
        r#"(?P<after>(?:[ \t\r\n]+|\[!--.*?--\])+|\||\]\])"#,
    ))
    .unwrap()
});
pub(in crate::services::render) static WIKIDOT_INCLUDE_OPEN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"(?i)\[\[\s*(?P<keyword>include)(?P<after>\s+|\[!--)").unwrap()
    });
pub(in crate::services::render) static WIKIDOT_EMAIL_SPAN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
        r#"<span class="wiki-email" style="visibility: visible;"><a href="mailto:([^"]+)">([^<]+)</a></span>"#,
    )
    .unwrap()
    });
pub(in crate::services::render) static WIKIDOT_EMAIL_CLASS_SPAN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r#"<span class="wiki-email">(?P<body>[^<]*)</span>"#).unwrap()
    });
pub(in crate::services::render) static WIKIDOT_OBFUSCATED_EMAIL_BODY_REGEX: LazyLock<
    Regex,
> = LazyLock::new(|| {
    Regex::new(r#"^[A-Za-z0-9.-]+\|[A-Za-z0-9._%+-]+#[^<\r\n]+$"#).unwrap()
});
pub(in crate::services::render) static WIKIDOT_RECOVERABLE_REVERSED_EMAIL_BODY_REGEX:
    LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
            r#";tg&(?P<domain1>[A-Za-z0-9.-]+)\|(?P<user1>[A-Za-z0-9._%+-]+);tl&#.*?;tg&(?P<domain2>[A-Za-z0-9.-]+)\|(?P<user2>[A-Za-z0-9._%+-]+);tl&"#,
        )
        .unwrap()
});
pub(in crate::services::render) static WIKIDOT_EMBED_PARAGRAPH_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r#"(?s)<p>\[\[embed\]\]<br/?>(.*?)<br/?>\[\[/embed\]\]</p>"#).unwrap()
    });
pub(in crate::services::render) static WIKIDOT_LOCAL_FILE_URL_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
        r#"(?P<quote>["']|[=&?])(?:https?:)?//(?P<host>[A-Za-z0-9.-]+)(?::[0-9]+)?(?P<path>/+local--(?:files|code_?|resized-images)/[^"'<>\s]+)"#,
    )
    .unwrap()
    });
pub(in crate::services::render) static WIKIDOT_STYLE_ATTR_URL_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"style="(?P<content>[^"]*)""#).unwrap());
pub(in crate::services::render) static WIKIDOT_STYLE_ATTR_ENTITY_URL_REGEX: LazyLock<
    Regex,
> = LazyLock::new(|| {
    Regex::new(
        r#"url\((?P<open>&#39;|&quot;)(?:https?:)?//(?P<host>[A-Za-z0-9.-]+)(?::[0-9]+)?(?P<path>/+local--(?:files|code_?|resized-images)/[^"'<>\s]*?)(?P<close>&#39;|&quot;)\)"#,
    )
    .unwrap()
});
pub(in crate::services::render) static WIKIDOT_LOCAL_FILE_CSS_URL_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
        r#"(?i)(?P<prefix>url\(\s*["']?)(?:https?:)?//(?P<host>[A-Za-z0-9.-]+)(?::[0-9]+)?(?P<path>/+local--(?:files|code_?|resized-images)/[^"')<>\s]+)"#,
    )
    .unwrap()
    });
pub(in crate::services::render) static WIKIDOT_RELATIVE_RESIZED_IMAGE_LINK_REGEX:
    LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"<a href="(?P<href>/local--files/[^"'<>\s]+)"><img(?P<before>[^>]*?)\bsrc="(?P<src>/local--resized-images/[^"'<>\s]+)""#,
    )
    .unwrap()
});
pub(in crate::services::render) static WIKIDOT_RELATIVE_IMAGE_SRC_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
            r#"<img(?P<before>[^>]*?)\bsrc="(?P<src>/local--(?:files|resized-images)/[^"'<>\s]+)""#,
        )
        .unwrap()
    });
