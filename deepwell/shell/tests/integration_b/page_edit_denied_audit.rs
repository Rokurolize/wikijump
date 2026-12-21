/*
 * tests/integration_b/page_edit_denied_audit.rs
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
use deepwell::models::audit_log::{self, Entity as AuditLog};
use deepwell::services::audit::{PageEditDenialCause, PageEditDeniedMetadata};
use deepwell::services::page_lock::CreatePageLockInput;
use deepwell::services::permission::PermissionService;
use deepwell::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::{
    GrantUserRoleInput, InternalCreateRoleInput, RoleService, UpdateRolePermissionsInput,
};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::{PageLockService, PageService, RequestContext};
use deepwell::types::{Action, PageLockType, Permission, Reference, Resource, UserType};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde_json::json;
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use time::Duration as TimeDuration;

const SITE_SLUG: &str = "scpaiueouiuiuiui";
static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_n() -> u64 {
    FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed)
}

fn fixture_slug(label: &str) -> String {
    format!("edit-denied-{label}-{}", next_n())
}

fn set_context(
    runner: &mut TestRunner,
    user_id: Option<i64>,
    site_id: i64,
    page_id: i64,
) {
    runner.set_request_context(RequestContext {
        session: None,
        user_id,
        site_id: Some(site_id),
        page_reference: Some(Reference::Id(page_id)),
    });
}

async fn create_user(runner: &TestRunner, label: &str) -> i64 {
    let n = next_n();
    UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Edit denial {label} {n}"),
            email: format!("edit-denial-{label}-{n}@example.invalid"),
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
    .expect("edit denial test user should be created")
    .user_id
}

async fn join_site(runner: &TestRunner, site_id: i64, user_id: i64) {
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
    .expect("edit denial test user should become a member");
}

async fn grant_permission(
    runner: &TestRunner,
    site_id: i64,
    user_id: i64,
    resource: Resource,
    action: Action,
    label: &str,
) {
    let role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: format!("edit-denial-{label}-{}", next_n()),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("edit denial role should be created");
    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id,
            role_reference: Reference::Id(role.role_id),
            expected_role_revision: role.revision,
            new_permissions: vec![Permission {
                resource_type: resource,
                resource_category: None,
                action,
            }],
            cascade_removals: false,
            updating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("edit denial role should receive its permission");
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
    .expect("edit denial role should be granted");
}

async fn grant_page_edit(runner: &TestRunner, site_id: i64, user_id: i64) {
    join_site(runner, site_id, user_id).await;
    grant_permission(
        runner,
        site_id,
        user_id,
        Resource::Page,
        Action::Edit,
        "page-edit",
    )
    .await;
}

async fn grant_site_admin(runner: &TestRunner, site_id: i64, user_id: i64) {
    join_site(runner, site_id, user_id).await;
    grant_permission(
        runner,
        site_id,
        user_id,
        Resource::Site,
        Action::Edit,
        "site-admin",
    )
    .await;
}

async fn setup_page(runner: &mut TestRunner, slug: &str) -> (i64, i64, i64) {
    let site = run_endpoint!(runner, site_get, json!({ "site": SITE_SLUG }))
        .expect("editable authoring site should exist")
        .site;
    let site_id = site.site_id;
    set_context(&mut *runner, Some(ADMIN_USER_ID), site_id, 1);
    let created = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": format!("Edit denial audit test page {slug}."),
            "title": format!("Edit denial audit test {slug}"),
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "edit denial audit test create",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    (site_id, created.page_id, created.revision_id)
}

fn edit_json(
    site_id: i64,
    page_id: i64,
    revision_id: i64,
    user_id: i64,
    wikitext: &str,
) -> serde_json::Value {
    json!({
        "site_id": site_id,
        "page": page_id,
        "last_revision_id": revision_id,
        "revision_comments": "edit denial audit attempt",
        "user_id": user_id,
        "wikitext": wikitext,
        "ip_address": common::IP_ADDRESS,
    })
}

async fn denial_events(runner: &TestRunner, page_id: i64) -> Vec<audit_log::Model> {
    AuditLog::find()
        .filter(audit_log::Column::EventType.eq("page.edit_denied"))
        .filter(audit_log::Column::PageId.eq(page_id))
        .order_by_asc(audit_log::Column::EventId)
        .all(&runner.state().database)
        .await
        .expect("durable edit denial events should be readable outside the transaction")
}

async fn cleanup_denial_events(runner: &TestRunner, page_ids: &[i64]) {
    if page_ids.is_empty() {
        return;
    }
    AuditLog::delete_many()
        .filter(audit_log::Column::EventType.eq("page.edit_denied"))
        .filter(audit_log::Column::PageId.is_in(page_ids.iter().copied()))
        .exec(&runner.state().database)
        .await
        .expect("durable edit denial test rows should be removable");
}

async fn assert_latest_revision(
    runner: &TestRunner,
    site_id: i64,
    page_id: i64,
    revision_id: i64,
) {
    let page = PageService::get(runner.context(), site_id, Reference::Id(page_id))
        .await
        .expect("denial test page should still exist");
    assert_eq!(page.latest_revision_id, Some(revision_id));
}

fn metadata(row: &audit_log::Model) -> PageEditDeniedMetadata {
    serde_json::from_str(
        row.extra_string_1
            .as_deref()
            .expect("edit denial event should have typed metadata"),
    )
    .expect("edit denial metadata should be valid JSON")
}

fn assert_denial_shape(
    row: &audit_log::Model,
    cause: PageEditDenialCause,
    user_id: i64,
    site_id: i64,
    page_id: i64,
) {
    assert_eq!(row.event_type, "page.edit_denied");
    assert_eq!(row.user_id, Some(user_id));
    assert_eq!(row.site_id, Some(site_id));
    assert_eq!(row.page_id, Some(page_id));
    assert_eq!(row.ip_address.ip(), common::IP_ADDRESS);
    assert_eq!(row.extra_id_1, None);
    assert_eq!(row.extra_id_2, None);
    assert_eq!(row.extra_string_2, None);
    let metadata = metadata(row);
    assert_eq!(metadata.action, "edit");
    assert_eq!(metadata.cause, cause);
}

#[tokio::test]
async fn permission_lock_and_lease_denials_are_durable_and_success_writes_none() {
    let mut runner = TestRunner::setup().await;
    let outsider = create_user(&runner, "outsider").await;
    let editor = create_user(&runner, "editor").await;

    let permission_slug = fixture_slug("permission");
    let (site_id, permission_page, permission_revision) =
        setup_page(&mut runner, &permission_slug).await;
    set_context(&mut runner, Some(outsider), site_id, permission_page);
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(
            site_id,
            permission_page,
            permission_revision,
            outsider,
            "denied source"
        ),
    );
    assert_contains_error!(denied, ErrorType::PermissionDenied);
    let events = denial_events(&runner, permission_page).await;
    assert_eq!(
        events.len(),
        1,
        "permission denial should write one durable event"
    );
    assert_denial_shape(
        &events[0],
        PageEditDenialCause::Permission,
        outsider,
        site_id,
        permission_page,
    );
    assert_eq!(events[0].extra_number, Some(1));
    assert_latest_revision(&runner, site_id, permission_page, permission_revision).await;

    grant_page_edit(&runner, site_id, editor).await;

    let lock_slug = fixture_slug("lock");
    let (_, lock_page, lock_revision) = setup_page(&mut runner, &lock_slug).await;
    PageLockService::create(
        runner.context(),
        site_id,
        ADMIN_USER_ID,
        Reference::Id(lock_page),
        CreatePageLockInput {
            page: Reference::Id(lock_page),
            expires_at: None,
            from_wikidot: false,
            lock_type: PageLockType::PermissionOnly,
            reason: Some("edit denial lock fixture".into()),
            override_existing: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("edit denial page lock should be created");
    set_context(&mut runner, Some(editor), site_id, lock_page);
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(site_id, lock_page, lock_revision, editor, "locked source"),
    );
    assert_contains_error!(denied, ErrorType::PermissionDenied);
    let events = denial_events(&runner, lock_page).await;
    assert_eq!(
        events.len(),
        1,
        "page-lock denial should write one durable event"
    );
    assert_denial_shape(
        &events[0],
        PageEditDenialCause::PageLock,
        editor,
        site_id,
        lock_page,
    );
    assert_latest_revision(&runner, site_id, lock_page, lock_revision).await;

    let lease_slug = fixture_slug("lease");
    let (_, lease_page, lease_revision) = setup_page(&mut runner, &lease_slug).await;
    set_context(&mut runner, Some(editor), site_id, lease_page);
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(
            site_id,
            lease_page,
            lease_revision,
            editor,
            "leaseless source"
        ),
    );
    assert_contains_error!(denied, ErrorType::PageEditLockMissing);
    let events = denial_events(&runner, lease_page).await;
    assert_eq!(
        events.len(),
        1,
        "edit-lease denial should write one durable event"
    );
    assert_denial_shape(
        &events[0],
        PageEditDenialCause::EditLease,
        editor,
        site_id,
        lease_page,
    );
    assert_latest_revision(&runner, site_id, lease_page, lease_revision).await;

    let success_slug = fixture_slug("success");
    let (_, success_page, success_revision) =
        setup_page(&mut runner, &success_slug).await;
    let lease =
        common::acquire_page_edit_lease(&runner, site_id, &json!(success_page), editor)
            .await;
    set_context(&mut runner, Some(editor), site_id, success_page);
    let mut successful_edit = edit_json(
        site_id,
        success_page,
        success_revision,
        editor,
        "successful source",
    );
    successful_edit["lease"] = lease;
    run_endpoint!(runner, page_edit, successful_edit)
        .expect("successful edit should create a revision");
    assert!(
        denial_events(&runner, success_page).await.is_empty(),
        "a successful edit must not write a denial event",
    );

    cleanup_denial_events(
        &runner,
        &[permission_page, lock_page, lease_page, success_page],
    )
    .await;
}

#[tokio::test]
async fn denial_event_does_not_store_submitted_content_or_payload_fragments() {
    let mut runner = TestRunner::setup().await;
    let editor = create_user(&runner, "privacy-editor").await;
    let slug = fixture_slug("privacy");
    let (site_id, page_id, revision_id) = setup_page(&mut runner, &slug).await;
    grant_page_edit(&runner, site_id, editor).await;
    set_context(&mut runner, Some(editor), site_id, page_id);

    let n = next_n();
    let source_marker = format!("PRIVATE_SOURCE_MARKER_{n}");
    let title_marker = format!("PRIVATE_TITLE_MARKER_{n}");
    let comment_marker = format!("PRIVATE_COMMENT_MARKER_{n}");
    let alt_title_marker = format!("PRIVATE_ALT_TITLE_MARKER_{n}");
    let tag_marker = format!("private-tag-marker-{n}");
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        json!({
            "site_id": site_id,
            "page": page_id,
            "last_revision_id": revision_id,
            "revision_comments": comment_marker,
            "user_id": editor,
            "wikitext": source_marker,
            "title": title_marker,
            "alt_title": alt_title_marker,
            "tags": [tag_marker],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(denied, ErrorType::PageEditLockMissing);

    let events = denial_events(&runner, page_id).await;
    assert_eq!(events.len(), 1);
    let serialized = serde_json::to_string(&events[0]).unwrap();
    for marker in [
        &source_marker,
        &title_marker,
        &comment_marker,
        &alt_title_marker,
        &tag_marker,
    ] {
        assert!(!serialized.contains(marker), "audit row leaked {marker}");
    }
    let metadata = metadata(&events[0]);
    assert_eq!(metadata.action, "edit");
    assert_eq!(metadata.cause, PageEditDenialCause::EditLease);
    cleanup_denial_events(&runner, &[page_id]).await;
}

#[tokio::test]
async fn identical_denials_coalesce_and_window_cause_and_page_keys_separate() {
    let mut runner = TestRunner::setup().await;
    let editor = create_user(&runner, "coalesce-editor").await;
    let window_slug = fixture_slug("window");
    let (site_id, window_page, window_revision) =
        setup_page(&mut runner, &window_slug).await;
    grant_page_edit(&runner, site_id, editor).await;
    set_context(&mut runner, Some(editor), site_id, window_page);

    for _ in 0..2 {
        let denied = run_endpoint_err!(
            runner,
            page_edit,
            edit_json(
                site_id,
                window_page,
                window_revision,
                editor,
                "coalescing source"
            ),
        );
        assert_contains_error!(denied, ErrorType::PageEditLockMissing);
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let events = denial_events(&runner, window_page).await;
    assert_eq!(events.len(), 1, "identical denials should coalesce");
    assert_eq!(events[0].extra_number, Some(2));
    let first_metadata = metadata(&events[0]);
    assert!(first_metadata.last_occurred_at > first_metadata.first_occurred_at);

    let aged_event = events[0].clone();
    let mut aged_metadata = metadata(&aged_event);
    aged_metadata.first_occurred_at -= TimeDuration::minutes(16);
    aged_metadata.last_occurred_at -= TimeDuration::minutes(16);
    audit_log::ActiveModel {
        event_id: Set(aged_event.event_id),
        created_at: Set(aged_event.created_at - TimeDuration::minutes(16)),
        extra_string_1: Set(Some(
            serde_json::to_string(&aged_metadata)
                .expect("aged metadata should serialize"),
        )),
        ..Default::default()
    }
    .update(&runner.state().database)
    .await
    .expect("test event should be aged outside the coalescing window");

    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(
            site_id,
            window_page,
            window_revision,
            editor,
            "after-window source"
        ),
    );
    assert_contains_error!(denied, ErrorType::PageEditLockMissing);
    let events = denial_events(&runner, window_page).await;
    assert_eq!(
        events.len(),
        2,
        "a denial after the window should start a new event"
    );
    assert_eq!(events[0].event_id, aged_event.event_id);
    assert_eq!(events[0].extra_number, Some(2));
    assert_eq!(events[1].extra_number, Some(1));

    let cause_slug = fixture_slug("cause");
    let (_, cause_page, cause_revision) = setup_page(&mut runner, &cause_slug).await;
    set_context(&mut runner, Some(editor), site_id, cause_page);
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(
            site_id,
            cause_page,
            cause_revision,
            editor,
            "cause key source"
        ),
    );
    assert_contains_error!(denied, ErrorType::PageEditLockMissing);
    PageLockService::create(
        runner.context(),
        site_id,
        ADMIN_USER_ID,
        Reference::Id(cause_page),
        CreatePageLockInput {
            page: Reference::Id(cause_page),
            expires_at: None,
            from_wikidot: false,
            lock_type: PageLockType::PermissionOnly,
            reason: Some("edit denial cause fixture".into()),
            override_existing: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("cause fixture lock should be created");
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(
            site_id,
            cause_page,
            cause_revision,
            editor,
            "cause key source"
        ),
    );
    assert_contains_error!(denied, ErrorType::PermissionDenied);
    let events = denial_events(&runner, cause_page).await;
    assert_eq!(events.len(), 2, "a different cause must not coalesce");
    assert_eq!(metadata(&events[0]).cause, PageEditDenialCause::EditLease);
    assert_eq!(metadata(&events[1]).cause, PageEditDenialCause::PageLock);
    assert!(events.iter().all(|event| event.extra_number == Some(1)));

    let other_slug = fixture_slug("other-page");
    let (_, other_page, other_revision) = setup_page(&mut runner, &other_slug).await;
    set_context(&mut runner, Some(editor), site_id, other_page);
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(
            site_id,
            other_page,
            other_revision,
            editor,
            "other page source"
        ),
    );
    assert_contains_error!(denied, ErrorType::PageEditLockMissing);
    let events = denial_events(&runner, other_page).await;
    assert_eq!(events.len(), 1, "a different page must not coalesce");
    assert_eq!(events[0].extra_number, Some(1));

    cleanup_denial_events(&runner, &[window_page, cause_page, other_page]).await;
}

#[tokio::test]
async fn unauthenticated_missing_page_and_malformed_requests_write_no_targeted_event() {
    let mut runner = TestRunner::setup().await;
    let editor = create_user(&runner, "noise-editor").await;
    let slug = fixture_slug("noise");
    let (site_id, page_id, revision_id) = setup_page(&mut runner, &slug).await;
    grant_page_edit(&runner, site_id, editor).await;

    set_context(&mut runner, None, site_id, page_id);
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(
            site_id,
            page_id,
            revision_id,
            editor,
            "unauthenticated source"
        ),
    );
    assert_contains_error!(denied, ErrorType::NotAuthenticated);
    assert!(denial_events(&runner, page_id).await.is_empty());

    let missing_page = page_id + 10_000_000;
    set_context(&mut runner, Some(editor), site_id, missing_page);
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(
            site_id,
            missing_page,
            revision_id,
            editor,
            "missing page source"
        ),
    );
    assert_no_error!(denied, ErrorType::PermissionDenied);
    assert!(denial_events(&runner, missing_page).await.is_empty());

    set_context(&mut runner, Some(editor), site_id, page_id);
    let malformed = run_endpoint_err!(
        runner,
        page_edit,
        json!({
            "site_id": site_id,
            "page": page_id,
            "revision_comments": "missing last revision",
            "user_id": editor,
            "wikitext": "malformed source",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_no_error!(malformed, ErrorType::PermissionDenied);
    assert!(denial_events(&runner, page_id).await.is_empty());

    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(site_id, page_id, revision_id, editor, "attributed source"),
    );
    assert_contains_error!(denied, ErrorType::PageEditLockMissing);
    let events = denial_events(&runner, page_id).await;
    assert_eq!(events.len(), 1);
    assert_denial_shape(
        &events[0],
        PageEditDenialCause::EditLease,
        editor,
        site_id,
        page_id,
    );
    cleanup_denial_events(&runner, &[page_id]).await;
}

#[tokio::test]
async fn reserved_admin_denial_has_reserved_admin_cause() {
    let mut runner = TestRunner::setup().await;
    let editor = create_user(&runner, "reserved-editor").await;
    let site = run_endpoint!(runner, site_get, json!({ "site": "test" }))
        .expect("seeded test site should exist")
        .site;
    let site_id = site.site_id;
    grant_page_edit(&runner, site_id, editor).await;
    let admin_page = PageService::get(
        runner.context(),
        site_id,
        Reference::Slug(Cow::Borrowed("_admin")),
    )
    .await
    .expect("the seeded reserved admin page should exist");
    let latest_revision = admin_page
        .latest_revision_id
        .expect("reserved admin page should have a revision");
    set_context(&mut runner, Some(editor), site_id, admin_page.page_id);
    let prior_count = denial_events(&runner, admin_page.page_id).await.len();
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(
            site_id,
            admin_page.page_id,
            latest_revision,
            editor,
            "reserved source"
        ),
    );
    assert_contains_error!(denied, ErrorType::PermissionDenied);
    let events = denial_events(&runner, admin_page.page_id).await;
    assert_eq!(events.len(), prior_count + 1);
    let event = &events[prior_count];
    assert_denial_shape(
        event,
        PageEditDenialCause::ReservedAdmin,
        editor,
        site_id,
        admin_page.page_id,
    );
    AuditLog::delete_by_id(event.event_id)
        .exec(&runner.state().database)
        .await
        .expect("the reserved page denial created by this test should be removable");
}

#[tokio::test]
async fn typed_projection_exposes_denial_evidence_with_existing_ip_redaction() {
    let mut runner = TestRunner::setup().await;
    let editor = create_user(&runner, "projection-editor").await;
    let site_admin = create_user(&runner, "projection-admin").await;
    let slug = fixture_slug("projection");
    let (site_id, page_id, revision_id) = setup_page(&mut runner, &slug).await;
    grant_page_edit(&runner, site_id, editor).await;
    grant_site_admin(&runner, site_id, site_admin).await;
    set_context(&mut runner, Some(editor), site_id, page_id);
    let denied = run_endpoint_err!(
        runner,
        page_edit,
        edit_json(site_id, page_id, revision_id, editor, "projection source"),
    );
    assert_contains_error!(denied, ErrorType::PageEditLockMissing);
    let rows = denial_events(&runner, page_id).await;
    assert_eq!(rows.len(), 1);
    let event_id = rows[0].event_id;

    set_context(&mut runner, Some(site_admin), site_id, page_id);
    let list = run_endpoint!(
        runner,
        audit_log_list,
        json!({
            "query": {
                "scope": "site",
                "site_id": site_id,
                "event_type": "page.edit_denied",
                "page_id": page_id,
                "actor_user_id": editor,
                "limit": 10,
            },
        }),
    );
    assert_eq!(list.events.len(), 1);
    let projected = &list.events[0];
    assert_eq!(projected.event_id, event_id);
    assert_eq!(projected.actor_user_id, Some(editor));
    assert_eq!(projected.subject_user_id, None);
    assert_eq!(projected.ip_address, None);
    assert_eq!(projected.metadata["action"], json!("edit"));
    assert_eq!(projected.metadata["cause"], json!("edit-lease"));
    assert_eq!(projected.metadata["occurrence_count"], json!(1));
    assert!(projected.metadata["first_occurred_at"].is_string());
    assert!(projected.metadata["last_occurred_at"].is_string());
    assert!(
        !serde_json::to_string(projected)
            .unwrap()
            .contains("extra_string")
    );

    set_context(&mut runner, Some(ADMIN_USER_ID), site_id, page_id);
    let staff_projection =
        run_endpoint!(runner, audit_log_get, json!({"event_id": event_id}),);
    assert_eq!(
        staff_projection.ip_address.as_deref(),
        Some(common::IP_ADDRESS.to_string().as_str()),
    );
    cleanup_denial_events(&runner, &[page_id]).await;
}
