/*
 * tests/integration_c/role_regrant.rs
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
 * along with this program.  If not, see <http://www.gnu.org/licenses/>.
 */

use crate::common::{IP_ADDRESS, TestRunner};
use cuid2::cuid;
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::error::prelude::ErrorType;
use deepwell::models::audit_log::{self, Entity as AuditLog};
use deepwell::models::role::Model as RoleModel;
use deepwell::models::user_role::{self, Entity as UserRole};
use deepwell::services::RequestContext;
use deepwell::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::{InternalCreateRoleInput, RoleService};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::user_merge::MergeUserAccountsOutput;
use deepwell::types::UserType;
use sea_orm::prelude::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use time::macros::datetime;

const FIRST_ASSIGNED: OffsetDateTime = datetime!(2020-01-01 00:00 UTC);
const EXPIRED: OffsetDateTime = datetime!(2021-01-01 00:00 UTC);
const EXPIRES: OffsetDateTime = datetime!(2099-01-01 00:00 UTC);

async fn create_site(runner: &mut TestRunner, slug: &str) -> i64 {
    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(ADMIN_USER_ID),
        site_id: None,
        page_reference: None,
    });
    run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": slug,
            "name": slug,
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": null,
            "license": "cc0",
            "locale": "en",
            "ip_address": IP_ADDRESS,
            "access_policy": "open",
        }),
    )
    .site_id
}

async fn create_member(runner: &TestRunner, site_id: i64, name: &str) -> i64 {
    let user_id = UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: name.to_owned(),
            email: format!("{name}@example.com"),
            locales: vec![String::from("en")],
            password: String::from("password-fixture"),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .expect("fixture user should be created")
    .user_id;
    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id,
            user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::SelfJoined,
            },
            created_by: SYSTEM_USER_ID,
        },
        IP_ADDRESS,
    )
    .await
    .expect("fixture user should join the site");
    user_id
}

async fn create_role(runner: &TestRunner, site_id: i64, name: &str) -> RoleModel {
    RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: name.to_owned(),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .expect("fixture role should be created")
}

async fn assignments(runner: &TestRunner, site_id: i64) -> Vec<user_role::Model> {
    UserRole::find()
        .filter(user_role::Column::SiteId.eq(site_id))
        .order_by_asc(user_role::Column::UserId)
        .all(runner.context().transaction())
        .await
        .expect("role assignments should load")
}

async fn backdate_assignments(runner: &TestRunner, site_id: i64) {
    UserRole::update_many()
        .col_expr(user_role::Column::AssignedAt, Expr::value(FIRST_ASSIGNED))
        .filter(user_role::Column::SiteId.eq(site_id))
        .exec(runner.context().transaction())
        .await
        .expect("role assignments should be backdated");
}

async fn let_assignment_expire(runner: &TestRunner, user_id: i64, role_id: i64) {
    let updated = UserRole::update_many()
        .col_expr(user_role::Column::ExpiresAt, Expr::value(EXPIRED))
        .filter(user_role::Column::UserId.eq(user_id))
        .filter(user_role::Column::RoleId.eq(role_id))
        .exec(runner.context().transaction())
        .await
        .expect("role assignment should expire");
    assert_eq!(updated.rows_affected, 1);
}

async fn grant(
    runner: &TestRunner,
    site_id: i64,
    user_id: i64,
    role_id: i64,
) -> user_role::Model {
    run_endpoint!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "role_id": role_id,
            "assigning_user_id": ADMIN_USER_ID,
            "expires_at": null,
            "ip_address": IP_ADDRESS,
        }),
    )
}

async fn merge(runner: &TestRunner, source: i64, target: i64) -> MergeUserAccountsOutput {
    run_endpoint!(
        runner,
        user_merge_accounts,
        json!({
            "source_user_id": source,
            "target_user_id": target,
            "actor_user_id": ADMIN_USER_ID,
            "reason": "duplicate account",
            "ip_address": IP_ADDRESS,
            "delete_source_account": false,
        }),
    )
}

async fn revoke(runner: &TestRunner, site_id: i64, user_id: i64, role_id: i64) {
    run_endpoint!(
        runner,
        revoke_role_from_user,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "role_id": role_id,
            "revoking_user_id": ADMIN_USER_ID,
            "ip_address": IP_ADDRESS,
        }),
    );
}

async fn held_role_ids(runner: &TestRunner, site_id: i64, user_id: i64) -> Vec<i64> {
    run_endpoint!(
        runner,
        get_user_roles,
        json!({"site_id": site_id, "user_id": user_id}),
    )
    .into_iter()
    .filter(|role| !role.is_virtual)
    .map(|role| role.role_id)
    .collect()
}

#[tokio::test]
async fn a_revoked_role_can_be_granted_again() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &format!("regrant-{token}")).await;
    let user_id = create_member(&runner, site_id, &format!("regrant-{token}")).await;
    let role_id = create_role(&runner, site_id, "Archivist").await.role_id;
    let grant = |expires_at: Option<OffsetDateTime>| {
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "role_id": role_id,
            "assigning_user_id": ADMIN_USER_ID,
            "expires_at": expires_at.map(|time| time.format(&Rfc3339).unwrap()),
            "ip_address": IP_ADDRESS,
        })
    };

    run_endpoint!(runner, grant_role_to_user, grant(None));
    backdate_assignments(&runner, site_id).await;
    revoke(&runner, site_id, user_id, role_id).await;
    assert!(held_role_ids(&runner, site_id, user_id).await.is_empty());

    let regranted = run_endpoint!(runner, grant_role_to_user, grant(Some(EXPIRES)));
    assert_eq!(regranted.deleted_at, None);
    assert_eq!(regranted.expires_at, Some(EXPIRES));
    assert_eq!(regranted.assigned_by, ADMIN_USER_ID);
    assert!(regranted.assigned_at > FIRST_ASSIGNED);
    let stored = assignments(&runner, site_id)
        .await
        .into_iter()
        .filter(|row| row.user_id == user_id)
        .collect::<Vec<_>>();
    assert_eq!(stored, [regranted]);
    assert_eq!(held_role_ids(&runner, site_id, user_id).await, [role_id]);

    let events = AuditLog::find()
        .filter(audit_log::Column::EventType.starts_with("user_role."))
        .filter(audit_log::Column::ExtraId1.eq(user_id))
        .filter(audit_log::Column::ExtraId2.eq(role_id))
        .order_by_asc(audit_log::Column::EventId)
        .all(runner.context().transaction())
        .await
        .expect("role audit events should load");
    let kinds = events
        .iter()
        .map(|event| event.event_type.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        ["user_role.grant", "user_role.revoke", "user_role.grant"],
    );
    assert_eq!(events[0].extra_string_1, None);
    assert_eq!(
        events[2].extra_string_1.as_deref(),
        Some(EXPIRES.to_string().as_str()),
    );
}

#[tokio::test]
async fn granting_a_role_the_user_already_holds_is_still_rejected() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &format!("held-{token}")).await;
    let user_id = create_member(&runner, site_id, &format!("held-{token}")).await;
    let role_id = create_role(&runner, site_id, "Archivist").await.role_id;
    let params = json!({
        "site_id": site_id,
        "user_id": user_id,
        "role_id": role_id,
        "assigning_user_id": ADMIN_USER_ID,
        "expires_at": null,
        "ip_address": IP_ADDRESS,
    });

    run_endpoint!(runner, grant_role_to_user, params.clone());
    let error = run_endpoint_err!(runner, grant_role_to_user, params);
    assert_contains_error!(error, ErrorType::GrantUserRole);
}

#[tokio::test]
async fn staff_sync_restores_a_revoked_assignment() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let source = create_site(&mut runner, &format!("sync-source-{token}")).await;
    let target = create_site(&mut runner, &format!("sync-target-{token}")).await;
    let returning = create_member(&runner, source, &format!("returning-{token}")).await;
    let steady = create_member(&runner, source, &format!("steady-{token}")).await;
    let source_role = create_role(&runner, source, "Archivist").await.role_id;
    let grant = |user_id: i64| {
        json!({
            "site_id": source,
            "user_id": user_id,
            "role_id": source_role,
            "assigning_user_id": ADMIN_USER_ID,
            "expires_at": null,
            "ip_address": IP_ADDRESS,
        })
    };
    run_endpoint!(runner, grant_role_to_user, grant(returning));
    run_endpoint!(runner, grant_role_to_user, grant(steady));

    let first = run_endpoint!(
        runner,
        site_staff_sync_set,
        json!({
            "target_site_id": target,
            "source_site_id": source,
            "actor_user_id": ADMIN_USER_ID,
            "ip_address": IP_ADDRESS,
        }),
    );
    assert_eq!(first.summary.assignments_granted, 2);
    backdate_assignments(&runner, target).await;

    let target_role = held_role_ids(&runner, target, returning).await[0];
    revoke(&runner, target, returning, target_role).await;
    assert!(held_role_ids(&runner, target, returning).await.is_empty());

    let second = run_endpoint!(
        runner,
        site_staff_sync_run,
        json!({"target_site_id": target, "ip_address": IP_ADDRESS}),
    );
    assert_eq!(second.assignments_granted, 1);
    assert_eq!(second.assignments_revoked, 0);
    assert_eq!(
        held_role_ids(&runner, target, returning).await,
        [target_role],
    );

    let rows = assignments(&runner, target).await;
    let restored = rows.iter().find(|row| row.user_id == returning).unwrap();
    assert_eq!(restored.deleted_at, None);
    assert_eq!(restored.assigned_by, ADMIN_USER_ID);
    assert!(restored.assigned_at > FIRST_ASSIGNED);
    let kept = rows.iter().find(|row| row.user_id == steady).unwrap();
    assert_eq!(kept.assigned_at, FIRST_ASSIGNED, "{kept:?}");
}

#[tokio::test]
async fn an_expired_role_can_be_granted_again() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &format!("expired-{token}")).await;
    let user_id = create_member(&runner, site_id, &format!("expired-{token}")).await;
    let role_id = create_role(&runner, site_id, "Archivist").await.role_id;

    grant(&runner, site_id, user_id, role_id).await;
    backdate_assignments(&runner, site_id).await;
    let_assignment_expire(&runner, user_id, role_id).await;
    assert!(held_role_ids(&runner, site_id, user_id).await.is_empty());

    let regranted = grant(&runner, site_id, user_id, role_id).await;
    assert_eq!(regranted.expires_at, None);
    assert_eq!(regranted.deleted_at, None);
    assert!(regranted.assigned_at > FIRST_ASSIGNED);
    assert_eq!(held_role_ids(&runner, site_id, user_id).await, [role_id]);
}

#[tokio::test]
async fn an_expired_staff_designation_can_be_set_again() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &format!("marker-{token}")).await;
    let user_id = create_member(&runner, site_id, &format!("marker-{token}")).await;
    let designate = async |is_staff: bool| {
        RoleService::set_user_staff_designation(
            runner.context(),
            site_id,
            user_id,
            is_staff,
            ADMIN_USER_ID,
            IP_ADDRESS,
        )
        .await
        .expect("staff designation should be set")
    };
    let is_staff = async || {
        RoleService::is_user_staff(runner.context(), site_id, user_id)
            .await
            .expect("staff designation should be read")
    };

    assert!(designate(true).await);
    assert!(is_staff().await);
    let role_id = held_role_ids(&runner, site_id, user_id).await[0];
    let_assignment_expire(&runner, user_id, role_id).await;
    assert!(!is_staff().await);

    assert!(designate(true).await);
    assert!(is_staff().await);
    assert!(!designate(false).await);
    assert!(!is_staff().await);
}

#[tokio::test]
async fn staff_sync_follows_expired_assignments() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let source = create_site(&mut runner, &format!("lapse-source-{token}")).await;
    let target = create_site(&mut runner, &format!("lapse-target-{token}")).await;
    let returning = create_member(&runner, source, &format!("returning-{token}")).await;
    let leaving = create_member(&runner, source, &format!("leaving-{token}")).await;
    let gone = create_member(&runner, source, &format!("gone-{token}")).await;
    let source_role = create_role(&runner, source, "Archivist").await.role_id;
    for user_id in [returning, leaving, gone] {
        grant(&runner, source, user_id, source_role).await;
    }
    let first = run_endpoint!(
        runner,
        site_staff_sync_set,
        json!({
            "target_site_id": target,
            "source_site_id": source,
            "actor_user_id": ADMIN_USER_ID,
            "ip_address": IP_ADDRESS,
        }),
    );
    assert_eq!(first.summary.assignments_granted, 3);

    let target_role = held_role_ids(&runner, target, returning).await[0];
    let_assignment_expire(&runner, returning, target_role).await;
    let_assignment_expire(&runner, leaving, source_role).await;
    let_assignment_expire(&runner, gone, source_role).await;
    let_assignment_expire(&runner, gone, target_role).await;

    let second = run_endpoint!(
        runner,
        site_staff_sync_run,
        json!({"target_site_id": target, "ip_address": IP_ADDRESS}),
    );
    assert_eq!(second.assignments_granted, 1);
    assert_eq!(second.assignments_revoked, 1);
    assert_eq!(
        held_role_ids(&runner, target, returning).await,
        [target_role],
    );
    for user_id in [leaving, gone] {
        assert!(held_role_ids(&runner, target, user_id).await.is_empty());
    }
}

#[tokio::test]
async fn a_merge_restores_roles_the_target_account_had_lost() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &format!("merge-{token}")).await;
    let source = create_member(&runner, site_id, &format!("source-{token}")).await;
    let target = create_member(&runner, site_id, &format!("target-{token}")).await;
    let revoked = create_role(&runner, site_id, "Archivist").await.role_id;
    let expired = create_role(&runner, site_id, "Curator").await.role_id;
    let shared = create_role(&runner, site_id, "Editor").await.role_id;
    let lapsed = create_role(&runner, site_id, "Guide").await.role_id;
    for role_id in [revoked, expired, shared, lapsed] {
        grant(&runner, site_id, source, role_id).await;
    }
    for role_id in [revoked, expired, shared] {
        grant(&runner, site_id, target, role_id).await;
    }
    revoke(&runner, site_id, target, revoked).await;
    let_assignment_expire(&runner, target, expired).await;
    let_assignment_expire(&runner, source, lapsed).await;
    assert_eq!(held_role_ids(&runner, site_id, target).await, [shared]);

    let merged = merge(&runner, source, target).await;
    assert_eq!(merged.summary.roles_transferred, 2);

    let mut held = held_role_ids(&runner, site_id, target).await;
    held.sort_unstable();
    assert_eq!(held, [revoked, expired, shared]);
    assert!(held_role_ids(&runner, site_id, source).await.is_empty());
    let rows = assignments(&runner, site_id).await;
    assert!(
        rows.iter()
            .filter(|row| row.user_id == source)
            .all(|row| row.deleted_at.is_some()),
        "{rows:#?}",
    );
}
