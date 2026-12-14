/*
 * tests/integration_b/logged_out_module.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use crate::common;

use crate::common::TestRunner;
use cuid2::cuid;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::services::RequestContext;
use deepwell::services::session::{CreateSession, SessionService};
use deepwell::services::view::{GetArticleViewOutput, GetPageViewOutput};
use deepwell::types::Reference;
use sea_orm::{ConnectionTrait, Statement, Value};
use serde_json::json;
use std::borrow::Cow;

const SECRET: &str = "ANON_ONLY_SECRET_7f3c1d";

fn mutation_context(runner: &mut TestRunner, site_id: i64, slug: &str) {
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: Some(Reference::Slug(Cow::Owned(slug.to_owned()))),
        ..Default::default()
    });
}

fn view_context(runner: &mut TestRunner, site_id: i64) {
    runner.set_request_context(RequestContext {
        site_id: Some(site_id),
        ..Default::default()
    });
}

fn source(label: &str) -> String {
    format!(
        "BEFORE_{label}\n[[module LoggedOut]]\n{SECRET}_{label} **bold**\n[[/module]]\nAFTER_{label}"
    )
}

async fn create_fixture_page(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    label: &str,
) {
    mutation_context(runner, site_id, slug);
    run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": source(label),
            "title": format!("LoggedOut fixture {label}"),
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "create LoggedOut fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let page =
        run_endpoint!(runner, page_get, json!({"site_id": site_id, "page": slug}),)
            .expect("LoggedOut fixture should exist");
    runner
        .context()
        .transaction()
        .execute_raw(Statement::from_sql_and_values(
            runner.context().transaction().get_database_backend(),
            "UPDATE page SET from_wikidot = TRUE WHERE page_id = $1",
            [Value::from(page.page_id)],
        ))
        .await
        .expect("LoggedOut fixture should become cache-eligible imported content");
}

async fn article(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    session_token: Option<&str>,
) -> (String, Option<String>) {
    view_context(runner, site_id);
    let output: GetArticleViewOutput = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": session_token,
            "route": {"slug": slug, "extra": ""},
            "locales": ["en-US", "en"],
        }),
    );
    let body = match output.page {
        GetPageViewOutput::Found {
            compiled_body_html, ..
        } => compiled_body_html,
        other => panic!("expected a found LoggedOut article for {slug}, got {other:?}"),
    };
    (body, output.article_page_cache_key)
}

async fn expect_pair(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    label: &str,
    session_token: Option<&str>,
    visible: bool,
) {
    for round in 1..=2 {
        let (body, cache_key) = article(runner, site_id, slug, session_token).await;
        assert_eq!(
            cache_key, None,
            "LoggedOut output must never enter the shared article cache"
        );
        assert_eq!(
            body.contains(&format!("{SECRET}_{label}")),
            visible,
            "round {round} visibility mismatch for {slug}:\n{body}",
        );
        assert!(body.contains(&format!("BEFORE_{label}")), "{body}");
        assert!(body.contains(&format!("AFTER_{label}")), "{body}");
    }
}

#[tokio::test]
async fn logged_out_module_is_viewer_safe_in_both_cache_orders() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scpaiueouiuiuiui"}))
        .expect("editable local site should exist")
        .site;
    let site_id = site.site_id;
    let run_id = cuid();
    let anonymous_first_slug = format!("loggedout-anon-first-{run_id}");
    let authenticated_first_slug = format!("loggedout-auth-first-{run_id}");
    create_fixture_page(&mut runner, site_id, &anonymous_first_slug, "ANONFIRST").await;
    create_fixture_page(&mut runner, site_id, &authenticated_first_slug, "AUTHFIRST")
        .await;

    for slug in [&anonymous_first_slug, &authenticated_first_slug] {
        let stored = run_endpoint!(
            runner,
            page_get,
            json!({"site_id": site_id, "page": slug, "details": {"compiled": true}}),
        )
        .expect("fixture should load");
        let stored_html = stored
            .compiled_body_html
            .expect("compiled fixture HTML should be present");
        assert!(
            !stored_html.contains(SECRET),
            "stored HTML must not bake in anonymous-only content: {stored_html}"
        );
    }

    let session_token = SessionService::create(
        runner.context(),
        CreateSession {
            user_id: ADMIN_USER_ID,
            ip_address: common::IP_ADDRESS,
            user_agent: "LoggedOut module integration test".to_owned(),
            restricted: false,
        },
    )
    .await
    .expect("fixture session should be created");

    expect_pair(
        &mut runner,
        site_id,
        &anonymous_first_slug,
        "ANONFIRST",
        None,
        true,
    )
    .await;
    expect_pair(
        &mut runner,
        site_id,
        &anonymous_first_slug,
        "ANONFIRST",
        Some(&session_token),
        false,
    )
    .await;
    expect_pair(
        &mut runner,
        site_id,
        &authenticated_first_slug,
        "AUTHFIRST",
        Some(&session_token),
        false,
    )
    .await;
    expect_pair(
        &mut runner,
        site_id,
        &authenticated_first_slug,
        "AUTHFIRST",
        None,
        true,
    )
    .await;
}

#[tokio::test]
async fn logged_out_module_preview_and_malformed_shapes_fail_closed() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scpaiueouiuiuiui"}))
        .expect("editable local site should exist")
        .site;
    let site_id = site.site_id;
    let valid = "[[module LoggedOut]]\nPREVIEW_SECRET\n[[/module]]";

    runner.set_request_context(RequestContext {
        site_id: Some(site_id),
        user_id: None,
        ..Default::default()
    });
    let anonymous = run_endpoint!(
        runner,
        wikidot_page_preview,
        json!({"site_id": site_id, "title": "LoggedOut preview", "wikitext": valid}),
    );
    assert!(
        anonymous.body.contains("PREVIEW_SECRET"),
        "{}",
        anonymous.body
    );

    runner.set_request_context(RequestContext {
        site_id: Some(site_id),
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let authenticated = run_endpoint!(
        runner,
        wikidot_page_preview,
        json!({"site_id": site_id, "title": "LoggedOut preview", "wikitext": valid}),
    );
    assert!(
        !authenticated.body.contains("PREVIEW_SECRET"),
        "{}",
        authenticated.body
    );

    for malformed in [
        "[[module LoggedOut]]\nMALFORMED_SECRET\n",
        "[[module LoggedOut unexpected=\"yes\"]]\nMALFORMED_SECRET\n[[/module]]",
    ] {
        let preview = run_endpoint!(
            runner,
            wikidot_page_preview,
            json!({"site_id": site_id, "title": "LoggedOut malformed preview", "wikitext": malformed}),
        );
        assert!(
            !preview.body.contains("MALFORMED_SECRET"),
            "{}",
            preview.body
        );
        assert!(preview.body.contains("No such module"), "{}", preview.body);
        assert!(!preview.body.contains("TODO: module"), "{}", preview.body);
    }

    let syntax = run_endpoint!(
        runner,
        wikidot_page_preview,
        json!({
            "site_id": site_id,
            "title": "LoggedOut syntax preview",
            "wikitext": valid,
            "syntax_only": true,
        }),
    );
    assert!(
        syntax.body.contains("[[module LoggedOut]]"),
        "{}",
        syntax.body
    );
    assert!(
        !syntax.body.contains("<p>PREVIEW_SECRET</p>"),
        "{}",
        syntax.body
    );
}
