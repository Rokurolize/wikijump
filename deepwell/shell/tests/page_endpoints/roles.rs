/*
 * tests/page_endpoints/roles.rs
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

//! Role endpoints that other endpoints and integration tests call directly.

use super::rpc::{Case, Rpc, USER};
use super::{make_params, request};
use deepwell::endpoints::role;
use deepwell_core::error::{ErrorType, Result};
use deepwell_core::models::role::Model as RoleModel;
use deepwell_core::services::ServiceContext;
use sea_orm::{DatabaseTransaction, TransactionTrait};
use serde_json::{Value, json};

const PARENT: i64 = 2;
const ROLE: i64 = 1;
const CHILD: i64 = 3;

/// A role between a parent and a child that each hold other page permissions.
async fn roles() -> (Rpc, DatabaseTransaction) {
    let rpc = Rpc::new().await;
    rpc.world().set(
        "role",
        [
            json!({"role_id": PARENT, "name": "parent", "parent_role_id": null}),
            json!({"role_id": ROLE, "name": "role", "parent_role_id": PARENT}),
            json!({"role_id": CHILD, "name": "child", "parent_role_id": ROLE}),
        ],
    );
    let held = [
        (PARENT, "create"),
        (PARENT, "edit"),
        (PARENT, "view"),
        (ROLE, "edit"),
        (ROLE, "view"),
        (CHILD, "view"),
    ];
    rpc.world().set(
        "role_permission",
        held.map(|(role_id, action)| {
            json!({
                "role_id": role_id, "resource_type": "page", "action": action,
                "resource_category_id": null,
            })
        }),
    );
    let transaction = rpc.state.database.begin().await.unwrap();
    rpc.world().take_changes();
    (rpc, transaction)
}

fn names(roles: Vec<RoleModel>) -> Vec<String> {
    roles.into_iter().map(|role| role.name).collect()
}

fn assert_error<T: std::fmt::Debug>(result: Result<T>, expected: ErrorType) {
    let error = result.unwrap_err();
    assert_eq!(error.error_type, expected, "{error:?}");
}

#[tokio::test]
async fn role_get_finds_a_role_by_id_or_reports_that_it_is_missing() {
    let (rpc, transaction) = roles().await;
    let ctx = ServiceContext::new(&rpc.state, &transaction);

    let found = role::role_get(
        &ctx,
        make_params(json!({"site_id": 1, "role_reference": ROLE})),
    )
    .await
    .unwrap();
    assert_eq!((found.role_id, found.parent_role_id), (ROLE, Some(PARENT)));

    let missing = make_params(json!({"site_id": 1, "role_reference": 99}));
    assert_error(role::role_get(&ctx, missing).await, ErrorType::Role);
    let malformed = make_params(json!({"site_id": 1}));
    assert_error(role::role_get(&ctx, malformed).await, ErrorType::Role);
}

#[tokio::test]
async fn role_permissions_say_what_can_be_added_or_removed() {
    let (rpc, transaction) = roles().await;
    let ctx = ServiceContext::new(&rpc.state, &transaction);
    let input = json!({"site_id": 1, "role_reference": ROLE});

    let held = role::get_role_permissions(&ctx, make_params(input.clone()))
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(held).unwrap(),
        json!([
            {"resource_type": "page", "resource_category": null, "action": "edit"},
            {"resource_type": "page", "resource_category": null, "action": "view"},
        ])
    );

    let decorated = rpc
        .call("get_decorated_role_permissions", input)
        .await
        .unwrap();
    let state_of = |action: &str| {
        let row = decorated
            .as_array()
            .unwrap()
            .iter()
            .find(|row| {
                let permission = &row["permission"];
                permission["resource_type"] == "page"
                    && permission["resource_category"].is_null()
                    && permission["action"] == action
            })
            .unwrap();
        ["active", "addable", "removable"].map(|name| row[name].as_bool().unwrap())
    };
    // The child still needs "view", and the parent does not hold "delete".
    assert_eq!(state_of("view"), [true, false, false]);
    assert_eq!(state_of("edit"), [true, false, true]);
    assert_eq!(state_of("create"), [false, true, false]);
    assert_eq!(state_of("delete"), [false, false, false]);

    let missing = json!({"site_id": 1, "role_reference": 99});
    let direct = role::get_role_permissions(&ctx, make_params(missing.clone())).await;
    assert_error(direct, ErrorType::Role);
    let refused = rpc.call("get_decorated_role_permissions", missing).await;
    assert_eq!(refused.unwrap_err().code, ErrorType::RoleNotFound.code());
}

#[tokio::test]
async fn role_reparent_needs_permission_and_keeps_the_tree_free_of_cycles() {
    let (rpc, transaction) = roles().await;
    let params = |new_parent_id: i64| -> Value {
        json!({
            "site_id": 1, "role_id": CHILD, "new_parent_id": new_parent_id,
            "reparenting_user_id": 7, "ip_address": "127.0.0.1",
        })
    };
    let ctx = ServiceContext::new(&rpc.state, &transaction)
        .with_request(request(Some(USER), Some(1)));

    let denied = role::role_reparent(&ctx, make_params(params(PARENT))).await;
    assert_error(denied, ErrorType::PermissionDenied);
    assert_eq!(rpc.world().take_changes(), [""; 0]);

    rpc.world().allow(&[("role", "edit")]);
    let ctx = ServiceContext::new(&rpc.state, &transaction)
        .with_request(request(Some(USER), Some(1)));
    let cycle = role::role_reparent(&ctx, make_params(params(CHILD))).await;
    assert_error(cycle, ErrorType::Role);
    assert_eq!(rpc.world().take_changes(), [""; 0]);

    role::role_reparent(&ctx, make_params(params(PARENT)))
        .await
        .unwrap();
    assert_eq!(
        rpc.world().take_changes(),
        ["update role", "insert audit_log"]
    );
}

#[tokio::test]
async fn a_missing_role_cannot_be_deleted() {
    let (rpc, _transaction) = roles().await;
    let case = Case {
        method: "role_delete",
        params: json!({
            "site_id": 1, "role_id": 99, "deleting_user_id": USER,
            "reparent_children": false, "ip_address": "127.0.0.1",
        }),
        tables: &[("role", json!([]))],
        permissions: &[("role", "edit")],
        ..Case::default()
    };
    rpc.check_refusal(case, ErrorType::RoleNotFound).await;
}

#[tokio::test]
async fn nobody_signed_in_can_change_a_role() {
    let (rpc, _transaction) = roles().await;
    let params = json!({
        "site_id": 1, "role_id": ROLE, "expected_role_revision": 1,
        "name": "name", "description": "description", "require_mfa": false,
        "updating_user_id": USER, "ip_address": "127.0.0.1",
    });

    let refused = rpc.call_anonymous("role_update_info", params).await;
    let refused = refused.unwrap_err();
    assert_eq!(
        refused.code,
        ErrorType::NotAuthenticated.code(),
        "{refused:?}"
    );
    assert_eq!(rpc.world().take_changes(), [""; 0]);
}

#[tokio::test]
async fn user_roles_leave_out_the_assigned_roles_of_a_banned_user() {
    let (rpc, transaction) = roles().await;
    let virtual_role = |name: &str| json!({"name": name, "is_virtual": true});
    rpc.world().set(
        "role",
        ["registered", "member", "guest", "banned", "everyone"].map(virtual_role),
    );
    rpc.world().answer(
        r#"INNER JOIN "user_role""#,
        &json!({"table": "role", "rows": [{"name": "reviewer"}]}),
    );
    let ctx = ServiceContext::new(&rpc.state, &transaction);
    let user_roles = async |user_id: Option<i64>| {
        let params = json!({"site_id": 1, "user_id": user_id, "page_reference": null});
        role::get_user_roles(&ctx, make_params(params)).await
    };

    let member = user_roles(Some(USER)).await.unwrap();
    assert_eq!(
        names(member),
        ["reviewer", "registered", "member", "everyone"]
    );
    let visitor = user_roles(None).await.unwrap();
    assert_eq!(names(visitor), ["guest", "everyone"]);

    rpc.world().set(
        "relation",
        [json!({
            "relation_type": "ban", "from_id": USER,
            "metadata": {"banned_until": null, "reason": "spam"},
        })],
    );
    let banned = user_roles(Some(USER)).await.unwrap();
    assert_eq!(names(banned), ["registered", "banned", "everyone"]);

    rpc.world().set(
        "relation",
        [json!({
            "relation_type": "ban", "from_id": USER,
            "metadata": {"banned_until": "tomorrow", "reason": "spam"},
        })],
    );
    assert_error(user_roles(Some(USER)).await, ErrorType::Role);
}
