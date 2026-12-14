/*
 * tests/integration_a/filter.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::common;

use crate::common::TestRunner;
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::error::prelude::*;
use deepwell::models::audit_log::{Column as AuditLogColumn, Entity as AuditLog};
use deepwell::models::site::{Column as SiteColumn, Entity as Site};
use deepwell::services::RequestContext;
use deepwell::services::audit::ObjectScope;
use deepwell::services::filter::{
    CreateFilter, FilterClass, FilterService, FilterType, UpdateFilter,
};
use deepwell::services::permission::PermissionService;
use deepwell::services::role::{
    GrantUserRoleInput, InternalCreateRoleInput, RoleService, UpdateRolePermissionsInput,
};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::{Action, Permission, Reference, Resource, UserType};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use str_macro::str;

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_n() -> u64 {
    FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed)
}

async fn create_filter_test_user(runner: &TestRunner, label: &str) -> i64 {
    let n = next_n();
    UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Filter Test {n} {label}"),
            email: format!("filter-test-{n}-{label}@example.invalid"),
            locales: vec![str!("en")],
            password: String::from("filter-test-password"),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("filter test user should be created")
    .user_id
}

async fn grant_permissions(
    runner: &TestRunner,
    site_id: i64,
    user_id: i64,
    permissions: Vec<Permission<'static>>,
) {
    let ctx = runner.context();
    let n = next_n();
    let role_id = RoleService::create(
        ctx,
        InternalCreateRoleInput {
            site_id,
            name: format!("Filter Test Role {n}"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("filter test role should be created")
    .role_id;
    PermissionService::update_permissions_for_role(
        ctx,
        UpdateRolePermissionsInput {
            site_id,
            role_reference: Reference::Id(role_id),
            expected_role_revision: 0,
            new_permissions: permissions,
            cascade_removals: false,
            updating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("filter test role permissions should be set");
    RoleService::grant_role_to_user(
        ctx,
        GrantUserRoleInput {
            site_id,
            user_id,
            role_id,
            assigning_user_id: SYSTEM_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("filter test role should be granted");
}

fn actor_context(user_id: i64) -> RequestContext {
    RequestContext {
        user_id: Some(user_id),
        ..Default::default()
    }
}

fn page_filter(regex: &str, description: &str) -> CreateFilter {
    CreateFilter {
        affects_user: false,
        affects_email: false,
        affects_page: true,
        affects_file: false,
        affects_forum: false,
        affects_message: false,
        match_kind: deepwell::types::FilterMatchKind::Regex,
        severity: deepwell::types::FilterSeverity::Block,
        public_reason: None,
        case_sensitive: false,
        regex: regex.to_owned(),
        description: description.to_owned(),
    }
}

#[tokio::test]
async fn filter_service_enforces_scope_conflicts_deletion_and_audit_contracts() {
    let runner = TestRunner::setup().await;
    let ctx = runner.context();
    let site_id = Site::find()
        .order_by_asc(SiteColumn::SiteId)
        .one(ctx.transaction())
        .await
        .expect("seed site lookup should succeed")
        .expect("integration seed should contain a site")
        .site_id;

    let platform = FilterService::create(
        ctx,
        None,
        page_filter("quality-needle-1990", "platform quality audit filter"),
    )
    .await
    .expect("platform filter should be created");
    assert_eq!(platform.regex, "(?i)quality-needle-1990");

    let site = FilterService::create(
        ctx,
        Some(site_id),
        page_filter("site-quality-needle-1990", "site quality audit filter"),
    )
    .await
    .expect("site filter should be created");
    assert_eq!(site.site_id, Some(site_id));

    let duplicate = FilterService::create(
        ctx,
        None,
        page_filter("quality-needle-1990", "duplicate platform filter"),
    )
    .await
    .expect_err("duplicate extant filter should be rejected");
    assert_contains_error!(duplicate, ErrorType::FilterExists);

    let platform_only = FilterService::get_all(
        ctx,
        FilterClass::Platform,
        Some(FilterType::Page),
        Some(false),
    )
    .await
    .expect("platform filter query should succeed");
    assert!(
        platform_only
            .iter()
            .any(|filter| filter.filter_id == platform.filter_id)
    );
    assert!(
        !platform_only
            .iter()
            .any(|filter| filter.filter_id == site.filter_id)
    );

    let site_only = FilterService::get_all(
        ctx,
        FilterClass::Site(site_id),
        Some(FilterType::Page),
        Some(false),
    )
    .await
    .expect("site filter query should succeed");
    assert!(
        !site_only
            .iter()
            .any(|filter| filter.filter_id == platform.filter_id)
    );
    assert!(
        site_only
            .iter()
            .any(|filter| filter.filter_id == site.filter_id)
    );

    let combined = FilterService::get_all(
        ctx,
        FilterClass::PlatformAndSite(site_id),
        Some(FilterType::Page),
        Some(false),
    )
    .await
    .expect("combined filter query should succeed");
    assert!(
        combined
            .iter()
            .any(|filter| filter.filter_id == platform.filter_id)
    );
    assert!(
        combined
            .iter()
            .any(|filter| filter.filter_id == site.filter_id)
    );

    let matcher =
        FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Page)
            .await
            .expect("platform matcher should build");
    matcher
        .verify(
            ctx,
            "title",
            "ordinary page title",
            ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect("unmatched content should pass the filter");
    let violation = matcher
        .verify(
            ctx,
            "title",
            "QUALITY-NEEDLE-1990 in mixed case",
            ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect_err("case-insensitive platform filter should reject a match");
    assert_contains_error!(violation, ErrorType::FilterViolation { .. });

    FilterService::delete(ctx, platform.filter_id)
        .await
        .expect("platform filter should delete");
    let extant = FilterService::get_all(
        ctx,
        FilterClass::Platform,
        Some(FilterType::Page),
        Some(false),
    )
    .await
    .expect("extant filter query should succeed");
    assert!(
        !extant
            .iter()
            .any(|filter| filter.filter_id == platform.filter_id)
    );
    let deleted = FilterService::get_all(
        ctx,
        FilterClass::Platform,
        Some(FilterType::Page),
        Some(true),
    )
    .await
    .expect("deleted filter query should succeed");
    assert!(
        deleted
            .iter()
            .any(|filter| filter.filter_id == platform.filter_id)
    );

    let matcher_after_delete =
        FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Page)
            .await
            .expect("matcher after deletion should build");
    matcher_after_delete
        .verify(
            ctx,
            "title",
            "QUALITY-NEEDLE-1990 in mixed case",
            ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect("deleted filters must not be enforced");

    let restored = FilterService::restore(ctx, platform.filter_id)
        .await
        .expect("deleted filter should restore");
    assert_eq!(restored.deleted_at, None);
    let matcher_after_restore =
        FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Page)
            .await
            .expect("matcher after restore should build");
    let violation = matcher_after_restore
        .verify(
            ctx,
            "title",
            "quality-needle-1990 again",
            ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect_err("restored filter should be enforced again");
    assert_contains_error!(violation, ErrorType::FilterViolation { .. });
}

#[tokio::test]
async fn filter_service_validates_updates_paginates_and_uses_file_type() {
    let runner = TestRunner::setup().await;
    let ctx = runner.context();

    let invalid = FilterService::create(ctx, None, page_filter("(", "invalid regex"))
        .await
        .expect_err("invalid regex should be rejected");
    assert_contains_error!(invalid, ErrorType::FilterRegexInvalid { .. });

    let empty = FilterService::create(ctx, None, page_filter("   ", "empty regex"))
        .await
        .expect_err("empty regex should be rejected");
    assert_contains_error!(empty, ErrorType::FilterRegexInvalid { .. });

    let mut file_filter = page_filter("blocked-file-name", "file filter");
    file_filter.affects_page = false;
    file_filter.affects_file = true;
    let file_filter = FilterService::create(ctx, None, file_filter)
        .await
        .expect("file filter should be created");
    assert!(file_filter.affects_file);
    assert!(!file_filter.affects_page);

    let file_matcher =
        FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::File)
            .await
            .expect("file matcher should build");
    let violation = file_matcher
        .verify(
            ctx,
            "filename",
            "blocked-file-name.png",
            ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect_err("file matcher should enforce affects_file rules");
    assert_contains_error!(violation, ErrorType::FilterViolation { .. });

    let mut forum_filter = page_filter("forum-only-needle", "forum filter");
    forum_filter.affects_page = false;
    forum_filter.affects_forum = true;
    FilterService::create(ctx, None, forum_filter)
        .await
        .expect("forum filter should be created");
    file_matcher
        .verify(
            ctx,
            "filename",
            "forum-only-needle.png",
            ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect("file matcher must not enforce affects_forum rules");

    let updated = FilterService::update(
        ctx,
        file_filter.filter_id,
        UpdateFilter {
            affects_user: deepwell::types::Maybe::Unset,
            affects_email: deepwell::types::Maybe::Unset,
            affects_page: deepwell::types::Maybe::Set(true),
            affects_file: deepwell::types::Maybe::Set(false),
            affects_forum: deepwell::types::Maybe::Unset,
            affects_message: deepwell::types::Maybe::Unset,
            match_kind: deepwell::types::Maybe::Unset,
            severity: deepwell::types::Maybe::Unset,
            public_reason: deepwell::types::Maybe::Unset,
            case_sensitive: deepwell::types::Maybe::Set(true),
            regex: deepwell::types::Maybe::Set("renamed-file-needle".to_owned()),
            description: deepwell::types::Maybe::Set("updated file filter".to_owned()),
        },
    )
    .await
    .expect("filter update should succeed");
    assert!(updated.affects_page);
    assert!(!updated.affects_file);
    assert_eq!(updated.regex, "renamed-file-needle");
    assert_eq!(updated.description, "updated file filter");
    assert!(updated.updated_at.is_some());

    FilterService::create(
        ctx,
        None,
        page_filter("second-page-needle", "second page filter"),
    )
    .await
    .expect("second page filter should be created");

    let (page, cursor) = FilterService::list_page(
        ctx,
        FilterClass::Platform,
        Some(FilterType::Page),
        Some(false),
        None,
        1,
    )
    .await
    .expect("filter pagination should succeed");
    assert_eq!(page.len(), 1);
    assert!(cursor.is_some());
}

#[tokio::test]
async fn filter_management_endpoints_enforce_platform_site_split_and_audit_changes() {
    let mut runner = TestRunner::setup().await;
    let site_id = Site::find()
        .order_by_asc(SiteColumn::SiteId)
        .one(runner.context().transaction())
        .await
        .expect("seed site lookup should succeed")
        .expect("integration seed should contain a site")
        .site_id;
    let manager_user_id = create_filter_test_user(&runner, "manager").await;
    grant_permissions(
        &runner,
        site_id,
        manager_user_id,
        vec![Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::Edit,
        }],
    )
    .await;
    runner.set_request_context(actor_context(manager_user_id));

    let n = next_n();
    let regex = format!("managed-site-filter-{n}");
    let created = run_endpoint!(
        runner,
        filter_create,
        json!({
            "site_id": site_id,
            "affects_user": false,
            "affects_email": false,
            "affects_page": true,
            "affects_file": false,
            "affects_forum": false,
            "case_sensitive": false,
            "regex": regex,
            "description": "managed site filter",
            "ip_address": "127.0.0.10",
        })
    );
    assert_eq!(created.site_id, Some(site_id));
    assert_eq!(created.regex, format!("(?i)managed-site-filter-{n}"));

    let platform_create = run_endpoint_err!(
        runner,
        filter_create,
        json!({
            "site_id": null,
            "affects_user": false,
            "affects_email": false,
            "affects_page": true,
            "affects_file": false,
            "affects_forum": false,
            "case_sensitive": false,
            "regex": format!("unauthorized-platform-filter-{n}"),
            "description": "unauthorized platform filter",
            "ip_address": "127.0.0.10",
        })
    );
    assert_contains_error!(platform_create, ErrorType::PermissionDenied);

    let platform = FilterService::create(
        runner.context(),
        None,
        page_filter(
            &format!("hidden-platform-filter-{n}"),
            "platform-only management filter",
        ),
    )
    .await
    .expect("platform filter should be created");
    let hidden_get = run_endpoint_err!(
        runner,
        filter_get,
        json!({ "filter_id": platform.filter_id })
    );
    assert_contains_error!(hidden_get, ErrorType::PermissionDenied);
    let hidden_update = run_endpoint_err!(
        runner,
        filter_update,
        json!({
            "filter_id": platform.filter_id,
            "description": "must not update",
            "ip_address": "127.0.0.10",
        })
    );
    assert_contains_error!(hidden_update, ErrorType::PermissionDenied);

    let listed = run_endpoint!(
        runner,
        filter_list,
        json!({ "site_id": site_id, "filter_type": "Page", "deleted": false })
    );
    assert!(
        listed
            .filters
            .iter()
            .any(|filter| filter.filter_id == created.filter_id)
    );
    assert!(
        !listed
            .filters
            .iter()
            .any(|filter| filter.filter_id == platform.filter_id)
    );

    let updated = run_endpoint!(
        runner,
        filter_update,
        json!({
            "filter_id": created.filter_id,
            "regex": format!("managed-site-filter-updated-{n}"),
            "description": "updated managed site filter",
            "ip_address": "127.0.0.10",
        })
    );
    assert_eq!(
        updated.regex,
        format!("(?i)managed-site-filter-updated-{n}")
    );

    let outsider_user_id = create_filter_test_user(&runner, "outsider").await;
    runner.set_request_context(actor_context(outsider_user_id));
    let denied_update = run_endpoint_err!(
        runner,
        filter_update,
        json!({
            "filter_id": created.filter_id,
            "description": "outsider update",
            "ip_address": "127.0.0.10",
        })
    );
    assert_contains_error!(denied_update, ErrorType::PermissionDenied);

    runner.set_request_context(actor_context(manager_user_id));
    let deleted = run_endpoint!(
        runner,
        filter_delete,
        json!({ "filter_id": created.filter_id, "ip_address": "127.0.0.10" })
    );
    assert!(deleted.deleted_at.is_some());
    let restored = run_endpoint!(
        runner,
        filter_restore,
        json!({ "filter_id": created.filter_id, "ip_address": "127.0.0.10" })
    );
    assert!(restored.deleted_at.is_none());

    for (event_type, before_present) in [
        ("filter.create", false),
        ("filter.update", true),
        ("filter.delete", true),
        ("filter.restore", true),
    ] {
        let audit = AuditLog::find()
            .filter(AuditLogColumn::EventType.eq(event_type))
            .filter(AuditLogColumn::ExtraId1.eq(created.filter_id))
            .order_by_desc(AuditLogColumn::EventId)
            .one(runner.context().transaction())
            .await
            .expect("filter management audit query should succeed")
            .expect("filter management change should write an audit event");
        assert_eq!(audit.user_id, Some(manager_user_id));
        assert_eq!(audit.site_id, Some(site_id));
        let metadata: Value = serde_json::from_str(
            audit
                .extra_string_1
                .as_deref()
                .expect("filter management audit should include metadata"),
        )
        .expect("filter management metadata should be JSON");
        assert_eq!(metadata["after"]["filter_id"], created.filter_id);
        assert_eq!(metadata["before"].is_object(), before_present);
    }

    runner.set_request_context(actor_context(ADMIN_USER_ID));
    let platform_created = run_endpoint!(
        runner,
        filter_create,
        json!({
            "site_id": null,
            "affects_user": false,
            "affects_email": false,
            "affects_page": true,
            "affects_file": false,
            "affects_forum": false,
            "case_sensitive": true,
            "regex": format!("authorized-platform-filter-{n}"),
            "description": "authorized platform filter",
            "ip_address": "127.0.0.10",
        })
    );
    assert_eq!(platform_created.site_id, None);
    let platform_listed = run_endpoint!(
        runner,
        filter_list,
        json!({ "site_id": null, "filter_type": "Page", "deleted": false })
    );
    assert!(
        platform_listed
            .filters
            .iter()
            .any(|filter| filter.filter_id == platform_created.filter_id)
    );
}

#[tokio::test]
async fn filter_override_requires_matching_scope_authority_and_writes_audit() {
    let mut runner = TestRunner::setup().await;
    let site_id = Site::find()
        .order_by_asc(SiteColumn::SiteId)
        .one(runner.context().transaction())
        .await
        .expect("seed site lookup should succeed")
        .expect("integration seed should contain a site")
        .site_id;
    let bypass_user_id = create_filter_test_user(&runner, "bypass").await;
    let plain_user_id = create_filter_test_user(&runner, "plain").await;
    grant_permissions(
        &runner,
        site_id,
        bypass_user_id,
        vec![Permission {
            resource_type: Resource::Filter,
            resource_category: None,
            action: Action::Bypass,
        }],
    )
    .await;

    let n = next_n();
    let filter = FilterService::create(
        runner.context(),
        Some(site_id),
        page_filter(
            &format!("override-site-filter-{n}"),
            "site override test filter",
        ),
    )
    .await
    .expect("site filter should be created");
    let matcher = FilterService::get_matcher(
        runner.context(),
        FilterClass::Site(site_id),
        FilterType::Page,
    )
    .await
    .expect("site matcher should build");
    let value = format!("title with override-site-filter-{n}");

    runner.set_request_context(actor_context(plain_user_id));
    let denied = matcher
        .verify_or_override(
            runner.context(),
            "title",
            &value,
            ObjectScope::Other,
            Some(site_id),
            common::IP_ADDRESS,
            true,
        )
        .await
        .expect_err("a user without filter bypass must not override");
    assert_contains_error!(denied, ErrorType::PermissionDenied);

    runner.set_request_context(actor_context(bypass_user_id));
    matcher
        .verify_or_override(
            runner.context(),
            "title",
            &value,
            ObjectScope::Other,
            Some(site_id),
            common::IP_ADDRESS,
            true,
        )
        .await
        .expect("site filter bypass permission should authorize override");

    let audit = AuditLog::find()
        .filter(AuditLogColumn::EventType.eq("filter.override"))
        .order_by_desc(AuditLogColumn::EventId)
        .one(runner.context().transaction())
        .await
        .expect("filter override audit query should succeed")
        .expect("authorized override should write an audit event");
    assert_eq!(audit.user_id, Some(bypass_user_id));
    assert_eq!(audit.site_id, Some(site_id));
    let metadata: Value = serde_json::from_str(
        audit
            .extra_string_1
            .as_deref()
            .expect("filter override audit should include metadata"),
    )
    .expect("filter override metadata should be JSON");
    assert_eq!(metadata["filters"][0]["filter_id"], filter.filter_id);
    assert_eq!(metadata["field"], "title");

    let platform = FilterService::create(
        runner.context(),
        None,
        page_filter(
            &format!("override-platform-filter-{n}"),
            "platform override test filter",
        ),
    )
    .await
    .expect("platform filter should be created");
    let platform_matcher = FilterService::get_matcher(
        runner.context(),
        FilterClass::Platform,
        FilterType::Page,
    )
    .await
    .expect("platform matcher should build");
    let platform_denied = platform_matcher
        .verify_or_override(
            runner.context(),
            "title",
            &format!("title with override-platform-filter-{n}"),
            ObjectScope::Other,
            Some(site_id),
            common::IP_ADDRESS,
            true,
        )
        .await
        .expect_err("site bypass authority must not override platform filters");
    assert_contains_error!(platform_denied, ErrorType::PermissionDenied);
    assert!(platform.filter_id > 0);
}
