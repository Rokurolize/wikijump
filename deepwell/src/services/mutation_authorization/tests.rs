/*
 * services/mutation_authorization/tests.rs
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

use super::*;
use crate::models::page::Model as PageModel;
use crate::models::role::Model as RoleModel;
use crate::models::role_permission::Model as RolePermissionModel;
use crate::services::context::RequestContext;
use crate::services::context::test_state::{sample_page, sample_site};
use crate::services::user::test_support::Script;
use crate::types::Action;
use time::OffsetDateTime;

fn acting_as(user_id: Option<i64>) -> Script {
    Script::default().request(RequestContext {
        user_id,
        ..Default::default()
    })
}

fn grant(resource_type: Resource, action: Action) -> RolePermissionModel {
    RolePermissionModel {
        permission_id: 1,
        role_id: 9,
        site_id: 1,
        resource_type,
        resource_category_id: None,
        action,
    }
}

/// Answers, in order: no site ban, the user's one role, no virtual roles, no membership, that role's grant, the site.
fn holding(script: Script, granted: RolePermissionModel) -> Script {
    let role = RoleModel {
        role_id: 9,
        site_id: 1,
        name: str!("editor"),
        description: String::new(),
        from_wikidot: false,
        is_virtual: false,
        require_mfa: false,
        parent_role_id: None,
        revision: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
    };
    script
        .no_rows()
        .rows([role])
        .no_rows()
        .no_rows()
        .rows([granted])
        .rows([sample_site()])
}

fn outcome(result: Result<i64>) -> std::result::Result<i64, ErrorType> {
    result.map_err(|error| error.error_type.clone())
}

#[tokio::test]
async fn actor_checks_accept_only_the_actor_or_the_platform_admin() {
    const DENIED: std::result::Result<i64, ErrorType> = Err(ErrorType::PermissionDenied);
    const ANONYMOUS: std::result::Result<i64, ErrorType> =
        Err(ErrorType::NotAuthenticated);
    for (actor, target, matching, self_or_staff, staff) in [
        (None, 42, ANONYMOUS, ANONYMOUS, ANONYMOUS),
        (Some(42), 42, Ok(42), Ok(42), DENIED),
        (Some(42), 7, DENIED, DENIED, DENIED),
        (
            Some(ADMIN_USER_ID),
            7,
            DENIED,
            Ok(ADMIN_USER_ID),
            Ok(ADMIN_USER_ID),
        ),
    ] {
        let (outcomes, _) = acting_as(actor)
            .run(async |ctx| {
                [
                    MutationAuthorization::require_matching_actor(ctx, target, "test"),
                    MutationAuthorization::require_self_or_platform_staff(
                        ctx, target, "test",
                    ),
                    MutationAuthorization::require_platform_staff(ctx, "test"),
                ]
                .map(outcome)
            })
            .await;
        assert_eq!(outcomes, [matching, self_or_staff, staff], "{actor:?}");
    }
}

async fn bypass_filters(ctx: &ServiceContext<'_>) -> Result<i64> {
    MutationAuthorization::require_filter_bypass_authority(ctx, 1, "bypass filters").await
}

#[tokio::test]
async fn filter_bypass_needs_its_own_grant_from_everyone_but_the_admin() {
    let member = acting_as(Some(42));
    for (script, expected) in [
        (acting_as(None), Err(ErrorType::NotAuthenticated)),
        (acting_as(Some(ADMIN_USER_ID)), Ok(ADMIN_USER_ID)),
        (
            holding(member.clone(), grant(Resource::Filter, Action::Bypass)),
            Ok(42),
        ),
        (
            holding(member.clone(), grant(Resource::Filter, Action::Edit)),
            Err(ErrorType::PermissionDenied),
        ),
        (
            holding(member.clone(), grant(Resource::Page, Action::Bypass)),
            Err(ErrorType::PermissionDenied),
        ),
    ] {
        let (allowed, _) = script.run(bypass_filters).await;
        assert_eq!(outcome(allowed), expected);
    }

    holding(member, grant(Resource::Filter, Action::Bypass))
        .assert_failures_surface(ErrorType::Permission, bypass_filters)
        .await;
}

async fn edit_site(ctx: &ServiceContext<'_>) -> Result<i64> {
    let permission = Permission {
        resource_type: Resource::Site,
        resource_category: None,
        action: Action::Edit,
    };
    MutationAuthorization::require_permission(ctx, 1, None, permission, "edit the site")
        .await
}

#[tokio::test]
async fn site_permission_is_checked_for_the_authenticated_actor() {
    let member = acting_as(Some(42));
    for (script, expected) in [
        (acting_as(None), Err(ErrorType::NotAuthenticated)),
        (
            holding(member.clone(), grant(Resource::Site, Action::Edit)),
            Ok(42),
        ),
        (
            holding(member, grant(Resource::Site, Action::View)),
            Err(ErrorType::PermissionDenied),
        ),
    ] {
        let (allowed, _) = script.run(edit_site).await;
        assert_eq!(outcome(allowed), expected);
    }
}

async fn edit_page(ctx: &ServiceContext<'_>) -> Result<i64> {
    let permission = Permission {
        resource_type: Resource::Page,
        resource_category: Some(Reference::Id(5)),
        action: Action::Edit,
    };
    MutationAuthorization::require_permission(
        ctx,
        1,
        Some(Reference::Id(10)),
        permission,
        "edit the page",
    )
    .await
}

#[tokio::test]
async fn page_permission_is_enough_for_an_ordinary_page() {
    let found = acting_as(Some(42)).rows([sample_page()]);
    let script = holding(found, grant(Resource::Page, Action::Edit)).no_rows();
    let (allowed, sql) = script.run(edit_page).await;
    assert_eq!(allowed.unwrap(), 42);
    assert!(sql[0].contains(r#""page"."page_id" = 10"#));
    assert!(sql[0].contains(r#""page"."site_id" = 1"#));
    assert!(sql[2].contains(r#""user_role"."user_id" = 42"#));
    assert!(sql[7].contains(r#""role_permission"."resource_category_id" = 5"#));
    script
        .assert_failures_surface(ErrorType::Permission, edit_page)
        .await;
}

#[tokio::test]
async fn reserved_admin_page_requires_site_permission() {
    let reserved = PageModel {
        slug: str!("_admin"),
        ..sample_page()
    };
    let found = acting_as(Some(42)).rows([reserved]);

    let page_editor = holding(found.clone(), grant(Resource::Page, Action::Edit));
    let (allowed, _) = page_editor.run(edit_page).await;
    assert_eq!(outcome(allowed), Err(ErrorType::PermissionDenied));

    let site_editor = holding(found, grant(Resource::Site, Action::Edit));
    let (allowed, _) = site_editor.run(edit_page).await;
    assert_eq!(outcome(allowed), Ok(42));
    site_editor
        .assert_failures_surface(ErrorType::Permission, edit_page)
        .await;
}
