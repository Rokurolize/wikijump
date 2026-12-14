/*
 * tests/integration_c/site_ban.rs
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
use cuid2::cuid;
use deepwell::api::{build_server_at, build_server_state_without_workers};
use deepwell::config::{Config, Secrets};
use deepwell::constants::{
    ADMIN_USER_ID, SAMPLE_USER_ID, SYSTEM_USER_ID, UNKNOWN_USER_ID,
};
use deepwell::error::prelude::*;
use deepwell::models::audit_log::{self, Entity as AuditLog};
use deepwell::models::relation::{self, Entity as Relation};
use deepwell::services::permission::PermissionService;
use deepwell::services::relation::{GetSiteBan, SiteBanBatchOutcome};
use deepwell::services::role::{
    GrantUserRoleInput, InternalCreateRoleInput, RoleService, UpdateRolePermissionsInput,
};
use deepwell::services::session::{CreateSession, SessionService};
use deepwell::services::user::CreateUser;
use deepwell::services::{
    RelationService, RequestContext, ServiceContext, SiteService, UserService,
};
use deepwell::types::{Action, Permission, Reference, RelationType, Resource, UserType};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, TransactionTrait,
};
use serde_json::json;
use std::borrow::Cow;
use std::env;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

const SITE_SLUG: &str = "test";

async fn site_ban_test_runner() -> TestRunner {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    run_endpoint!(
        runner,
        platform_setting_update,
        json!({
            "registration_challenge_required": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    runner
}

async fn test_site_id(runner: &TestRunner) -> i64 {
    run_endpoint!(runner, site_get, json!({ "site": SITE_SLUG }))
        .expect("Seeded test site not found")
        .site
        .site_id
}

async fn clear_site_ban(runner: &TestRunner, site_id: i64, user_id: i64) {
    let current = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    );

    if current.is_some() {
        run_endpoint!(
            runner,
            site_ban_remove,
            json!({
                "site_id": site_id,
                "user_id": user_id,
                "removed_by": ADMIN_USER_ID,
                "reason": "Test site ban removal",
                "ip_address": common::IP_ADDRESS,
            }),
        );
    }
}

async fn clear_site_membership(runner: &TestRunner, site_id: i64, user_id: i64) {
    let current = run_endpoint!(
        runner,
        membership_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    );

    if current.is_some() {
        run_endpoint!(
            runner,
            membership_remove,
            json!({
                "site_id": site_id,
                "user_id": user_id,
                "removed_by": ADMIN_USER_ID,

                "ip_address": common::IP_ADDRESS,
                "reason": "test membership removal",
            }),
        );
    }
}

async fn latest_audit_event(
    runner: &TestRunner,
    event_type: &str,
    site_id: i64,
    target_user_id: i64,
) -> audit_log::Model {
    AuditLog::find()
        .filter(audit_log::Column::EventType.eq(event_type))
        .filter(audit_log::Column::SiteId.eq(site_id))
        .filter(audit_log::Column::UserId.eq(target_user_id))
        .order_by_desc(audit_log::Column::EventId)
        .one(runner.context().transaction())
        .await
        .expect("Unable to query audit log")
        .expect("Expected audit event was not found")
}

fn request_actor(user_id: Option<i64>) -> RequestContext {
    RequestContext {
        user_id,
        ..Default::default()
    }
}

async fn audit_event_count(
    runner: &TestRunner,
    event_type: &str,
    site_id: i64,
    target_user_id: i64,
) -> usize {
    AuditLog::find()
        .filter(audit_log::Column::EventType.eq(event_type))
        .filter(audit_log::Column::SiteId.eq(site_id))
        .filter(audit_log::Column::UserId.eq(target_user_id))
        .all(runner.context().transaction())
        .await
        .expect("Unable to query site-ban audit events")
        .len()
}

async fn assert_site_ban_set_denied(
    runner: &mut TestRunner,
    request: RequestContext,
    site_id: i64,
    target_user_id: i64,
    created_by: i64,
) {
    let had_user = request.user_id.is_some();
    runner.set_request_context(request);
    let error = run_endpoint_err!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": target_user_id,
            "metadata": {
                "banned_until": null,
                "reason": "authorization probe",
            },
            "created_by": created_by,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    // PR #3808: missing session user -> NotAuthenticated (3007); an
    // authenticated but unauthorized actor keeps PermissionDenied (3106).
    if had_user {
        assert_contains_error!(error, ErrorType::PermissionDenied);
    } else {
        assert_contains_error!(error, ErrorType::NotAuthenticated);
    }
}

async fn assert_site_ban_remove_denied(
    runner: &mut TestRunner,
    request: RequestContext,
    site_id: i64,
    target_user_id: i64,
    removed_by: i64,
) {
    let had_user = request.user_id.is_some();
    runner.set_request_context(request);
    let error = run_endpoint_err!(
        runner,
        site_ban_remove,
        json!({
            "site_id": site_id,
            "user_id": target_user_id,
            "removed_by": removed_by,
            "reason": "authorization probe",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    // PR #3808: missing session user -> NotAuthenticated (3007); an
    // authenticated but unauthorized actor keeps PermissionDenied (3106).
    if had_user {
        assert_contains_error!(error, ErrorType::PermissionDenied);
    } else {
        assert_contains_error!(error, ErrorType::NotAuthenticated);
    }
}

#[tokio::test]
async fn lifecycle_membership_blocking_and_audit() {
    let mut runner = site_ban_test_runner().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let site_id = test_site_id(&runner).await;
    let user_id = SAMPLE_USER_ID;

    const REASON: &str = "site-ban integration test";

    clear_site_ban(&runner, site_id, user_id).await;
    clear_site_membership(&runner, site_id, user_id).await;

    let role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: String::from("Site Ban Test Role"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: ADMIN_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to create site-ban test role");

    run_endpoint!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "role_id": role.role_id,
            "assigning_user_id": ADMIN_USER_ID,
            "expires_at": null,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let error = run_endpoint_err!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "metadata": {
                "banned_until": null,
                "reason": "missing IP address",
            },
            "created_by": ADMIN_USER_ID,
        }),
    );

    assert_contains_error!(error, ErrorType::SiteBanRelation);

    let ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    );
    assert!(ban.is_none(), "Malformed request created a site ban");

    run_endpoint!(
        runner,
        membership_set,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "metadata": {
                "accepted": {
                    "cause": "accepted",
                    "user_id": ADMIN_USER_ID,
                },
            },
            "created_by": ADMIN_USER_ID,

            "ip_address": common::IP_ADDRESS,
        }),
    );

    let membership = run_endpoint!(
        runner,
        membership_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    );
    assert!(membership.is_some(), "Site membership was not created");

    let create_audit_count =
        audit_event_count(&runner, "site_ban.create", site_id, user_id).await;

    assert_site_ban_set_denied(
        &mut runner,
        request_actor(Some(UNKNOWN_USER_ID)),
        site_id,
        user_id,
        UNKNOWN_USER_ID,
    )
    .await;

    let other_site_id =
        run_endpoint!(runner, site_get, json!({"site": "scpaiueouiuiuiui"}),)
            .expect("Seeded editable site not found")
            .site
            .site_id;
    let manager_role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id: other_site_id,
            name: String::from("Cross-site Site Ban Manager"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: ADMIN_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to create cross-site manager role");
    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id: other_site_id,
            role_reference: Reference::Id(manager_role.role_id),
            expected_role_revision: manager_role.revision,
            new_permissions: vec![Permission {
                resource_type: Resource::Role,
                resource_category: None,
                action: Action::Assign,
            }],
            cascade_removals: false,
            updating_user_id: ADMIN_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to configure cross-site manager role");
    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            user_id: UNKNOWN_USER_ID,
            role_id: manager_role.role_id,
            site_id: other_site_id,
            assigning_user_id: ADMIN_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to grant cross-site manager role");

    for (request, created_by) in [
        (request_actor(Some(UNKNOWN_USER_ID)), UNKNOWN_USER_ID),
        (request_actor(None), ADMIN_USER_ID),
        (request_actor(Some(ADMIN_USER_ID)), UNKNOWN_USER_ID),
    ] {
        assert_site_ban_set_denied(&mut runner, request, site_id, user_id, created_by)
            .await;
    }

    let ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({"site_id": site_id, "user_id": user_id}),
    );
    let membership = run_endpoint!(
        runner,
        membership_get,
        json!({"site_id": site_id, "user_id": user_id}),
    );
    let roles = run_endpoint!(
        runner,
        get_user_roles,
        json!({"site_id": site_id, "user_id": user_id}),
    );
    let create_audit_count_after =
        audit_event_count(&runner, "site_ban.create", site_id, user_id).await;
    assert!(ban.is_none(), "Denied request created a site ban");
    assert!(membership.is_some(), "Denied request removed membership");
    assert!(
        roles.iter().any(|item| item.role_id == role.role_id),
        "Denied request removed the target role",
    );
    assert_eq!(create_audit_count_after, create_audit_count);

    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "metadata": {
                "banned_until": null,
                "reason": REASON,
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    )
    .expect("Site ban was not created");

    assert_eq!(ban.from_id, user_id);
    assert_eq!(ban.dest_id, site_id);
    assert_eq!(ban.metadata["banned_until"], json!(null));
    assert_eq!(ban.metadata["private_reason"], json!(REASON));

    let membership = run_endpoint!(
        runner,
        membership_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    );
    assert!(
        membership.is_none(),
        "Banning the user did not remove their site membership",
    );

    let roles = run_endpoint!(
        runner,
        get_user_roles,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    );

    assert!(
        roles.iter().all(|item| item.role_id != role.role_id),
        "Banning the user did not remove their site role",
    );

    let error = run_endpoint_err!(
        runner,
        membership_set,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "metadata": {
                "accepted": {
                    "cause": "accepted",
                    "user_id": ADMIN_USER_ID,
                },
            },
            "created_by": ADMIN_USER_ID,

            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_contains_error!(error, ErrorType::SiteBannedUser);

    let membership = run_endpoint!(
        runner,
        membership_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    );
    assert!(
        membership.is_none(),
        "Failed membership attempt left a partial relation",
    );

    let error = run_endpoint_err!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "role_id": role.role_id,
            "assigning_user_id": ADMIN_USER_ID,
            "expires_at": null,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_contains_error!(error, ErrorType::SiteBannedUser);

    let roles = run_endpoint!(
        runner,
        get_user_roles,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    );

    assert!(
        roles.iter().all(|item| item.role_id != role.role_id),
        "Failed role-grant attempt restored the removed role",
    );

    let create_event =
        latest_audit_event(&runner, "site_ban.create", site_id, user_id).await;

    assert_eq!(create_event.ip_address.ip(), common::IP_ADDRESS);
    assert_eq!(create_event.user_id, Some(user_id));
    assert_eq!(create_event.site_id, Some(site_id));
    assert_eq!(create_event.extra_id_1, Some(ADMIN_USER_ID));
    let create_metadata: serde_json::Value =
        serde_json::from_str(create_event.extra_string_1.as_deref().unwrap())
            .expect("site-ban create audit metadata should be JSON");
    assert_eq!(create_metadata["public_reason"], json!(""));
    assert!(
        !create_event
            .extra_string_1
            .as_deref()
            .unwrap()
            .contains(REASON)
    );
    assert_eq!(create_event.extra_string_2, None);

    let remove_audit_count =
        audit_event_count(&runner, "site_ban.remove", site_id, user_id).await;
    for (request, removed_by) in [
        (request_actor(Some(user_id)), user_id),
        (request_actor(Some(UNKNOWN_USER_ID)), UNKNOWN_USER_ID),
        (request_actor(None), ADMIN_USER_ID),
        (request_actor(Some(ADMIN_USER_ID)), UNKNOWN_USER_ID),
    ] {
        assert_site_ban_remove_denied(&mut runner, request, site_id, user_id, removed_by)
            .await;
    }
    let active_ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({"site_id": site_id, "user_id": user_id}),
    )
    .expect("Denied request removed the site ban");
    let remove_audit_count_after =
        audit_event_count(&runner, "site_ban.remove", site_id, user_id).await;
    assert_eq!(active_ban.relation_id, ban.relation_id);
    assert_eq!(remove_audit_count_after, remove_audit_count);

    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));

    let removed = run_endpoint!(
        runner,
        site_ban_remove,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "removed_by": ADMIN_USER_ID,
            "reason": "Test site ban removal",
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_eq!(removed.deleted_by, Some(ADMIN_USER_ID));
    assert!(removed.deleted_at.is_some());

    let ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    );
    assert!(ban.is_none(), "Removed site ban is still active");

    let remove_event =
        latest_audit_event(&runner, "site_ban.remove", site_id, user_id).await;

    assert_eq!(remove_event.ip_address.ip(), common::IP_ADDRESS);
    assert_eq!(remove_event.user_id, Some(user_id));
    assert_eq!(remove_event.site_id, Some(site_id));
    assert_eq!(remove_event.extra_id_1, Some(ADMIN_USER_ID));
    assert_eq!(remove_event.extra_id_2, Some(removed.relation_id));
    assert_eq!(
        remove_event.extra_string_1.as_deref(),
        Some("Test site ban removal")
    );
    assert_eq!(remove_event.extra_string_2, None);
}

#[tokio::test]
async fn authorized_manager_can_remove_ban_after_target_is_tombstoned() {
    let mut runner = site_ban_test_runner().await;
    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    let site_id = test_site_id(&runner).await;

    let target = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": "Tombstoned Site Ban Target",
            "email": "tombstoned-site-ban-target@example.invalid",
            "locales": ["en"],
            "password": "password-fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let manager_role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: String::from("Tombstoned Site Ban Manager"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: ADMIN_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to create site-ban manager role");
    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id,
            role_reference: Reference::Id(manager_role.role_id),
            expected_role_revision: manager_role.revision,
            new_permissions: vec![
                Permission {
                    resource_type: Resource::Page,
                    resource_category: None,
                    action: Action::View,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: None,
                    action: Action::Edit,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: Some(Reference::Slug(Cow::Borrowed("system"))),
                    action: Action::Edit,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: None,
                    action: Action::Create,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: None,
                    action: Action::Delete,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: None,
                    action: Action::Rename,
                },
                Permission {
                    resource_type: Resource::Role,
                    resource_category: None,
                    action: Action::View,
                },
                Permission {
                    resource_type: Resource::Role,
                    resource_category: None,
                    action: Action::Edit,
                },
                Permission {
                    resource_type: Resource::Role,
                    resource_category: None,
                    action: Action::Assign,
                },
                Permission {
                    resource_type: Resource::Site,
                    resource_category: None,
                    action: Action::Edit,
                },
            ],
            cascade_removals: false,
            updating_user_id: ADMIN_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to configure site-ban manager role");
    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            user_id: UNKNOWN_USER_ID,
            role_id: manager_role.role_id,
            site_id,
            assigning_user_id: ADMIN_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to grant site-ban manager role");

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": target.user_id,
            "metadata": {
                "banned_until": null,
                "reason": "tombstone removal test",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let deleted = run_endpoint!(
        runner,
        user_delete,
        json!({
            "user": target.user_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(deleted.deleted_at.is_some());

    runner.set_request_context(request_actor(Some(UNKNOWN_USER_ID)));
    let error = run_endpoint_err!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": target.user_id,
            "metadata": {
                "banned_until": null,
                "reason": "must not recreate against a deleted user",
            },
            "created_by": UNKNOWN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(error, ErrorType::UserNotFound);

    assert_site_ban_remove_denied(
        &mut runner,
        request_actor(Some(UNKNOWN_USER_ID)),
        site_id,
        target.user_id,
        ADMIN_USER_ID,
    )
    .await;
    assert_site_ban_remove_denied(
        &mut runner,
        request_actor(Some(SAMPLE_USER_ID)),
        site_id,
        target.user_id,
        SAMPLE_USER_ID,
    )
    .await;

    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    let other_site_id =
        run_endpoint!(runner, site_get, json!({"site": "scpaiueouiuiuiui"}),)
            .expect("Seeded editable site not found")
            .site
            .site_id;
    for (candidate_site_id, candidate_user_id) in
        [(other_site_id, target.user_id), (site_id, 700_999_i64)]
    {
        let error = run_endpoint_err!(
            runner,
            site_ban_remove,
            json!({
                "site_id": candidate_site_id,
                "user_id": candidate_user_id,
                "removed_by": ADMIN_USER_ID,
                "reason": "non-matching site ban",
                "ip_address": common::IP_ADDRESS,
            }),
        );
        assert_contains_error!(error, ErrorType::SiteBanRelation);
    }
    let active = run_endpoint!(
        runner,
        site_ban_get,
        json!({"site_id": site_id, "user_id": target.user_id}),
    );
    assert!(active.is_some(), "Rejected removal removed the site ban");

    runner.set_request_context(request_actor(Some(UNKNOWN_USER_ID)));
    let removed = run_endpoint!(
        runner,
        site_ban_remove,
        json!({
            "site_id": site_id,
            "user_id": target.user_id,
            "removed_by": UNKNOWN_USER_ID,
            "reason": "target account was deleted",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(removed.deleted_by, Some(UNKNOWN_USER_ID));
    assert!(removed.deleted_at.is_some());

    let ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({"site_id": site_id, "user_id": target.user_id}),
    );
    assert!(ban.is_none(), "Removed site ban is still active");

    let tombstone =
        UserService::get_real(runner.context(), Reference::Id(target.user_id))
            .await
            .expect("Tombstoned target user was not found");
    assert!(
        tombstone.deleted_at.is_some(),
        "Removing the site ban restored the target account",
    );

    let remove_event =
        latest_audit_event(&runner, "site_ban.remove", site_id, target.user_id).await;
    assert_eq!(remove_event.extra_id_1, Some(UNKNOWN_USER_ID));
    assert_eq!(remove_event.extra_id_2, Some(removed.relation_id));
    assert_eq!(
        remove_event.extra_string_1.as_deref(),
        Some("target account was deleted"),
    );
}

#[tokio::test]
async fn expiration_cleanup_preserves_future_and_permanent_bans() {
    let mut runner = site_ban_test_runner().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let site_id = test_site_id(&runner).await;
    let user_id = UNKNOWN_USER_ID;

    clear_site_ban(&runner, site_id, user_id).await;
    clear_site_membership(&runner, site_id, user_id).await;

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "metadata": {
                "banned_until": "2000-01-01",
                "reason": "expired site-ban test",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let lifted = RelationService::lift_expired_site_bans(runner.context())
        .await
        .expect("Failed to lift expired site bans");

    assert!(lifted >= 1, "Expired site ban was not lifted");

    let ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    );
    assert!(ban.is_none(), "Expired site ban is still active");

    let expired_relation = Relation::find()
        .filter(relation::Column::RelationType.eq(RelationType::SiteBan))
        .filter(relation::Column::DestId.eq(site_id))
        .filter(relation::Column::FromId.eq(user_id))
        .order_by_desc(relation::Column::RelationId)
        .one(runner.context().transaction())
        .await
        .expect("Unable to query expired site-ban relation")
        .expect("Expired site-ban relation was not found");

    assert_eq!(expired_relation.deleted_by, Some(SYSTEM_USER_ID));
    assert!(
        expired_relation.deleted_at.is_some(),
        "Expired site ban was not soft-deleted",
    );
    let expiry_event =
        latest_audit_event(&runner, "site_ban.remove", site_id, user_id).await;

    assert_eq!(expiry_event.ip_address.ip().to_string(), "::1");
    assert_eq!(expiry_event.user_id, Some(user_id));
    assert_eq!(expiry_event.site_id, Some(site_id));
    assert_eq!(expiry_event.extra_id_1, Some(SYSTEM_USER_ID));
    assert_eq!(expiry_event.extra_id_2, Some(expired_relation.relation_id));
    assert_eq!(
        expiry_event.extra_string_1.as_deref(),
        Some("Site ban expired")
    );
    assert_eq!(expiry_event.extra_string_2, None);

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "metadata": {
                "banned_until": "2999-01-01",
                "reason": "future site-ban test",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    RelationService::lift_expired_site_bans(runner.context())
        .await
        .expect("Failed to run cleanup for future site ban");

    let future_ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    )
    .expect("Future site ban was incorrectly lifted");

    assert_eq!(future_ban.metadata["banned_until"], json!("2999-01-01"));

    run_endpoint!(
        runner,
        site_ban_remove,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "removed_by": ADMIN_USER_ID,
            "reason": "Test site ban removal",
            "ip_address": common::IP_ADDRESS,
        }),
    );

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "metadata": {
                "banned_until": null,
                "reason": "permanent site-ban test",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    RelationService::lift_expired_site_bans(runner.context())
        .await
        .expect("Failed to run cleanup for permanent site ban");

    let permanent_ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    )
    .expect("Permanent site ban was incorrectly lifted");

    assert_eq!(permanent_ban.metadata["banned_until"], json!(null));
}

#[tokio::test]
async fn expiration_cleanup_does_not_remove_a_replacement_ban() {
    let mut runner = site_ban_test_runner().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let site_id = test_site_id(&runner).await;
    let user_id = UNKNOWN_USER_ID;

    clear_site_ban(&runner, site_id, user_id).await;
    clear_site_membership(&runner, site_id, user_id).await;

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "metadata": {
                "banned_until": "2000-01-01",
                "reason": "stale expired ban",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let expired = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    )
    .expect("Expired ban fixture was not created");

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "metadata": {
                "banned_until": "2999-01-01",
                "reason": "replacement future ban",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let replacement = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    )
    .expect("Replacement ban fixture was not created");
    assert_ne!(expired.relation_id, replacement.relation_id);

    let lifted = RelationService::lift_expired_site_ban_if_current(
        runner.context(),
        expired.clone(),
    )
    .await
    .expect("Stale cleanup attempt failed");
    assert!(!lifted, "Stale expired relation was reported as lifted");

    let active = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": user_id,
        }),
    )
    .expect("Replacement ban was incorrectly removed");
    assert_eq!(active.relation_id, replacement.relation_id);
    assert_eq!(active.metadata["banned_until"], json!("2999-01-01"));

    let stale = Relation::find_by_id(expired.relation_id)
        .one(runner.context().transaction())
        .await
        .expect("Unable to query stale ban relation")
        .expect("Stale ban relation was not found");
    assert!(stale.overwritten_at.is_some());
    assert_eq!(stale.deleted_at, None);

    let removal_events = AuditLog::find()
        .filter(audit_log::Column::EventType.eq("site_ban.remove"))
        .filter(audit_log::Column::SiteId.eq(site_id))
        .filter(audit_log::Column::UserId.eq(user_id))
        .all(runner.context().transaction())
        .await
        .expect("Unable to query ban-removal audit events");
    assert!(
        removal_events.is_empty(),
        "Stale cleanup emitted a removal audit event: {removal_events:?}",
    );
}

#[tokio::test]
async fn site_ban_carries_over_when_banned_user_reregisters_with_same_email() {
    let mut runner = site_ban_test_runner().await;
    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    let site_id = test_site_id(&runner).await;

    let target = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": "Ban Carryover Target",
            "email": "ban-carryover-target@example.invalid",
            "locales": ["en"],
            "password": "password-fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": target.user_id,
            "metadata": {
                "banned_until": null,
                "reason": "carry-over fixture ban",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    runner.set_request_context(request_actor(Some(target.user_id)));
    let deleted = run_endpoint!(
        runner,
        user_delete,
        json!({
            "user": target.user_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(deleted.deleted_at.is_some());

    runner.set_request_context(request_actor(None));
    let reregistered = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": "Ban Carryover Target",
            "email": "ban-carryover-target@example.invalid",
            "locales": ["en"],
            "password": "password-fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_ne!(reregistered.user_id, target.user_id);

    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    let ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": reregistered.user_id,
        }),
    )
    .expect("site ban should carry over to the re-registered account");
    assert_eq!(ban.metadata["private_reason"], "carry-over fixture ban");

    let error = RelationService::check_site_ban(
        runner.context(),
        GetSiteBan {
            site_id,
            user_id: reregistered.user_id,
        },
        "apply",
    )
    .await
    .expect_err("carried-over ban should block site actions");
    assert_contains_error!(error, ErrorType::SiteBannedUser);

    let control = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": "Ban Carryover Control",
            "email": "ban-carryover-control@example.invalid",
            "locales": ["en"],
            "password": "password-fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": control.user_id,
        }),
    );
    assert!(
        ban.is_none(),
        "unrelated account should not inherit the ban"
    );
}

#[tokio::test]
async fn expired_site_ban_does_not_carry_over_to_reregistration() {
    let mut runner = site_ban_test_runner().await;
    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    let site_id = test_site_id(&runner).await;

    let target = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": "Ban Carryover Expired",
            "email": "ban-carryover-expired@example.invalid",
            "locales": ["en"],
            "password": "password-fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": target.user_id,
            "metadata": {
                "banned_until": "2020-01-01",
                "reason": "expired fixture ban",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    runner.set_request_context(request_actor(Some(target.user_id)));
    let deleted = run_endpoint!(
        runner,
        user_delete,
        json!({
            "user": target.user_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(deleted.deleted_at.is_some());

    runner.set_request_context(request_actor(None));
    let reregistered = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": "Ban Carryover Expired",
            "email": "ban-carryover-expired@example.invalid",
            "locales": ["en"],
            "password": "password-fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_ne!(reregistered.user_id, target.user_id);

    RelationService::check_site_ban(
        runner.context(),
        GetSiteBan {
            site_id,
            user_id: reregistered.user_id,
        },
        "apply",
    )
    .await
    .expect("expired ban should not carry over to the re-registered account");
}

async fn create_batch_target(runner: &TestRunner, label: &str) -> i64 {
    run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": format!("Batch Ban Target {label}"),
            "email": format!("batch-ban-target-{label}@example.invalid"),
            "locales": ["en"],
            "password": "password-fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .user_id
}

fn batch_params(site_id: i64, user_ids: Vec<i64>) -> serde_json::Value {
    json!({
        "site_id": site_id,
        "user_ids": user_ids,
        "metadata": {
            "banned_until": null,
            "reason": "batch site-ban integration test",
        },
        "created_by": ADMIN_USER_ID,
        "ip_address": common::IP_ADDRESS,
    })
}

#[tokio::test]
async fn batch_mixed_outcomes_idempotency_enforcement_and_audit() {
    let mut runner = site_ban_test_runner().await;
    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    let site_id = test_site_id(&runner).await;

    let first_user_id = create_batch_target(&runner, "mixed-a").await;
    let second_user_id = create_batch_target(&runner, "mixed-b").await;
    let already_user_id = create_batch_target(&runner, "mixed-already").await;
    let missing_user_id = 999_999_991;

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": already_user_id,
            "metadata": {
                "banned_until": null,
                "reason": "pre-existing batch test ban",
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let user_ids = vec![
        first_user_id,
        already_user_id,
        missing_user_id,
        0,
        second_user_id,
    ];
    let result = run_endpoint!(
        runner,
        site_ban_set_batch,
        batch_params(site_id, user_ids.clone()),
    );
    assert_eq!(result.site_id, site_id);
    let outcomes: Vec<(i64, SiteBanBatchOutcome)> = result
        .results
        .iter()
        .map(|result| (result.user_id, result.outcome))
        .collect();
    assert_eq!(
        outcomes,
        vec![
            (first_user_id, SiteBanBatchOutcome::Banned),
            (already_user_id, SiteBanBatchOutcome::AlreadyBanned),
            (missing_user_id, SiteBanBatchOutcome::NotFound),
            (0, SiteBanBatchOutcome::Invalid),
            (second_user_id, SiteBanBatchOutcome::Banned),
        ],
    );

    let first_ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({ "site_id": site_id, "user_id": first_user_id }),
    )
    .expect("first batch target should be banned");
    let second_ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({ "site_id": site_id, "user_id": second_user_id }),
    )
    .expect("second batch target should be banned");
    let already_ban = run_endpoint!(
        runner,
        site_ban_get,
        json!({ "site_id": site_id, "user_id": already_user_id }),
    )
    .expect("already-banned target should retain the original ban");
    assert_eq!(
        first_ban.metadata["private_reason"],
        "batch site-ban integration test"
    );
    assert_eq!(
        second_ban.metadata["private_reason"],
        "batch site-ban integration test"
    );
    assert_eq!(
        already_ban.metadata["private_reason"],
        "pre-existing batch test ban"
    );
    assert!(
        run_endpoint!(
            runner,
            site_ban_get,
            json!({ "site_id": site_id, "user_id": missing_user_id }),
        )
        .is_none(),
        "missing target should not have a ban",
    );
    assert!(
        run_endpoint!(
            runner,
            site_ban_get,
            json!({ "site_id": site_id, "user_id": 0 }),
        )
        .is_none(),
        "invalid target should not have a ban",
    );

    assert_eq!(
        audit_event_count(&runner, "site_ban.create", site_id, first_user_id).await,
        1,
    );
    assert_eq!(
        audit_event_count(&runner, "site_ban.create", site_id, second_user_id).await,
        1,
    );
    assert_eq!(
        audit_event_count(&runner, "site_ban.create", site_id, already_user_id).await,
        1,
    );
    assert_eq!(
        audit_event_count(&runner, "site_ban.create", site_id, missing_user_id).await,
        0,
    );
    let first_audit =
        latest_audit_event(&runner, "site_ban.create", site_id, first_user_id).await;
    assert_eq!(first_audit.extra_id_1, Some(ADMIN_USER_ID));
    let first_metadata: serde_json::Value =
        serde_json::from_str(first_audit.extra_string_1.as_deref().unwrap())
            .expect("batch create audit metadata should be JSON");
    assert_eq!(first_metadata["public_reason"], json!(""));
    assert!(
        !first_audit
            .extra_string_1
            .as_deref()
            .unwrap()
            .contains("batch site-ban integration test")
    );

    let enforcement_error = RelationService::check_site_ban(
        runner.context(),
        GetSiteBan {
            site_id,
            user_id: first_user_id,
        },
        "apply",
    )
    .await
    .expect_err("batch-banned user should be denied through check_site_ban");
    assert_contains_error!(enforcement_error, ErrorType::SiteBannedUser);

    let first_relation_id = first_ban.relation_id;
    let second_relation_id = second_ban.relation_id;
    let already_relation_id = already_ban.relation_id;
    let rerun =
        run_endpoint!(runner, site_ban_set_batch, batch_params(site_id, user_ids),);
    let rerun_outcomes: Vec<(i64, SiteBanBatchOutcome)> = rerun
        .results
        .iter()
        .map(|result| (result.user_id, result.outcome))
        .collect();
    assert_eq!(
        rerun_outcomes,
        vec![
            (first_user_id, SiteBanBatchOutcome::AlreadyBanned),
            (already_user_id, SiteBanBatchOutcome::AlreadyBanned),
            (missing_user_id, SiteBanBatchOutcome::NotFound),
            (0, SiteBanBatchOutcome::Invalid),
            (second_user_id, SiteBanBatchOutcome::AlreadyBanned),
        ],
    );
    assert_eq!(
        run_endpoint!(
            runner,
            site_ban_get,
            json!({ "site_id": site_id, "user_id": first_user_id }),
        )
        .expect("first ban should remain after rerun")
        .relation_id,
        first_relation_id,
    );
    assert_eq!(
        run_endpoint!(
            runner,
            site_ban_get,
            json!({ "site_id": site_id, "user_id": second_user_id }),
        )
        .expect("second ban should remain after rerun")
        .relation_id,
        second_relation_id,
    );
    assert_eq!(
        run_endpoint!(
            runner,
            site_ban_get,
            json!({ "site_id": site_id, "user_id": already_user_id }),
        )
        .expect("pre-existing ban should remain after rerun")
        .relation_id,
        already_relation_id,
    );
    assert_eq!(
        audit_event_count(&runner, "site_ban.create", site_id, first_user_id).await,
        1,
    );
    assert_eq!(
        audit_event_count(&runner, "site_ban.create", site_id, second_user_id).await,
        1,
    );
    assert_eq!(
        audit_event_count(&runner, "site_ban.create", site_id, already_user_id).await,
        1,
    );
}

#[tokio::test]
async fn batch_input_shape_validation_is_atomic() {
    let mut runner = site_ban_test_runner().await;
    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    let site_id = test_site_id(&runner).await;
    let target_user_id = create_batch_target(&runner, "shape").await;

    for user_ids in [
        vec![],
        vec![target_user_id, target_user_id],
        (1_i64..=101).collect(),
    ] {
        let error = run_endpoint_err!(
            runner,
            site_ban_set_batch,
            batch_params(site_id, user_ids),
        );
        assert_contains_error!(error, ErrorType::BadRequest);
    }

    assert!(
        run_endpoint!(
            runner,
            site_ban_get,
            json!({ "site_id": site_id, "user_id": target_user_id }),
        )
        .is_none(),
        "input-shape validation should happen before any ban write",
    );
    assert_eq!(
        audit_event_count(&runner, "site_ban.create", site_id, target_user_id).await,
        0,
    );
}

#[tokio::test]
async fn batch_unauthorized_actor_denies_entire_operation() {
    let mut runner = site_ban_test_runner().await;
    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    let site_id = test_site_id(&runner).await;
    let target_user_id = create_batch_target(&runner, "unauthorized").await;

    runner.set_request_context(request_actor(Some(UNKNOWN_USER_ID)));
    let error = run_endpoint_err!(
        runner,
        site_ban_set_batch,
        json!({
            "site_id": site_id,
            "user_ids": [target_user_id],
            "metadata": {
                "banned_until": null,
                "reason": "unauthorized batch probe",
            },
            "created_by": UNKNOWN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    assert!(
        run_endpoint!(
            runner,
            site_ban_get,
            json!({ "site_id": site_id, "user_id": target_user_id }),
        )
        .is_none(),
        "unauthorized batch should not write a ban",
    );
    assert_eq!(
        audit_event_count(&runner, "site_ban.create", site_id, target_user_id).await,
        0,
    );
}

#[tokio::test]
async fn batch_rate_limit_counts_operations_not_targets() {
    let mut runner = site_ban_test_runner().await;
    runner.set_request_context(request_actor(Some(ADMIN_USER_ID)));
    let site_id = test_site_id(&runner).await;
    let missing_user_ids = vec![999_999_920, 999_999_921, 999_999_922, 999_999_923];

    for _ in 0..10 {
        let result = run_endpoint!(
            runner,
            site_ban_set_batch,
            batch_params(site_id, missing_user_ids.clone()),
        );
        assert!(
            result
                .results
                .iter()
                .all(|result| result.outcome == SiteBanBatchOutcome::NotFound),
        );
    }

    let error = run_endpoint_err!(
        runner,
        site_ban_set_batch,
        batch_params(site_id, missing_user_ids),
    );
    assert_contains_error!(error, ErrorType::RateLimited);
}

async fn create_committed_batch_user(
    ctx: &deepwell::services::ServiceContext<'_>,
    nonce: &str,
    label: &str,
) -> i64 {
    UserService::create(
        ctx,
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Batch Rollback {nonce} {label}"),
            email: format!("batch-rollback-{nonce}-{label}@example.invalid"),
            locales: vec![String::from("en")],
            password: String::from("password-fixture"),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("committed batch rollback fixture user should be created")
    .user_id
}

#[tokio::test]
async fn batch_error_rolls_back_all_rpc_writes() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("batch rollback test server state should build");
    let (address, handle) = build_server_at(
        state.clone(),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
    )
    .await
    .expect("batch rollback test RPC server should start");

    let nonce = cuid();
    let (session_token, site_id, first_user_id, corrupt_user_id) = {
        let transaction = state
            .database
            .begin()
            .await
            .expect("batch rollback fixture transaction should begin");
        let ctx = ServiceContext::new(&state, &transaction);
        let site = SiteService::get(&ctx, Reference::from(SITE_SLUG))
            .await
            .expect("seeded test site should exist");
        let session_token = SessionService::create(
            &ctx,
            CreateSession {
                user_id: ADMIN_USER_ID,
                ip_address: common::IP_ADDRESS,
                user_agent: "batch rollback test".to_owned(),
                restricted: false,
            },
        )
        .await
        .expect("batch rollback admin session should be created");
        let first_user_id = create_committed_batch_user(&ctx, &nonce, "first").await;
        let corrupt_user_id = create_committed_batch_user(&ctx, &nonce, "corrupt").await;

        let function_name = format!("batch_ban_rollback_{nonce}");
        let trigger_name = format!("{function_name}_trigger");
        transaction
            .execute_unprepared(&format!(
                "CREATE OR REPLACE FUNCTION {function_name}() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.relation_type = 'ban' AND NEW.from_id = {corrupt_user_id} THEN RAISE EXCEPTION 'batch ban rollback induced failure'; END IF; RETURN NEW; END $$"
            ))
            .await
            .expect("batch rollback failure function should be created");
        transaction
            .execute_unprepared(&format!(
                "CREATE TRIGGER {trigger_name} BEFORE INSERT ON relation FOR EACH ROW EXECUTE FUNCTION {function_name}()"
            ))
            .await
            .expect("batch rollback failure trigger should be created");
        transaction
            .commit()
            .await
            .expect("batch rollback fixture transaction should commit");
        (session_token, site.site_id, first_user_id, corrupt_user_id)
    };

    let response = reqwest::Client::new()
        .post(format!("http://{address}"))
        .bearer_auth(
            env::var("DEEPWELL_RPC_TOKEN").expect("test RPC token must be configured"),
        )
        .header("X-Deepwell-Site-Id", site_id)
        .header("X-Deepwell-Page", "batch:rollback")
        .header("X-Deepwell-Session-Token", session_token)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "site_ban_set_batch",
            "params": {
                "site_id": site_id,
                "user_ids": [first_user_id, corrupt_user_id],
                "metadata": {
                    "banned_until": null,
                    "reason": "batch rollback probe",
                },
                "created_by": ADMIN_USER_ID,
                "ip_address": common::IP_ADDRESS,
            },
        }))
        .send()
        .await
        .expect("batch rollback RPC request should complete")
        .json::<serde_json::Value>()
        .await
        .expect("batch rollback RPC response should be JSON");
    handle
        .stop()
        .expect("batch rollback RPC server should stop");
    handle.stopped().await;

    state
        .database
        .execute_unprepared(&format!(
            "DROP TRIGGER IF EXISTS batch_ban_rollback_{nonce}_trigger ON relation"
        ))
        .await
        .expect("batch rollback failure trigger should be dropped");
    state
        .database
        .execute_unprepared(&format!(
            "DROP FUNCTION IF EXISTS batch_ban_rollback_{nonce}()"
        ))
        .await
        .expect("batch rollback failure function should be dropped");

    assert!(
        response.get("result").is_none(),
        "corrupted metadata should fail the batch: {response}",
    );
    assert_eq!(
        response["error"]["code"],
        ErrorType::SiteBanRelation.code(),
        "the corrupted metadata failure should be wrapped as a site-ban error: {response}",
    );

    let transaction = state
        .database
        .begin()
        .await
        .expect("batch rollback verification transaction should begin");
    let ctx = ServiceContext::new(&state, &transaction);
    assert!(
        RelationService::get_optional_site_ban(
            &ctx,
            GetSiteBan {
                site_id,
                user_id: first_user_id,
            },
        )
        .await
        .expect("first batch target verification query should succeed")
        .is_none(),
        "a later batch failure must roll back the first target's ban",
    );
    assert!(
        AuditLog::find()
            .filter(audit_log::Column::EventType.eq("site_ban.create"))
            .filter(audit_log::Column::SiteId.eq(site_id))
            .filter(audit_log::Column::UserId.eq(first_user_id))
            .all(&transaction)
            .await
            .expect("first batch target audit verification query should succeed")
            .is_empty(),
        "a later batch failure must roll back the first target's audit event",
    );
    transaction
        .rollback()
        .await
        .expect("batch rollback verification transaction should roll back");
}
