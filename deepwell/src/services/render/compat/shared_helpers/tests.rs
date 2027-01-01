/*
 * services/render/compat/shared_helpers/tests.rs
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

use super::super::{CompatHtmlFragments, text_fragments::CompatTextFragments};
use super::*;
use crate::error::ErrorType;
use crate::models::{page, page_revision};
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{
    sample_category, sample_page, sample_revision, sample_site,
};
use crate::types::{Action, PageVisibilityPolicy, Resource};
use sea_orm::Value;

const SITE_ID: i64 = 1;
const LINKS: &str = "[[[sample]]] [[[untitled]]] [[[draft]]] [[[orphan]]] [[[staff]]] [[[gone]]] [[[sample|label]]]";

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
    linked_pages_with_revision_failure(false)
}

fn linked_pages_with_revision_failure(fail_revision_query: bool) -> TestDatabase {
    let database = TestDatabase::new()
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
        );
    let database = if fail_revision_query {
        database.fails([
            "FROM \"page_revision\"",
            "\"revision_type\"",
            "\"revision_id\" IN",
        ])
    } else {
        database
    };
    database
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

fn bundle(
    css_modules: Vec<String>,
    compat_html: CompatHtmlFragments,
    compat_text: CompatTextFragments,
) -> RenderProtectionBundle {
    RenderProtectionBundle::new(css_modules, compat_html, compat_text, Vec::new())
}

#[tokio::test]
async fn list_pages_page_existence_resolves_page_links() {
    let runtime = TestDatabase::new().start().await;
    let snapshot = RenderService::resolve_list_pages_page_existence(
        &runtime.ctx(),
        1,
        "test-site",
        "[[[sample]]]",
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        snapshot.known_page_exists("test-site", "sample"),
        Some(false)
    );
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
async fn wikidot_empty_link_titles_use_viewable_latest_revisions() {
    let runtime = linked_pages().start().await;
    let site = sample_site().slug;
    let titles = RenderService::load_wikidot_compat_fallback_link_titles(
        &runtime.ctx(),
        SITE_ID,
        &site,
        &format!("{LINKS} [[[[sample]]]] [[[sample|]]]"),
        None,
    )
    .await
    .unwrap();

    assert_eq!(titles.title("sample"), Some("Sample page"));
    assert_eq!(titles.title("untitled"), None);
    assert_eq!(titles.title("draft"), None);
    assert_eq!(titles.title("orphan"), None);
    assert_eq!(titles.title("staff"), None);
    assert_eq!(titles.title("gone"), None);
}

#[tokio::test]
async fn wikidot_link_title_lookup_skips_page_queries_without_empty_labels() {
    let runtime = TestDatabase::new().start().await;
    let titles = RenderService::load_wikidot_compat_fallback_link_titles(
        &runtime.ctx(),
        SITE_ID,
        "test-site",
        "plain text",
        None,
    )
    .await
    .unwrap();

    assert_eq!(titles.title("sample"), None);
}

#[tokio::test]
async fn wikidot_link_title_lookup_reports_revision_query_failures() {
    let runtime = linked_pages_with_revision_failure(true).start().await;
    let site = sample_site().slug;
    let ctx = runtime.ctx();
    let wikitext = format!("{LINKS} [[[[sample]]]]");

    let error = RenderService::load_wikidot_compat_fallback_link_titles(
        &ctx, SITE_ID, &site, &wikitext, None,
    );
    let error = error.await.unwrap_err();
    assert_eq!(error.error_type, ErrorType::PageRevision);
    assert_eq!(error.message, "failed to batch Wikidot link titles");
}

#[test]
fn nested_render_skips_residual_marker_stripping() {
    let marker = format!("WIKIJUMPWIKIDOTCOMPATHTML{}X", "0".repeat(32));
    let html = format!("<p>{marker}</p>");

    assert_eq!(
        RenderService::strip_residual_markers_if_nested(&html, true),
        html
    );
    assert_eq!(
        RenderService::strip_residual_markers_if_nested(&html, false),
        "<p></p>"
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
fn restoring_compat_text_resolves_nested_html_markers_and_cleans_up() {
    let mut compat_html = CompatHtmlFragments::new("");
    let mut compat_text = CompatTextFragments::new("");
    let html_marker = compat_html.push_html("<b>nested</b>".to_owned());
    let text_marker = compat_text.push(&format!("x {html_marker} y"));
    let protection = bundle(Vec::new(), compat_html, compat_text);

    let restored = protection.restore_compat_text_with_cleanup(
        &format!(
            "<p>{text_marker} WIKIJUMPWIKIDOTCOMPATHTML{}X</p>",
            "0".repeat(32)
        ),
        |text| {
            RenderService::strip_residual_wikidot_protection_markers(
                &text.replace("nested", "cleaned"),
            )
        },
    );
    assert_eq!(restored, "<p>x <b>cleaned</b> y </p>");
    protection.defuse();
}

#[test]
fn taking_css_modules_restores_their_compat_text_and_cleans_up() {
    let mut compat_text = CompatTextFragments::new("");
    let text_marker = compat_text.push("color: red");
    let mut protection = bundle(
        vec![
            format!(".a {{ {text_marker} }}"),
            ".b { margin: 0 }".to_owned(),
        ],
        CompatHtmlFragments::new(""),
        compat_text,
    );

    let modules = protection.take_css_modules(|text| text.replace("red", "blue"));
    assert_eq!(modules, [".a { color: blue }", ".b { margin: 0 }"]);
    assert_eq!(
        protection.take_css_modules(str::to_owned),
        Vec::<String>::new()
    );
    protection.defuse();
}
