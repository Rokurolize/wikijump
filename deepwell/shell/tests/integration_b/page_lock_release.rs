/*
 * tests/integration_b/page_lock_release.rs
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
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::error::ErrorType;
use deepwell::models::page_lock_release::{
    Entity as ReleaseTable, Model as ReleaseModel,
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
use sea_orm::{ActiveModelTrait, EntityTrait, IntoActiveModel, Set};
use serde_json::json;
use std::borrow::Cow;
use time::OffsetDateTime;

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
            name: format!("Lock Release {label} {n}"),
            email: format!("lock-release-{label}-{n}@email.com"),
            locales: vec!["en".to_owned()],
            password: "lock-release-test-password".to_owned(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("release fixture user should be created")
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
    .expect("release fixture membership should be created");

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
            name: format!("lock-release-editor-{user_id}"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("release editor role should be created");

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
    .expect("release editor role permissions should be set");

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
    .expect("release editor role should be granted");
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
            name: format!("lock-release-bypass-{user_id}"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("release bypass role should be created");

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
    .expect("release bypass role permissions should be set");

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
    .expect("release bypass role should be granted");
}

async fn create_page(runner: &mut TestRunner, site_id: i64, slug: &str) -> i64 {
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
            "wikitext": "release fixture",
            "title": slug,
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "create release fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    created.page_id
}

struct Fixture {
    site_id: i64,
    page_id: i64,
    released_user: i64,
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
        &format!("lock-release-{label}"),
    )
    .await
    .expect("release fixture category should be created");
    let category_id = category.category_id;

    let released_user = create_member(runner, site_id, "released").await;
    let blocked_user = create_member(runner, site_id, "blocked").await;
    grant_editor_role(runner, site_id, category_id, released_user).await;
    grant_editor_role(runner, site_id, category_id, blocked_user).await;
    grant_bypass_role(runner, site_id, category_id, ADMIN_USER_ID).await;
    PermissionCache::invalidate_site(runner.context(), site_id)
        .await
        .expect("release fixture permission cache should be invalidated");

    let page_id =
        create_page(runner, site_id, &format!("lock-release-{label}-target")).await;
    let page = PageService::get(runner.context(), site_id, Reference::Id(page_id))
        .await
        .expect("fixture page should be readable");
    let mut active = page.into_active_model();
    active.page_category_id = Set(category_id);
    active
        .update(runner.context().transaction())
        .await
        .expect("fixture page category should be set");

    set_context(runner, ADMIN_USER_ID, site_id, page_id);
    PageLockService::create(
        runner.context(),
        site_id,
        ADMIN_USER_ID,
        Reference::Id(page_id),
        CreatePageLockInput {
            page: Reference::Id(page_id),
            expires_at: None,
            from_wikidot: false,
            lock_type: PageLockType::PermissionOnly,
            reason: Some(String::from("test lock")),
            override_existing: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("lock should be created");

    Fixture {
        site_id,
        page_id,
        released_user,
        blocked_user,
    }
}

async fn edit_page(
    runner: &mut TestRunner,
    fixture: &Fixture,
    user_id: i64,
    wikitext: &str,
) {
    set_context(runner, user_id, fixture.site_id, fixture.page_id);
    let lease = run_endpoint!(
        runner,
        page_edit_lock_acquire,
        json!({"page": fixture.page_id, "mode": "page"})
    )
    .grant
    .expect("edit lease should be granted");
    let page = PageService::get(
        runner.context(),
        fixture.site_id,
        Reference::Id(fixture.page_id),
    )
    .await
    .expect("page should be readable");
    let params = json!({
        "site_id": fixture.site_id,
        "page": fixture.page_id,
        "last_revision_id": page.latest_revision_id,
        "revision_comments": "edit",
        "user_id": user_id,
        "wikitext": wikitext,
        "ip_address": common::IP_ADDRESS,
        "lease": {
            "lock_id": lease.lock_id,
            "lock_secret": lease.lock_secret,
            "mode": "page",
            "section_index": null,
        },
    });
    let _ = run_endpoint!(runner, page_edit, params).expect("edit should succeed");
}

async fn edit_page_err(
    runner: &mut TestRunner,
    fixture: &Fixture,
    user_id: i64,
) -> deepwell::error::ExnError {
    set_context(runner, user_id, fixture.site_id, fixture.page_id);
    run_endpoint_err!(
        runner,
        page_edit_lock_acquire,
        json!({"page": fixture.page_id, "mode": "page"})
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn page_lock_temporary_release_grant_expiry_and_consume() {
    let mut runner = TestRunner::setup().await;
    let fixture = setup(&mut runner, "basic").await;

    let err = edit_page_err(&mut runner, &fixture, fixture.blocked_user).await;
    assert_contains_error!(err, ErrorType::PermissionDenied);

    set_context(&mut runner, ADMIN_USER_ID, fixture.site_id, fixture.page_id);
    let expires_at = OffsetDateTime::now_utc() + time::Duration::hours(1);
    let release: ReleaseModel = run_endpoint!(
        runner,
        page_lock_release_grant,
        json!({
            "page": fixture.page_id,
            "user_id": fixture.released_user,
            "expires_at": expires_at.format(&time::format_description::well_known::Rfc3339).unwrap(),
            "reason": "temporary edit window",
            "ip_address": common::IP_ADDRESS.to_string(),
        })
    );
    assert_eq!(release.user_id, fixture.released_user);
    assert!(release.consumed_at.is_none());
    assert!(release.revoked_at.is_none());

    edit_page(
        &mut runner,
        &fixture,
        fixture.released_user,
        "released edit 1",
    )
    .await;

    let err = edit_page_err(&mut runner, &fixture, fixture.released_user).await;
    assert_contains_error!(err, ErrorType::PermissionDenied);

    let err = edit_page_err(&mut runner, &fixture, fixture.blocked_user).await;
    assert_contains_error!(err, ErrorType::PermissionDenied);

    set_context(&mut runner, ADMIN_USER_ID, fixture.site_id, fixture.page_id);
    let expires_at = OffsetDateTime::now_utc() + time::Duration::hours(1);
    let release2: ReleaseModel = run_endpoint!(
        runner,
        page_lock_release_grant,
        json!({
            "page": fixture.page_id,
            "user_id": fixture.released_user,
            "expires_at": expires_at.format(&time::format_description::well_known::Rfc3339).unwrap(),
            "reason": "expiry test",
            "ip_address": common::IP_ADDRESS.to_string(),
        })
    );

    let model = ReleaseTable::find_by_id(release2.page_lock_release_id)
        .one(runner.context().transaction())
        .await
        .expect("release row should exist")
        .expect("release row should be present");
    let mut active: deepwell::models::page_lock_release::ActiveModel =
        model.into_active_model();
    let past = OffsetDateTime::now_utc() - time::Duration::hours(2);
    active.created_at = Set(past);
    active.expires_at = Set(past + time::Duration::hours(1));
    active
        .update(runner.context().transaction())
        .await
        .expect("release expiry should be updated for test");

    let err = edit_page_err(&mut runner, &fixture, fixture.released_user).await;
    assert_contains_error!(err, ErrorType::PermissionDenied);
}
