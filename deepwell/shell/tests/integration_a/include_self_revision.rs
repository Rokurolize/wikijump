/*
 * tests/integration_a/include_self_revision.rs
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

use crate::common;

use crate::common::TestRunner;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::models::page::Entity as PageTable;
use deepwell::services::page::CreatePageOutput;
use deepwell::services::view::{GetPageView, GetPageViewOutput, PageRoute};
use deepwell::services::{PageRevisionService, RequestContext, ViewService};
use sea_orm::{ActiveModelTrait, EntityTrait, IntoActiveModel, Set};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

async fn setup_runner() -> (TestRunner, i64) {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        ..Default::default()
    });
    (runner, site_id)
}

async fn create_page(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    wikitext: String,
) -> CreatePageOutput {
    run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": wikitext,
            "title": format!("Self include revision fixture {slug}"),
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "create self include revision fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    )
}

async fn edit_page(
    runner: &mut TestRunner,
    site_id: i64,
    page_id: i64,
    revision_id: i64,
    wikitext: String,
) {
    let lease =
        common::acquire_page_edit_lease(runner, site_id, &json!(page_id), ADMIN_USER_ID)
            .await;
    let output = run_endpoint!(
        runner,
        page_edit,
        json!({
            "lease": lease,
            "site_id": site_id,
            "page": page_id,
            "last_revision_id": revision_id,
            "revision_comments": "edit self include revision fixture",
            "user_id": ADMIN_USER_ID,
            "wikitext": wikitext,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(output.is_some(), "the edit should create a revision");
}

async fn compiled_body(runner: &mut TestRunner, site_id: i64, slug: &str) -> String {
    run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": site_id,
            "page": slug,
            "details": {"compiled": true},
        }),
    )
    .expect("the saved page should exist")
    .compiled_body_html
    .expect("the saved page should have compiled body HTML")
}

#[tokio::test]
async fn self_include_edit_uses_the_revision_being_saved_at_every_depth() {
    let n = FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let (mut runner, site_id) = setup_runner().await;
    let slug = format!("selfinc-save-{n}");
    let canary_a = format!("SELFINC-CANARY-A-{n}");
    let canary_b = format!("SELFINC-CANARY-B-{n}");

    let created = create_page(
        &mut runner,
        site_id,
        &slug,
        format!("{canary_a}\n[[include {slug}]]\n"),
    )
    .await;
    edit_page(
        &mut runner,
        site_id,
        created.page_id,
        created.revision_id,
        format!("{canary_b}\n[[include {slug}]]\n"),
    )
    .await;

    let html = compiled_body(&mut runner, site_id, &slug).await;
    assert_eq!(
        html.matches(&canary_b).count(),
        11,
        "the outer page and ten included copies should all render the new canary: {html}",
    );
    assert_eq!(
        html.matches(&canary_a).count(),
        0,
        "the previous revision canary should be absent: {html}",
    );
}

#[tokio::test]
async fn parameterized_self_include_edit_uses_the_new_value_at_every_depth() {
    let n = FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let (mut runner, site_id) = setup_runner().await;
    let slug = format!("selfinc-param-save-{n}");
    let value_a = format!("SELFPARAM-A-{n}");
    let value_b = format!("SELFPARAM-B-{n}");

    let created = create_page(
        &mut runner,
        site_id,
        &slug,
        format!("VALUE-[{{$token}}]\n[[include {slug} | token={value_a}]]\n"),
    )
    .await;
    edit_page(
        &mut runner,
        site_id,
        created.page_id,
        created.revision_id,
        format!("VALUE-[{{$token}}]\n[[include {slug} | token={value_b}]]\n"),
    )
    .await;

    let html = compiled_body(&mut runner, site_id, &slug).await;
    assert_eq!(
        html.matches(&format!("VALUE-[{value_b}]")).count(),
        10,
        "every included copy should substitute the new parameter value: {html}",
    );
    assert_eq!(
        html.matches(&format!("VALUE-[{value_a}]")).count(),
        0,
        "the previous parameter value should be absent: {html}",
    );
}

async fn native_consumer(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    source: String,
) -> i64 {
    let page = create_page(runner, site_id, slug, "Initial version".into()).await;
    run_endpoint!(
        runner,
        page_set_layout,
        json!({
            "site_id": site_id,
            "page_id": page.page_id,
            "layout": "wikijump",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    edit_page(runner, site_id, page.page_id, page.revision_id, source).await;
    page.page_id
}

#[tokio::test]
async fn pinned_includes_distinguish_old_latest_missing_and_nested_sources() {
    let (mut runner, site_id) = setup_runner().await;
    let target = create_page(
        &mut runner,
        site_id,
        "pin-target",
        "FIRST-{$rev}-{$revision}".into(),
    )
    .await;
    edit_page(
        &mut runner,
        site_id,
        target.page_id,
        target.revision_id,
        "SECOND-{$rev}-{$revision}".into(),
    )
    .await;
    let wrapper = create_page(
        &mut runner,
        site_id,
        "pin-wrapper",
        "[[include pin-target@rev=0 |rev=inner|revision={$label}]]".into(),
    )
    .await;
    edit_page(
        &mut runner,
        site_id,
        wrapper.page_id,
        wrapper.revision_id,
        "WRONG-WRAPPER".into(),
    )
    .await;
    native_consumer(
        &mut runner,
        site_id,
        "pin-mixed",
        concat!(
            "[[include pin-target |rev=latest|revision=ordinary]]\n",
            "[[include pin-target@rev=0 |rev=old|revision=zero]]\n",
            "[[include pin-target@rev=42]]\n",
            "[[include pin-target@rev=1 |rev=new|revision=one]]\n",
            "[[include pin-wrapper@rev=0 |label=forwarded]]\n",
            "[[include pin-target@rev=0 |rev=old|revision=zero]]\n",
            "[[include pin-mixed@rev=0]]",
        )
        .into(),
    )
    .await;
    let html = compiled_body(&mut runner, site_id, "pin-mixed").await;
    assert_eq!(html.matches("FIRST-old-zero").count(), 2, "{html}");
    for expected in [
        "SECOND-latest-ordinary",
        "SECOND-new-one",
        "FIRST-inner-forwarded",
        "Included revision 42 is unavailable.",
        "Initial version",
    ] {
        assert_eq!(html.matches(expected).count(), 1, "{html}");
    }
    assert_eq!(html.matches("SECOND-").count(), 2, "{html}");
    assert!(!html.contains("WRONG-WRAPPER"), "{html}");
}

#[tokio::test]
async fn pinned_includes_deny_hidden_revisions_and_restricted_pages_even_for_admin() {
    let (mut runner, site_id) = setup_runner().await;
    let target = create_page(
        &mut runner,
        site_id,
        "pin-private",
        "HISTORY-CONTENT".into(),
    )
    .await;
    edit_page(
        &mut runner,
        site_id,
        target.page_id,
        target.revision_id,
        "CURRENT-CONTENT".into(),
    )
    .await;
    let consumer = native_consumer(
        &mut runner,
        site_id,
        "pin-reader",
        "[[include pin-private@rev=0]]".into(),
    )
    .await;
    let stored = compiled_body(&mut runner, site_id, "pin-reader").await;
    assert!(stored.contains("HISTORY-CONTENT"), "{stored}");
    let revision = PageRevisionService::get_latest(runner.context(), site_id, consumer)
        .await
        .unwrap();
    for (hidden, source, history, visible) in [
        (vec!["wikitext"], false, false, false),
        (vec!["compiled"], false, false, false),
        (vec!["comments"], false, false, true),
        (vec![], false, true, false),
        (vec![], true, false, false),
        (vec![], false, false, true),
    ] {
        run_endpoint!(
            runner,
            page_revision_edit,
            json!({
                "site_id": site_id, "page_id": target.page_id, "revision_id": target.revision_id,
                "hidden": hidden, "user_id": ADMIN_USER_ID, "ip_address": common::IP_ADDRESS,
            })
        );
        run_endpoint!(
            runner,
            page_set_restrictions,
            json!({
                "site_id": site_id, "page_id": target.page_id, "source_restricted": source,
                "history_restricted": history, "user_id": ADMIN_USER_ID, "ip_address": common::IP_ADDRESS,
            })
        );
        let html = ViewService::viewer_safe_compiled_body(
            runner.context(),
            site_id,
            consumer,
            &revision,
            None,
            None,
            stored.clone(),
        )
        .await
        .unwrap();
        assert_eq!(html.contains("HISTORY-CONTENT"), visible, "{html}");
        assert_eq!(
            html.contains("Included revision 0 is unavailable."),
            !visible,
            "{html}"
        );
        assert!(!html.contains("CURRENT-CONTENT"), "{html}");
    }
}

#[tokio::test]
async fn pinned_includes_do_not_expose_private_or_deleted_pages() {
    let (mut runner, site_id) = setup_runner().await;
    let private =
        create_page(&mut runner, site_id, "pin-staff", "STAFF-CONTENT".into()).await;
    let deleted = create_page(
        &mut runner,
        site_id,
        "pin-deleted",
        "DELETED-CONTENT".into(),
    )
    .await;
    run_endpoint!(
        runner,
        page_set_visibility_policy,
        json!({
            "site_id": site_id, "page_id": private.page_id, "visibility_policy": "staff-only",
            "user_id": ADMIN_USER_ID, "ip_address": common::IP_ADDRESS,
        })
    );
    run_endpoint!(
        runner,
        page_delete,
        json!({
            "site_id": site_id, "page": deleted.page_id, "last_revision_id": deleted.revision_id,
            "revision_comments": "remove", "user_id": ADMIN_USER_ID, "ip_address": common::IP_ADDRESS,
        })
    );
    native_consumer(
        &mut runner,
        site_id,
        "pin-unavailable",
        concat!(
            "[[include pin-staff@rev=0]]\n",
            "[[include pin-deleted@rev=0]]\n",
            "[[include pin-absent@rev=0]]",
        )
        .into(),
    )
    .await;
    let html = compiled_body(&mut runner, site_id, "pin-unavailable").await;
    assert_eq!(
        html.matches("Included revision 0 is unavailable.").count(),
        3,
        "{html}"
    );
    assert!(
        !html.contains("STAFF-CONTENT") && !html.contains("DELETED-CONTENT"),
        "{html}"
    );
}

async fn mark_page_from_wikidot(runner: &TestRunner, page_id: i64) {
    let page = PageTable::find_by_id(page_id)
        .one(runner.context().transaction())
        .await
        .expect("page lookup should succeed")
        .expect("page row should exist");
    let mut active = page.into_active_model();
    active.from_wikidot = Set(true);
    active
        .update(runner.context().transaction())
        .await
        .expect("page should be marked from_wikidot");
}

async fn view_pinned_page(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
) -> (String, String, Vec<String>) {
    runner.set_request_context(RequestContext {
        user_id: None,
        site_id: Some(site_id),
        ..Default::default()
    });
    let output = ViewService::page(
        runner.context(),
        GetPageView {
            site_id,
            session_token: None,
            route: Some(PageRoute {
                slug: slug.to_owned(),
                extra: String::new(),
            }),
            locales: vec!["en".to_owned()],
        },
    )
    .await
    .expect("page view should succeed");
    let GetPageViewOutput::Found {
        compiled_top_bar_html,
        compiled_side_bar_html,
        compiled_body_styles,
        ..
    } = output
    else {
        panic!("expected Found page view, got {output:?}");
    };
    (
        compiled_top_bar_html.unwrap(),
        compiled_side_bar_html.unwrap(),
        compiled_body_styles,
    )
}

#[tokio::test]
async fn wikidot_nav_disallows_direct_and_nested_pins_on_native_pages() {
    let n = FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let (mut runner, site_id) = setup_runner().await;
    let canary = format!("NAV-PIN-CANARY-{n}");
    let target_slug = format!("pin-nav-target-{n}");
    let nav_slug = format!("pin-nav-top-{n}");
    let viewer_slug = format!("pin-nav-viewer-{n}");

    let target = create_page(
        &mut runner,
        site_id,
        &target_slug,
        format!("{canary}\n[[module CSS]]\n.pin-private {{ color: red; }}\n[[/module]]"),
    )
    .await;
    edit_page(
        &mut runner,
        site_id,
        target.page_id,
        target.revision_id,
        format!("CURRENT-VERSION-{n}"),
    )
    .await;

    let side_slug = format!("pin-nav-side-{n}");
    create_page(&mut runner, site_id, &nav_slug,
        format!("TOP-{n}\n[[include {target_slug}@rev=0]]\n[[module CSS]]\n.nav-public {{ color: blue; }}\n[[/module]]")).await;
    create_page(
        &mut runner,
        site_id,
        &side_slug,
        format!("SIDE-{n}\n[[include {nav_slug}]]"),
    )
    .await;
    let site_before = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let original_revision = site_before.site.settings_revision;
    run_endpoint!(
        runner,
        site_update,
        json!({
            "site": site_id,
            "user_id": ADMIN_USER_ID,
            "expected_settings_revision": original_revision,
            "top_bar_page": nav_slug, "side_bar_page": side_slug,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    native_consumer(
        &mut runner,
        site_id,
        &viewer_slug,
        format!("Viewer body {n}.\n[[include {target_slug}@rev=0]]"),
    )
    .await;
    let before = view_pinned_page(&mut runner, site_id, &viewer_slug).await;

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        page_revision_edit,
        json!({
            "site_id": site_id, "page_id": target.page_id, "revision_id": target.revision_id,
            "hidden": ["wikitext"], "user_id": ADMIN_USER_ID, "ip_address": common::IP_ADDRESS,
        })
    );
    let after = view_pinned_page(&mut runner, site_id, &viewer_slug).await;
    for (top, side, styles) in [&before, &after] {
        assert!(top.contains(&format!("TOP-{n}")), "{top}");
        assert!(
            side.contains(&format!("SIDE-{n}")) && side.contains(&format!("TOP-{n}")),
            "{side}"
        );
        assert!(
            !top.contains(&canary) && !side.contains(&canary),
            "{top} {side}"
        );
        assert!(styles.join("").contains(".nav-public"), "{styles:?}");
    }
    assert!(before.2.join("").contains(".pin-private"), "{before:?}");
    assert!(!after.2.join("").contains(".pin-private"), "{after:?}");
}

#[tokio::test]
async fn pinned_include_page_is_excluded_from_article_cache_and_hide_bumps_consumer_fence()
 {
    let n = FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let (mut runner, site_id) = setup_runner().await;
    let canary = format!("CACHE-PIN-CANARY-{n}");
    let target_slug = format!("pin-cache-target-{n}");
    let consumer_slug = format!("pin-cache-reader-{n}");
    let control_slug = format!("pin-cache-control-{n}");

    let target = create_page(&mut runner, site_id, &target_slug, canary.clone()).await;
    edit_page(
        &mut runner,
        site_id,
        target.page_id,
        target.revision_id,
        format!("CURRENT-VERSION-{n}"),
    )
    .await;
    let consumer_id = native_consumer(
        &mut runner,
        site_id,
        &consumer_slug,
        format!("[[include {target_slug}@rev=0]]"),
    )
    .await;
    let nested_slug = format!("pin-cache-nested-{n}");
    let nested_id = native_consumer(
        &mut runner,
        site_id,
        &nested_slug,
        format!("[[include {consumer_slug}]]"),
    )
    .await;
    mark_page_from_wikidot(&runner, nested_id).await;
    let control = create_page(
        &mut runner,
        site_id,
        &control_slug,
        "Cache-safe control body.".into(),
    )
    .await;
    mark_page_from_wikidot(&runner, consumer_id).await;
    mark_page_from_wikidot(&runner, control.page_id).await;

    async fn cache_key(
        runner: &mut TestRunner,
        site_id: i64,
        slug: &str,
    ) -> Option<String> {
        runner.set_request_context(RequestContext {
            user_id: None,
            site_id: Some(site_id),
            ..Default::default()
        });
        ViewService::article_cache_metadata(
            runner.context(),
            GetPageView {
                site_id,
                session_token: None,
                route: Some(PageRoute {
                    slug: slug.to_owned(),
                    extra: String::new(),
                }),
                locales: vec!["en".to_owned()],
            },
        )
        .await
        .expect("article cache metadata should succeed")
        .article_page_cache_key
    }

    assert!(
        cache_key(&mut runner, site_id, &nested_slug)
            .await
            .is_none()
    );
    let control_key = cache_key(&mut runner, site_id, &control_slug).await;
    let consumer_key = cache_key(&mut runner, site_id, &consumer_slug).await;

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        ..Default::default()
    });
    runner
        .context()
        .drain_post_commit_actions()
        .expect("post-commit actions should drain");
    run_endpoint!(
        runner,
        page_revision_edit,
        json!({
            "site_id": site_id, "page_id": target.page_id, "revision_id": target.revision_id,
            "hidden": ["wikitext"], "user_id": ADMIN_USER_ID, "ip_address": common::IP_ADDRESS,
        })
    );
    let queued_after_hide = runner
        .context()
        .drain_post_commit_actions()
        .expect("post-commit actions should drain");

    assert!(
        control_key.is_some(),
        "cache-safe control page must remain article-cache eligible",
    );
    assert_eq!(
        consumer_key, None,
        "page with a revision-pinned include must not be article-cache eligible",
    );
    assert!(queued_after_hide.invalidates_public_content(site_id));
}
