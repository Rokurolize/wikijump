/*
 * services/view/reading_time.rs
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

use super::service::ViewService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::page::collect_active_fragment_children;
use crate::services::permission::PermissionService;
use crate::services::{PageRevisionService, PageService, ServiceContext, TextService};
use crate::types::Reference;
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

pub const DEFAULT_WORDS_PER_MINUTE: u32 = 225;
pub const DEFAULT_CJK_CHARS_PER_MINUTE: u32 = 500;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum UnmeasuredMediaKind {
    Video,
    Audio,
    Embed,
    InteractiveIframe,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadingTimeOptions {
    pub words_per_minute: u32,
    pub cjk_chars_per_minute: u32,
}

impl Default for ReadingTimeOptions {
    fn default() -> Self {
        Self {
            words_per_minute: DEFAULT_WORDS_PER_MINUTE,
            cjk_chars_per_minute: DEFAULT_CJK_CHARS_PER_MINUTE,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageReadingTime {
    pub estimated_seconds: u32,
    pub estimated_minutes: u32,
    pub word_count: usize,
    pub cjk_char_count: usize,
    pub offset_count: usize,
    pub has_unmeasured_media: bool,
    pub unmeasured_media_count: usize,
    pub unmeasured_media_types: Vec<UnmeasuredMediaKind>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageReadingTime<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
    #[serde(default)]
    pub words_per_minute: Option<u32>,
    #[serde(default)]
    pub cjk_chars_per_minute: Option<u32>,
}

static COMMENT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)\[!--.*?--\]").expect("valid regex"));
static CSS_MODULE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[\s*module\s+css\b.*?\[\[\s*/module\s*\]\]")
        .expect("valid regex")
});
static CODE_BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[\s*code\b.*?\[\[\s*/code\s*\]\]").expect("valid regex")
});
static HTML_BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[\s*html\b.*?\[\[\s*/html\s*\]\]").expect("valid regex")
});
static EMBED_VIDEO_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[\s*embedvideo\b.*?\[\[\s*/embedvideo\s*\]\]")
        .expect("valid regex")
});
static EMBED_AUDIO_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[\s*embedaudio\b.*?\[\[\s*/embedaudio\s*\]\]")
        .expect("valid regex")
});
static EMBED_GENERIC_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[\s*embed\b.*?\[\[\s*/embed\s*\]\]").expect("valid regex")
});
static IFRAME_WIKITEXT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)\[\[\s*iframe\b[^\]]*\]\]").expect("valid regex"));
static HTML_VIDEO_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<video\b").expect("valid regex"));
static HTML_AUDIO_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<audio\b").expect("valid regex"));
static HTML_IFRAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<iframe\b").expect("valid regex"));
static TRIPLE_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[\[\[([^\]|]+)\|([^\]]+)\]\]\]").expect("valid regex")
});
static TRIPLE_BARE_LINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[\[([^\]]+)\]\]\]").expect("valid regex"));
static EXT_LINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\*?https?://\S+\s+([^\]]+)\]").expect("valid regex"));
static DOUBLE_BRACKET_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)\[\[[^\]]*\]\]").expect("valid regex"));
static URL_BARE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"https?://\S+").expect("valid regex"));
static HTML_STYLE_SCRIPT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<(style|script|noscript)\b[^>]*>.*?</(style|script|noscript)>")
        .expect("valid regex")
});
static HTML_COMMENT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<!--.*?-->").expect("valid regex"));
static HTML_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<[^>]+>").expect("valid regex"));

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x309F // Hiragana
            | 0x30A0..=0x30FF // Katakana
            | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0x20000..=0x2A6DF // CJK Extension B
    )
}

fn count_visible_text(text: &str) -> (usize, usize) {
    let mut word_count = 0usize;
    let mut cjk_char_count = 0usize;
    let mut in_word = false;

    for ch in text.chars() {
        if is_cjk_char(ch) {
            if in_word {
                word_count += 1;
                in_word = false;
            }
            cjk_char_count += 1;
        } else if ch.is_alphanumeric() || (in_word && (ch == '\'' || ch == '-')) {
            in_word = true;
        } else if in_word {
            word_count += 1;
            in_word = false;
        }
    }
    if in_word {
        word_count += 1;
    }
    (word_count, cjk_char_count)
}

fn strip_wikitext_to_visible_and_media(
    source: &str,
    media_types: &mut BTreeSet<UnmeasuredMediaKind>,
    media_count: &mut usize,
) -> String {
    // 1. Remove wikitext comments and CSS/code blocks before scanning media.
    let without_comments = COMMENT_RE.replace_all(source, " ");
    let without_css = CSS_MODULE_RE.replace_all(&without_comments, " ");
    let without_code = CODE_BLOCK_RE.replace_all(&without_css, " ");

    // 2. Scan and strip media blocks and HTML blocks.
    let mut record = |kind: UnmeasuredMediaKind, count: usize| {
        if count > 0 {
            media_types.insert(kind);
            *media_count += count;
        }
    };

    record(
        UnmeasuredMediaKind::Video,
        EMBED_VIDEO_RE.find_iter(&without_code).count()
            + HTML_VIDEO_RE.find_iter(&without_code).count(),
    );
    record(
        UnmeasuredMediaKind::Audio,
        EMBED_AUDIO_RE.find_iter(&without_code).count()
            + HTML_AUDIO_RE.find_iter(&without_code).count(),
    );
    record(
        UnmeasuredMediaKind::Embed,
        EMBED_GENERIC_RE.find_iter(&without_code).count(),
    );
    record(
        UnmeasuredMediaKind::InteractiveIframe,
        IFRAME_WIKITEXT_RE.find_iter(&without_code).count()
            + HTML_IFRAME_RE.find_iter(&without_code).count(),
    );

    let text = EMBED_VIDEO_RE.replace_all(&without_code, " ");
    let text = EMBED_AUDIO_RE.replace_all(&text, " ");
    let text = EMBED_GENERIC_RE.replace_all(&text, " ");
    let text = IFRAME_WIKITEXT_RE.replace_all(&text, " ");
    let text = HTML_BLOCK_RE.replace_all(&text, " ");

    // 3. Keep visible labels of internal/external links, then strip remaining directives.
    let text = TRIPLE_LINK_RE.replace_all(&text, "$2");
    let text = TRIPLE_BARE_LINK_RE.replace_all(&text, "$1");
    let text = EXT_LINK_RE.replace_all(&text, "$1");
    let text = DOUBLE_BRACKET_RE.replace_all(&text, " ");
    let text = URL_BARE_RE.replace_all(&text, " ");

    // 4. Strip inline wikitext formatting markers.
    text.replace("**", " ")
        .replace("//", " ")
        .replace("__", " ")
        .replace("--", " ")
        .replace("^^", " ")
        .replace(",,", " ")
        .replace("{{", " ")
        .replace("}}", " ")
        .replace("@@", " ")
}

fn finalize_reading_time(
    word_count: usize,
    cjk_char_count: usize,
    offset_count: usize,
    media_types: BTreeSet<UnmeasuredMediaKind>,
    media_count: usize,
    options: ReadingTimeOptions,
) -> PageReadingTime {
    let wpm = options.words_per_minute.max(1) as f64;
    let cpm = options.cjk_chars_per_minute.max(1) as f64;
    let minutes_float = (word_count as f64 / wpm) + (cjk_char_count as f64 / cpm);
    let estimated_seconds = (minutes_float * 60.0).ceil() as u32;
    let estimated_minutes = if word_count == 0 && cjk_char_count == 0 {
        0
    } else {
        estimated_seconds.div_ceil(60).max(1)
    };

    PageReadingTime {
        estimated_seconds,
        estimated_minutes,
        word_count,
        cjk_char_count,
        offset_count,
        has_unmeasured_media: media_count > 0,
        unmeasured_media_count: media_count,
        unmeasured_media_types: media_types.into_iter().collect(),
    }
}

/// Estimates reading time across one or more wikitext segments (such as a page and
/// its offset fragments), excluding comments, CSS, and wikitext syntax while
/// flagging difficult-to-measure media (video, audio, embeds, iframes).
pub fn estimate_reading_time_from_wikitext_segments(
    segments: &[&str],
    options: ReadingTimeOptions,
) -> PageReadingTime {
    let mut total_words = 0usize;
    let mut total_cjk = 0usize;
    let mut media_types = BTreeSet::new();
    let mut media_count = 0usize;

    for segment in segments {
        let visible = strip_wikitext_to_visible_and_media(
            segment,
            &mut media_types,
            &mut media_count,
        );
        let (words, cjk) = count_visible_text(&visible);
        total_words += words;
        total_cjk += cjk;
    }

    finalize_reading_time(
        total_words,
        total_cjk,
        segments.len().max(1),
        media_types,
        media_count,
        options,
    )
}

/// Estimates reading time across rendered HTML segments, stripping `<style>`,
/// `<script>`, comments, and tags while detecting `<video>`, `<audio>`, and `<iframe>`.
pub fn estimate_reading_time_from_html_segments(
    segments: &[&str],
    options: ReadingTimeOptions,
) -> PageReadingTime {
    let mut total_words = 0usize;
    let mut total_cjk = 0usize;
    let mut media_types = BTreeSet::new();
    let mut media_count = 0usize;

    for segment in segments {
        let without_comments = HTML_COMMENT_RE.replace_all(segment, " ");
        let without_style_script =
            HTML_STYLE_SCRIPT_RE.replace_all(&without_comments, " ");

        let videos = HTML_VIDEO_RE.find_iter(&without_style_script).count();
        if videos > 0 {
            media_types.insert(UnmeasuredMediaKind::Video);
            media_count += videos;
        }
        let audios = HTML_AUDIO_RE.find_iter(&without_style_script).count();
        if audios > 0 {
            media_types.insert(UnmeasuredMediaKind::Audio);
            media_count += audios;
        }
        let iframes = HTML_IFRAME_RE.find_iter(&without_style_script).count();
        if iframes > 0 {
            media_types.insert(UnmeasuredMediaKind::InteractiveIframe);
            media_count += iframes;
        }

        let plain = HTML_TAG_RE
            .replace_all(&without_style_script, " ")
            .replace("&nbsp;", " ")
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'");
        let (words, cjk) = count_visible_text(&plain);
        total_words += words;
        total_cjk += cjk;
    }

    finalize_reading_time(
        total_words,
        total_cjk,
        segments.len().max(1),
        media_types,
        media_count,
        options,
    )
}

impl ViewService {
    pub async fn reading_time(
        ctx: &ServiceContext<'_>,
        input: GetPageReadingTime<'_>,
    ) -> Result<PageReadingTime> {
        let make_error =
            || Error::new("failed to estimate page reading time", ErrorType::Page);
        let Some(page) = PageService::get_optional(ctx, input.site_id, input.page)
            .await
            .or_raise(make_error)?
        else {
            return Err(
                Error::new("page is not viewable", ErrorType::PermissionDenied).into(),
            );
        };
        let can_view = PermissionService::check_user_can_view_page(
            ctx,
            ctx.request().user_id,
            &page,
        )
        .await
        .or_raise(make_error)?;
        if !can_view {
            return Err(
                Error::new("page is not viewable", ErrorType::PermissionDenied).into(),
            );
        }

        let options = ReadingTimeOptions {
            words_per_minute: input.words_per_minute.unwrap_or(DEFAULT_WORDS_PER_MINUTE),
            cjk_chars_per_minute: input
                .cjk_chars_per_minute
                .unwrap_or(DEFAULT_CJK_CHARS_PER_MINUTE),
        };

        let fragments =
            collect_active_fragment_children(ctx, input.site_id, page.page_id)
                .await
                .or_raise(make_error)?;

        let source_page_ids = if fragments.is_empty() {
            vec![page.page_id]
        } else {
            fragments.iter().map(|fragment| fragment.page_id).collect()
        };
        let revisions =
            PageRevisionService::get_latest_batch(ctx, source_page_ids.iter().copied())
                .await
                .or_raise(make_error)?;
        let hashes = source_page_ids
            .iter()
            .map(|page_id| {
                revisions
                    .get(&(input.site_id, *page_id))
                    .map(|revision| revision.wikitext_hash.as_slice())
                    .ok_or_else(make_error)
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let sources = TextService::get_all(ctx, hashes)
            .await
            .or_raise(make_error)?;

        let refs = sources.iter().map(String::as_str).collect::<Vec<_>>();
        Ok(estimate_reading_time_from_wikitext_segments(&refs, options))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GetPageReadingTime, ReadingTimeOptions, UnmeasuredMediaKind, ViewService,
        estimate_reading_time_from_html_segments,
        estimate_reading_time_from_wikitext_segments,
    };
    use crate::error::exn_any_error;
    use crate::error::prelude::ErrorType;
    use crate::services::context::test_database::TestDatabase;
    use crate::services::context::test_state::{sample_page, sample_site};
    use crate::types::Reference;

    #[test]
    fn excludes_comments_css_and_wikitext_while_counting_visible_words_across_offsets() {
        let offset_0 = r#"
[!-- hidden author note with many secret words that must not count --]
[[module CSS]]
.scp-image-block { color: red; font-family: serif; }
[[/module]]
[[include :scp-wiki:theme:black-highlighter-theme]]
**Item #:** SCP-173
See [[[scp-096|Shy Guy]]] and [https://example.com external report].
"#;
        let offset_1 = "Addendum two adds six visible words.";

        let result = estimate_reading_time_from_wikitext_segments(
            &[offset_0, offset_1],
            ReadingTimeOptions {
                words_per_minute: 200,
                cjk_chars_per_minute: 500,
            },
        );

        assert_eq!(result.offset_count, 2);
        assert_eq!(result.word_count, 14);
        assert_eq!(result.cjk_char_count, 0);
        assert_eq!(result.estimated_minutes, 1);
        assert!(!result.has_unmeasured_media);
        assert!(result.unmeasured_media_types.is_empty());
    }

    #[test]
    fn detects_unmeasured_media_in_wikitext_and_html() {
        let wikitext = r#"
Short intro text.
[[embedvideo]]<iframe src="https://youtube.com/embed/abc"></iframe>[[/embedvideo]]
[[html]]<audio controls src="clip.mp3"></audio>[[/html]]
"#;
        let wt_result = estimate_reading_time_from_wikitext_segments(
            &[wikitext],
            ReadingTimeOptions::default(),
        );
        assert!(wt_result.has_unmeasured_media);
        assert!(wt_result.unmeasured_media_count >= 2);
        assert!(
            wt_result
                .unmeasured_media_types
                .contains(&UnmeasuredMediaKind::Video)
        );
        assert!(
            wt_result
                .unmeasured_media_types
                .contains(&UnmeasuredMediaKind::Audio)
        );

        let html = r#"
<style>.hidden { display: none; }</style>
<!-- ignore this comment -->
<p>日本語の本文テキスト。</p>
<video src="clip.mp4"></video>
"#;
        let html_result = estimate_reading_time_from_html_segments(
            &[html],
            ReadingTimeOptions::default(),
        );
        assert_eq!(html_result.cjk_char_count, 10);
        assert_eq!(html_result.estimated_minutes, 1);
        assert!(html_result.has_unmeasured_media);
        assert_eq!(
            html_result.unmeasured_media_types,
            vec![UnmeasuredMediaKind::Video]
        );
    }

    #[tokio::test]
    async fn fragment_sources_load_with_one_query_each_for_revisions_and_texts() {
        use super::super::service::page_text_batch_tests::read_view;
        use crate::hash::k12_hash;
        use crate::models::{page, page_revision, text};
        use crate::services::context::test_state::sample_revision;
        use crate::services::render::wikidot_site;
        use sea_orm::IntoMockRow;

        let fragment = |page_id: i64| {
            page::Model {
                page_id,
                slug: format!("fragment:part-{page_id}"),
                ..sample_page()
            }
            .into_mock_row()
        };
        let revision = |page_id: i64, source: &str| {
            page_revision::Model {
                page_id,
                wikitext_hash: k12_hash(source.as_bytes()).to_vec(),
                ..sample_revision()
            }
            .into_mock_row()
        };
        let stored = |source: &str| {
            text::Model {
                hash: k12_hash(source.as_bytes()).to_vec(),
                contents: source.to_owned(),
            }
            .into_mock_row()
        };
        let page_lead = || {
            [
                vec![sample_page().into_mock_row()],
                vec![wikidot_site("sample-site", None).into_mock_row()],
            ]
        };
        let read = async |results: Vec<Vec<_>>| {
            read_view(page_lead().into_iter().chain(results), async |ctx| {
                ViewService::reading_time(
                    ctx,
                    GetPageReadingTime {
                        site_id: 1,
                        page: Reference::Id(10),
                        words_per_minute: None,
                        cjk_chars_per_minute: None,
                    },
                )
                .await
            })
            .await
        };
        let count = |queries: &[String], table: &str| {
            let from = format!(r#"FROM "{table}""#);
            queries.iter().filter(|sql| sql.contains(&from)).count()
        };

        let (time, queries) = read(vec![
            vec![fragment(12), fragment(11)],
            vec![],
            vec![revision(12, "one two"), revision(11, "three four five")],
            vec![stored("three four five"), stored("one two")],
        ])
        .await;
        assert_eq!(time.unwrap().word_count, 5);
        assert_eq!(count(&queries, "page_revision"), 1, "{queries:?}");
        assert_eq!(count(&queries, "text"), 1, "{queries:?}");
        assert_eq!(count(&queries, "page_parent"), 2, "{queries:?}");

        let (time, _) = read(vec![
            vec![],
            vec![revision(10, "one two")],
            vec![stored("one two")],
        ])
        .await;
        assert_eq!(time.unwrap().word_count, 2);

        let (without_revision, _) = read(vec![vec![], vec![]]).await;
        assert!(without_revision.is_err());
        let (failed_revision_query, _) = read(vec![vec![]]).await;
        assert!(failed_revision_query.is_err());
    }

    #[test]
    fn a_word_ends_where_japanese_text_begins() {
        let time = estimate_reading_time_from_wikitext_segments(
            &["SCP財団 by Roku日本"],
            ReadingTimeOptions::default(),
        );
        assert_eq!((time.word_count, time.cjk_char_count), (3, 4));
    }

    #[test]
    fn a_page_of_players_alone_takes_no_reading_time() {
        let time = estimate_reading_time_from_html_segments(
            &["<audio src=\"a.mp3\"></audio><iframe></iframe><iframe></iframe>"],
            ReadingTimeOptions::default(),
        );
        assert_eq!((time.estimated_seconds, time.estimated_minutes), (0, 0));
        assert_eq!(time.unmeasured_media_count, 3);
        assert_eq!(
            time.unmeasured_media_types,
            [
                UnmeasuredMediaKind::Audio,
                UnmeasuredMediaKind::InteractiveIframe,
            ],
        );
    }

    #[tokio::test]
    async fn the_reading_time_of_a_missing_or_hidden_page_is_denied_alike() {
        let hidden = TestDatabase::new()
            .rows("FROM \"page\"", [sample_page()])
            .rows("FROM \"site\"", [sample_site()]);
        for database in [TestDatabase::new(), hidden] {
            let runtime = database.start().await;
            let error = ViewService::reading_time(
                &runtime.ctx(),
                GetPageReadingTime {
                    site_id: 1,
                    page: Reference::Id(10),
                    words_per_minute: None,
                    cjk_chars_per_minute: None,
                },
            )
            .await
            .unwrap_err();
            assert!(exn_any_error(&error, |error| {
                matches!(error.error_type, ErrorType::PermissionDenied)
            }));
            assert_eq!(runtime.count("FROM \"page_revision\""), 0);
        }
    }
}
