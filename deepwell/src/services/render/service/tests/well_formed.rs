/*
 * services/render/service/tests/well_formed.rs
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

use super::render_inner_expanded::{expansion_options, render_args, test_state};
use super::*;
use crate::services::ServiceContext;
use ftml::data::{KarmaLevel, PageInfo, UserInfo};
use regex::{Captures, Regex};
use sea_orm::TransactionTrait;
use serde::Deserialize;
use std::sync::LazyLock;

const CAPTURE_SITE: &str = "sandbox-for-codex";
const LIVE_CAPTURES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../install/local/wikidot-verification/fixtures/well-formed-pages/live_captures.jsonl",
));

/// One page saved on live Wikidot: the source an author wrote and the page
/// content Wikidot served for it at `sandbox-for-codex.wikidot.com/{page}`.
#[derive(Deserialize)]
struct LiveCapture {
    id: String,
    family: String,
    page: String,
    source: String,
    html: String,
}

#[tokio::test]
async fn well_formed_pages_match_live_wikidot() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);

    let mut mismatches = String::new();
    for line in LIVE_CAPTURES.lines() {
        let capture: LiveCapture = serde_json::from_str(line).expect("capture row");
        let rendered = render(&ctx, &capture).await;
        mismatches += &mismatch(&capture, &rendered);
    }
    assert!(mismatches.is_empty(), "{mismatches}");
}

#[test]
fn mismatch_reports_the_first_differing_node() {
    let capture = LiveCapture {
        id: "inline-00".to_owned(),
        family: "inline".to_owned(),
        page: "p".to_owned(),
        source: "**a**".to_owned(),
        html: "<p><strong>a</strong></p>".to_owned(),
    };
    assert_eq!(mismatch(&capture, "<p><strong>a</strong></p>\n"), "");
    assert_eq!(
        mismatch(&capture, "<p><b>a</b></p>"),
        "inline-00 (inline) \"**a**\"\n  live:     <strong>\n  rendered: <b>\n",
    );
    assert_eq!(
        mismatch(&capture, "<p><strong>a</strong></p><hr />"),
        "inline-00 (inline) \"**a**\"\n  live:     (end)\n  rendered: <hr>\n",
    );
}

#[test]
fn canonical_dom_keeps_every_observable_difference() {
    for (left, right) in [
        ("<p>a b</p>", "<p>ab</p>"),
        ("<p>a <b>b</b></p>", "<p>a<b>b</b></p>"),
        ("<pre>a\n b</pre>", "<pre>a b</pre>"),
        ("<p>a</p><p>b</p>", "<p>a<br />b</p>"),
        (r#"<a href="/x">x</a>"#, r#"<a href="/y">x</a>"#),
        (r#"<i class="a b">x</i>"#, r#"<i class="b a">x</i>"#),
        ("<p>&amp;lt;</p>", "<p>&lt;</p>"),
    ] {
        assert_ne!(canonical_dom(left), canonical_dom(right), "{left} {right}");
    }
    for (left, right) in [
        ("<p>a</p>\n\n<p>b</p>", "<p>a</p><p>b</p>"),
        (r#"<img src="a" alt="b" />"#, r#"<img alt='b' src="a">"#),
        ("<p>&#8212;&quot;</p>", "<p>—\"</p>"),
        (
            r#"<div id="wiki-tabview-0af3"></div>"#,
            r#"<div id="wiki-tabview-99"></div>"#,
        ),
    ] {
        assert_eq!(canonical_dom(left), canonical_dom(right), "{left} {right}");
    }
}

async fn render(ctx: &ServiceContext<'_>, capture: &LiveCapture) -> String {
    let page_info = PageInfo {
        page: Cow::Borrowed(&capture.page),
        category: None,
        site: Cow::Borrowed(CAPTURE_SITE),
        title: Cow::Borrowed(&capture.page),
        alt_title: None,
        score: ftml::data::ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("en"),
    };
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let expanded = RenderService::expand_render_wikitext(
        ctx,
        capture.source.clone(),
        &page_info,
        &settings,
        expansion_options(),
    )
    .await
    .expect("expansion without a database");

    let mut args = render_args(ctx, expanded, &page_info, &settings);
    args.observed_user_info = Some(vec![wikidot_user(1, "michal-frackowiak")]);
    RenderService::render_inner_expanded(args)
        .await
        .expect("render without a database")
        .html_output
        .body
}

fn wikidot_user(user_id: i64, name: &'static str) -> UserInfo<'static> {
    UserInfo {
        user_id,
        user_slug: Cow::Borrowed(name),
        user_name: Cow::Borrowed(name),
        user_karma: KarmaLevel::Zero,
        user_avatar_data: Cow::Borrowed(""),
        user_profile_url: Cow::Owned(format!("https://www.wikidot.com/user:info/{name}")),
    }
}

fn mismatch(capture: &LiveCapture, rendered: &str) -> String {
    let mut live = canonical_dom(&capture.html);
    let mut rendered = canonical_dom(rendered);
    live.push("(end)".to_owned());
    rendered.push("(end)".to_owned());
    live.iter()
        .zip(&rendered)
        .find(|(live, rendered)| live != rendered)
        .map(|(live, rendered)| {
            format!(
                "{} ({}) {:?}\n  live:     {live}\n  rendered: {rendered}\n",
                capture.id, capture.family, capture.source,
            )
        })
        .unwrap_or_default()
}

static SCRIPT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<script\b.*?</script>").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<(/?)([a-zA-Z][\w:-]*)((?:[^>"']|"[^"]*"|'[^']*')*)>"#).unwrap()
});
static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"([^\s=/>"']+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'))?"#).unwrap()
});
static NUMERIC_ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&#(\d+);").unwrap());
static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t\r\n]+").unwrap());
static STYLE_SPACING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*([:;])\s*").unwrap());

/// Identifiers Wikidot draws at random or stamps with the time of the request,
/// and the origin of the capture site's own files.
static PER_REQUEST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"((?:wiki-tabview-|bibcite-\d+-|/html/|[?&]timestamp=))[0-9a-f]+(?:-\d+)?$",
        r"|^https://sandbox-for-codex\.wdfiles\.com",
    ))
    .unwrap()
});

const INLINE_ELEMENTS: &[&str] = &[
    "a", "b", "em", "i", "iframe", "img", "input", "span", "strong", "sub", "sup", "tt",
];

/// The tags and text a browser builds the page from, in document order.
///
/// Attribute order, void-element spelling, CSS declaration spacing, and
/// whitespace that touches a block element do not reach a reader and are
/// dropped. Everything else is compared exactly.
fn canonical_dom(html: &str) -> Vec<String> {
    let html = SCRIPT.replace_all(html, "");
    let mut nodes = Vec::new();
    let mut position = 0;
    let mut after_block = true;
    let mut preformatted = false;
    for tag in TAG.captures_iter(&html) {
        let range = tag.get(0).expect("whole match").range();
        let name = tag[2].to_ascii_lowercase();
        let is_block = !INLINE_ELEMENTS.contains(&name.as_str());
        let text = &html[position..range.start];
        nodes.push(canonical_text(text, preformatted, after_block, is_block));
        nodes.push(format!("<{}{name}{}>", &tag[1], attributes(&tag[3])));
        position = range.end;
        after_block = is_block;
        preformatted = matches!((&tag[1], name.as_str()), ("", "pre"))
            || preformatted && name != "pre";
    }
    nodes.push(canonical_text(&html[position..], false, after_block, true));
    nodes.retain(|node| !node.is_empty());
    nodes
}

fn canonical_text(
    text: &str,
    preformatted: bool,
    after_block: bool,
    before_block: bool,
) -> String {
    if preformatted {
        return decode_entities(text);
    }
    let collapsed = WHITESPACE.replace_all(text, " ");
    let start = usize::from(after_block && collapsed.starts_with(' '));
    let text = &collapsed[start..];
    let end = text.len() - usize::from(before_block && text.ends_with(' '));
    decode_entities(&text[..end])
}

fn attributes(source: &str) -> String {
    let mut attributes = ATTRIBUTE
        .captures_iter(source)
        .map(|attribute| {
            let name = attribute[1].to_ascii_lowercase();
            let value = attribute.get(2).or(attribute.get(3));
            let value = decode_entities(value.map_or("", |value| value.as_str()));
            let value = PER_REQUEST.replace(&value, "$1");
            let value = match name.as_str() {
                "style" => STYLE_SPACING.replace_all(value.trim_end_matches(';'), "$1"),
                _ => value,
            };
            format!(" {name}={value:?}")
        })
        // Whether a linked page exists is a property of the capture site.
        .filter(|attribute| attribute != " class=\"newpage\"")
        .collect::<Vec<_>>();
    attributes.sort();
    attributes.concat()
}

fn decode_entities(text: &str) -> String {
    NUMERIC_ENTITY
        .replace_all(text, |entity: &Captures<'_>| {
            let code = entity[1].parse().expect("numeric entity");
            char::from_u32(code).expect("entity character").to_string()
        })
        .replace("&nbsp;", "\u{a0}")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}
