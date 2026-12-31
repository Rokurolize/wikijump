/*
 * services/render/compat/fallback_render/tests.rs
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

use super::*;
use crate::models::{page, page_revision};
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{
    sample_category, sample_page, sample_revision, sample_site,
};
use crate::types::{Action, PageVisibilityPolicy, Resource};
use ftml::data::PageRef;
use sea_orm::Value;

const SITE_ID: i64 = 1;
const TABVIEW_OPEN: &str =
    r#"<div class="yui-navset wikidot-compat-tabview"><div class="yui-content">"#;
const COLLAPSIBLE_OPEN: &str = concat!(
    r#"<div class="collapsible-block">"#,
    r#"<div class="collapsible-block-folded">"#,
    r#"<a class="collapsible-block-link" href="javascript:;">+ show block</a></div>"#,
    r#"<div class="collapsible-block-unfolded" style="display:none">"#,
    r#"<div class="collapsible-block-unfolded-link">"#,
    r#"<a class="collapsible-block-link" href="javascript:;">– hide block</a></div>"#,
    r#"<div class="collapsible-block-content">"#,
);

/// The fallback of `source`, without the element that wraps every fallback.
fn fallback(source: &str) -> String {
    let body =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);
    body.strip_prefix(r#"<div class="wikidot-compat-fallback">"#)
        .and_then(|body| body.strip_suffix("</div>"))
        .unwrap()
        .to_owned()
}

fn page(page_id: i64, slug: &str, latest_revision_id: Option<i64>) -> page::Model {
    page::Model {
        page_id,
        slug: slug.to_owned(),
        latest_revision_id,
        ..sample_page()
    }
}

fn revision(revision_id: i64, title: &str) -> page_revision::Model {
    page_revision::Model {
        revision_id,
        title: title.to_owned(),
        ..sample_revision()
    }
}

fn linked_pages() -> TestDatabase {
    TestDatabase::new()
        .grants([(Resource::Page, Action::View)])
        .rows("FROM \"site\"", [sample_site()])
        .rows("FROM \"page_category\"", [sample_category("_default")])
        .rows(
            "FROM \"page\"",
            [
                page(10, "sample", Some(20)),
                page(11, "untitled", Some(21)),
                page(12, "draft", None),
                page(13, "orphan", Some(22)),
                page::Model {
                    visibility_policy: PageVisibilityPolicy::StaffOnly,
                    ..page(14, "staff", Some(23))
                },
            ],
        )
        .rows(
            ["FROM \"page_revision\"", "\"wikitext_hash\""],
            [
                revision(20, "  Sample page "),
                revision(21, "  "),
                revision(23, "Staff only"),
            ],
        )
        .rows(
            "FROM \"page_revision\"",
            [row([
                ("0", Value::from(20_i64)),
                ("1", Value::from("Sample page")),
            ])],
        )
}

async fn load_titles(
    ctx: &ServiceContext<'_>,
    wikitext: &str,
) -> Result<WikidotCompatLinkTitleMap> {
    RenderService::load_wikidot_compat_fallback_link_titles(
        ctx,
        SITE_ID,
        &sample_site().slug,
        wikitext,
        None,
    )
    .await
}

const LINKS: &str = "[[[sample]]] [[[untitled]]] [[[draft]]] [[[orphan]]] [[[staff]]] [[[gone]]] [[[sample|label]]]";

#[tokio::test]
async fn unlabeled_links_get_the_titles_of_pages_the_viewer_may_read() {
    let runtime = linked_pages().start().await;
    let titles = load_titles(&runtime.ctx(), LINKS).await.unwrap();

    assert_eq!(titles.title("sample"), Some("Sample page"));
    for untitled in ["untitled", "draft", "orphan", "staff", "gone"] {
        assert_eq!(titles.title(untitled), None, "{untitled}");
    }
    assert!(!titles.page_is_missing(&PageRef::page_only("sample")));
    assert!(titles.page_is_missing(&PageRef::page_only("gone")));
    assert_eq!(
        runtime.count(["\"wikitext_hash\"", "\"revision_id\" IN (22, 20, 21)"]),
        1,
        "the title of a page the viewer may not read is never asked for",
    );
}

#[tokio::test]
async fn labeled_links_need_no_title() {
    let runtime = linked_pages().start().await;
    let titles = load_titles(&runtime.ctx(), "[[[sample|label]]] [[[gone|label]]]")
        .await
        .unwrap();
    assert_eq!(titles.title("sample"), None);
    assert!(!titles.page_is_missing(&PageRef::page_only("sample")));
    assert!(titles.page_is_missing(&PageRef::page_only("gone")));
    assert_eq!(runtime.count("\"wikitext_hash\""), 0);
}

#[tokio::test]
async fn list_pages_rows_learn_which_linked_pages_exist() {
    let runtime = linked_pages().start().await;
    let site = sample_site().slug;
    let resolve = async |ctx: &ServiceContext<'_>| {
        RenderService::resolve_list_pages_page_existence(ctx, SITE_ID, &site, LINKS, None)
            .await
    };
    let pages = resolve(&runtime.ctx()).await.unwrap();
    assert_eq!(pages.known_page_exists(&site, "sample"), Some(true));
    assert_eq!(pages.known_page_exists(&site, "gone"), Some(false));
    assert_eq!(pages.known_page_exists(&site, "unlinked"), None);
    runtime.assert_every_failure_is_reported(resolve).await;
}

#[tokio::test]
async fn a_failed_title_lookup_is_an_error() {
    let runtime = linked_pages().start().await;
    runtime
        .assert_every_failure_is_reported(async |ctx| load_titles(ctx, LINKS).await)
        .await;

    let failing = TestDatabase::new()
        .fails("\"wikitext_hash\"")
        .grants([(Resource::Page, Action::View)])
        .rows("FROM \"site\"", [sample_site()])
        .rows("FROM \"page_category\"", [sample_category("_default")])
        .rows("FROM \"page\"", [sample_page()])
        .start()
        .await;
    let error = load_titles(&failing.ctx(), LINKS).await.unwrap_err();
    assert!(
        format!("{error:?}").contains("failed to batch fallback link titles"),
        "{error:?}",
    );
}

#[test]
fn protection_markers_stay_until_the_outermost_render() {
    let html = "a WIKIJUMPWIKIDOTINLINEHTMLabcdef0123456789abcdef0123456789X b";
    assert_eq!(
        RenderService::strip_residual_markers_if_nested(html, true),
        html,
    );
    assert_eq!(
        RenderService::strip_residual_markers_if_nested(html, false),
        "a  b",
    );
}

#[test]
fn block_tags_left_open_are_closed_at_the_end() {
    let init = WIKIDOT_TABVIEW_INIT_SCRIPT;
    for (source, expected) in [
        (
            "[[=]]\nx",
            r#"<div style="text-align: center;"><p>x</p></div>"#.to_owned(),
        ),
        (
            "[[size 80%]]\nx",
            r#"<span style="font-size: 80%;"><p>x</p></span>"#.to_owned(),
        ),
        (
            "[[tab One]]\nx",
            format!(
                r#"{TABVIEW_OPEN}<div class="wikidot-compat-tab"><h3>One</h3><p>x</p></div></div></div>{init}"#
            ),
        ),
        ("[[embed]]\nx", "<p>[[embed]]\nx</p>".to_owned()),
        ("[[html]]\nx", "<p>[[html]]\n\nx</p>".to_owned()),
        ("[[tabview]]\nx", "<p>[[tabview]]\nx</p>".to_owned()),
        (
            "[[collapsible]]\nx",
            format!("{COLLAPSIBLE_OPEN}<pre>x</pre></div></div></div>"),
        ),
    ] {
        assert_eq!(fallback(source), expected, "{source}");
    }
}

#[test]
fn closing_tags_without_an_opening_leave_the_text_in_place() {
    for (source, expected) in [
        ("[[/=]]\nx", "<p>[[/=]]\nx</p>".to_owned()),
        ("[[/size]]\nx", "<p>x</p>".to_owned()),
        ("[[/tab]]\nx", "<p>x</p>".to_owned()),
        ("[[/tabview]]\nx", "<p>x</p>".to_owned()),
        (
            "[[/collapsible]]\n[[collapsible]]\nx\n[[/collapsible]]",
            format!(
                "<pre>[[/collapsible]]</pre>{COLLAPSIBLE_OPEN}<pre>x</pre></div></div></div>"
            ),
        ),
    ] {
        assert_eq!(fallback(source), expected, "{source}");
    }
}

#[test]
fn tabs_outside_a_tabview_are_shown_below_each_other() {
    let tab = r#"<div class="wikidot-compat-tab"><h3>"#;
    for source in [
        "[[tab One]]\na\n[[tab **Two**]]\nb\n[[/tab]]\n[[/tabview]]",
        "[[tab One]]\na\n[[/tab]]\n[[tab **Two**]]\nb\n[[/tabview]]",
    ] {
        assert_eq!(
            fallback(source),
            format!(
                "{TABVIEW_OPEN}{tab}One</h3><p>a</p></div>{tab}<strong>Two</strong></h3><p>b</p></div></div></div>{WIKIDOT_TABVIEW_INIT_SCRIPT}"
            ),
            "{source}",
        );
    }
}

#[test]
fn a_tabview_with_text_between_its_tabs_keeps_its_tags_as_text() {
    assert_eq!(
        fallback("[[tabview]]\nintro\n[[tab One]]\na\n[[/tab]]\n[[/tabview]]"),
        format!(
            r#"<p>[[tabview]]</p><p>intro</p>{TABVIEW_OPEN}<div class="wikidot-compat-tab"><h3>One</h3><p>a</p></div></div></div>{WIKIDOT_TABVIEW_INIT_SCRIPT}<p>[[/tabview]]</p>"#
        ),
    );
}

#[test]
fn a_tabview_body_is_read_as_tabs_only_when_nothing_else_is_in_it() {
    let tab = |title: &str, body: &str| (title.to_owned(), body.to_owned());
    for (body, expected) in [
        ("", Some(vec![])),
        ("\n[[tab A]]\n[[/tab]]\n\n", Some(vec![tab("A", "")])),
        (
            "[[tab A]]\na\n[[tab B]]\nb",
            Some(vec![tab("A", "a\n"), tab("B", "b\n")]),
        ),
        ("x\n[[tab A]]\n[[/tab]]", None),
        ("[[tab A]]\n[[/tab]]\nx", None),
        ("[[/tab]]", None),
    ] {
        assert_eq!(
            RenderService::parse_wikidot_compat_fallback_tabs(body),
            expected,
            "{body:?}",
        );
    }
}

#[test]
fn an_unknown_tag_that_starts_like_code_is_ordinary_text() {
    assert_eq!(
        fallback("[[codex]]\n<x>"),
        "<pre>[[codex]]\n&lt;x&gt;</pre>"
    );

    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        "[[codex]]\n[[html]]\n<b>x</b>\n[[/html]]",
        Some("sample"),
        None,
        None,
    );
    assert_eq!(output.html_block_texts, ["\n<b>x</b>\n"]);
    assert_eq!(
        output.body,
        r#"<div class="wikidot-compat-fallback"><p>[[codex]]</p><p><iframe src="/sample/html/1" allowtransparency="true" frameborder="0" class="html-block-iframe"></iframe></p></div>"#,
    );
    assert!(output.code_blocks.is_empty());
}

#[test]
fn a_rate_widget_line_keeps_its_vote_links() {
    assert_eq!(
        fallback(concat!(
            r#"[[div class="page-rate-widget-box"]]"#,
            r#"[[span class="rateup"]][[a href="javascript:;" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, 1)" title="I like it"]]+[[/a]][[/span]]"#,
            r#"[[span class="cancel"]][[a href="javascript:;" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)" title="Cancel <my> vote"]]x[[/a]][[/span]]"#,
            "[[/div]]",
        )),
        concat!(
            r#"<div class="page-rate-widget-box">"#,
            r#"<span class="rateup"><a href="javascript:;" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, 1)" title="I like it">+</a></span>"#,
            r#"<span class="cancel"><a href="javascript:;" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)" title="Cancel &lt;my&gt; vote">x</a></span>"#,
            "</div>",
        ),
    );
}

#[test]
fn images_name_their_file_class_size_and_style() {
    let image = |marker: &str, page: Option<&str>, site: Option<&str>| {
        RenderService::render_wikidot_compat_fallback_image(marker, page, site)
    };
    let page = Some("sample");
    let site = Some("sample-site");
    for (marker, page, site, expected) in [
        (
            "[[image a.png]]",
            page,
            site,
            r#"<img src="https://sample-site.wdfiles.com/local--files/sample/a.png" class="image">"#,
        ),
        (
            "[[image a.png]]",
            page,
            Some("sample.site"),
            r#"<img src="/local--files/sample/a.png" class="image">"#,
        ),
        (
            "[[image a.png]]",
            None,
            site,
            r#"<img src="/local--files/./a.png" class="image">"#,
        ),
        (
            r#"[[IMAGE /a.png class="box wide" size="small"]]"#,
            page,
            site,
            r#"<img src="/a.png" class="image box wide image-size-small">"#,
        ),
        (
            r#"[[image http://example.com/a.png class="a&b" size="1%"]]"#,
            page,
            site,
            r#"<img src="http://example.com/a.png" class="image">"#,
        ),
        (
            r#"[[=image https://example.com/a.png style="width: 5px"]]"#,
            page,
            site,
            r#"<div class="image-container aligncenter"><img src="https://example.com/a.png" class="image" style="width: 5px"></div>"#,
        ),
    ] {
        assert_eq!(
            image(marker, page, site).as_deref(),
            Some(expected),
            "{marker}"
        );
    }
    for marker in [
        "[[image a.png",
        "[[image ]]",
        "[[image <a>.png]]",
        "[[image 'a.png']]",
        "[[file a.png]]",
    ] {
        assert_eq!(image(marker, page, site), None, "{marker}");
    }
}

#[test]
fn div_attributes_are_kept_only_when_they_are_safe() {
    for (marker, fallback, residual) in [
        ("[[div]]", Some(""), Some("")),
        ("[[div_]]", Some(""), Some("")),
        ("[[div_ ]]", Some(""), Some("")),
        (
            r#"[[div_ class="a b" id="top" style="color: red"]]"#,
            Some(r#" class="a b" id="u-top" style="color: red""#),
            Some(r#" class="a b" id="top" style="color: red""#),
        ),
        (r#"[[div class="a<b"]]"#, None, None),
        (r#"[[div id="a b"]]"#, None, None),
        (r#"[[div onclick="x()"]]"#, None, None),
        (r#"[[div class="a""#, None, None),
        ("[[divider]]", None, None),
    ] {
        assert_eq!(
            RenderService::wikidot_compat_div_attributes(marker).as_deref(),
            fallback,
            "{marker}",
        );
        assert_eq!(
            RenderService::wikidot_residual_div_attributes(marker).as_deref(),
            residual,
            "{marker}",
        );
    }
}

#[test]
fn inline_text_that_only_looks_like_markup_is_escaped() {
    let inline = |text: &str| {
        RenderService::render_wikidot_compat_fallback_inline_html_for_page(
            text, None, None,
        )
    };
    for (text, expected) in [
        ("1 < 2", "1 &lt; 2"),
        ("a <b>x</b>", "a &lt;b&gt;x&lt;/b&gt;"),
        (r#"<span title="t">x</span>"#, r#"<span title="t">x</span>"#),
        (
            "[[size 80%]]x[[/size]]",
            r#"<span style="font-size: 80%;">x</span>"#,
        ),
        ("[[size a;b]]x", "[[size a;b]]x"),
        ("[[size 80%", "[[size 80%"),
        (
            "##red|x## ##x##",
            r#"<span style="color: red">x</span> ##x##"#,
        ),
    ] {
        assert_eq!(inline(text), expected, "{text}");
    }
}

#[test]
fn comments_disappear_up_to_their_end_or_the_end_of_the_text() {
    for (text, expected) in [
        ("a[!-- b --]c", "ac"),
        ("a[!-- b --]c[!-- d", "ac"),
        ("[!-- a --]", ""),
        ("a --] b", "a --] b"),
    ] {
        assert_eq!(
            RenderService::strip_wikidot_comments_from_text(text),
            expected,
            "{text}",
        );
    }
}

#[test]
fn an_oversized_page_with_markup_keeps_its_formatting() {
    let render = |wikitext: &str| {
        RenderService::render_oversized_wikidot_compatibility_fallback(
            wikitext,
            None,
            &Config::integration_testing(),
            None,
            None,
            WikidotHtmlBlockEmission::default(),
        )
        .body
    };
    let formatted = render("**bold** text");
    assert!(
        formatted.contains("<strong>bold</strong> text"),
        "{formatted}"
    );
    let plain = render("only text");
    assert!(plain.contains("only text"), "{plain}");
    assert!(!plain.contains("<strong>"), "{plain}");
}
