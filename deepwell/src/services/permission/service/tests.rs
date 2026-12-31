/*
 * services/permission/service/tests.rs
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
use crate::models::forum_category::Model as ForumCategoryModel;
use crate::models::page::Model as PageModel;
use crate::models::relation::Model as RelationModel;
use crate::models::role::Model as RoleModel;
use crate::models::role_permission::Model as GrantModel;
use crate::models::site::Model as SiteModel;
use crate::services::context::test_state::{sample_category, sample_page, sample_site};
use crate::services::context::{PostCommitAction, RenderAheadCache, RequestContext};
use crate::services::relation::{
    PageAttributionKind, PageAttributionMetadata, SiteBanData,
};
use crate::services::user::test_support::Script;
use crate::types::{PageVisibilityPolicy, RelationObjectType, RelationType};
use std::fmt::Debug;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use time::macros::date;
use time::{Date, OffsetDateTime};

const SITE: i64 = 1;
const USER: i64 = 42;
const OTHER_USER: i64 = 43;
const CATEGORY: i64 = 5;
const MISS: &[u8] = b"$-1\r\n";
const OFFLINE: &[u8] = b"-ERR offline\r\n";

fn permission(
    resource_type: Resource,
    category_id: Option<i64>,
    action: Action,
) -> Permission<'static> {
    Permission {
        resource_type,
        resource_category: category_id.map(Reference::Id),
        action,
    }
}

fn grant(
    resource_type: Resource,
    resource_category_id: Option<i64>,
    action: Action,
) -> GrantModel {
    GrantModel {
        permission_id: 1,
        role_id: 11,
        site_id: SITE,
        resource_type,
        resource_category_id,
        action,
    }
}

fn view_everywhere() -> GrantModel {
    grant(Resource::Page, None, Action::View)
}

fn sample_role(role_id: i64, name: &str) -> RoleModel {
    RoleModel {
        role_id,
        site_id: SITE,
        name: str!(name),
        description: String::new(),
        from_wikidot: false,
        is_virtual: false,
        require_mfa: false,
        parent_role_id: None,
        revision: 3,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
    }
}

fn virtual_roles() -> Vec<RoleModel> {
    [
        (101, "member"),
        (102, "guest"),
        (103, "registered"),
        (104, "anonymous"),
        (105, "everyone"),
        (106, "page-author"),
        (107, "banned"),
    ]
    .into_iter()
    .map(|(role_id, name)| RoleModel {
        is_virtual: true,
        ..sample_role(role_id, name)
    })
    .collect()
}

fn site(access_policy: AccessPolicy) -> SiteModel {
    SiteModel {
        access_policy,
        ..sample_site()
    }
}

fn membership() -> RelationModel {
    RelationModel {
        relation_id: 1,
        relation_type: RelationType::SiteMember,
        dest_type: RelationObjectType::Site,
        dest_id: SITE,
        from_type: RelationObjectType::User,
        from_id: USER,
        metadata: serde_json::Value::Null,
        created_by: USER,
        created_at: OffsetDateTime::UNIX_EPOCH,
        overwritten_by: None,
        overwritten_at: None,
        deleted_by: None,
        deleted_at: None,
    }
}

fn ban(banned_until: Option<Date>) -> RelationModel {
    let metadata = SiteBanData {
        banned_until,
        public_reason: String::new(),
        private_reason: String::new(),
        age_requirement_ban: false,
    };
    RelationModel {
        relation_type: RelationType::SiteBan,
        metadata: serde_json::to_value(metadata).unwrap(),
        ..membership()
    }
}

fn attribution(user_id: i64) -> RelationModel {
    let metadata = PageAttributionMetadata {
        attribution_type: PageAttributionKind::Author,
        attribution_date: date!(2020 - 01 - 01),
    };
    RelationModel {
        relation_type: RelationType::PageAttribution,
        dest_type: RelationObjectType::Page,
        dest_id: 10,
        from_id: user_id,
        metadata: serde_json::to_value(metadata).unwrap(),
        ..membership()
    }
}

fn load_anonymous(script: Script, grants: &[GrantModel]) -> Script {
    script.rows(virtual_roles()).rows(grants.to_vec())
}

fn load_outsider(script: Script, grants: &[GrantModel]) -> Script {
    script
        .no_rows()
        .no_rows()
        .rows(virtual_roles())
        .no_rows()
        .rows(grants.to_vec())
}

fn load_member(script: Script, grants: &[GrantModel]) -> Script {
    script
        .no_rows()
        .no_rows()
        .rows(virtual_roles())
        .rows([membership()])
        .rows(grants.to_vec())
}

fn load_banned(script: Script, grants: &[GrantModel]) -> Script {
    script
        .rows([ban(None)])
        .rows(virtual_roles())
        .no_rows()
        .rows(grants.to_vec())
}

fn load_member_on_page(script: Script, author: i64, grants: &[GrantModel]) -> Script {
    script
        .no_rows()
        .no_rows()
        .rows(virtual_roles())
        .rows([membership()])
        .rows([sample_page()])
        .rows([sample_page()])
        .rows([attribution(author)])
        .rows(grants.to_vec())
}

fn on_open_site(script: Script) -> Script {
    script.rows([site(AccessPolicy::Open)])
}

async fn check(
    ctx: &ServiceContext<'_>,
    user_id: Option<i64>,
    permission: Permission<'static>,
) -> Result<bool> {
    let perm_ctx = CheckPermissionContext {
        user_id,
        site_id: SITE,
        page_reference: None,
    };
    PermissionService::check_user_can(ctx, &perm_ctx, permission).await
}

async fn assert_failures<T: Debug>(
    script: &Script,
    expected: impl IntoIterator<Item = (usize, ErrorType)>,
    call: impl AsyncFn(&ServiceContext<'_>) -> Result<T>,
) {
    for (index, error_type) in expected {
        let (output, _) = script.failing_at(index).run(&call).await;
        assert_eq!(output.unwrap_err().error_type, error_type, "{index}");
    }
}

#[tokio::test]
async fn private_sites_admit_only_members_and_the_answer_is_remembered() {
    let open = Script::default().rows([site(AccessPolicy::Open)]);
    let closed = Script::default().rows([site(AccessPolicy::Closed)]);
    let private = Script::default().rows([site(AccessPolicy::Private)]);
    for (case, user_id, script, expected) in [
        ("open, anonymous", None, open, true),
        ("closed, anonymous", None, closed, true),
        ("private, anonymous", None, private.clone(), false),
        (
            "private, outsider",
            Some(USER),
            private.clone().no_rows(),
            false,
        ),
        (
            "private, member",
            Some(USER),
            private.rows([membership()]),
            true,
        ),
    ] {
        let (allowed, _) = script
            .run(async |ctx| {
                let first = PermissionService::site_allows_view(ctx, user_id, SITE).await;
                let again = PermissionService::site_allows_view(ctx, user_id, SITE).await;
                (first.unwrap(), again.unwrap())
            })
            .await;
        assert_eq!(allowed, (expected, expected), "{case}");
    }
}

async fn user_visits_site(ctx: &ServiceContext<'_>) -> Result<bool> {
    PermissionService::site_allows_view(ctx, Some(USER), SITE).await
}

#[tokio::test]
async fn site_access_is_an_error_when_the_site_or_membership_is_unknown() {
    let member = Script::default()
        .rows([site(AccessPolicy::Private)])
        .rows([membership()]);
    let failures = [(0, ErrorType::Site), (1, ErrorType::Permission)];
    assert_failures(&member, failures, user_visits_site).await;

    let (missing_site, _) = Script::default().no_rows().run(user_visits_site).await;
    assert_eq!(missing_site.unwrap_err().error_type, ErrorType::Site);
}

async fn anonymous_view_while_rendering_ahead(ctx: &ServiceContext<'_>) -> Result<bool> {
    let state = ctx.state();
    let ctx = ServiceContext::new(&state, ctx.transaction())
        .with_render_ahead_cache(Arc::new(RenderAheadCache::default()));
    PermissionService::site_allows_view_bypassing_read_cache(&ctx, None, SITE).await
}

#[tokio::test]
async fn render_ahead_keeps_private_sites_closed_to_anonymous_readers() {
    for (policy, expected) in [("open", true), ("closed", true), ("private", false)] {
        let script = Script::default().value("access_policy", policy);
        let (allowed, sql) = script.run(anonymous_view_while_rendering_ahead).await;
        assert_eq!(allowed.unwrap(), expected, "{policy}");
        assert!(sql[0].starts_with(r#"SELECT "site"."access_policy" FROM "site""#));
        assert!(sql[0].contains(r#""site"."site_id" = 1"#));
        script
            .assert_failures_surface(
                ErrorType::Site,
                anonymous_view_while_rendering_ahead,
            )
            .await;
    }
    let (missing_site, _) = Script::default()
        .no_rows()
        .run(anonymous_view_while_rendering_ahead)
        .await;
    assert_eq!(missing_site.unwrap_err().error_type, ErrorType::Site);
}

#[tokio::test]
async fn permissions_come_only_from_the_roles_that_apply_to_the_visitor() {
    let grants = [view_everywhere()];
    let page = Some(Reference::Id(10));
    let expired_ban = Script::default()
        .rows([ban(Some(date!(2020 - 01 - 01)))])
        .no_rows()
        .rows(virtual_roles())
        .no_rows()
        .rows(grants.to_vec());
    let explicit_role = Script::default()
        .no_rows()
        .rows([sample_role(11, "editor")])
        .rows(virtual_roles())
        .rows([membership()])
        .rows(grants.to_vec());
    for (case, user_id, page_reference, script, role_ids) in [
        (
            "anonymous",
            None,
            None,
            load_anonymous(Script::default(), &grants),
            "104, 102, 105",
        ),
        (
            "outsider",
            Some(USER),
            None,
            load_outsider(Script::default(), &grants),
            "103, 102, 105",
        ),
        (
            "member",
            Some(USER),
            None,
            load_member(Script::default(), &grants),
            "103, 101, 105",
        ),
        (
            "member with a role",
            Some(USER),
            None,
            explicit_role,
            "11, 103, 101, 105",
        ),
        (
            "banned",
            Some(USER),
            None,
            load_banned(Script::default(), &grants),
            "103, 107, 105",
        ),
        (
            "expired ban",
            Some(USER),
            None,
            expired_ban,
            "103, 102, 105",
        ),
        (
            "page author",
            Some(USER),
            page.clone(),
            load_member_on_page(Script::default(), USER, &grants),
            "103, 101, 106, 105",
        ),
        (
            "member on another author's page",
            Some(USER),
            page,
            load_member_on_page(Script::default(), OTHER_USER, &grants),
            "103, 101, 105",
        ),
    ] {
        let (permissions, sql) = script
            .run(async |ctx| {
                PermissionService::get_permissions_for_user(
                    ctx,
                    user_id,
                    SITE,
                    page_reference,
                )
                .await
            })
            .await;
        let expected = HashSet::from([permission(Resource::Page, None, Action::View)]);
        assert_eq!(permissions.unwrap(), expected, "{case}");
        let predicate = format!(r#""role_permission"."role_id" IN ({role_ids})"#);
        assert!(sql.last().unwrap().ends_with(&predicate), "{case}");
    }
}

#[tokio::test]
async fn deleted_expired_and_foreign_roles_are_excluded_from_a_users_permissions() {
    let (permissions, sql) = load_member(Script::default(), &[])
        .run(async |ctx| {
            PermissionService::get_permissions_for_user(ctx, Some(USER), SITE, None).await
        })
        .await;
    assert!(permissions.unwrap().is_empty());
    for predicate in [
        r#""user_role"."user_id" = 42"#,
        r#""role"."site_id" = 1"#,
        r#""role"."deleted_at" IS NULL"#,
        r#""user_role"."deleted_at" IS NULL"#,
        r#""user_role"."expires_at" IS NULL OR "user_role"."expires_at" > "#,
    ] {
        assert!(sql[1].contains(predicate), "{predicate}");
    }
    for relation in [&sql[0], &sql[3]] {
        assert!(relation.contains(r#""relation"."dest_id" = 1"#));
        assert!(relation.contains(r#""relation"."from_id" = 42"#));
        assert!(relation.contains(r#""relation"."deleted_at" IS NULL"#));
    }
}

#[tokio::test]
async fn visitors_without_any_permission_are_denied_everything() {
    for (case, user_id, script) in [
        ("anonymous", None, load_anonymous(Script::default(), &[])),
        (
            "outsider",
            Some(USER),
            load_outsider(Script::default(), &[]),
        ),
        ("banned", Some(USER), load_banned(Script::default(), &[])),
        ("member", Some(USER), load_member(Script::default(), &[])),
    ] {
        let edit = permission(Resource::Page, Some(CATEGORY), Action::Edit);
        let (allowed, _) = script
            .run(async |ctx| check(ctx, user_id, edit).await)
            .await;
        assert!(!allowed.unwrap(), "{case}");
    }
}

#[tokio::test]
async fn a_category_with_its_own_grants_ignores_site_wide_ones() {
    let edit = |category_id| grant(Resource::Page, category_id, Action::Edit);
    for (case, held, category_has_grants, expected) in [
        ("site-wide grant, plain category", edit(None), false, true),
        (
            "site-wide grant, restricted category",
            edit(None),
            true,
            false,
        ),
        (
            "grant on the restricted category",
            edit(Some(CATEGORY)),
            true,
            true,
        ),
        ("grant on another category", edit(Some(6)), true, false),
        (
            "grant on another category, plain category",
            edit(Some(6)),
            false,
            false,
        ),
        ("grant of another action", view_everywhere(), false, false),
        (
            "grant on another resource",
            grant(Resource::Role, None, Action::Edit),
            false,
            false,
        ),
    ] {
        let (allowed, sql) = on_open_site(load_member(Script::default(), &[held]))
            .rows(category_has_grants.then(|| edit(Some(CATEGORY))))
            .run(async |ctx| {
                let edit = permission(Resource::Page, Some(CATEGORY), Action::Edit);
                check(ctx, Some(USER), edit).await
            })
            .await;
        assert_eq!(allowed.unwrap(), expected, "{case}");
        assert!(sql.last().unwrap().contains(concat!(
            r#""role_permission"."site_id" = 1"#,
            r#" AND "role_permission"."resource_type" = 'page'"#,
            r#" AND "role_permission"."resource_category_id" = 5"#,
            r#" AND "role_permission"."action" = 'edit'"#,
        )));
    }
}

fn edit_fragment() -> Permission<'static> {
    Permission {
        resource_type: Resource::Page,
        resource_category: Some(Reference::from("fragment")),
        action: Action::Edit,
    }
}

async fn check_edit_fragment(ctx: &ServiceContext<'_>) -> Result<bool> {
    check(ctx, Some(USER), edit_fragment()).await
}

#[tokio::test]
async fn category_slugs_are_resolved_inside_the_site_before_checking() {
    let held = grant(Resource::Page, Some(CATEGORY), Action::Edit);
    let grants = std::slice::from_ref(&held);
    let loaded = on_open_site(load_member(Script::default(), grants));

    let known = loaded
        .clone()
        .rows([sample_category("fragment")])
        .rows([held]);
    let (allowed, sql) = known.run(check_edit_fragment).await;
    assert!(allowed.unwrap());
    assert!(sql[6].contains(r#""page_category"."site_id" = 1"#));
    assert!(sql[6].contains(r#""page_category"."slug" = 'fragment'"#));
    known
        .assert_failures_surface(ErrorType::Permission, check_edit_fragment)
        .await;

    let (allowed, _) = loaded.no_rows().run(check_edit_fragment).await;
    assert!(!allowed.unwrap());
}

#[tokio::test]
async fn private_sites_deny_grants_held_by_non_members() {
    let grants = [grant(Resource::Site, None, Action::Edit)];
    let private = |script: Script| script.rows([site(AccessPolicy::Private)]);
    for (case, user_id, script, expected) in [
        (
            "anonymous",
            None,
            private(load_anonymous(Script::default(), &grants)),
            false,
        ),
        (
            "outsider",
            Some(USER),
            private(load_outsider(Script::default(), &grants)).no_rows(),
            false,
        ),
        (
            "member",
            Some(USER),
            private(load_member(Script::default(), &grants)).rows([membership()]),
            true,
        ),
    ] {
        let edit = permission(Resource::Site, None, Action::Edit);
        let (allowed, _) = script
            .run(async |ctx| check(ctx, user_id, edit).await)
            .await;
        assert_eq!(allowed.unwrap(), expected, "{case}");
    }
}

#[tokio::test]
async fn targets_need_a_grant_on_their_own_resource() {
    let page = PermissionTarget::Page {
        page_id: 10,
        category_id: CATEGORY,
    };
    let site_edit = [grant(Resource::Site, None, Action::Edit)];
    let page_edit = [grant(Resource::Page, None, Action::Edit)];
    let lock_edit = [grant(Resource::PageLock, None, Action::Edit)];
    let member = |grants| on_open_site(load_member(Script::default(), grants));
    let on_page = |grants| {
        on_open_site(load_member_on_page(Script::default(), OTHER_USER, grants)).no_rows()
    };
    for (target, script, expected) in [
        (PermissionTarget::Site, member(&site_edit), true),
        (PermissionTarget::Site, member(&page_edit), false),
        (PermissionTarget::Lock, member(&lock_edit), true),
        (PermissionTarget::Lock, member(&page_edit), false),
        (page, on_page(&page_edit), true),
        (page, on_page(&site_edit), false),
    ] {
        let (allowed, _) = script
            .run(async |ctx| {
                PermissionService::can_user_as(
                    ctx,
                    Some(USER),
                    Some(SITE),
                    Action::Edit,
                    target,
                )
                .await
            })
            .await;
        assert_eq!(allowed.unwrap(), expected, "{target:?}");
    }
}

#[tokio::test]
async fn can_user_decides_for_the_requesting_user_on_a_known_site() {
    let grants = [grant(Resource::Site, None, Action::Edit)];
    let requested_by = |user_id| RequestContext {
        user_id,
        ..Default::default()
    };
    for (case, user_id, site_id, script, expected) in [
        (
            "member",
            Some(USER),
            Some(SITE),
            on_open_site(load_member(Script::default(), &grants)),
            true,
        ),
        (
            "anonymous",
            None,
            Some(SITE),
            load_anonymous(Script::default(), &[]),
            false,
        ),
        ("no site", Some(USER), None, Script::default(), false),
    ] {
        let (allowed, _) = script
            .request(requested_by(user_id))
            .run(async |ctx| {
                PermissionService::can_user(
                    ctx,
                    site_id,
                    Action::Edit,
                    PermissionTarget::Site,
                )
                .await
            })
            .await;
        assert_eq!(allowed.unwrap(), expected, "{case}");
    }
}

fn view_then_bypass(load: impl Fn(Script) -> Script) -> Script {
    let view = on_open_site(load(Script::default())).no_rows();
    on_open_site(load(view)).no_rows()
}

#[tokio::test]
async fn page_visibility_policies_deny_everyone_they_do_not_name() {
    let reader = [view_everywhere()];
    let staff = [
        view_everywhere(),
        grant(Resource::Page, None, Action::BypassLock),
    ];
    let outsider = |script| load_outsider(script, &reader);
    let member = |script| load_member_on_page(script, OTHER_USER, &reader);
    let author = |script| load_member_on_page(script, USER, &reader);
    let anonymous_view = Script::default().redis(&[MISS, MISS, MISS, b":1\r\n"]);
    let anonymous_view = on_open_site(load_anonymous(anonymous_view, &reader)).no_rows();
    for (case, user_id, visibility_policy, script, expected) in [
        (
            "default, outsider",
            Some(USER),
            PageVisibilityPolicy::Default,
            on_open_site(outsider(Script::default())).no_rows(),
            true,
        ),
        (
            "unlisted, outsider",
            Some(USER),
            PageVisibilityPolicy::Unlisted,
            on_open_site(outsider(Script::default())).no_rows(),
            true,
        ),
        (
            "default, nobody may view",
            Some(USER),
            PageVisibilityPolicy::Default,
            load_outsider(Script::default(), &[]),
            false,
        ),
        (
            "members only, outsider",
            Some(USER),
            PageVisibilityPolicy::MembersOnly,
            view_then_bypass(outsider).no_rows(),
            false,
        ),
        (
            "members only, member",
            Some(USER),
            PageVisibilityPolicy::MembersOnly,
            view_then_bypass(member).rows([membership()]),
            true,
        ),
        (
            "author or staff, author",
            Some(USER),
            PageVisibilityPolicy::AuthorOrStaff,
            view_then_bypass(author)
                .rows([membership()])
                .rows([sample_page()])
                .rows([attribution(USER)]),
            true,
        ),
        (
            "author or staff, another member",
            Some(USER),
            PageVisibilityPolicy::AuthorOrStaff,
            view_then_bypass(member)
                .rows([membership()])
                .rows([sample_page()])
                .rows([attribution(OTHER_USER)]),
            false,
        ),
        (
            "staff only, member",
            Some(USER),
            PageVisibilityPolicy::StaffOnly,
            view_then_bypass(member).rows([membership()]),
            false,
        ),
        (
            "staff only, staff",
            Some(USER),
            PageVisibilityPolicy::StaffOnly,
            view_then_bypass(|script| load_outsider(script, &staff)),
            true,
        ),
        (
            "staff only, anonymous",
            None,
            PageVisibilityPolicy::StaffOnly,
            load_anonymous(anonymous_view, &reader),
            false,
        ),
    ] {
        let page = PageModel {
            visibility_policy,
            ..sample_page()
        };
        let (allowed, _) = script
            .run(async |ctx| {
                PermissionService::check_user_can_view_page(ctx, user_id, &page).await
            })
            .await;
        assert_eq!(allowed.unwrap(), expected, "{case}");
    }
}

#[tokio::test]
async fn page_visibility_failures_are_errors_instead_of_decisions() {
    let author = |script| load_member_on_page(script, USER, &[view_everywhere()]);
    let script = view_then_bypass(author)
        .rows([membership()])
        .rows([sample_page()])
        .rows([attribution(USER)]);
    let failures = (0..20).map(|index| (index, ErrorType::Permission)).chain([
        (20, ErrorType::Relation),
        (21, ErrorType::PageAttributionRelation),
        (22, ErrorType::PageAttributionRelation),
    ]);
    assert_failures(&script, failures, async |ctx| {
        let page = PageModel {
            visibility_policy: PageVisibilityPolicy::AuthorOrStaff,
            ..sample_page()
        };
        PermissionService::check_user_can_view_page(ctx, Some(USER), &page).await
    })
    .await;
}

#[tokio::test]
async fn restricted_source_and_history_need_the_bypass_grant() {
    let reader = [view_everywhere()];
    let staff = [grant(Resource::Page, None, Action::BypassLock)];
    let anonymous = on_open_site(load_anonymous(Script::default(), &reader)).no_rows();
    let trusted = on_open_site(load_outsider(Script::default(), &staff)).no_rows();
    for (case, restricted, user_id, script, expected) in [
        ("open page", false, None, Script::default(), true),
        ("anonymous", true, None, on_open_site(anonymous), false),
        (
            "staff",
            true,
            Some(USER),
            on_open_site(load_outsider(trusted, &staff)),
            true,
        ),
    ] {
        let page = PageModel {
            source_restricted: restricted,
            history_restricted: restricted,
            ..sample_page()
        };
        let (allowed, _) = script
            .run(async |ctx| {
                let source = PermissionService::check_user_can_view_page_source(
                    ctx, user_id, &page,
                )
                .await;
                let history = PermissionService::check_user_can_view_page_history(
                    ctx, user_id, &page,
                )
                .await;
                (source.unwrap(), history.unwrap())
            })
            .await;
        assert_eq!(allowed, (expected, expected), "{case}");
    }
}

#[tokio::test]
async fn the_reserved_admin_page_is_gated_on_site_edit_for_every_action() {
    for slug in ["_admin", "_ADMIN"] {
        for (held, expected) in [
            (view_everywhere(), false),
            (grant(Resource::Site, None, Action::View), false),
            (grant(Resource::Site, None, Action::Edit), true),
        ] {
            let page = PageModel {
                slug: str!(slug),
                ..sample_page()
            };
            let script = on_open_site(load_member(Script::default(), &[held]));
            let (allowed, _) = script
                .run(async |ctx| {
                    PermissionService::check_user_can_view_page(ctx, Some(USER), &page)
                        .await
                })
                .await;
            assert_eq!(allowed.unwrap(), expected, "{slug}");
            assert!(script.redis_commands().is_empty());
        }
    }
}

async fn check_view(ctx: &ServiceContext<'_>) -> Result<bool> {
    let view = permission(Resource::Page, Some(CATEGORY), Action::View);
    check(ctx, Some(USER), view).await
}

#[tokio::test]
async fn a_cached_view_decision_is_used_as_it_is() {
    for (reply, expected) in [(b"+1\r\n", true), (b"+0\r\n", false)] {
        let script = Script::default().redis(&[b"+3\r\n", b"+4\r\n", reply]);
        let script = on_open_site(load_member(script, &[view_everywhere()])).no_rows();
        let (allowed, _) = script.run(check_view).await;
        assert_eq!(allowed.unwrap(), expected);
        assert_eq!(
            script.redis_commands(),
            [
                "GET permission:site:1:version",
                "GET permission:site:1:user:42:version",
                "GET permission:site:1:user:42:v:3:4:permission:page:5:view",
            ],
        );
    }
}

#[tokio::test]
async fn a_cache_miss_decides_on_reloaded_permissions_and_stores_the_decision() {
    for (reloaded, expected) in [(vec![], false), (vec![view_everywhere()], true)] {
        let script = Script::default().redis(&[b"+3\r\n", b"+4\r\n", MISS, b":1\r\n"]);
        let script = on_open_site(load_member(script, &[view_everywhere()]))
            .no_rows()
            .no_rows();
        let script = load_member(script, &reloaded);
        let (allowed, _) = script.run(check_view).await;
        assert_eq!(allowed.unwrap(), expected);
        let stored = script.redis_commands().pop().unwrap();
        assert!(stored.starts_with("EVALSHA "));
        assert!(stored.ends_with(&format!(
            " permission:site:1:user:42:v:3:4:permission:page:5:view 3 4 300 {}",
            i32::from(expected),
        )));
    }
}

#[tokio::test]
async fn a_decision_whose_fence_went_stale_is_still_returned() {
    let script = Script::default().redis(&[MISS, MISS, MISS, b":0\r\n"]);
    let script = on_open_site(load_member(script, &[view_everywhere()]))
        .no_rows()
        .no_rows();
    let (allowed, _) = load_member(script, &[view_everywhere()])
        .run(check_view)
        .await;
    assert!(allowed.unwrap());
}

#[tokio::test]
async fn decisions_about_banned_users_never_touch_the_cache() {
    let script = on_open_site(load_banned(Script::default(), &[view_everywhere()]))
        .rows([ban(None)])
        .no_rows();
    let (allowed, _) = script.run(check_view).await;
    assert!(allowed.unwrap());
    assert!(script.redis_commands().is_empty());
}

#[tokio::test]
async fn cached_checks_report_database_and_redis_failures() {
    let before_cache =
        on_open_site(load_member(Script::default(), &[view_everywhere()])).no_rows();
    let after_miss = load_member(before_cache.clone().no_rows(), &[view_everywhere()]);
    after_miss
        .clone()
        .redis(&[MISS, MISS, MISS, b":1\r\n"])
        .assert_failures_surface(ErrorType::Permission, check_view)
        .await;
    for script in [
        before_cache.clone().redis(&[OFFLINE]),
        before_cache.redis(&[MISS, MISS, OFFLINE]),
        after_miss.redis(&[MISS, MISS, MISS, OFFLINE]),
    ] {
        let (allowed, _) = script.run(check_view).await;
        assert_eq!(allowed.unwrap_err().error_type, ErrorType::Permission);
    }
}

async fn batch_view(
    ctx: &ServiceContext<'_>,
    category_ids: &[Option<i64>],
) -> Result<Vec<bool>> {
    PermissionService::batch_check_page_view_without_page_roles(
        ctx,
        Some(USER),
        SITE,
        category_ids,
        &mut BTreeMap::new(),
    )
    .await
}

#[tokio::test]
async fn a_batch_applies_category_grants_page_by_page_and_queries_each_category_once() {
    let pages = [Some(CATEGORY), None, Some(6), Some(CATEGORY)];
    let script =
        load_member(on_open_site(Script::default()), &[view_everywhere()]).rows([
            grant(Resource::Page, Some(CATEGORY), Action::View),
            view_everywhere(),
        ]);
    let (visible, sql) = script
        .run(async |ctx| {
            let first = batch_view(ctx, &pages).await.unwrap();
            assert_eq!(batch_view(ctx, &pages).await.unwrap(), first);
            first
        })
        .await;
    assert_eq!(visible, [false, true, true, false]);
    let categories = sql.last().unwrap();
    assert!(categories.contains(r#""role_permission"."site_id" = 1"#));
    assert!(categories.contains(r#""role_permission"."action" = 'view'"#));
    assert!(categories.contains(r#""resource_category_id" IN (5, 6)"#));
    script
        .assert_failures_surface(ErrorType::Permission, async |ctx| {
            batch_view(ctx, &pages).await
        })
        .await;
}

#[tokio::test]
async fn a_batch_denies_every_page_to_visitors_without_access() {
    let private = Script::default().rows([site(AccessPolicy::Private)]);
    let unprivileged = load_outsider(on_open_site(Script::default()), &[]);
    for (case, pages, script) in [
        ("no pages", vec![], Script::default()),
        (
            "private site",
            vec![Some(CATEGORY), None],
            private.no_rows(),
        ),
        ("no permissions", vec![Some(CATEGORY), None], unprivileged),
    ] {
        let (visible, _) = script.run(async |ctx| batch_view(ctx, &pages).await).await;
        assert_eq!(visible.unwrap(), vec![false; pages.len()], "{case}");
    }
}

fn update_input(
    expected_role_revision: i64,
    new_permissions: Vec<Permission<'static>>,
) -> UpdateRolePermissionsInput<'static> {
    UpdateRolePermissionsInput {
        site_id: SITE,
        role_reference: Reference::Id(11),
        expected_role_revision,
        new_permissions,
        cascade_removals: false,
        updating_user_id: 7,
        ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    }
}

fn child_of(parent_role_id: i64, role: RoleModel) -> RoleModel {
    RoleModel {
        parent_role_id: Some(parent_role_id),
        ..role
    }
}

async fn update_editor(ctx: &ServiceContext<'_>) -> Result<()> {
    let view = permission(Resource::Page, None, Action::View);
    let input = UpdateRolePermissionsInput {
        role_reference: Reference::from("editor"),
        ..update_input(3, vec![view, edit_fragment()])
    };
    PermissionService::update_permissions_for_role(ctx, input).await
}

#[tokio::test]
async fn updating_a_role_replaces_its_grants_and_records_the_change() {
    let editor = child_of(10, sample_role(11, "editor"));
    let edit_category = grant(Resource::Page, Some(CATEGORY), Action::Edit);
    let script = Script::default()
        .rows([editor.clone()])
        .rows([editor.clone()])
        .rows([sample_category("fragment")])
        .rows([view_everywhere(), edit_category])
        .no_rows()
        .rows([grant(Resource::Page, None, Action::Delete)])
        .value("permission_id", 2i64)
        .rows([editor])
        .value("event_id", 1i64);
    let (actions, sql) = script
        .run(async |ctx| {
            update_editor(ctx).await.unwrap();
            ctx.drain_post_commit_actions_vec().unwrap()
        })
        .await;
    assert!(matches!(
        actions[..],
        [PostCommitAction::PermissionSite { site_id: SITE }]
    ));
    assert!(sql[0].contains(r#""role"."name" = 'editor'"#));
    assert!(sql[0].contains(r#""role"."deleted_at" IS NULL"#));
    assert!(sql[1].contains(r#""role"."role_id" = 11 AND "role"."site_id" = 1"#));
    assert!(sql[1].ends_with("FOR UPDATE"));
    assert!(sql[3].contains(r#""role_permission"."role_id" = 10"#));
    assert!(sql[4].contains(r#""role"."parent_role_id" = 11"#));
    assert!(sql[5].starts_with(
        r#"DELETE FROM "role_permission" WHERE "role_permission"."role_id" = 11 "#
    ));
    assert!(sql[6].starts_with(r#"INSERT INTO "role_permission""#));
    assert!(sql[6].contains("(11, 1, 'page', NULL, 'view')"));
    assert!(sql[6].contains("(11, 1, 'page', 5, 'edit')"));
    assert!(sql[7].starts_with(r#"UPDATE "role" SET "revision" = 4 WHERE "#));
    assert!(sql[7].contains(r#""role"."role_id" = 11"#));
    assert!(sql[8].contains("'role.update_permissions'"));
    assert!(sql[8].contains(
        r#"'[{"resource_type":"page","resource_category":null,"action":"delete"}]'"#
    ));

    let failures = (0..2)
        .map(|index| (index, ErrorType::RoleNotFound))
        .chain((2..sql.len()).map(|index| (index, ErrorType::Role)));
    assert_failures(&script, failures, update_editor).await;
}

#[tokio::test]
async fn clearing_a_role_inserts_nothing_even_for_the_staff_marker() {
    let staff = sample_role(11, "staff");
    let (output, sql) = Script::default()
        .rows([staff.clone()])
        .no_rows()
        .rows([view_everywhere()])
        .rows([staff])
        .value("event_id", 1i64)
        .run(async |ctx| {
            let input = update_input(3, Vec::new());
            PermissionService::update_permissions_for_role(ctx, input).await
        })
        .await;
    output.unwrap();
    assert!(sql[2].starts_with(r#"DELETE FROM "role_permission""#));
    assert!(sql[3].starts_with(r#"UPDATE "role" SET "revision" = 4"#));
    assert!(sql[4].starts_with(r#"INSERT INTO "audit_log""#));
}

#[tokio::test]
async fn refused_role_updates_write_nothing() {
    let editor = sample_role(11, "editor");
    let view = permission(Resource::Page, None, Action::View);
    let edit = permission(Resource::Page, None, Action::Edit);
    for (case, script, input, expected) in [
        (
            "role of another site",
            Script::default().no_rows(),
            update_input(3, vec![view.clone()]),
            ErrorType::RoleNotFound,
        ),
        (
            "stale revision",
            Script::default().rows([editor.clone()]),
            update_input(2, vec![view.clone()]),
            ErrorType::RoleRevisionConflict {
                expected_revision: 2,
                current_revision: 3,
            },
        ),
        (
            "staff marker",
            Script::default().rows([sample_role(11, " Staff ")]),
            update_input(3, vec![view.clone()]),
            ErrorType::BadRequest,
        ),
        (
            "grant the parent lacks",
            Script::default()
                .rows([child_of(10, editor.clone())])
                .rows([view_everywhere()]),
            update_input(3, vec![view.clone(), edit]),
            ErrorType::RoleHierarchyViolation {
                role_id: 11,
                parent_role_id: 10,
            },
        ),
        (
            "missing page category slug",
            Script::default().rows([editor.clone()]).no_rows(),
            update_input(3, vec![edit_fragment()]),
            ErrorType::PageCategoryNotFound,
        ),
        (
            "forum category slug",
            Script::default().rows([editor.clone()]),
            update_input(
                3,
                vec![Permission {
                    resource_type: Resource::ForumCategory,
                    resource_category: Some(Reference::from("General")),
                    action: Action::Create,
                }],
            ),
            ErrorType::BadRequest,
        ),
        (
            "category on non-category resource",
            Script::default().rows([editor.clone()]),
            update_input(
                3,
                vec![Permission {
                    resource_type: Resource::Site,
                    resource_category: Some(Reference::Id(CATEGORY)),
                    action: Action::Edit,
                }],
            ),
            ErrorType::BadRequest,
        ),
        (
            "grant a child still holds",
            Script::default()
                .rows([editor.clone()])
                .rows([child_of(11, sample_role(12, "helper"))])
                .rows([grant(Resource::Page, None, Action::Edit)]),
            update_input(3, vec![view]),
            ErrorType::RoleHierarchyViolation {
                role_id: 12,
                parent_role_id: 11,
            },
        ),
    ] {
        let (output, sql) = script
            .run(async |ctx| {
                let output =
                    PermissionService::update_permissions_for_role(ctx, input).await;
                assert!(ctx.drain_post_commit_actions_vec().unwrap().is_empty());
                output
            })
            .await;
        assert_eq!(output.unwrap_err().error_type, expected, "{case}");
        assert!(sql.iter().all(|sql| sql.starts_with("SELECT")), "{case}");
    }
}

async fn cascade_view_only(ctx: &ServiceContext<'_>) -> Result<()> {
    let view = permission(Resource::Page, None, Action::View);
    let input = UpdateRolePermissionsInput {
        cascade_removals: true,
        ..update_input(3, vec![view])
    };
    PermissionService::update_permissions_for_role(ctx, input).await
}

#[tokio::test]
async fn cascading_an_update_removes_lost_grants_from_every_descendant() {
    let edit_category = grant(Resource::Page, Some(CATEGORY), Action::Edit);
    let delete = grant(Resource::Page, None, Action::Delete);
    let child_grants = [view_everywhere(), edit_category.clone(), delete];
    let editor = sample_role(11, "editor");
    let child = child_of(11, sample_role(12, "child"));
    let unaffected_child = child_of(11, sample_role(14, "unaffected child"));
    let grandchild = child_of(12, sample_role(13, "grandchild"));
    let unaffected_grandchild = child_of(12, sample_role(15, "unaffected grandchild"));
    let script = Script::default()
        .rows([editor.clone()])
        .rows([child.clone(), unaffected_child])
        .rows(child_grants.clone())
        .rows([child.clone()])
        .rows(child_grants)
        .affected(1)
        .affected(1)
        .rows([child])
        .rows([grandchild.clone(), unaffected_grandchild.clone()])
        .rows([grandchild.clone()])
        .rows([edit_category.clone()])
        .affected(1)
        .rows([grandchild])
        .no_rows()
        .rows([unaffected_grandchild])
        .rows([view_everywhere()])
        .no_rows()
        .rows([view_everywhere()])
        .rows([edit_category])
        .value("permission_id", 2i64)
        .rows([editor])
        .value("event_id", 1i64);
    let (output, sql) = script.run(cascade_view_only).await;
    output.unwrap();

    let removal = |role_id: i64, category: &str, action: &str| {
        format!(
            concat!(
                r#"DELETE FROM "role_permission" WHERE "role_permission"."role_id" = {}"#,
                r#" AND "role_permission"."resource_type" = 'page'"#,
                r#" AND "role_permission"."resource_category_id" {}"#,
                r#" AND "role_permission"."action" = '{}'"#,
            ),
            role_id, category, action,
        )
    };
    let mut child_removals = sql[5..7].to_vec();
    child_removals.sort();
    assert_eq!(
        child_removals,
        [removal(12, "= 5", "edit"), removal(12, "IS NULL", "delete")],
    );
    assert_eq!(sql[11], removal(13, "= 5", "edit"));

    let revised: Vec<&String> = sql
        .iter()
        .filter(|sql| sql.starts_with(r#"UPDATE "role" SET "revision" = 4 WHERE "#))
        .collect();
    assert_eq!(revised.len(), 3);
    for (update, role_id) in revised.iter().zip([12, 13, 11]) {
        assert!(update.contains(&format!(r#""role"."role_id" = {role_id}"#)));
    }

    let failures = [(0, ErrorType::RoleNotFound)]
        .into_iter()
        .chain((1..sql.len()).map(|index| (index, ErrorType::Role)));
    assert_failures(&script, failures, cascade_view_only).await;
}

fn general_forum() -> ForumCategoryModel {
    ForumCategoryModel {
        forum_category_id: 8,
        forum_group_id: 3,
        site_id: SITE,
        created_by: 7,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
        updated_at: None,
        deleted_by: None,
        deleted_at: None,
        name: str!("General"),
        description: String::new(),
        sort_index: 0,
        from_wikidot: false,
        max_nest_level: None,
        per_page_discussion: None,
        layout: None,
    }
}

fn read_input(human_readable_categories: bool) -> GetRolePermissionsInput<'static> {
    GetRolePermissionsInput {
        site_id: SITE,
        role_reference: Reference::Id(11),
        human_readable_categories,
    }
}

async fn list_named(ctx: &ServiceContext<'_>) -> Result<Vec<Permission<'static>>> {
    PermissionService::get_permissions_for_role(ctx, read_input(true)).await
}

#[tokio::test]
async fn role_permissions_are_listed_with_category_ids_or_names() {
    let listed = Script::default().rows([sample_role(11, "editor")]).rows([
        view_everywhere(),
        grant(Resource::Page, Some(CATEGORY), Action::Edit),
        grant(Resource::ForumCategory, Some(8), Action::Create),
    ]);
    let (permissions, sql) = listed
        .run(async |ctx| {
            PermissionService::get_permissions_for_role(ctx, read_input(false)).await
        })
        .await;
    assert_eq!(
        permissions.unwrap(),
        [
            permission(Resource::Page, None, Action::View),
            permission(Resource::Page, Some(CATEGORY), Action::Edit),
            permission(Resource::ForumCategory, Some(8), Action::Create),
        ],
    );
    assert!(sql[0].contains(r#""role"."role_id" = 11"#));
    assert!(sql[0].contains(r#""role"."site_id" = 1"#));
    assert!(sql[1].contains(r#""role_permission"."role_id" = 11"#));

    let named = listed
        .rows([sample_category("fragment")])
        .rows([general_forum()]);
    let (permissions, _) = named.run(list_named).await;
    let categories: Vec<_> = permissions
        .unwrap()
        .into_iter()
        .map(|permission| permission.resource_category)
        .collect();
    assert_eq!(
        categories,
        [
            None,
            Some(Reference::from("fragment")),
            Some(Reference::from("General")),
        ],
    );
    let failures = [(0, ErrorType::Role)]
        .into_iter()
        .chain((1..4).map(|index| (index, ErrorType::Permission)));
    assert_failures(&named, failures, list_named).await;
}

fn decoration(
    decorated: &[DecoratedPermission<'static>],
    permission: Permission<'static>,
) -> (bool, bool, bool) {
    let entry = decorated
        .iter()
        .find(|entry| entry.permission == permission)
        .unwrap();
    (entry.active, entry.addable, entry.removable)
}

async fn decorate_named(
    ctx: &ServiceContext<'_>,
) -> Result<Vec<DecoratedPermission<'static>>> {
    PermissionService::get_decorated_permissions_for_role(ctx, read_input(true)).await
}

#[tokio::test]
async fn decorations_follow_the_grants_of_the_parent_and_the_children() {
    let page = |category_id, action| grant(Resource::Page, category_id, action);
    let script = Script::default()
        .rows([child_of(10, sample_role(11, "editor"))])
        .rows([page(None, Action::View), page(Some(CATEGORY), Action::Edit)])
        .rows([
            page(None, Action::View),
            page(None, Action::Edit),
            page(Some(CATEGORY), Action::Edit),
            page(Some(CATEGORY), Action::Delete),
        ])
        .rows([child_of(11, sample_role(12, "helper"))])
        .rows([page(None, Action::View)]);
    let (decorated, sql) = script
        .run(async |ctx| {
            PermissionService::get_decorated_permissions_for_role(ctx, read_input(false))
                .await
        })
        .await;
    let decorated = decorated.unwrap();
    assert_eq!(decorated.len(), Permission::ALL.len() + 2);
    for (resource_type, category_id, action, expected) in [
        (Resource::Page, None, Action::View, (true, false, false)),
        (Resource::Page, None, Action::Edit, (false, true, false)),
        (
            Resource::Page,
            Some(CATEGORY),
            Action::Edit,
            (true, false, true),
        ),
        (
            Resource::Page,
            Some(CATEGORY),
            Action::Delete,
            (false, true, false),
        ),
        (Resource::Site, None, Action::Edit, (false, false, false)),
    ] {
        let permission = permission(resource_type, category_id, action);
        assert_eq!(decoration(&decorated, permission), expected);
    }
    assert!(sql[2].contains(r#""role_permission"."role_id" = 10"#));
    assert!(sql[3].contains(concat!(
        r#""role"."parent_role_id" = 11"#,
        r#" AND "role"."site_id" = 1"#,
        r#" AND "role"."deleted_at" IS NULL"#,
    )));

    let named = script.rows([sample_category("fragment")]);
    let (decorated, _) = named.run(decorate_named).await;
    assert_eq!(
        decoration(&decorated.unwrap(), edit_fragment()),
        (true, false, true),
    );
    let failures = [(0, ErrorType::Role)]
        .into_iter()
        .chain((1..6).map(|index| (index, ErrorType::Permission)));
    assert_failures(&named, failures, decorate_named).await;
}

#[tokio::test]
async fn a_role_without_a_parent_may_gain_any_known_permission() {
    let (decorated, _) = Script::default()
        .rows([sample_role(11, "root")])
        .rows([view_everywhere()])
        .no_rows()
        .run(async |ctx| {
            PermissionService::get_decorated_permissions_for_role(ctx, read_input(false))
                .await
        })
        .await;
    let decorated = decorated.unwrap();
    assert_eq!(decorated.len(), Permission::ALL.len());
    let view = permission(Resource::Page, None, Action::View);
    assert_eq!(decoration(&decorated, view), (true, false, true));
    let addable = decorated.iter().filter(|entry| entry.addable).count();
    assert_eq!(addable, Permission::ALL.len() - 1);
}
