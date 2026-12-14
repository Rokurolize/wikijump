/*
 * tests/integration_a/audit_read.rs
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
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::error::ErrorType;
use deepwell::license::License;
use deepwell::models::audit_log;
use deepwell::services::RequestContext;
use deepwell::services::audit::{AuditEvent, AuditService, ObjectScope};
use deepwell::services::filter::FilterSummary;
use deepwell::services::permission::PermissionService;
use deepwell::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::{
    GrantUserRoleInput, InternalCreateRoleInput, RoleService, UpdateRolePermissionsInput,
};
use deepwell::services::site::{CreateSite, SiteService};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::{Action, Permission, Reference, Resource, UserType};
use sea_orm::{ActiveModelTrait, Set};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_n() -> u64 {
    FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed)
}

struct AuditFixture {
    site_a: i64,
    site_b: i64,
    admin_a: i64,
    admin_b: i64,
    ordinary_user: i64,
}

async fn create_user(runner: &TestRunner, n: u64, label: &str) -> i64 {
    UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Audit Test User {n} {label}"),
            email: format!("audit-test-{n}-{label}@example.com"),
            locales: vec!["en".into()],
            password: "password-fixture".into(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("audit test user should be created")
    .user_id
}

async fn create_site(runner: &TestRunner, n: u64, label: &str) -> i64 {
    SiteService::create(
        runner.context(),
        CreateSite {
            slug: format!("audit-test-{n}-{label}"),
            name: format!("Audit test site {n} {label}"),
            tagline: String::new(),
            description: String::new(),
            default_page: None,
            layout: None,
            license: License::CcBySa40,
            locale: "en".into(),
            ip_address: common::IP_ADDRESS,
            access_policy: Default::default(),
        },
        None,
    )
    .await
    .expect("audit test site should be created")
    .site_id
}

async fn grant_site_admin(runner: &TestRunner, site_id: i64, user_id: i64, n: u64) {
    let role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: format!("Audit Administrator {n}"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("audit administrator role should be created");

    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id,
            user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Accepted(SYSTEM_USER_ID),
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("audit administrator should be a site member");

    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id,
            role_reference: Reference::Id(role.role_id),
            expected_role_revision: role.revision,
            new_permissions: vec![Permission {
                resource_type: Resource::Site,
                resource_category: None,
                action: Action::Edit,
            }],
            cascade_removals: false,
            updating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("audit administrator role should receive site edit");

    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            site_id,
            user_id,
            role_id: role.role_id,
            assigning_user_id: SYSTEM_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("audit administrator role should be granted");
}

async fn setup_fixture() -> (TestRunner, AuditFixture) {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_a = create_site(&runner, n, "a").await;
    let site_b = create_site(&runner, n, "b").await;
    let admin_a = create_user(&runner, n, "admin-a").await;
    let admin_b = create_user(&runner, n, "admin-b").await;
    let ordinary_user = create_user(&runner, n, "ordinary").await;
    grant_site_admin(&runner, site_a, admin_a, n).await;
    grant_site_admin(&runner, site_b, admin_b, n).await;
    runner.set_request_context(RequestContext {
        user_id: Some(admin_a),
        ..Default::default()
    });
    (
        runner,
        AuditFixture {
            site_a,
            site_b,
            admin_a,
            admin_b,
            ordinary_user,
        },
    )
}

async fn log_page_create(
    runner: &TestRunner,
    site_id: i64,
    page_id: i64,
    actor: i64,
) -> i64 {
    AuditService::log(
        runner.context(),
        common::IP_ADDRESS,
        AuditEvent::PageCreate {
            user_id: actor,
            site_id,
            page_id,
            revision_id: page_id + 10_000,
            category_id: 1,
        },
    )
    .await
    .expect("page audit fixture should be written")
}

async fn log_filter_violation(runner: &TestRunner, site_id: i64) -> i64 {
    let info = FilterSummary {
        filter_id: 987_001,
        site_id: Some(site_id),
        match_kind: deepwell::types::FilterMatchKind::Regex,
        severity: deepwell::types::FilterSeverity::Block,
        public_reason: None,
        regex: "SECRET_ADMIN_REGEX".into(),
        description: "PRIVATE administrator description".into(),
    };
    AuditService::log(
        runner.context(),
        common::IP_ADDRESS,
        AuditEvent::FilterViolation {
            object: ObjectScope::Site(site_id),
            info: &info,
            field: "title",
            value: "SECRET_SUBMITTED_VALUE",
        },
    )
    .await
    .expect("filter violation audit fixture should be written")
}

fn request_context(user_id: i64) -> RequestContext {
    RequestContext {
        user_id: Some(user_id),
        ..Default::default()
    }
}

#[tokio::test]
async fn audit_read_scope_and_redaction_are_enforced_in_both_directions() {
    let (mut runner, fixture) = setup_fixture().await;
    let page_a = log_page_create(&runner, fixture.site_a, 10_001, fixture.admin_a).await;
    let page_b = log_page_create(&runner, fixture.site_b, 20_001, fixture.admin_b).await;
    let violation_a = log_filter_violation(&runner, fixture.site_a).await;
    assert!(page_a != page_b);

    runner.set_request_context(request_context(fixture.admin_a));
    let site_events = run_endpoint!(
        runner,
        audit_log_list,
        json!({
            "query": {
                "scope": "site",
                "site_id": fixture.site_a,
                "limit": 100,
            },
        }),
    );
    let serialized = serde_json::to_value(&site_events).unwrap().to_string();
    assert!(
        site_events
            .events
            .iter()
            .any(|event| event.event_id == page_a)
    );
    assert!(
        site_events
            .events
            .iter()
            .any(|event| event.event_id == violation_a)
    );
    assert!(
        !site_events
            .events
            .iter()
            .any(|event| event.event_id == page_b)
    );
    assert!(
        site_events
            .events
            .iter()
            .all(|event| event.ip_address.is_none())
    );
    assert!(!serialized.contains("extra_string"));
    assert!(!serialized.contains("extra_id"));
    assert!(!serialized.contains("SECRET_ADMIN_REGEX"));
    assert!(!serialized.contains("PRIVATE administrator description"));
    assert!(!serialized.contains("SECRET_SUBMITTED_VALUE"));

    let violation = site_events
        .events
        .iter()
        .find(|event| event.event_id == violation_a)
        .expect("site administrator should read the site violation");
    assert_eq!(violation.metadata["filter_id"], json!(987_001));
    assert_eq!(violation.metadata["field"], json!("title"));
    assert_eq!(violation.metadata["regex_redacted"], json!(true));

    runner.set_request_context(request_context(ADMIN_USER_ID));
    let staff_violation =
        run_endpoint!(runner, audit_log_get, json!({"event_id": violation_a}),);
    assert_eq!(
        staff_violation.ip_address.as_deref(),
        Some(common::IP_ADDRESS.to_string().as_str())
    );
    let staff_serialized = serde_json::to_value(&staff_violation).unwrap().to_string();
    assert!(!staff_serialized.contains("SECRET_ADMIN_REGEX"));
    assert!(!staff_serialized.contains("PRIVATE administrator description"));
    assert!(!staff_serialized.contains("SECRET_SUBMITTED_VALUE"));
    assert!(!staff_serialized.contains("extra_string"));
    runner.set_request_context(request_context(fixture.admin_a));
    for scope in [
        json!({"scope": "all"}),
        json!({"scope": "platform"}),
        json!({"scope": "site", "site_id": fixture.site_b}),
    ] {
        let error = run_endpoint_err!(runner, audit_log_list, json!({"query": scope}),);
        assert_contains_error!(error, ErrorType::PermissionDenied);
    }

    runner.set_request_context(request_context(fixture.ordinary_user));
    let error = run_endpoint_err!(
        runner,
        audit_log_list,
        json!({"query": {"scope": "site", "site_id": fixture.site_a}}),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    runner.set_request_context(RequestContext::default());
    let error = run_endpoint_err!(
        runner,
        audit_log_list,
        json!({"query": {"scope": "site", "site_id": fixture.site_a}}),
    );
    assert_contains_error!(error, ErrorType::NotAuthenticated);
}

#[tokio::test]
async fn audit_list_cursor_is_stable_and_unknown_events_fail_closed() {
    let (mut runner, fixture) = setup_fixture().await;
    let first = log_page_create(&runner, fixture.site_a, 30_001, fixture.admin_a).await;
    let second = log_page_create(&runner, fixture.site_a, 30_002, fixture.admin_a).await;
    let third = log_page_create(&runner, fixture.site_a, 30_003, fixture.admin_a).await;

    audit_log::ActiveModel {
        event_type: Set("future.unknown".into()),
        ip_address: Set(common::IP_ADDRESS.into()),
        site_id: Set(Some(fixture.site_a)),
        extra_string_1: Set(Some("MUST_NOT_LEAK".into())),
        ..Default::default()
    }
    .insert(runner.context().transaction())
    .await
    .expect("unknown audit fixture should be inserted");

    runner.set_request_context(request_context(fixture.admin_a));
    let first_page = run_endpoint!(
        runner,
        audit_log_list,
        json!({
            "query": {
                "scope": "site",
                "site_id": fixture.site_a,
                "event_type": "page.create",
                "actor_user_id": fixture.admin_a,
                "limit": 2,
            },
        }),
    );
    assert_eq!(first_page.events.len(), 2);
    assert_eq!(first_page.events[0].event_id, third);
    assert_eq!(first_page.events[1].event_id, second);
    let cursor = first_page
        .next_cursor
        .expect("first audit page should have a cursor");

    let second_page = run_endpoint!(
        runner,
        audit_log_list,
        json!({
            "query": {
                "scope": "site",
                "site_id": fixture.site_a,
                "event_type": "page.create",
                "actor_user_id": fixture.admin_a,
                "cursor": cursor,
                "limit": 2,
            },
        }),
    );
    assert_eq!(second_page.events.len(), 1);
    assert_eq!(second_page.events[0].event_id, first);
    assert!(second_page.next_cursor.is_none());

    let unknown = run_endpoint!(
        runner,
        audit_log_list,
        json!({
            "query": {
                "scope": "site",
                "site_id": fixture.site_a,
                "event_type": "future.unknown",
                "limit": 10,
            },
        }),
    );
    assert_eq!(unknown.events.len(), 1);
    assert!(unknown.events[0].metadata.is_null());
    assert!(unknown.events[0].metadata_redacted);
    assert!(
        !serde_json::to_string(&unknown)
            .unwrap()
            .contains("MUST_NOT_LEAK")
    );
}

#[tokio::test]
async fn audit_actor_filter_uses_the_event_actor_location() {
    let (mut runner, fixture) = setup_fixture().await;
    let event_id = AuditService::log(
        runner.context(),
        common::IP_ADDRESS,
        AuditEvent::SiteBanCreate {
            site_id: fixture.site_a,
            user_id: fixture.ordinary_user,
            banning_user_id: fixture.admin_a,
            public_reason: "actor filter probe",
            private_reason_present: false,
            banned_until: None,
        },
    )
    .await
    .expect("site ban audit fixture should be written");

    runner.set_request_context(request_context(fixture.admin_a));
    let actor_events = run_endpoint!(
        runner,
        audit_log_list,
        json!({
            "query": {
                "scope": "site",
                "site_id": fixture.site_a,
                "event_type": "site_ban.create",
                "actor_user_id": fixture.admin_a,
                "limit": 10,
            },
        }),
    );
    assert!(
        actor_events
            .events
            .iter()
            .any(|event| event.event_id == event_id)
    );

    let subject_as_actor_events = run_endpoint!(
        runner,
        audit_log_list,
        json!({
            "query": {
                "scope": "site",
                "site_id": fixture.site_a,
                "event_type": "site_ban.create",
                "actor_user_id": fixture.ordinary_user,
                "limit": 10,
            },
        }),
    );
    assert!(
        !subject_as_actor_events
            .events
            .iter()
            .any(|event| event.event_id == event_id)
    );

    let projected = actor_events
        .events
        .iter()
        .find(|event| event.event_id == event_id)
        .expect("actor-filtered ban event should be projected");
    assert_eq!(projected.actor_user_id, Some(fixture.admin_a));
    assert_eq!(projected.subject_user_id, Some(fixture.ordinary_user));
}

#[tokio::test]
async fn audit_monitors_are_scoped_saved_queries_with_soft_delete() {
    let (mut runner, fixture) = setup_fixture().await;
    runner.set_request_context(request_context(fixture.admin_a));
    let created = run_endpoint!(
        runner,
        audit_monitor_create,
        json!({
            "name": "Page changes",
            "query": {
                "scope": "site",
                "site_id": fixture.site_a,
                "event_type_prefix": "page.",
                "limit": 25,
            },
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(created.site_id, Some(fixture.site_a));
    assert_eq!(created.query.event_type_prefix.as_deref(), Some("page."));

    let listed = run_endpoint!(
        runner,
        audit_monitor_list,
        json!({"scope": "site", "site_id": fixture.site_a}),
    );
    assert!(
        listed
            .iter()
            .any(|monitor| monitor.monitor_id == created.monitor_id)
    );

    let updated = run_endpoint!(
        runner,
        audit_monitor_update,
        json!({
            "monitor_id": created.monitor_id,
            "name": "Page audit",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(updated.name, "Page audit");

    runner.set_request_context(request_context(fixture.admin_b));
    let error = run_endpoint_err!(
        runner,
        audit_monitor_delete,
        json!({
            "monitor_id": created.monitor_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    runner.set_request_context(request_context(fixture.admin_a));
    let deleted = run_endpoint!(
        runner,
        audit_monitor_delete,
        json!({
            "monitor_id": created.monitor_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(deleted.monitor_id, created.monitor_id);
    let listed_after_delete = run_endpoint!(
        runner,
        audit_monitor_list,
        json!({"scope": "site", "site_id": fixture.site_a}),
    );
    assert!(
        !listed_after_delete
            .iter()
            .any(|monitor| monitor.monitor_id == created.monitor_id)
    );

    runner.set_request_context(request_context(fixture.admin_a));
    let error = run_endpoint_err!(
        runner,
        audit_monitor_create,
        json!({
            "name": "Platform monitor as site admin",
            "query": {"scope": "platform"},
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    runner.set_request_context(request_context(ADMIN_USER_ID));
    run_endpoint!(
        runner,
        audit_monitor_create,
        json!({
            "name": "Platform monitor",
            "query": {"scope": "platform", "event_type_prefix": "user."},
            "ip_address": common::IP_ADDRESS,
        }),
    );
}

#[tokio::test]
async fn ban_search_lookup_audit_projection_is_typed_and_reason_free() {
    let (mut runner, fixture) = setup_fixture().await;
    AuditService::log(
        runner.context(),
        common::IP_ADDRESS,
        AuditEvent::BanSearchLookup {
            site_id: fixture.site_a,
            actor_user_id: fixture.admin_a,
            subject_user_id: Some(fixture.ordinary_user),
            outcome: "banned",
        },
    )
    .await
    .expect("ban-search audit fixture should be written");

    runner.set_request_context(request_context(fixture.admin_a));
    let output = run_endpoint!(
        runner,
        audit_log_list,
        json!({
            "query": {
                "scope": "site",
                "site_id": fixture.site_a,
                "event_type": "ban_search.lookup",
                "limit": 10,
            },
        }),
    );
    let event = output
        .events
        .iter()
        .find(|event| event.event_type == "ban_search.lookup")
        .expect("ban-search audit event should be projected");
    assert_eq!(event.actor_user_id, Some(fixture.admin_a));
    assert_eq!(event.subject_user_id, Some(fixture.ordinary_user));
    assert_eq!(event.metadata["outcome"], json!("banned"));
    assert!(
        !serde_json::to_string(&event)
            .unwrap()
            .contains("private_reason")
    );
}
