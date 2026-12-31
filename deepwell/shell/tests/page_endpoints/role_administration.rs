/*
 * tests/page_endpoints/role_administration.rs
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

use super::rpc::{Case, Rpc};
use serde_json::json;

#[tokio::test]
async fn role_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "list_site_roles",
        params: json!({"site_id": 1}),
        returns: json!([{"created_at": "1970-01-01T00:00:00Z", "role_id": 1, "site_id": 1}]),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_staff_sync_get",
        params: json!({"site_id": 1}),
        permissions: &[("role", "edit")],
        returns: json!({
            "created_at": "1970-01-01T00:00:00Z", "created_by": 1, "source_site_id": 1,
            "target_site_id": 1, "updated_at": "1970-01-01T00:00:00Z",
        }),
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn role_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "role_create",
        params: json!({
            "site_id": 1, "name": "name", "description": "description",
            "require_mfa": true, "parent_role_id": 1, "creating_user_id": 1,
            "ip_address": "127.0.0.1",
        }),
        permissions: &[("role", "edit")],
        returns: json!({
            "created_at": "1970-01-01T00:00:00Z", "description": "sample",
            "require_mfa": true, "role_id": 1, "site_id": 1,
        }),
        changes: &["insert role", "insert audit_log", "update role"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "role_delete",
        params: json!({
            "site_id": 1, "role_id": 1, "deleting_user_id": 1,
            "reparent_children": true, "ip_address": "127.0.0.1",
        }),
        permissions: &[("role", "edit")],
        returns: json!({
            "created_at": "1970-01-01T00:00:00Z", "description": "sample",
            "from_wikidot": false, "role_id": 1, "site_id": 1,
        }),
        changes: &["update user_role", "update role", "insert audit_log"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "role_update_info",
        params: json!({
            "site_id": 1, "role_id": 1, "expected_role_revision": 1, "name": "name",
            "description": "description", "require_mfa": true, "updating_user_id": 1,
            "ip_address": "127.0.0.1",
        }),
        permissions: &[("role", "edit")],
        returns: json!({
            "description": "description", "name": "name", "require_mfa": true,
            "role_id": 1, "site_id": 1,
        }),
        changes: &["update role", "insert audit_log"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "role_update_permissions",
        params: json!({
            "site_id": 1, "role_reference": 1, "expected_role_revision": 1,
            "new_permissions": [{"resource_type": "page", "resource_category": 1, "action": "view"}],
            "cascade_removals": true, "updating_user_id": 1, "ip_address": "127.0.0.1",
        }),
        permissions: &[("role", "edit")],
        changes: &["delete role_permission", "insert role_permission", "update role", "insert audit_log"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "user_role_grant",
        params: json!({
            "user_id": 42, "role_id": 1, "site_id": 1, "assigning_user_id": 1,
            "expires_at": null, "ip_address": "127.0.0.1",
        }),
        permissions: &[("role", "assign")],
        returns: json!({
            "assigned_by": 42, "deleted_at": null, "role_id": 1, "site_id": 1,
            "user_id": 42,
        }),
        changes: &["insert user_role", "insert audit_log"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "user_role_revoke",
        params: json!({
            "user_id": 42, "role_id": 1, "site_id": 1, "revoking_user_id": 1,
            "ip_address": "127.0.0.1",
        }),
        permissions: &[("role", "assign")],
        returns: json!({
            "assigned_at": "1970-01-01T00:00:00Z", "assigned_by": 1, "role_id": 1,
            "site_id": 1, "user_id": 42,
        }),
        changes: &["update user_role", "insert audit_log"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_staff_sync_set",
        params: json!({
            "target_site_id": 1, "source_site_id": 2, "actor_user_id": 1,
            "ip_address": "127.0.0.1",
        }),
        permissions: &[("role", "edit")],
        returns: json!({
            "config": {
                "created_at": "1970-01-01T00:00:00Z", "source_site_id": 2,
                "target_site_id": 1,
            },
            "summary": {"assignments_granted": 0, "source_site_id": 1, "target_site_id": 1},
        }),
        changes: &["update site_staff_sync", "insert audit_log", "update role", "delete role_permission", "insert role_permission"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_staff_sync_remove",
        params: json!({
            "target_site_id": 1, "actor_user_id": 1, "keep_synced_roles": true,
            "ip_address": "127.0.0.1",
        }),
        permissions: &[("role", "edit")],
        returns: json!({
            "assignments_revoked": 0, "keep_synced_roles": true, "source_site_id": 1,
            "target_site_id": 1,
        }),
        changes: &["delete site_staff_sync", "insert audit_log"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_staff_sync_run",
        params: json!({"target_site_id": 1, "ip_address": "127.0.0.1"}),
        permissions: &[("role", "edit")],
        returns: json!({
            "assignments_granted": 0, "assignments_revoked": 0, "permissions_synced": 1,
            "source_site_id": 1, "target_site_id": 1,
        }),
        changes: &[
            "update role",
            "delete role_permission",
            "insert role_permission",
        ],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "role_create",
        params: json!({
            "site_id": 1, "name": "name", "description": "description",
            "require_mfa": false, "parent_role_id": 1, "creating_user_id": 1,
            "ip_address": "127.0.0.1",
        }),
        permissions: &[("role", "edit")],
        returns: json!({
            "description": "description", "name": "name", "parent_role_id": 1,
            "role_id": 1, "site_id": 1,
        }),
        changes: &["insert role", "insert audit_log"],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn role_preview_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "role_preview_list_targets",
        params: json!({"viewer_tier": "guest"}),
        returns: json!({"previewable_tiers": [], "viewer_tier": "guest"}),
        ..Case::default()
    })
    .await;
}
