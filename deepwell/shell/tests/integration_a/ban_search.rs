/*
 * tests/integration_a/ban_search.rs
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
use deepwell::error::prelude::*;
use deepwell::models::audit_log::{self, Entity as AuditLog};
use deepwell::services::RequestContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::json;

fn admin_context(runner: &mut TestRunner) {
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
}

async fn create_site(runner: &mut TestRunner, run_id: &str) -> i64 {
    admin_context(runner);
    run_endpoint!(
        runner,
        platform_setting_update,
        json!({
            "registration_challenge_required": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("ban-search-{run_id}"),
            "name": format!("Ban search {run_id}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": null,
            "license": "cc0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .site_id
}

async fn set_ban_search_enabled(runner: &mut TestRunner, site_id: i64, enabled: bool) {
    admin_context(runner);
    let site = run_endpoint!(
        runner,
        site_get,
        json!({
            "site": site_id,
        }),
    )
    .expect("created site should load");
    run_endpoint!(
        runner,
        site_update,
        json!({
            "site": site_id,
            "user_id": ADMIN_USER_ID,
            "expected_settings_revision": site.site.settings_revision,
            "ban_search_enabled": enabled,
            "ip_address": common::IP_ADDRESS,
        }),
    );
}

async fn create_user(
    runner: &mut TestRunner,
    run_id: &str,
    label: &str,
) -> (i64, String) {
    let name = format!("Ban Search {run_id} {label}");
    let output = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": name,
            "email": format!("ban-search-{run_id}-{label}@example.invalid"),
            "locales": ["en"],
            "password": "password-fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let slug = output.slug.clone();
    (output.user_id, slug)
}

async fn lookup_as(
    runner: &mut TestRunner,
    actor_user_id: i64,
    site_id: i64,
    user: &str,
) -> (String, Option<String>) {
    runner.set_request_context(RequestContext {
        user_id: Some(actor_user_id),
        ..Default::default()
    });
    let output = run_endpoint!(
        runner,
        wikidot_ban_search_module,
        json!({
            "site_id": site_id,
            "user": user,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    (output.outcome, output.public_reason)
}

async fn lookup(
    runner: &mut TestRunner,
    site_id: i64,
    user: &str,
) -> (String, Option<String>) {
    lookup_as(runner, ADMIN_USER_ID, site_id, user).await
}

#[tokio::test]
async fn ban_search_defaults_off_and_explicit_optin_enables_exact_lookup() {
    let mut runner = TestRunner::setup().await;
    let run_id = cuid();
    let site_id = create_site(&mut runner, &run_id).await;
    let (target_id, target_slug) = create_user(&mut runner, &run_id, "target").await;
    let (viewer_id, _) = create_user(&mut runner, &run_id, "viewer").await;
    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": target_id,
            "metadata": {
                "banned_until": null,
                "public_reason": "opt-in public copy",
                "private_reason": "opt-in PRIVATE_MUST_NOT_LEAK",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let site = run_endpoint!(
        runner,
        site_get,
        json!({
            "site": site_id,
        }),
    )
    .expect("created site should load");
    assert!(!site.site.ban_search_enabled);
    assert!(!site.settings.ban_search_enabled);

    let column_default_row = runner
        .context()
        .transaction()
        .query_one_raw(Statement::from_string(
            runner.context().transaction().get_database_backend(),
            "SELECT column_default FROM information_schema.columns WHERE table_schema = current_schema() AND table_name = 'site' AND column_name = 'ban_search_enabled'",
        ))
        .await
        .expect("site ban-search default query should succeed")
        .expect("site ban-search column should exist");
    let column_default: String = column_default_row
        .try_get("", "column_default")
        .expect("site ban-search column default should be readable");
    assert_eq!(column_default, "false");

    let (outcome, reason) =
        lookup_as(&mut runner, viewer_id, site_id, &target_slug).await;
    assert_eq!(outcome, "unavailable");
    assert_eq!(reason, None);

    set_ban_search_enabled(&mut runner, site_id, true).await;
    let (outcome, reason) =
        lookup_as(&mut runner, viewer_id, site_id, &target_slug).await;
    assert_eq!(outcome, "banned");
    assert_eq!(reason.as_deref(), Some("opt-in public copy"));
}

#[tokio::test]
async fn ban_search_reports_one_member_guest_or_banned_user() {
    let mut runner = TestRunner::setup().await;
    let run_id = cuid();
    let site_id = create_site(&mut runner, &run_id).await;
    set_ban_search_enabled(&mut runner, site_id, true).await;
    let (member_id, member_slug) = create_user(&mut runner, &run_id, "member").await;
    let (banned_id, banned_slug) = create_user(&mut runner, &run_id, "banned").await;
    let (_, guest_slug) = create_user(&mut runner, &run_id, "guest").await;
    let (unrelated_id, _) = create_user(&mut runner, &run_id, "unrelated").await;

    for user_id in [member_id, banned_id] {
        run_endpoint!(
            runner,
            membership_set,
            json!({
                "site_id": site_id,
                "user_id": user_id,
                "metadata": {"accepted": {"cause": "accepted", "user_id": ADMIN_USER_ID}},
                "created_by": ADMIN_USER_ID,
                "ip_address": common::IP_ADDRESS,
            }),
        );
    }
    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": banned_id,
            "metadata": {
                "banned_until": "2999-01-01",
                "public_reason": "public transparency copy",
                "private_reason": "PRIVATE_MUST_NOT_LEAK",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_eq!(lookup(&mut runner, site_id, &member_slug).await.0, "member");
    assert_eq!(lookup(&mut runner, site_id, &guest_slug).await.0, "guest");
    assert_eq!(
        lookup(&mut runner, site_id, "missing-user-never-exists")
            .await
            .0,
        "guest"
    );
    let (outcome, reason) = lookup(&mut runner, site_id, &banned_slug).await;
    assert_eq!(outcome, "banned");
    assert_eq!(reason.as_deref(), Some("public transparency copy"));

    admin_context(&mut runner);
    let staff_view = run_endpoint!(
        runner,
        site_ban_get,
        json!({"site_id": site_id, "user_id": banned_id}),
    )
    .expect("staff should see the ban detail");
    assert_eq!(
        staff_view.metadata["private_reason"],
        json!("PRIVATE_MUST_NOT_LEAK")
    );

    runner.set_request_context(RequestContext {
        user_id: Some(banned_id),
        ..Default::default()
    });
    let self_view = run_endpoint!(
        runner,
        site_ban_get,
        json!({"site_id": site_id, "user_id": banned_id}),
    )
    .expect("the subject should see their public ban detail");
    let self_wire = serde_json::to_value(&self_view)
        .expect("the self-view response should serialize as RPC output");
    let self_metadata = &self_wire["metadata"];
    assert_eq!(self_metadata["banned_until"], json!("2999-01-01"));
    assert_eq!(
        self_metadata["public_reason"],
        json!("public transparency copy")
    );
    assert_eq!(self_metadata["private_reason"], json!(""));

    runner.set_request_context(RequestContext {
        user_id: Some(unrelated_id),
        ..Default::default()
    });
    let unrelated_error = run_endpoint_err!(
        runner,
        site_ban_get,
        json!({"site_id": site_id, "user_id": banned_id}),
    );
    assert_contains_error!(unrelated_error, ErrorType::PermissionDenied);

    let events = AuditLog::find()
        .filter(audit_log::Column::EventType.eq("ban_search.lookup"))
        .filter(audit_log::Column::SiteId.eq(site_id))
        .order_by_asc(audit_log::Column::EventId)
        .all(runner.context().transaction())
        .await
        .expect("ban-search audit events should query");
    assert_eq!(events.len(), 4);
    assert!(
        events
            .iter()
            .all(|event| event.user_id == Some(ADMIN_USER_ID))
    );
    assert!(events.iter().all(|event| {
        event
            .extra_string_1
            .as_deref()
            .is_some_and(|value| !value.contains("PRIVATE_MUST_NOT_LEAK"))
    }));
    let banned_event = events
        .iter()
        .find(|event| event.extra_string_1.as_deref() == Some("banned"))
        .expect("banned lookup should be audited");
    assert_eq!(banned_event.extra_id_1, Some(banned_id));

    let site_events = AuditLog::find()
        .filter(audit_log::Column::SiteId.eq(site_id))
        .all(runner.context().transaction())
        .await
        .expect("site audit events should query");
    assert!(site_events.iter().all(|event| {
        [
            event.extra_string_1.as_deref(),
            event.extra_string_2.as_deref(),
        ]
        .into_iter()
        .flatten()
        .all(|value| !value.contains("PRIVATE_MUST_NOT_LEAK"))
    }));
}

#[tokio::test]
async fn ban_search_reason_split_migration_maps_legacy_reason_to_private() {
    let mut runner = TestRunner::setup().await;
    let run_id = cuid();
    let site_id = create_site(&mut runner, &run_id).await;
    let (target_id, _) = create_user(&mut runner, &run_id, "migration-target").await;
    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": target_id,
            "metadata": {
                "banned_until": null,
                "public_reason": "",
                "private_reason": "modern copy",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    runner
        .context()
        .transaction()
        .execute_unprepared(
            "UPDATE relation SET metadata = jsonb_build_object('banned_until', metadata->'banned_until', 'reason', 'legacy private copy') WHERE relation_type IN ('ban', 'site-ban')",
        )
        .await
        .expect("legacy ban fixture should be written");

    let migration = include_str!("../../../migrations/20261130060000_ban_search.sql");
    let (_, update) = migration
        .split_once("UPDATE relation")
        .expect("ban-search migration should contain its relation update");
    runner
        .context()
        .transaction()
        .execute_unprepared(&format!("UPDATE relation{update}"))
        .await
        .expect("ban-search relation migration update should apply");

    admin_context(&mut runner);
    let migrated = run_endpoint!(
        runner,
        site_ban_get,
        json!({"site_id": site_id, "user_id": target_id}),
    )
    .expect("migrated ban should remain readable");
    assert_eq!(migrated.metadata["public_reason"], json!(""));
    assert_eq!(
        migrated.metadata["private_reason"],
        json!("legacy private copy")
    );
    assert!(migrated.metadata.get("reason").is_none());
}

#[tokio::test]
async fn ban_search_disable_and_rate_limit_are_server_enforced() {
    let mut runner = TestRunner::setup().await;
    let run_id = cuid();
    let site_id = create_site(&mut runner, &run_id).await;
    let (target_id, slug) = create_user(&mut runner, &run_id, "target").await;
    let (disabled_viewer, _) = create_user(&mut runner, &run_id, "disable-viewer").await;
    let (rate_viewer, _) = create_user(&mut runner, &run_id, "rate-viewer").await;
    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": target_id,
            "metadata": {
                "banned_until": null,
                "public_reason": "disabled-site public copy",
                "private_reason": "disabled-site PRIVATE_MUST_NOT_LEAK",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let site = run_endpoint!(
        runner,
        site_get,
        json!({"site": format!("ban-search-{run_id}")}),
    )
    .expect("created site should load");
    run_endpoint!(
        runner,
        site_update,
        json!({
            "site": site_id,
            "user_id": ADMIN_USER_ID,
            "expected_settings_revision": site.site.settings_revision,
            "ban_search_enabled": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(
        lookup_as(&mut runner, disabled_viewer, site_id, &slug)
            .await
            .0,
        "unavailable"
    );
    admin_context(&mut runner);
    let staff_view = run_endpoint!(
        runner,
        site_ban_get,
        json!({"site_id": site_id, "user_id": target_id}),
    )
    .expect("staff ban detail should remain available while ban search is disabled");
    assert_eq!(
        staff_view.metadata["private_reason"],
        json!("disabled-site PRIVATE_MUST_NOT_LEAK")
    );
    run_endpoint!(
        runner,
        site_update,
        json!({
            "site": site_id,
            "user_id": ADMIN_USER_ID,
            "expected_settings_revision": site.site.settings_revision + 1,
            "ban_search_enabled": true,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let mut outcomes = Vec::new();
    for _ in 0..11 {
        outcomes.push(lookup_as(&mut runner, rate_viewer, site_id, &slug).await.0);
    }
    assert!(outcomes[..10].iter().all(|outcome| outcome == "banned"));
    assert_eq!(outcomes[10], "rate_limited");
}

#[tokio::test]
async fn ban_search_rejects_anonymous_and_multi_user_shaped_input_before_lookup() {
    let mut runner = TestRunner::setup().await;
    let run_id = cuid();
    let site_id = create_site(&mut runner, &run_id).await;
    let (_, slug) = create_user(&mut runner, &run_id, "target").await;

    runner.set_request_context(RequestContext::default());
    let anonymous = run_endpoint_err!(
        runner,
        wikidot_ban_search_module,
        json!({
            "site_id": site_id,
            "user": slug,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(anonymous, ErrorType::NotAuthenticated);

    admin_context(&mut runner);
    let oversized = "x".repeat(129);
    for user in [
        "",
        "two words",
        "one,two",
        "wild*",
        "wild?",
        oversized.as_str(),
    ] {
        let error = run_endpoint_err!(
            runner,
            wikidot_ban_search_module,
            json!({
                "site_id": site_id,
                "user": user,
                "ip_address": common::IP_ADDRESS,
            }),
        );
        assert_contains_error!(error, ErrorType::BadRequest);
    }

    let audit_count = AuditLog::find()
        .filter(audit_log::Column::EventType.eq("ban_search.lookup"))
        .filter(audit_log::Column::SiteId.eq(site_id))
        .all(runner.context().transaction())
        .await
        .expect("ban-search audit events should query")
        .len();
    assert_eq!(audit_count, 0);
}

#[tokio::test]
async fn ban_search_module_renders_a_static_lookup_form_without_user_state() {
    let mut runner = TestRunner::setup().await;
    let run_id = cuid();
    let site_id = create_site(&mut runner, &run_id).await;
    admin_context(&mut runner);
    let slug = format!("ban-search-module-{run_id}");
    run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": "Before\n[[module BanSearch user=\"prefilled-user\"]]\nAfter",
            "title": "BanSearch fixture",
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "create BanSearch fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let output: deepwell::services::view::GetArticleViewOutput = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": slug, "extra": ""},
            "locales": ["en-US", "en"],
        }),
    );
    let body = match output.page {
        deepwell::services::view::GetPageViewOutput::Found {
            compiled_body_html, ..
        } => compiled_body_html,
        other => panic!("expected a found BanSearch article, got {other:?}"),
    };
    assert!(body.contains(r#"class="ban-search-module""#), "{body}");
    assert!(
        body.contains(r#"name="moduleName" value="moderation/BanSearchModule""#),
        "{body}"
    );
    assert!(
        body.contains(r#"name="user" value="prefilled-user""#),
        "{body}"
    );
    assert!(!body.contains("PRIVATE_MUST_NOT_LEAK"), "{body}");
}

#[tokio::test]
async fn ban_search_module_preview_and_malformed_shapes_fail_closed() {
    let mut runner = TestRunner::setup().await;
    let run_id = cuid();
    let site_id = create_site(&mut runner, &run_id).await;
    admin_context(&mut runner);
    let valid = "Before\n[[module BanSearch user=\"prefilled-user\"]]\nAfter";

    let preview = run_endpoint!(
        runner,
        wikidot_page_preview,
        json!({
            "site_id": site_id,
            "title": "BanSearch preview",
            "wikitext": valid,
        }),
    );
    assert!(
        preview.body.contains(r#"class="ban-search-module""#),
        "{}",
        preview.body
    );

    let syntax = run_endpoint!(
        runner,
        wikidot_page_preview,
        json!({
            "site_id": site_id,
            "title": "BanSearch syntax preview",
            "wikitext": valid,
            "syntax_only": true,
        }),
    );
    assert!(
        syntax.body.contains("[[module BanSearch"),
        "{}",
        syntax.body
    );
    assert!(
        !syntax.body.contains("ban-search-module"),
        "{}",
        syntax.body
    );

    for malformed in [
        "before [[module BanSearch]] after",
        "[[module BanSearch user='single-quoted']]",
        "[[module BanSearch unexpected=\"yes\"]]",
        "[[module BanSearch user=\"one\" user=\"two\"]]",
        "[[module BanSearch]]\nbody\n[[/module]]",
    ] {
        let preview = run_endpoint!(
            runner,
            wikidot_page_preview,
            json!({
                "site_id": site_id,
                "title": "BanSearch malformed preview",
                "wikitext": malformed,
            }),
        );
        assert!(
            !preview.body.contains("ban-search-module"),
            "{}",
            preview.body
        );
    }
}
