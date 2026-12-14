/*
 * tests/integration_b/page_hold.rs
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
use cuid2::cuid;
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::error::ErrorType;
use deepwell::services::category::CategoryService;
use deepwell::services::page_hold::{CreatePageHoldInput, PageHoldService};
use deepwell::services::permission::{PermissionCache, PermissionService};
use deepwell::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::{
    GrantUserRoleInput, InternalCreateRoleInput, RoleService, UpdateRolePermissionsInput,
};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::{PageService, RequestContext};
use deepwell::types::{Action, Permission, Reference, Resource, UserType};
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

async fn create_member_with_lock_permission(
    runner: &TestRunner,
    site_id: i64,
    category_id: i64,
    label: &str,
) -> i64 {
    let n = cuid();
    let user_id = UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Hold Staff {label} {n}"),
            email: format!("hold-staff-{label}-{n}@email.com"),
            locales: vec!["en".to_owned()],
            password: common::generate_test_password(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("hold staff fixture user should be created")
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
    .expect("hold staff fixture membership should be created");

    let role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: format!("hold-staff-{label}-{n}"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("hold staff role should be created");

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
                    action: Action::View,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: Some(Reference::Id(category_id)),
                    action: Action::Create,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: Some(Reference::Id(category_id)),
                    action: Action::Edit,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: Some(Reference::Id(category_id)),
                    action: Action::Delete,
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
    .expect("hold staff role permissions should be set");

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
    .expect("hold staff role should be granted");

    PermissionCache::invalidate_site(runner.context(), site_id)
        .await
        .expect("permission cache should invalidate after role grant");

    user_id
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
            "wikitext": "hold enforcement fixture",
            "title": slug,
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "create hold enforcement fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    (created.page_id, created.revision_id)
}

#[tokio::test]
async fn page_hold_blocks_delete_until_lifted_by_other_staff() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": SITE_SLUG}))
        .expect("the editable local site should exist")
        .site;
    let site_id = site.site_id;
    let category_id =
        CategoryService::get_or_create(runner.context(), site_id, "_default")
            .await
            .expect("default category should exist")
            .category_id;

    let admin_role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: format!("hold-admin-{}", cuid()),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("admin hold role should be created");
    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id,
            role_reference: Reference::Id(admin_role.role_id),
            expected_role_revision: admin_role.revision,
            new_permissions: vec![
                Permission {
                    resource_type: Resource::Page,
                    resource_category: Some(Reference::Id(category_id)),
                    action: Action::View,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: Some(Reference::Id(category_id)),
                    action: Action::Create,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: Some(Reference::Id(category_id)),
                    action: Action::Edit,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: Some(Reference::Id(category_id)),
                    action: Action::Delete,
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
    .expect("admin hold role permissions should be set");
    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            site_id,
            user_id: ADMIN_USER_ID,
            role_id: admin_role.role_id,
            assigning_user_id: SYSTEM_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("admin hold role should be granted");
    PermissionCache::invalidate_site(runner.context(), site_id)
        .await
        .expect("permission cache should invalidate after admin role grant");

    let staff_a =
        create_member_with_lock_permission(&runner, site_id, category_id, "a").await;
    let staff_b =
        create_member_with_lock_permission(&runner, site_id, category_id, "b").await;

    let slug = format!("hold-enforcement-{}", cuid());
    let (page_id, revision_id) = create_page(&mut runner, site_id, &slug).await;

    set_context(&mut runner, staff_a, site_id, page_id);
    let hold = PageHoldService::create(
        runner.context(),
        site_id,
        staff_a,
        Reference::Id(page_id),
        CreatePageHoldInput {
            page: Reference::Id(page_id),
            reason: "Investigating accidental deletion".to_owned(),
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("staff A should be able to place a hold");
    assert_eq!(hold.user_id, staff_a);
    assert_eq!(hold.reason, "Investigating accidental deletion");
    assert!(hold.lifted_at.is_none());

    set_context(&mut runner, staff_b, site_id, page_id);
    let delete_err = PageService::delete(
        runner.context(),
        deepwell::services::page::DeletePage {
            site_id,
            page: Reference::Id(page_id),
            last_revision_id: revision_id,
            user_id: staff_b,
            revision_comments: "attempt delete while held".to_owned(),
            ip_address: common::IP_ADDRESS,
            deletion_message: None,
        },
    )
    .await
    .expect_err("delete should be refused while hold is active");

    let found = extract_error!(&delete_err, ErrorType::PageHoldActive { .. })
        .expect("expected PageHoldActive");
    match &found.error_type {
        ErrorType::PageHoldActive {
            page_hold_id,
            user_id,
            created_at,
            reason,
        } => {
            assert_eq!(*page_hold_id, hold.page_hold_id);
            assert_eq!(*user_id, staff_a);
            assert!(!created_at.is_empty(), "created_at should be surfaced");
            assert_eq!(reason, "Investigating accidental deletion");
        }
        other => panic!("expected PageHoldActive, got {other:?}"),
    }
    let message = found.message.to_lowercase();
    assert!(
        message.contains("hold") || message.contains("held"),
        "error message should mention hold: {message}"
    );
    assert!(
        message.contains("investigating accidental deletion"),
        "error message should surface reason: {message}"
    );

    let lifted = PageHoldService::lift(
        runner.context(),
        site_id,
        staff_b,
        Reference::Id(page_id),
        common::IP_ADDRESS,
    )
    .await
    .expect("staff B should be able to lift staff A's hold");
    assert!(lifted.lifted_at.is_some());
    assert_eq!(lifted.lifted_by_user_id, Some(staff_b));

    let delete_result = PageService::delete(
        runner.context(),
        deepwell::services::page::DeletePage {
            site_id,
            page: Reference::Id(page_id),
            last_revision_id: revision_id,
            user_id: staff_b,
            revision_comments: "delete after hold lifted".to_owned(),
            ip_address: common::IP_ADDRESS,
            deletion_message: None,
        },
    )
    .await;
    assert!(
        delete_result.is_ok(),
        "delete should succeed after hold is lifted: {delete_result:?}"
    );
}
