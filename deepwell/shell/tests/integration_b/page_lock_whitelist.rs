/*
 * tests/integration_b/page_lock_whitelist.rs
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
use deepwell::constants::{ADMIN_USER_ID, SAMPLE_USER_ID, SYSTEM_USER_ID};
use deepwell::error::ErrorType;
use deepwell::models::page::Entity as PageTable;
use deepwell::models::page_lock_whitelist::{
    Column as WhitelistColumn, Entity as WhitelistTable,
};
use deepwell::services::category::CategoryService;
use deepwell::services::page_lock::{CreatePageLockInput, PageLockService};
use deepwell::services::permission::PermissionCache;
use deepwell::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::{
    GrantUserRoleInput, InternalCreateRoleInput, RoleService, UpdateRolePermissionsInput,
};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::{PageService, PermissionService, RequestContext};
use deepwell::types::{Action, PageLockType, Permission, Reference, Resource, UserType};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, Set,
};
use serde_json::json;
use std::borrow::Cow;

const SITE_SLUG: &str = "scpaiueouiuiuiui";

fn set_context(runner: &mut TestRunner, user_id: i64, site_id: i64, page_id: i64) {
    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(user_id),
        site_id: Some(site_id),
        page_reference: Some(Reference::Id(page_id)),
    });
}

async fn create_member(runner: &TestRunner, site_id: i64, label: &str) -> i64 {
    let n = cuid();
    let user_id = UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Lock Whitelist {label} {n}"),
            email: format!("lock-whitelist-{label}-{n}@email.com"),
            locales: vec!["en".to_owned()],
            password: "lock-whitelist-test-password".to_owned(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("whitelist fixture user should be created")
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
        common::IP_ADDRESS,
    )
    .await
    .expect("whitelist fixture membership should be created");

    user_id
}

async fn grant_editor_role(
    runner: &TestRunner,
    site_id: i64,
    category_id: i64,
    user_id: i64,
) {
    let role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: format!("lock-whitelist-editor-{user_id}"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("whitelist editor role should be created");

    let permissions = [
        Action::View,
        Action::Create,
        Action::Edit,
        Action::Delete,
        Action::Rename,
    ]
    .into_iter()
    .map(|action| Permission {
        resource_type: Resource::Page,
        resource_category: Some(Reference::Id(category_id)),
        action,
    })
    .collect();

    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id,
            role_reference: Reference::Id(role.role_id),
            expected_role_revision: role.revision,
            new_permissions: permissions,
            cascade_removals: false,
            updating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("whitelist editor role permissions should be set");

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
    .expect("whitelist editor role should be granted");
}

async fn grant_bypass_role(
    runner: &TestRunner,
    site_id: i64,
    category_id: i64,
    user_id: i64,
) {
    let role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: format!("lock-whitelist-bypass-{user_id}"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("whitelist bypass role should be created");

    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id,
            role_reference: Reference::Id(role.role_id),
            expected_role_revision: role.revision,
            new_permissions: vec![
                Permission {
                    resource_type: Resource::Page,
                    resource_category: Some(Reference::Id(category_id)),
                    action: Action::BypassLock,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: None,
                    action: Action::BypassLock,
                },
            ],
            cascade_removals: false,
            updating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("whitelist bypass role permissions should be set");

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
    .expect("whitelist bypass role should be granted");
}

async fn create_page(runner: &mut TestRunner, site_id: i64, slug: &str) -> (i64, i64) {
    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: Some(Reference::Slug(Cow::Owned(slug.to_owned()))),
    });
    let created = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": "lock whitelist fixture",
            "title": slug,
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "create lock whitelist fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    (created.page_id, created.revision_id)
}

async fn set_page_category(runner: &TestRunner, page_id: i64, category_id: i64) {
    let page = PageTable::find_by_id(page_id)
        .one(runner.context().transaction())
        .await
        .expect("whitelist fixture page lookup should succeed")
        .expect("whitelist fixture page should exist");
    let mut page = page.into_active_model();
    page.page_category_id = Set(category_id);
    page.update(runner.context().transaction())
        .await
        .expect("whitelist fixture category update should succeed");
}

struct Fixture {
    site_id: i64,
    category_id: i64,
    page_id: i64,
    revision_id: i64,
    allowed_user: i64,
    blocked_user: i64,
}

async fn setup(runner: &mut TestRunner, label: &str) -> Fixture {
    let site = run_endpoint!(runner, site_get, json!({"site": SITE_SLUG}))
        .expect("editable authoring site should exist")
        .site;
    let site_id = site.site_id;
    let category = CategoryService::get_or_create(
        runner.context(),
        site_id,
        &format!("lock-whitelist-{label}"),
    )
    .await
    .expect("whitelist fixture category should be created");

    let allowed_user = create_member(runner, site_id, "allowed").await;
    let blocked_user = create_member(runner, site_id, "blocked").await;
    for user_id in [allowed_user, blocked_user, SAMPLE_USER_ID, ADMIN_USER_ID] {
        grant_editor_role(runner, site_id, category.category_id, user_id).await;
    }
    grant_bypass_role(runner, site_id, category.category_id, ADMIN_USER_ID).await;
    PermissionCache::invalidate_site(runner.context(), site_id)
        .await
        .expect("whitelist fixture permission cache should be invalidated");

    let (page_id, revision_id) =
        create_page(runner, site_id, &format!("lock-whitelist-{label}-target")).await;
    set_page_category(runner, page_id, category.category_id).await;

    Fixture {
        site_id,
        category_id: category.category_id,
        page_id,
        revision_id,
        allowed_user,
        blocked_user,
    }
}

async fn create_lock(runner: &TestRunner, fixture: &Fixture, label: &str) -> i64 {
    PageLockService::create(
        runner.context(),
        fixture.site_id,
        ADMIN_USER_ID,
        Reference::Id(fixture.page_id),
        CreatePageLockInput {
            page: Reference::Id(fixture.page_id),
            expires_at: None,
            from_wikidot: false,
            lock_type: PageLockType::PermissionOnly,
            reason: Some(format!("{label} whitelist regression")),
            override_existing: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("whitelist regression page lock should be created")
    .page_lock_id
}

async fn set_whitelist(runner: &mut TestRunner, fixture: &Fixture, user_ids: &[i64]) {
    set_context(runner, ADMIN_USER_ID, fixture.site_id, fixture.page_id);
    run_endpoint!(
        runner,
        page_lock_whitelist_set,
        json!({
            "page": fixture.page_id,
            "user_ids": user_ids,
            "ip_address": common::IP_ADDRESS,
        })
    );
}

async fn get_whitelist(runner: &mut TestRunner, fixture: &Fixture) -> Vec<i64> {
    set_context(runner, ADMIN_USER_ID, fixture.site_id, fixture.page_id);
    run_endpoint!(
        runner,
        page_lock_whitelist_get,
        json!({"page": fixture.page_id})
    )
}

fn edit_params(
    fixture: &Fixture,
    user_id: i64,
    wikitext: &str,
    lease: Option<serde_json::Value>,
) -> serde_json::Value {
    let mut params = json!({
        "site_id": fixture.site_id,
        "page": fixture.page_id,
        "last_revision_id": fixture.revision_id,
        "revision_comments": "whitelist regression edit",
        "user_id": user_id,
        "wikitext": wikitext,
        "ip_address": common::IP_ADDRESS,
    });
    if let Some(lease) = lease {
        params["lease"] = lease;
    }
    params
}

#[tokio::test]
async fn whitelisted_user_edits_locked_page() {
    let mut runner = TestRunner::setup().await;
    let fixture = setup(&mut runner, "editor").await;
    create_lock(&runner, &fixture, "editor").await;
    set_whitelist(&mut runner, &fixture, &[fixture.allowed_user]).await;

    set_context(
        &mut runner,
        fixture.allowed_user,
        fixture.site_id,
        fixture.page_id,
    );
    let lease = run_endpoint!(
        runner,
        page_edit_lock_acquire,
        json!({"page": fixture.page_id, "mode": "page"})
    )
    .grant
    .expect("whitelisted user should acquire an ordinary edit lease");
    let lease = json!({
        "lock_id": lease.lock_id,
        "lock_secret": lease.lock_secret,
        "mode": "page",
        "section_index": null,
    });
    let output = run_endpoint!(
        runner,
        page_edit,
        edit_params(
            &fixture,
            fixture.allowed_user,
            "whitelisted edit committed",
            Some(lease)
        )
    )
    .expect("whitelisted user should edit the locked page");
    assert_eq!(output.revision_number, 1);
}

#[tokio::test]
async fn non_whitelisted_user_gets_the_existing_lock_denial() {
    let mut runner = TestRunner::setup().await;
    let fixture = setup(&mut runner, "denial").await;
    create_lock(&runner, &fixture, "denial").await;
    set_whitelist(&mut runner, &fixture, &[fixture.allowed_user]).await;

    set_context(
        &mut runner,
        fixture.blocked_user,
        fixture.site_id,
        fixture.page_id,
    );
    let error = run_endpoint_err!(
        runner,
        page_edit_lock_acquire,
        json!({"page": fixture.page_id, "mode": "page"})
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    let error = run_endpoint_err!(
        runner,
        page_edit,
        edit_params(&fixture, fixture.blocked_user, "denied edit", None)
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    let permission = run_endpoint!(runner, page_edit_permission, json!({}));
    assert!(!permission.can_edit);
    assert!(permission.lock_status.bypass.lock_present);
    assert!(!permission.lock_status.bypass.can_edit);
    assert_eq!(permission.lock_status.reason, "denial whitelist regression");
}

#[tokio::test]
async fn lock_manager_without_whitelist_keeps_lock_management() {
    let mut runner = TestRunner::setup().await;
    let fixture = setup(&mut runner, "manager").await;
    let first_lock = create_lock(&runner, &fixture, "manager").await;
    set_whitelist(&mut runner, &fixture, &[fixture.allowed_user]).await;

    let whitelist = get_whitelist(&mut runner, &fixture).await;
    assert_eq!(whitelist, vec![fixture.allowed_user]);

    set_context(&mut runner, ADMIN_USER_ID, fixture.site_id, fixture.page_id);
    run_endpoint!(
        runner,
        page_lock_remove,
        json!({
            "page": fixture.page_id,
            "ip_address": common::IP_ADDRESS,
        })
    );

    let second_lock = create_lock(&runner, &fixture, "manager-again").await;
    assert_ne!(first_lock, second_lock);
    assert!(get_whitelist(&mut runner, &fixture).await.is_empty());

    set_context(
        &mut runner,
        fixture.allowed_user,
        fixture.site_id,
        fixture.page_id,
    );
    let error = run_endpoint_err!(
        runner,
        page_lock_whitelist_set,
        json!({
            "page": fixture.page_id,
            "user_ids": [fixture.blocked_user],
            "ip_address": common::IP_ADDRESS,
        })
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);
    let error = run_endpoint_err!(
        runner,
        page_lock_remove,
        json!({
            "page": fixture.page_id,
            "ip_address": common::IP_ADDRESS,
        })
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    assert!(get_whitelist(&mut runner, &fixture).await.is_empty());
}

#[tokio::test]
async fn whitelist_edits_require_lock_authority() {
    let mut runner = TestRunner::setup().await;
    let fixture = setup(&mut runner, "authority").await;
    create_lock(&runner, &fixture, "authority").await;
    set_whitelist(&mut runner, &fixture, &[fixture.allowed_user]).await;

    set_context(
        &mut runner,
        fixture.blocked_user,
        fixture.site_id,
        fixture.page_id,
    );
    let error = run_endpoint_err!(
        runner,
        page_lock_whitelist_set,
        json!({
            "page": fixture.page_id,
            "user_ids": [fixture.blocked_user],
            "ip_address": common::IP_ADDRESS,
        })
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);
    let error = run_endpoint_err!(
        runner,
        page_lock_whitelist_get,
        json!({"page": fixture.page_id})
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    assert_eq!(
        get_whitelist(&mut runner, &fixture).await,
        vec![fixture.allowed_user]
    );
}

#[tokio::test]
async fn removing_the_lock_retires_the_whitelist() {
    let mut runner = TestRunner::setup().await;
    let fixture = setup(&mut runner, "retire").await;
    let lock_id = create_lock(&runner, &fixture, "retire").await;
    set_whitelist(&mut runner, &fixture, &[fixture.allowed_user]).await;

    let rows = WhitelistTable::find()
        .filter(WhitelistColumn::PageLockId.eq(lock_id))
        .all(runner.context().transaction())
        .await
        .expect("whitelist rows should be readable");
    assert_eq!(rows.len(), 1);

    set_context(&mut runner, ADMIN_USER_ID, fixture.site_id, fixture.page_id);
    let removed = PageLockService::remove(
        runner.context(),
        fixture.site_id,
        ADMIN_USER_ID,
        Reference::Id(fixture.page_id),
        common::IP_ADDRESS,
    )
    .await
    .expect("lock should be removable")
    .expect("an active lock should have been removed");
    assert_eq!(removed.page_lock_id, lock_id);

    let rows = WhitelistTable::find()
        .filter(WhitelistColumn::PageLockId.eq(lock_id))
        .all(runner.context().transaction())
        .await
        .expect("whitelist rows should be readable after removal");
    assert!(rows.is_empty(), "lock removal must retire its whitelist");

    for (index, user_id) in [fixture.allowed_user, fixture.blocked_user]
        .into_iter()
        .enumerate()
    {
        set_context(&mut runner, user_id, fixture.site_id, fixture.page_id);
        let lease = run_endpoint!(
            runner,
            page_edit_lock_acquire,
            json!({"page": fixture.page_id, "mode": "page"})
        )
        .grant
        .expect("unlocked page should allow an ordinary edit lease");
        let page = PageService::get(
            runner.context(),
            fixture.site_id,
            Reference::Id(fixture.page_id),
        )
        .await
        .expect("page should remain readable");
        let mut params = edit_params(
            &fixture,
            user_id,
            &format!("edit after lock removal {index}"),
            Some(json!({
                "lock_id": lease.lock_id,
                "lock_secret": lease.lock_secret,
                "mode": "page",
                "section_index": null,
            })),
        );
        params["last_revision_id"] = json!(page.latest_revision_id);
        let output = run_endpoint!(runner, page_edit, params)
            .expect("unlocked page should be editable by both users");
        assert_eq!(output.revision_number, index as i32 + 1);
    }

    create_lock(&runner, &fixture, "retire-replaced").await;
    for user_id in [fixture.allowed_user, fixture.blocked_user] {
        set_context(&mut runner, user_id, fixture.site_id, fixture.page_id);
        let error = run_endpoint_err!(
            runner,
            page_edit_lock_acquire,
            json!({"page": fixture.page_id, "mode": "page"})
        );
        assert_contains_error!(error, ErrorType::PermissionDenied);
    }
    assert!(get_whitelist(&mut runner, &fixture).await.is_empty());

    let page = PageService::get(
        runner.context(),
        fixture.site_id,
        Reference::Id(fixture.page_id),
    )
    .await
    .expect("page should remain readable");
    assert_eq!(page.page_id, fixture.page_id);
    assert_eq!(fixture.category_id, page.page_category_id);
}
