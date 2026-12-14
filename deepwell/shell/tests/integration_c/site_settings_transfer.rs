/*
 * tests/integration_c/site_settings_transfer.rs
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
use deepwell::constants::SYSTEM_USER_ID;
use deepwell::error::prelude::*;
use deepwell::services::RequestContext;
use deepwell::services::forum::{
    CreateForumCategory, CreateForumGroup, ForumService, GetForumStructure,
};
use deepwell::services::membership::{
    CreateMembershipEmailInvitation, MembershipService,
};
use deepwell::services::permission::PermissionService;
use deepwell::services::role::{
    GrantUserRoleInput, InternalCreateRoleInput, RoleService, UpdateRolePermissionsInput,
};
use deepwell::services::settings_transfer::SiteSettingsImportOutput;
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::{Action, Permission, Reference, Resource, UserType};
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_n() -> u64 {
    FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed)
}

async fn create_actor(runner: &TestRunner, n: u64, label: &str) -> i64 {
    UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Settings Transfer {n} {label}"),
            email: format!("settings-transfer-{n}-{label}@email.com"),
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
    .expect("failed to create actor")
    .user_id
}

async fn grant_site_edit(runner: &TestRunner, site_id: i64, user_id: i64, n: u64) {
    let role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: format!("Settings Transfer Role {n}"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("failed to create role");

    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id,
            role_reference: Reference::Id(role.role_id),
            expected_role_revision: role.revision,
            new_permissions: vec![
                Permission {
                    resource_type: Resource::Site,
                    resource_category: None,
                    action: Action::Edit,
                },
                Permission {
                    resource_type: Resource::Role,
                    resource_category: None,
                    action: Action::Assign,
                },
            ],
            cascade_removals: false,
            updating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("failed to set role permissions");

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
    .expect("failed to grant role");
}

fn set_actor(runner: &mut TestRunner, user_id: i64) {
    runner.set_request_context(RequestContext {
        user_id: Some(user_id),
        ..Default::default()
    });
}

fn encode_hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn transfer_user_slug(runner: &TestRunner, user_id: i64) -> String {
    run_endpoint!(runner, user_get, json!({"user": user_id}))
        .expect("user")
        .user
        .unwrap_wikijump()
        .expect("wikijump user")
        .slug
        .clone()
}

async fn create_transfer_site(runner: &TestRunner, n: u64, label: &str) -> i64 {
    run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("{label}-{n}"),
            "name": format!("Settings Transfer {label} {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .site_id
}

async fn export_membership_text(runner: &TestRunner, site_id: i64) -> String {
    let export = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_id,
            "categories": ["membership"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    String::from_utf8(export.document.clone().into()).expect("utf8 toml")
}

async fn import_membership_document(
    runner: &TestRunner,
    site_id: i64,
    document: &str,
) -> SiteSettingsImportOutput {
    run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(document.as_bytes()),
            "categories": ["membership"],
            "ip_address": common::IP_ADDRESS,
        }),
    )
}

async fn add_transfer_member(
    runner: &TestRunner,
    site_id: i64,
    user_id: i64,
    accepted: serde_json::Value,
) {
    run_endpoint!(
        runner,
        membership_set,
        json!({
            "site_id": site_id,
            "user_id": user_id,
            "metadata": {
                "accepted": accepted,
            },
            "created_by": 0,
            "ip_address": common::IP_ADDRESS,
        }),
    );
}

async fn create_transfer_invitation(
    runner: &TestRunner,
    site_id: i64,
    sender_user_id: i64,
    email: &str,
    recipient_name: &str,
    message: &str,
) -> (i64, String) {
    MembershipService::create_email_invitation(
        runner.context(),
        CreateMembershipEmailInvitation {
            site_id,
            sender_user_id,
            email,
            recipient_name,
            message,
            to_contacts: false,
        },
    )
    .await
    .expect("invitation should be created")
}

#[derive(Debug, FromQueryResult)]
struct MembershipInvitationTestRow {
    token_digest: String,
    email: String,
    recipient_name: String,
    message: String,
    to_contacts: bool,
    delivered: bool,
    attempts: i16,
    accepted: bool,
    created_at: time::OffsetDateTime,
    accepted_at: Option<time::OffsetDateTime>,
}

async fn invitation_test_rows(
    runner: &TestRunner,
    site_id: i64,
) -> Vec<MembershipInvitationTestRow> {
    MembershipInvitationTestRow::find_by_statement(Statement::from_sql_and_values(
        runner.context().transaction().get_database_backend(),
        r#"
SELECT token_digest, email, recipient_name, message,
       to_contacts, delivered, attempts, accepted, created_at, accepted_at
FROM membership_email_invitation
WHERE site_id = $1
ORDER BY email ASC, invitation_id ASC
        "#,
        [Value::from(site_id)],
    ))
    .all(runner.context().transaction())
    .await
    .expect("invitation rows should load")
}

#[tokio::test]
async fn settings_transfer_round_trip_and_cross_site_import() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    set_actor(&mut runner, actor);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("settings-xfer-{n}"),
            "name": format!("Settings Transfer {n}"),
            "tagline": "before",
            "description": "desc before",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_id = site.site_id;
    grant_site_edit(&runner, site_id, actor, n).await;

    let site_info =
        run_endpoint!(runner, site_get, json!({"site": site_id})).expect("site exists");
    let initial_revision = site_info.settings.revision;

    run_endpoint!(
        runner,
        site_update,
        json!({
            "site": site_id,
            "expected_settings_revision": initial_revision,
            "user_id": actor,
            "name": format!("Settings Transfer {n} updated"),
            "tagline": "after-tagline",
            "description": "after-description",
            "google_analytics": {"enabled": false, "profile": ""},
            "toolbars": {"top": false, "bottom": false, "promote": false},
            "ban_search_enabled": false,
            "forum_enabled": true,
            "mailto_enabled": true,
            "forum_signatures_enabled": false,
            "block_cross_site_includes": true,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let categories = run_endpoint!(runner, category_get_all, json!({"site": site_id}));
    let default_cat = categories
        .iter()
        .find(|c| c.slug == "_default")
        .expect("default category");
    let default_cat_id = default_cat.category_id;
    let default_cat_rev = default_cat.settings_revision;

    run_endpoint!(
        runner,
        category_update,
        json!({
            "site": site_id,
            "category": default_cat_id,
            "expected_settings_revision": default_cat_rev,
            "user_id": actor,
            "top_bar_page": "nav:top",
            "side_bar_page": "nav:side",
            "rating_enabled": true,
            "rating_permission": "members",
            "rating_visibility": "anonymous",
            "rating_type": "plus",
            "per_page_discussion": true,
            "autonumber_enabled": true,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let export = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_id,
            "categories": ["general", "page_categories"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let export_bytes: Vec<u8> = export.document.clone().into();
    let export_text = String::from_utf8(export_bytes.clone()).expect("utf8 toml");
    assert!(export_text.contains("format = \"wikijump-site-settings\""));
    assert!(export_text.contains("[general]"));
    assert!(export_text.contains("[[page_categories]]"));

    let site_info_after =
        run_endpoint!(runner, site_get, json!({"site": site_id})).expect("site");
    let revision_after_export = site_info_after.settings.revision;

    run_endpoint!(
        runner,
        site_update,
        json!({
            "site": site_id,
            "expected_settings_revision": revision_after_export,
            "user_id": actor,
            "name": format!("Settings Transfer {n} changed"),
            "tagline": "changed-tagline",
            "ban_search_enabled": true,
            "forum_signatures_enabled": true,
            "block_cross_site_includes": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let cats_after = run_endpoint!(runner, category_get_all, json!({"site": site_id}));
    let default_after = cats_after
        .iter()
        .find(|c| c.slug == "_default")
        .expect("default");
    run_endpoint!(
        runner,
        category_update,
        json!({
            "site": site_id,
            "category": default_cat_id,
            "expected_settings_revision": default_after.settings_revision,
            "user_id": actor,
            "top_bar_page": null,
            "rating_enabled": false,
            "autonumber_enabled": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(&export_bytes),
            "categories": ["general", "page_categories"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import.error.is_none(),
        "import should succeed: {:?}",
        import.error
    );
    assert_eq!(import.applied_categories.len(), 2);
    let snapshot: Vec<u8> = import.snapshot.clone().into();
    assert!(!snapshot.is_empty());

    let restored =
        run_endpoint!(runner, site_get, json!({"site": site_id})).expect("site");
    assert_eq!(restored.site.name, format!("Settings Transfer {n} updated"));
    assert_eq!(restored.site.tagline, "after-tagline");
    assert_eq!(restored.site.description, "after-description");
    assert!(!restored.settings.ban_search_enabled);
    assert!(!restored.settings.forum_signatures_enabled);
    assert!(restored.settings.block_cross_site_includes);

    let restored_cats = run_endpoint!(runner, category_get_all, json!({"site": site_id}));
    let restored_default = restored_cats
        .iter()
        .find(|c| c.slug == "_default")
        .expect("default");
    assert_eq!(restored_default.top_bar_page.as_deref(), Some("nav:top"));
    assert_eq!(restored_default.side_bar_page.as_deref(), Some("nav:side"));
    assert_eq!(restored_default.rating_enabled, Some(true));
    assert_eq!(
        restored_default.rating_permission.as_deref(),
        Some("members")
    );
    assert_eq!(
        restored_default.rating_visibility.as_deref(),
        Some("anonymous")
    );
    assert_eq!(restored_default.rating_type.as_deref(), Some("plus"));
    assert_eq!(restored_default.per_page_discussion, Some(true));
    assert!(restored_default.autonumber_enabled);

    let site2 = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("settings-xfer2-{n}"),
            "name": format!("Settings Transfer 2 {n}"),
            "tagline": "other",
            "description": "other",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    grant_site_edit(&runner, site2.site_id, actor, n + 1000).await;
    let import2 = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site2.site_id,
            "document": encode_hex_bytes(&export_bytes),
            "categories": ["general", "page_categories"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import2.error.is_none(),
        "cross-site import should succeed: {:?}",
        import2.error
    );
    let restored2 =
        run_endpoint!(runner, site_get, json!({"site": site2.site_id})).expect("site2");
    assert_eq!(restored2.site.tagline, "after-tagline");
    assert!(!restored2.settings.ban_search_enabled);
}

#[tokio::test]
async fn settings_transfer_requires_site_edit_permission() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let owner = create_actor(&runner, n, "owner").await;
    let other = create_actor(&runner, n, "other").await;
    set_actor(&mut runner, owner);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("settings-xfer-auth-{n}"),
            "name": format!("Settings Transfer Auth {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );

    set_actor(&mut runner, other);
    let export_err = run_endpoint_err!(
        runner,
        site_settings_export,
        json!({
            "site": site.site_id,
            "categories": ["general"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(export_err, ErrorType::PermissionDenied);

    let import_err = run_endpoint_err!(
        runner,
        site_settings_import,
        json!({
            "site": site.site_id,
            "document": encode_hex_bytes(b"format = \"wikijump-site-settings\"\nversion = 1\n"),
            "categories": ["general"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(import_err, ErrorType::PermissionDenied);
}

#[tokio::test]
async fn settings_transfer_import_is_all_or_nothing() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    set_actor(&mut runner, actor);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("settings-xfer-atomic-{n}"),
            "name": format!("Settings Transfer Atomic {n}"),
            "tagline": "original-tagline",
            "description": "original-description",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_id = site.site_id;
    grant_site_edit(&runner, site_id, actor, n).await;

    let export = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_id,
            "categories": ["general", "page_categories"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let export_bytes: Vec<u8> = export.document.clone().into();
    let mut bad_doc = String::from_utf8(export_bytes).expect("utf8");
    let needle = "slug = \"_default\"";
    let pos = bad_doc.find(needle).expect("_default category in export");
    let insert_at = bad_doc[pos..]
        .find("\nautonumber_enabled")
        .map(|i| pos + i)
        .expect("autonumber_enabled");
    bad_doc.insert_str(
        insert_at,
        &format!("\ntemplate_page = \"template:does-not-exist-{n}\""),
    );

    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(bad_doc.as_bytes()),
            "categories": ["general", "page_categories"],
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert!(import.error.is_some(), "import should fail");
    assert_eq!(import.applied_categories.len(), 0);
    assert_eq!(import.failed_category.as_deref(), Some("page_categories"));
    assert!(import.failed_field.is_some());
    let snapshot: Vec<u8> = import.snapshot.clone().into();
    let snapshot_text = String::from_utf8(snapshot).expect("snapshot utf8");
    assert!(snapshot_text.contains("original-tagline"));

    let after = run_endpoint!(runner, site_get, json!({"site": site_id})).expect("site");
    assert_eq!(after.site.tagline, "original-tagline");
    assert_eq!(after.site.name, format!("Settings Transfer Atomic {n}"));
}

#[tokio::test]
async fn settings_transfer_bans_round_trip() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    let banned_user = create_actor(&runner, n, "banned").await;
    set_actor(&mut runner, actor);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("settings-xfer-bans-{n}"),
            "name": format!("Settings Transfer Bans {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_id = site.site_id;
    grant_site_edit(&runner, site_id, actor, n).await;

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": banned_user,
            "created_by": actor,
            "metadata": {
                "banned_until": null,
                "public_reason": "public-reason",
                "private_reason": "private-reason",
            },
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let export = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_id,
            "categories": ["bans"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let export_bytes: Vec<u8> = export.document.clone().into();
    let export_text = String::from_utf8(export_bytes.clone()).expect("utf8 toml");
    assert!(export_text.contains("[[bans]]"));
    assert!(export_text.contains("user_slug"));
    assert!(export_text.contains("public-reason"));
    assert!(export_text.contains("private-reason"));

    run_endpoint!(
        runner,
        site_ban_remove,
        json!({
            "site_id": site_id,
            "user_id": banned_user,
            "removed_by": actor,
            "reason": "clear for import test",
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let ban_after_remove = run_endpoint!(
        runner,
        site_ban_get,
        json!({
            "site_id": site_id,
            "user_id": banned_user,
        }),
    );
    assert!(
        ban_after_remove.is_none(),
        "ban should be removed before import"
    );

    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(&export_bytes),
            "categories": ["bans"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import.error.is_none(),
        "bans import should succeed: {:?}",
        import.error
    );
    assert_eq!(import.applied_categories, vec![String::from("bans")]);

    let reexport = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_id,
            "categories": ["bans"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let reexport_text =
        String::from_utf8(reexport.document.clone().into()).expect("utf8 toml");
    assert!(reexport_text.contains("[[bans]]"));
    assert!(reexport_text.contains("public-reason"));
    assert!(reexport_text.contains("private-reason"));
}

#[tokio::test]
async fn settings_transfer_bans_unresolvable_user_fails_with_snapshot() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    let banned_user = create_actor(&runner, n, "banned").await;
    set_actor(&mut runner, actor);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("settings-xfer-bans-fail-{n}"),
            "name": format!("Settings Transfer Bans Fail {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_id = site.site_id;
    grant_site_edit(&runner, site_id, actor, n).await;

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": banned_user,
            "created_by": actor,
            "metadata": {
                "banned_until": null,
                "public_reason": "existing-public",
                "private_reason": "existing-private",
            },
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let banned_user_info =
        run_endpoint!(runner, user_get, json!({"user": banned_user})).expect("user");
    let banned_slug = banned_user_info
        .user
        .unwrap_wikijump()
        .expect("wikijump user")
        .slug
        .clone();

    let bad_doc = format!(
        "format = \"wikijump-site-settings\"\nversion = 1\n\n[[bans]]\nuser_slug = \"{banned_slug}\"\npublic_reason = \"new-public\"\nprivate_reason = \"new-private\"\n\n[[bans]]\nuser_slug = \"no-such-user-{n}\"\npublic_reason = \"bad\"\nprivate_reason = \"bad\"\n"
    );

    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(bad_doc.as_bytes()),
            "categories": ["bans"],
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert!(import.error.is_some(), "import should fail");
    assert_eq!(import.applied_categories.len(), 0);
    assert_eq!(import.failed_category.as_deref(), Some("bans"));
    assert_eq!(import.failed_field.as_deref(), Some("user_slug"));
    let snapshot: Vec<u8> = import.snapshot.clone().into();
    let snapshot_text = String::from_utf8(snapshot).expect("snapshot utf8");
    assert!(snapshot_text.contains("[[bans]]"));
    assert!(snapshot_text.contains(&banned_slug));

    let reexport = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_id,
            "categories": ["bans"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let reexport_text =
        String::from_utf8(reexport.document.clone().into()).expect("utf8 toml");
    assert!(reexport_text.contains("existing-public"));
    assert!(reexport_text.contains("existing-private"));
    assert!(
        !reexport_text.contains("new-public"),
        "partial ban state must not be applied"
    );
}

#[tokio::test]
async fn settings_transfer_bans_duplicate_replaces_existing() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    let banned_user = create_actor(&runner, n, "banned").await;
    set_actor(&mut runner, actor);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("settings-xfer-bans-dup-{n}"),
            "name": format!("Settings Transfer Bans Dup {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_id = site.site_id;
    grant_site_edit(&runner, site_id, actor, n).await;

    run_endpoint!(
        runner,
        site_ban_set,
        json!({
            "site_id": site_id,
            "user_id": banned_user,
            "created_by": actor,
            "metadata": {
                "banned_until": null,
                "public_reason": "old-public",
                "private_reason": "old-private",
            },
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let banned_user_info =
        run_endpoint!(runner, user_get, json!({"user": banned_user})).expect("user");
    let banned_slug = banned_user_info
        .user
        .unwrap_wikijump()
        .expect("wikijump user")
        .slug
        .clone();

    let doc = format!(
        "format = \"wikijump-site-settings\"\nversion = 1\n\n[[bans]]\nuser_slug = \"{banned_slug}\"\npublic_reason = \"new-public\"\nprivate_reason = \"new-private\"\n"
    );

    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(doc.as_bytes()),
            "categories": ["bans"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import.error.is_none(),
        "duplicate replace import should succeed: {:?}",
        import.error
    );

    let reexport = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_id,
            "categories": ["bans"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let reexport_text =
        String::from_utf8(reexport.document.clone().into()).expect("utf8 toml");
    assert!(reexport_text.contains("new-public"));
    assert!(reexport_text.contains("new-private"));
    assert!(!reexport_text.contains("old-public"));
    assert!(!reexport_text.contains("old-private"));
}

#[tokio::test]
async fn settings_transfer_roles_round_trip_and_cross_site_import() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    set_actor(&mut runner, actor);

    let site_a = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("roles-xfer-a-{n}"),
            "name": format!("Roles Transfer A {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_a_id = site_a.site_id;
    grant_site_edit(&runner, site_a_id, actor, n).await;

    // Create a custom role on site A.
    let custom_role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id: site_a_id,
            name: format!("custom-role-{n}"),
            description: Some(String::from("Custom role for transfer")),
            is_virtual: false,
            parent_role_id: Some(
                RoleService::get(
                    runner.context(),
                    site_a_id,
                    Reference::Slug(std::borrow::Cow::Borrowed("admin")),
                )
                .await
                .expect("admin role")
                .role_id,
            ),
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("create custom role");

    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id: site_a_id,
            role_reference: Reference::Id(custom_role.role_id),
            expected_role_revision: custom_role.revision,
            new_permissions: vec![Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }],
            cascade_removals: false,
            updating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("set custom role permissions");

    let export = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_a_id,
            "categories": ["roles"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let export_bytes: Vec<u8> = export.document.clone().into();
    let export_text = String::from_utf8(export_bytes.clone()).expect("utf8 toml");
    assert!(export_text.contains("[[roles]]"));
    assert!(export_text.contains(&format!("custom-role-{n}")));
    assert!(export_text.contains("page:view"));

    let site_b = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("roles-xfer-b-{n}"),
            "name": format!("Roles Transfer B {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_b_id = site_b.site_id;
    grant_site_edit(&runner, site_b_id, actor, n + 1000).await;

    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_b_id,
            "document": encode_hex_bytes(&export_bytes),
            "categories": ["roles"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import.error.is_none(),
        "roles import should succeed: {:?}",
        import.error
    );
    assert_eq!(import.applied_categories, vec![String::from("roles")]);

    // Compare roles by exporting from site B.
    let reexport = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_b_id,
            "categories": ["roles"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let reexport_text =
        String::from_utf8(reexport.document.clone().into()).expect("utf8 toml");

    let a_doc: toml::Value = toml::from_str(&export_text).expect("parse a");
    let b_doc: toml::Value = toml::from_str(&reexport_text).expect("parse b");
    let mut a_roles = a_doc["roles"].as_array().expect("roles array").clone();
    let mut b_roles = b_doc["roles"].as_array().expect("roles array").clone();
    let sort_key = |v: &toml::Value| v["name"].as_str().unwrap_or("").to_string();
    a_roles.sort_by_key(sort_key);
    b_roles.sort_by_key(sort_key);

    // REPLACE-by-name: roles present in the import must match exactly on the
    // target site; roles not in the import are left unchanged.
    let b_by_name: std::collections::BTreeMap<String, toml::Value> =
        b_roles.iter().map(|r| (sort_key(r), r.clone())).collect();
    for a_role in &a_roles {
        let name = sort_key(a_role);
        let b_role = b_by_name
            .get(&name)
            .unwrap_or_else(|| panic!("imported role '{name}' missing on target site"));
        assert_eq!(
            a_role, b_role,
            "role '{name}' should be equal after cross-site import"
        );
    }
}

#[tokio::test]
async fn settings_transfer_roles_builtin_match_without_duplication() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    set_actor(&mut runner, actor);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("roles-xfer-nodup-{n}"),
            "name": format!("Roles NoDup {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_id = site.site_id;
    grant_site_edit(&runner, site_id, actor, n).await;

    let roles_before = RoleService::get_all_roles_for_site(runner.context(), site_id)
        .await
        .expect("roles before");
    let count_before = roles_before.len();

    let export = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_id,
            "categories": ["roles"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let export_bytes: Vec<u8> = export.document.clone().into();

    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(&export_bytes),
            "categories": ["roles"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import.error.is_none(),
        "import should succeed: {:?}",
        import.error
    );

    let roles_after = RoleService::get_all_roles_for_site(runner.context(), site_id)
        .await
        .expect("roles after");
    assert_eq!(
        roles_after.len(),
        count_before,
        "built-in roles must not be duplicated"
    );

    let mut names: Vec<String> = roles_after.iter().map(|r| r.name.clone()).collect();
    names.sort();
    let mut dedup = names.clone();
    dedup.dedup();
    assert_eq!(names, dedup, "role names must be unique");
}

#[tokio::test]
async fn settings_transfer_roles_unknown_permission_refused_atomically() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    set_actor(&mut runner, actor);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("roles-xfer-badperm-{n}"),
            "name": format!("Roles BadPerm {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_id = site.site_id;
    grant_site_edit(&runner, site_id, actor, n).await;

    let roles_before = RoleService::get_all_roles_for_site(runner.context(), site_id)
        .await
        .expect("roles before");

    let bad_doc = r#"format = "wikijump-site-settings"
version = 1

[[roles]]
name = "member"
description = "Regular site member"
is_virtual = true
parent_role = "root"
permissions = ["page:view", "page:not-a-real-action"]
"#
    .to_string();

    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(bad_doc.as_bytes()),
            "categories": ["roles"],
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert!(
        import.error.is_some(),
        "import should fail on unknown permission"
    );
    assert_eq!(import.applied_categories.len(), 0);
    assert_eq!(import.failed_category.as_deref(), Some("roles"));
    assert_eq!(import.failed_field.as_deref(), Some("permissions"));
    let snapshot: Vec<u8> = import.snapshot.clone().into();
    assert!(
        !snapshot.is_empty(),
        "snapshot should be present on failure"
    );

    let roles_after = RoleService::get_all_roles_for_site(runner.context(), site_id)
        .await
        .expect("roles after");
    assert_eq!(
        roles_before.len(),
        roles_after.len(),
        "no partial role changes should be applied"
    );
}

#[tokio::test]
async fn settings_transfer_roles_staff_marker_has_no_permissions() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    set_actor(&mut runner, actor);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("roles-xfer-staff-{n}"),
            "name": format!("Roles Staff {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_id = site.site_id;
    grant_site_edit(&runner, site_id, actor, n).await;

    let export = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_id,
            "categories": ["roles"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let export_text =
        String::from_utf8(export.document.clone().into()).expect("utf8 toml");
    let doc: toml::Value = toml::from_str(&export_text).expect("parse");
    let roles = doc["roles"].as_array().expect("roles");
    let staff = roles
        .iter()
        .find(|r| r["name"].as_str() == Some("staff"))
        .expect("staff role present");
    let perms = staff["permissions"].as_array().expect("permissions array");
    assert!(
        perms.is_empty(),
        "staff marker role must export with no permissions"
    );

    // Importing a staff role with permissions must be refused atomically.
    let bad_doc = r#"format = "wikijump-site-settings"
version = 1

[[roles]]
name = "staff"
description = "Staff designation marker without inherent permissions"
is_virtual = false
parent_role = "member"
permissions = ["page:view"]
"#;
    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(bad_doc.as_bytes()),
            "categories": ["roles"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import.error.is_some(),
        "staff with permissions must be refused"
    );
    assert_eq!(import.applied_categories.len(), 0);
    assert_eq!(import.failed_category.as_deref(), Some("roles"));
}

#[tokio::test]
async fn settings_transfer_forum_structure_round_trip_cross_site_and_ordering() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    set_actor(&mut runner, actor);

    let site_a = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("forum-xfer-a-{n}"),
            "name": format!("Forum Transfer A {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_a_id = site_a.site_id;
    grant_site_edit(&runner, site_a_id, actor, n).await;

    let group_b = ForumService::create_group(
        runner.context(),
        CreateForumGroup {
            site_id: site_a_id,
            user_id: actor,
            name: format!("Group B {n}"),
            description: String::from("second group"),
            visible: true,
            sort_index: Some(20),
            from_wikidot: false,
        },
    )
    .await
    .expect("create group b");

    let group_a = ForumService::create_group(
        runner.context(),
        CreateForumGroup {
            site_id: site_a_id,
            user_id: actor,
            name: format!("Group A {n}"),
            description: String::from("first group"),
            visible: false,
            sort_index: Some(10),
            from_wikidot: false,
        },
    )
    .await
    .expect("create group a");

    ForumService::create_category(
        runner.context(),
        CreateForumCategory {
            forum_group_id: group_a.forum_group_id,
            user_id: actor,
            name: format!("Cat A2 {n}"),
            description: String::from("cat a2"),
            sort_index: Some(5),
            max_nest_level: Some(3),
            per_page_discussion: Some(true),
            layout: Some(String::from("wikidot")),
            from_wikidot: false,
        },
    )
    .await
    .expect("create cat a2");

    ForumService::create_category(
        runner.context(),
        CreateForumCategory {
            forum_group_id: group_a.forum_group_id,
            user_id: actor,
            name: format!("Cat A1 {n}"),
            description: String::from("cat a1"),
            sort_index: Some(1),
            max_nest_level: Some(0),
            per_page_discussion: Some(false),
            layout: None,
            from_wikidot: false,
        },
    )
    .await
    .expect("create cat a1");

    ForumService::create_category(
        runner.context(),
        CreateForumCategory {
            forum_group_id: group_b.forum_group_id,
            user_id: actor,
            name: format!("Cat B1 {n}"),
            description: String::from("cat b1"),
            sort_index: Some(7),
            max_nest_level: None,
            per_page_discussion: None,
            layout: None,
            from_wikidot: false,
        },
    )
    .await
    .expect("create cat b1");

    let export = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_a_id,
            "categories": ["forum_structure"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let export_bytes: Vec<u8> = export.document.clone().into();
    let export_text = String::from_utf8(export_bytes.clone()).expect("utf8 toml");
    assert!(
        export_text.contains("[forum_structure"),
        "export missing forum_structure:\n{export_text}"
    );
    assert!(export_text.contains(&format!("Group A {n}")));

    let site_b = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("forum-xfer-b-{n}"),
            "name": format!("Forum Transfer B {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_b_id = site_b.site_id;
    grant_site_edit(&runner, site_b_id, actor, n + 1000).await;

    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_b_id,
            "document": encode_hex_bytes(&export_bytes),
            "categories": ["forum_structure"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import.error.is_none(),
        "forum_structure import should succeed: {:?}",
        import.error
    );
    assert_eq!(
        import.applied_categories,
        vec![String::from("forum_structure")]
    );

    let reexport = run_endpoint!(
        runner,
        site_settings_export,
        json!({
            "site": site_b_id,
            "categories": ["forum_structure"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let reexport_text =
        String::from_utf8(reexport.document.clone().into()).expect("utf8 toml");
    let a_doc: toml::Value = toml::from_str(&export_text).expect("parse a");
    let b_doc: toml::Value = toml::from_str(&reexport_text).expect("parse b");
    assert_eq!(
        a_doc["forum_structure"], b_doc["forum_structure"],
        "forum structure should round-trip exactly"
    );

    // Ordering preserved exactly: assert sort_index values explicitly.
    let b_groups = b_doc["forum_structure"]["groups"]
        .as_array()
        .expect("groups array");
    let mut group_sorts: Vec<(String, i64)> = b_groups
        .iter()
        .map(|g| {
            (
                g["name"].as_str().unwrap().to_string(),
                g["sort_index"].as_integer().unwrap(),
            )
        })
        .collect();
    group_sorts.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        group_sorts,
        vec![(format!("Group A {n}"), 10), (format!("Group B {n}"), 20),]
    );

    let b_cats = b_doc["forum_structure"]["categories"]
        .as_array()
        .expect("categories array");
    let mut cat_sorts: Vec<(String, String, i64)> = b_cats
        .iter()
        .map(|c| {
            (
                c["group"].as_str().unwrap().to_string(),
                c["name"].as_str().unwrap().to_string(),
                c["sort_index"].as_integer().unwrap(),
            )
        })
        .collect();
    cat_sorts.sort();
    assert_eq!(
        cat_sorts,
        vec![
            (format!("Group A {n}"), format!("Cat A1 {n}"), 1),
            (format!("Group A {n}"), format!("Cat A2 {n}"), 5),
            (format!("Group B {n}"), format!("Cat B1 {n}"), 7),
        ]
    );

    // REPLACE-by-key, never deletes: add a group on B not in import, re-import, it remains.
    let extra_group = ForumService::create_group(
        runner.context(),
        CreateForumGroup {
            site_id: site_b_id,
            user_id: actor,
            name: format!("Extra B {n}"),
            description: String::from("not in import"),
            visible: true,
            sort_index: Some(99),
            from_wikidot: false,
        },
    )
    .await
    .expect("create extra group on b");

    let import2 = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_b_id,
            "document": encode_hex_bytes(&export_bytes),
            "categories": ["forum_structure"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import2.error.is_none(),
        "re-import should succeed: {:?}",
        import2.error
    );

    let structure_b = ForumService::get_structure(
        runner.context(),
        GetForumStructure {
            site_id: site_b_id,
            include_deleted: false,
            visible_groups_only: false,
        },
    )
    .await
    .expect("get structure b");
    assert!(
        structure_b
            .iter()
            .any(|g| g.group.forum_group_id == extra_group.forum_group_id),
        "non-imported group must remain after import"
    );
}

#[tokio::test]
async fn settings_transfer_forum_structure_unknown_parent_refused_atomically() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    set_actor(&mut runner, actor);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("forum-xfer-badparent-{n}"),
            "name": format!("Forum BadParent {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_id = site.site_id;
    grant_site_edit(&runner, site_id, actor, n).await;

    let before = ForumService::get_structure(
        runner.context(),
        GetForumStructure {
            site_id,
            include_deleted: false,
            visible_groups_only: false,
        },
    )
    .await
    .expect("structure before");

    let bad_doc = format!(
        r#"format = "wikijump-site-settings"
version = 1

[forum_structure]

[[forum_structure.categories]]
name = "Orphan Cat {n}"
group = "Missing Group {n}"
description = ""
sort_index = 0
"#
    );

    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(bad_doc.as_bytes()),
            "categories": ["forum_structure"],
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert!(import.error.is_some(), "unknown parent should be refused");
    assert_eq!(import.applied_categories.len(), 0);
    assert_eq!(import.failed_category.as_deref(), Some("forum_structure"));
    assert_eq!(import.failed_field.as_deref(), Some("categories.group"));
    let snapshot: Vec<u8> = import.snapshot.clone().into();
    assert!(
        !snapshot.is_empty(),
        "snapshot should be present on failure"
    );

    let after = ForumService::get_structure(
        runner.context(),
        GetForumStructure {
            site_id,
            include_deleted: false,
            visible_groups_only: false,
        },
    )
    .await
    .expect("structure after");
    assert_eq!(before.len(), after.len(), "no partial changes applied");
}

#[tokio::test]
async fn settings_transfer_forum_structure_duplicate_keys_refused_atomically() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "owner").await;
    set_actor(&mut runner, actor);

    let site = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("forum-xfer-dup-{n}"),
            "name": format!("Forum Dup {n}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": "wikidot",
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let site_id = site.site_id;
    grant_site_edit(&runner, site_id, actor, n).await;

    // Duplicate group name.
    let dup_group_doc = format!(
        r#"format = "wikijump-site-settings"
version = 1

[forum_structure]

[[forum_structure.groups]]
name = "Dup Group {n}"
description = ""
visible = true
sort_index = 0

[[forum_structure.groups]]
name = "Dup Group {n}"
description = "again"
visible = true
sort_index = 1
"#
    );
    let import = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(dup_group_doc.as_bytes()),
            "categories": ["forum_structure"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import.error.is_some(),
        "duplicate group name should be refused"
    );
    assert_eq!(import.applied_categories.len(), 0);
    assert_eq!(import.failed_category.as_deref(), Some("forum_structure"));
    assert_eq!(import.failed_field.as_deref(), Some("groups.name"));

    // Duplicate category key within same group.
    let dup_cat_doc = format!(
        r#"format = "wikijump-site-settings"
version = 1

[forum_structure]

[[forum_structure.groups]]
name = "G {n}"
description = ""
visible = true
sort_index = 0

[[forum_structure.categories]]
name = "C {n}"
group = "G {n}"
description = ""
sort_index = 0

[[forum_structure.categories]]
name = "C {n}"
group = "G {n}"
description = "again"
sort_index = 1
"#
    );
    let import2 = run_endpoint!(
        runner,
        site_settings_import,
        json!({
            "site": site_id,
            "document": encode_hex_bytes(dup_cat_doc.as_bytes()),
            "categories": ["forum_structure"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        import2.error.is_some(),
        "duplicate category key should be refused"
    );
    assert_eq!(import2.applied_categories.len(), 0);
    assert_eq!(import2.failed_category.as_deref(), Some("forum_structure"));
    assert_eq!(import2.failed_field.as_deref(), Some("categories.name"));

    let after = ForumService::get_structure(
        runner.context(),
        GetForumStructure {
            site_id,
            include_deleted: false,
            visible_groups_only: false,
        },
    )
    .await
    .expect("structure after");
    assert!(after.is_empty(), "no partial changes applied");
}

#[tokio::test]
async fn settings_transfer_membership_round_trip_and_cross_site_import() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "membership-owner").await;
    let member_user = create_actor(&runner, n, "member").await;
    let invited_user = create_actor(&runner, n, "invited").await;
    set_actor(&mut runner, actor);

    let source_site_id = create_transfer_site(&runner, n, "membership-xfer-a").await;
    grant_site_edit(&runner, source_site_id, actor, n).await;
    add_transfer_member(
        &runner,
        source_site_id,
        member_user,
        json!({"cause": "accepted", "user_id": actor}),
    )
    .await;
    add_transfer_member(
        &runner,
        source_site_id,
        invited_user,
        json!({"cause": "invitation", "user_id": actor}),
    )
    .await;

    let export_text = export_membership_text(&runner, source_site_id).await;
    assert!(export_text.contains("[membership]"));
    assert!(export_text.contains("[[membership.members]]"));
    assert!(export_text.contains("accepted_cause = \"accepted\""));
    assert!(export_text.contains("accepted_cause = \"invitation\""));
    let actor_slug = transfer_user_slug(&runner, actor).await;
    assert!(export_text.contains(&format!("accepted_user_slug = \"{actor_slug}\"")));

    let source_doc: toml::Value = toml::from_str(&export_text).expect("parse source");
    let source_members = source_doc["membership"]["members"]
        .as_array()
        .expect("members array")
        .clone();
    assert!(
        source_members
            .iter()
            .all(|member| member.get("roles").is_none()),
        "role assignments belong to the roles category and must not travel in membership records",
    );

    let target_site_id = create_transfer_site(&runner, n, "membership-xfer-b").await;
    grant_site_edit(&runner, target_site_id, actor, n + 1000).await;
    let import = import_membership_document(&runner, target_site_id, &export_text).await;
    assert!(
        import.error.is_none(),
        "membership import should succeed: {:?}",
        import.error
    );
    assert_eq!(import.applied_categories, vec![String::from("membership")]);

    let reexport_text = export_membership_text(&runner, target_site_id).await;
    let target_doc: toml::Value = toml::from_str(&reexport_text).expect("parse target");
    let target_members = target_doc["membership"]["members"]
        .as_array()
        .expect("members array")
        .clone();
    assert_eq!(
        source_members, target_members,
        "membership records, causes, actor slugs, and joined timestamps should survive cross-site import",
    );
}

#[tokio::test]
async fn settings_transfer_invitations_round_trip_with_state_without_secret() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "invitation-owner").await;
    set_actor(&mut runner, actor);

    let source_site_id = create_transfer_site(&runner, n, "invitation-xfer-a").await;
    grant_site_edit(&runner, source_site_id, actor, n).await;
    let email = format!("invited-transfer-{n}@example.com");
    let (invitation_id, token) = create_transfer_invitation(
        &runner,
        source_site_id,
        actor,
        &email,
        "Transfer Recipient",
        "Please join the transferred site",
    )
    .await;
    runner
        .context()
        .transaction()
        .execute_raw(Statement::from_sql_and_values(
            runner.context().transaction().get_database_backend(),
            "UPDATE membership_email_invitation SET delivered = TRUE, attempts = 3 WHERE invitation_id = $1",
            [Value::from(invitation_id)],
        ))
        .await
        .expect("invitation delivery-state fixture should update");

    let source_rows = invitation_test_rows(&runner, source_site_id).await;
    assert_eq!(source_rows.len(), 1);
    let source_row = &source_rows[0];

    let export_text = export_membership_text(&runner, source_site_id).await;
    assert!(export_text.contains("[[membership.invitations]]"));
    assert!(export_text.contains(&format!("email = \"{email}\"")));
    assert!(export_text.contains("recipient_name = \"Transfer Recipient\""));
    assert!(export_text.contains("delivered = true"));
    assert!(export_text.contains("attempts = 3"));
    assert!(export_text.contains("accepted = false"));
    assert!(
        !export_text.contains(&token),
        "the live invitation token must never be exported",
    );
    assert!(
        !export_text.contains(&source_row.token_digest),
        "the invitation token digest must never be exported",
    );

    let source_doc: toml::Value = toml::from_str(&export_text).expect("parse source");
    let source_invitations = source_doc["membership"]["invitations"]
        .as_array()
        .expect("invitations array")
        .clone();

    let target_site_id = create_transfer_site(&runner, n, "invitation-xfer-b").await;
    grant_site_edit(&runner, target_site_id, actor, n + 1000).await;
    let import = import_membership_document(&runner, target_site_id, &export_text).await;
    assert!(
        import.error.is_none(),
        "invitation import should succeed: {:?}",
        import.error
    );

    let reexport_text = export_membership_text(&runner, target_site_id).await;
    let target_doc: toml::Value = toml::from_str(&reexport_text).expect("parse target");
    let target_invitations = target_doc["membership"]["invitations"]
        .as_array()
        .expect("invitations array")
        .clone();
    assert_eq!(
        source_invitations, target_invitations,
        "pending invitation state and creation time should survive cross-site import",
    );

    let target_rows = invitation_test_rows(&runner, target_site_id).await;
    assert_eq!(target_rows.len(), 1);
    assert_eq!(target_rows[0].email, source_row.email);
    assert_eq!(target_rows[0].created_at, source_row.created_at);
    assert!(target_rows[0].delivered);
    assert_eq!(target_rows[0].attempts, 3);
    assert!(!target_rows[0].accepted);
    assert_eq!(target_rows[0].accepted_at, None);
    assert_ne!(
        target_rows[0].token_digest, source_row.token_digest,
        "import must not clone the invitation secret digest",
    );
}

#[tokio::test]
async fn settings_transfer_membership_unresolvable_users_fail_atomically() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "unresolvable-owner").await;
    let member_user = create_actor(&runner, n, "existing-member").await;
    set_actor(&mut runner, actor);

    let site_id = create_transfer_site(&runner, n, "membership-unresolved").await;
    grant_site_edit(&runner, site_id, actor, n).await;
    add_transfer_member(
        &runner,
        site_id,
        member_user,
        json!({"cause": "self_joined"}),
    )
    .await;
    let member_slug = transfer_user_slug(&runner, member_user).await;
    let actor_slug = transfer_user_slug(&runner, actor).await;

    let bad_member_doc = format!(
        "format = \"wikijump-site-settings\"\nversion = 1\n\n[membership]\n\n[[membership.members]]\nuser_slug = \"{member_slug}\"\naccepted_cause = \"accepted\"\naccepted_user_slug = \"{actor_slug}\"\n\n[[membership.members]]\nuser_slug = \"no-such-user-{n}\"\naccepted_cause = \"self_joined\"\n"
    );
    let import = import_membership_document(&runner, site_id, &bad_member_doc).await;
    assert!(import.error.is_some(), "unknown member user must fail");
    assert_eq!(import.applied_categories.len(), 0);
    assert_eq!(import.failed_category.as_deref(), Some("membership"));
    assert_eq!(import.failed_field.as_deref(), Some("user_slug"));
    let snapshot: Vec<u8> = import.snapshot.clone().into();
    let snapshot_text = String::from_utf8(snapshot).expect("snapshot utf8");
    assert!(snapshot_text.contains(&member_slug));

    let relation = run_endpoint!(
        runner,
        membership_get,
        json!({"site_id": site_id, "user_id": member_user}),
    )
    .expect("existing membership should remain");
    assert_eq!(relation.metadata["accepted"]["cause"], "self_joined");

    let bad_invitation_doc = format!(
        "format = \"wikijump-site-settings\"\nversion = 1\n\n[membership]\n\n[[membership.invitations]]\nemail = \"valid-{n}@example.com\"\nsender_user_slug = \"{actor_slug}\"\nrecipient_name = \"Valid Recipient\"\nmessage = \"valid\"\nto_contacts = false\ndelivered = false\nattempts = 0\naccepted = false\ncreated_at = \"2025-01-02T03:04:05Z\"\n\n[[membership.invitations]]\nemail = \"invalid-{n}@example.com\"\nsender_user_slug = \"no-such-user-{n}\"\nrecipient_name = \"Invalid Sender\"\nmessage = \"invalid\"\nto_contacts = false\ndelivered = false\nattempts = 0\naccepted = false\ncreated_at = \"2025-01-02T03:04:05Z\"\n"
    );
    let import = import_membership_document(&runner, site_id, &bad_invitation_doc).await;
    assert!(
        import.error.is_some(),
        "unknown invitation sender must fail"
    );
    assert_eq!(import.applied_categories.len(), 0);
    assert_eq!(import.failed_category.as_deref(), Some("membership"));
    assert_eq!(import.failed_field.as_deref(), Some("sender_user_slug"));
    assert!(
        invitation_test_rows(&runner, site_id).await.is_empty(),
        "no partial invitation should be applied",
    );
}

#[tokio::test]
async fn settings_transfer_membership_replaces_keys_and_refuses_document_duplicates() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let actor = create_actor(&runner, n, "duplicate-owner").await;
    let member_user = create_actor(&runner, n, "replace-member").await;
    let other_member = create_actor(&runner, n, "other-member").await;
    set_actor(&mut runner, actor);

    let site_id = create_transfer_site(&runner, n, "membership-duplicates").await;
    grant_site_edit(&runner, site_id, actor, n).await;
    add_transfer_member(
        &runner,
        site_id,
        member_user,
        json!({"cause": "self_joined"}),
    )
    .await;
    add_transfer_member(
        &runner,
        site_id,
        other_member,
        json!({"cause": "self_joined"}),
    )
    .await;
    let replaced_email = format!("replace-{n}@example.com");
    let other_email = format!("other-{n}@example.com");
    create_transfer_invitation(
        &runner,
        site_id,
        actor,
        &replaced_email,
        "Old Recipient",
        "old message",
    )
    .await;
    create_transfer_invitation(
        &runner,
        site_id,
        actor,
        &other_email,
        "Other Recipient",
        "other message",
    )
    .await;

    let member_slug = transfer_user_slug(&runner, member_user).await;
    let actor_slug = transfer_user_slug(&runner, actor).await;
    let replace_doc = format!(
        "format = \"wikijump-site-settings\"\nversion = 1\n\n[membership]\n\n[[membership.members]]\nuser_slug = \"{member_slug}\"\naccepted_cause = \"imported\"\njoined_at = \"2024-01-02T03:04:05Z\"\n\n[[membership.invitations]]\nemail = \"{replaced_email}\"\nsender_user_slug = \"{actor_slug}\"\nrecipient_name = \"New Recipient\"\nmessage = \"new message\"\nto_contacts = true\ndelivered = true\nattempts = 4\naccepted = false\ncreated_at = \"2024-02-03T04:05:06Z\"\n"
    );
    let import = import_membership_document(&runner, site_id, &replace_doc).await;
    assert!(
        import.error.is_none(),
        "REPLACE-by-key import should succeed: {:?}",
        import.error
    );

    let relation = run_endpoint!(
        runner,
        membership_get,
        json!({"site_id": site_id, "user_id": member_user}),
    )
    .expect("replaced membership should exist");
    assert_eq!(relation.metadata["accepted"]["cause"], "imported");
    let expected_joined_at = time::OffsetDateTime::parse(
        "2024-01-02T03:04:05Z",
        &time::format_description::well_known::Rfc3339,
    )
    .expect("fixture timestamp");
    assert_eq!(relation.created_at, expected_joined_at);
    run_endpoint!(
        runner,
        membership_get,
        json!({"site_id": site_id, "user_id": other_member}),
    )
    .expect("membership absent from the document must not be deleted");

    let rows = invitation_test_rows(&runner, site_id).await;
    assert_eq!(rows.len(), 2, "unlisted invitations must not be deleted");
    let replaced = rows
        .iter()
        .find(|row| row.email == replaced_email)
        .expect("replaced invitation");
    assert_eq!(replaced.recipient_name, "New Recipient");
    assert_eq!(replaced.message, "new message");
    assert!(replaced.to_contacts);
    assert!(replaced.delivered);
    assert_eq!(replaced.attempts, 4);
    assert!(!replaced.accepted);
    assert_eq!(replaced.accepted_at, None);
    assert!(
        rows.iter().any(|row| row.email == other_email),
        "invitation absent from the document must remain",
    );

    let duplicate_members_doc = format!(
        "format = \"wikijump-site-settings\"\nversion = 1\n\n[membership]\n\n[[membership.members]]\nuser_slug = \"{member_slug}\"\naccepted_cause = \"imported\"\n\n[[membership.members]]\nuser_slug = \"{member_slug}\"\naccepted_cause = \"self_joined\"\n"
    );
    let import =
        import_membership_document(&runner, site_id, &duplicate_members_doc).await;
    assert!(import.error.is_some(), "duplicate member key must fail");
    assert_eq!(import.applied_categories.len(), 0);
    assert_eq!(import.failed_field.as_deref(), Some("user_slug"));

    let duplicate_invitations_doc = format!(
        "format = \"wikijump-site-settings\"\nversion = 1\n\n[membership]\n\n[[membership.invitations]]\nemail = \"{replaced_email}\"\nsender_user_slug = \"{actor_slug}\"\nrecipient_name = \"One\"\n\n[[membership.invitations]]\nemail = \"{replaced_email}\"\nsender_user_slug = \"{actor_slug}\"\nrecipient_name = \"Two\"\n"
    );
    let import =
        import_membership_document(&runner, site_id, &duplicate_invitations_doc).await;
    assert!(import.error.is_some(), "duplicate invitation key must fail");
    assert_eq!(import.applied_categories.len(), 0);
    assert_eq!(import.failed_field.as_deref(), Some("email"));
}
