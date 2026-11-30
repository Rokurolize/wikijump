/*
 * tests/content_warning.rs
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

#[macro_use]
mod common;

use self::common::TestRunner;
use deepwell::constants::SYSTEM_USER_ID;
use deepwell::error::prelude::*;
use deepwell::license::License;
use deepwell::services::RequestContext;
use deepwell::services::page::{CreatePage, PageService};
use deepwell::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use deepwell::services::site::{CreateSite, SiteService};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::view::GetPageViewOutput;
use deepwell::types::{PageId, Reference, UserType};
use ftml::layout::Layout;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use str_macro::str;

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);
const PASSWORD: &str = "password-fixture";

fn next_n() -> u64 {
    FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed)
}

async fn create_user(runner: &TestRunner, n: u64, label: &str) -> (String, i64) {
    let name = format!("Content Warning {n} {label}");
    let user = UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: name.clone(),
            email: format!("content-warning-{n}-{label}@email.com"),
            locales: vec![str!("en")],
            password: PASSWORD.to_owned(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("content-warning test user should be created");
    (name, user.user_id)
}

async fn create_site(runner: &TestRunner, n: u64) -> (i64, String) {
    let slug = format!("content-warning-{n}");
    let site = SiteService::create(
        runner.context(),
        CreateSite {
            slug: slug.clone(),
            name: format!("Content warning {n}"),
            tagline: String::new(),
            description: String::new(),
            default_page: None,
            layout: Some(Layout::Wikidot),
            license: License::CcBySa40,
            locale: String::from("en"),
            ip_address: common::IP_ADDRESS,
            access_policy: Default::default(),
        },
        None,
    )
    .await
    .expect("content-warning test site should be created");
    (site.site_id, slug)
}

async fn create_page(
    runner: &TestRunner,
    site_id: i64,
    slug: &str,
    tags: Vec<&str>,
) -> i64 {
    PageService::create(
        runner.context(),
        CreatePage {
            site_id,
            wikitext: format!("Content for {slug}"),
            title: format!("Title {slug}"),
            alt_title: None,
            tags: tags.into_iter().map(str::to_owned).collect(),
            slug: slug.to_owned(),
            layout: Some(Layout::Wikidot),
            revision_comments: String::from("content-warning fixture"),
            user_id: SYSTEM_USER_ID,
            bypass_filter: true,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("content-warning test page should be created")
    .page_id
}

#[tokio::test]
async fn content_warning_preferences_are_private_normalized_and_bounded() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let (_, first_user_id) = create_user(&runner, n, "first").await;
    let (_, second_user_id) = create_user(&runner, n, "second").await;

    let anonymous_error = run_endpoint_err!(runner, user_content_warning_tags_get);
    assert_contains_error!(anonymous_error, ErrorType::NotAuthenticated);

    runner.set_request_context(RequestContext {
        user_id: Some(first_user_id),
        ..Default::default()
    });
    let warn = run_endpoint!(
        runner,
        user_content_warning_tag_set,
        json!({ "tag": " graphic-VIOLENCE ", "mode": "warn" }),
    );
    assert_eq!(warn.tag, "graphic-violence");
    assert_eq!(warn.mode, deepwell::types::UserContentWarningMode::Warn);

    run_endpoint!(
        runner,
        user_content_warning_tag_set,
        json!({ "tag": "nsfw", "mode": "hide" }),
    );
    let preferences = run_endpoint!(runner, user_content_warning_tags_get);
    assert_eq!(preferences.len(), 2);
    assert_eq!(preferences[0].tag, "graphic-violence");
    assert_eq!(preferences[1].tag, "nsfw");

    let updated = run_endpoint!(
        runner,
        user_content_warning_tag_set,
        json!({ "tag": "GRAPHIC-violence", "mode": "hide" }),
    );
    assert_eq!(updated.tag, "graphic-violence");
    assert_eq!(updated.mode, deepwell::types::UserContentWarningMode::Hide);
    assert_eq!(
        run_endpoint!(runner, user_content_warning_tags_get).len(),
        2
    );
    let restored = run_endpoint!(
        runner,
        user_content_warning_tag_set,
        json!({ "tag": "graphic-violence", "mode": "warn" }),
    );
    assert_eq!(restored.mode, deepwell::types::UserContentWarningMode::Warn);

    runner.set_request_context(RequestContext {
        user_id: Some(second_user_id),
        ..Default::default()
    });
    assert!(
        run_endpoint!(runner, user_content_warning_tags_get).is_empty(),
        "one user's private content-warning list must never appear in another user's list"
    );

    runner.set_request_context(RequestContext {
        user_id: Some(first_user_id),
        ..Default::default()
    });
    assert!(run_endpoint!(
        runner,
        user_content_warning_tag_delete,
        json!({ "tag": "NSFW" }),
    ));
    assert!(!run_endpoint!(
        runner,
        user_content_warning_tag_delete,
        json!({ "tag": "missing" }),
    ));

    let invalid = run_endpoint_err!(
        runner,
        user_content_warning_tag_set,
        json!({ "tag": "", "mode": "warn" }),
    );
    assert_contains_error!(invalid, ErrorType::BadRequest);

    runner.teardown().await;
}

#[tokio::test]
async fn content_warning_hide_filters_listings_and_warn_annotates_article_view() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let (site_id, site_slug) = create_site(&runner, n).await;
    let hidden_slug = format!("hidden-{n}");
    let visible_slug = format!("visible-{n}");
    let hidden_page_id = create_page(&runner, site_id, &hidden_slug, vec!["Gore"]).await;
    let visible_page_id =
        create_page(&runner, site_id, &visible_slug, vec!["essay"]).await;
    let (user_name, user_id) = create_user(&runner, n, "viewer").await;
    let (other_user_name, other_user_id) = create_user(&runner, n, "other").await;

    runner.set_request_context(RequestContext {
        user_id: Some(user_id),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        user_content_warning_tag_set,
        json!({ "tag": "gore", "mode": "hide" }),
    );
    run_endpoint!(
        runner,
        user_content_warning_tag_set,
        json!({ "tag": "essay", "mode": "warn" }),
    );

    let hidden_page =
        PageService::get(runner.context(), site_id, Reference::Id(hidden_page_id))
            .await
            .expect("hidden fixture page should load");
    let visible_page =
        PageService::get(runner.context(), site_id, Reference::Id(visible_page_id))
            .await
            .expect("visible fixture page should load");
    let scanned_pages = [&hidden_page, &visible_page]
        .into_iter()
        .map(|page| ViewablePageRef {
            page_id: page.page_id,
            site_id: page.site_id,
            page_category_id: Some(page.page_category_id),
            slug: Some(page.slug.clone()),
        })
        .collect::<Vec<_>>();
    let mut category_permissions = BTreeMap::new();
    let authenticated_decisions = view_decisions_for_scanned_pages(
        runner.context(),
        Some(user_id),
        &scanned_pages,
        &mut category_permissions,
    )
    .await
    .expect("authenticated listing visibility decisions should succeed");
    assert_eq!(
        authenticated_decisions,
        vec![false, true],
        "hidden-tag pages must be filtered only for viewers with a hide preference"
    );

    let mut category_permissions = BTreeMap::new();
    let anonymous_decisions = view_decisions_for_scanned_pages(
        runner.context(),
        None,
        &scanned_pages,
        &mut category_permissions,
    )
    .await
    .expect("anonymous listing visibility decisions should succeed");
    assert_eq!(
        anonymous_decisions,
        vec![true, true],
        "anonymous visitors have no content-warning preferences"
    );
    let mut category_permissions = BTreeMap::new();
    let other_viewer_decisions = view_decisions_for_scanned_pages(
        runner.context(),
        Some(other_user_id),
        &scanned_pages,
        &mut category_permissions,
    )
    .await
    .expect("other viewer listing visibility decisions should succeed");
    assert_eq!(
        other_viewer_decisions,
        vec![true, true],
        "a viewer without the hidden-tag preference must receive the ordinary presentation"
    );

    let login = run_endpoint!(
        runner,
        auth_login,
        json!({
            "name_or_email": user_name,
            "password": PASSWORD,
            "ip_address": common::IP_ADDRESS,
            "user_agent": "content-warning-test",
        }),
    );
    let article = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": login.session_token,
            "route": { "slug": visible_slug, "extra": "" },
            "locales": ["en"],
        }),
    );
    assert!(
        article.article_page_cache_key.is_none(),
        "an authenticated viewer-specific article response must never use the anonymous cache key"
    );
    let GetPageViewOutput::Found {
        content_warning_matches,
        ..
    } = article.page
    else {
        panic!("visible fixture page should be found");
    };
    assert_eq!(
        content_warning_matches.warned_tags,
        vec![String::from("essay")]
    );
    assert!(content_warning_matches.hidden_tags.is_empty());

    let other_login = run_endpoint!(
        runner,
        auth_login,
        json!({
            "name_or_email": other_user_name,
            "password": PASSWORD,
            "ip_address": common::IP_ADDRESS,
            "user_agent": "content-warning-test",
        }),
    );
    let other_article = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": other_login.session_token,
            "route": { "slug": visible_slug, "extra": "" },
            "locales": ["en"],
        }),
    );
    let GetPageViewOutput::Found {
        content_warning_matches,
        ..
    } = other_article.page
    else {
        panic!("other viewer fixture page should be found");
    };
    assert!(
        content_warning_matches.is_empty(),
        "one viewer's warning preference must not contaminate another viewer's rendering"
    );

    let hidden_article = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": login.session_token,
            "route": { "slug": hidden_slug, "extra": "" },
            "locales": ["en"],
        }),
    );
    assert!(
        matches!(hidden_article.page, GetPageViewOutput::Found { .. }),
        "hide mode must not block direct page visits"
    );

    let anonymous_article = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": { "slug": visible_slug, "extra": "" },
            "locales": ["en"],
        }),
    );
    let GetPageViewOutput::Found {
        content_warning_matches,
        ..
    } = anonymous_article.page
    else {
        panic!("anonymous visible fixture page should be found");
    };
    assert!(content_warning_matches.is_empty());

    assert!(run_endpoint!(
        runner,
        user_content_warning_tag_delete,
        json!({ "tag": "gore" }),
    ));
    let mut category_permissions = BTreeMap::new();
    let restored_decisions = view_decisions_for_scanned_pages(
        runner.context(),
        Some(user_id),
        &scanned_pages,
        &mut category_permissions,
    )
    .await
    .expect("restored listing visibility decisions should succeed");
    assert_eq!(
        restored_decisions,
        vec![true, true],
        "removing a hidden-tag preference must restore normal listing presentation"
    );

    assert_ne!(hidden_page_id, visible_page_id);
    runner.teardown().await;
}
