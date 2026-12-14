/*
 * tests/integration_c/role.rs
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

use crate::common;

use deepwell::services::RequestContext;
use deepwell::services::membership::{
    JoinActorState, MembershipJoinOutcome, MembershipPolicy, MembershipService,
};
use deepwell::services::permission::PermissionService;
use deepwell::services::relation::{
    CreateSiteMember, RelationObject, RelationService, SiteBanData, SiteMemberAccepted,
    SiteMemberData,
};
use deepwell::services::role::{
    GetUserRolesInput, GrantUserRoleInput, InternalCreateRoleInput, RoleService,
    UpdateRolePermissionsInput, is_reserved_role_name,
    normalize_role_name_for_reservation,
};
use deepwell::services::session::CreateSession;
use deepwell::services::view::GetPageViewOutput;
use deepwell::utils::{normalize_slug_without_category_separator, now};
use std::sync::atomic::{AtomicU64, Ordering};
use str_macro::str;
use time::format_description::well_known::Rfc3339;
use time::macros::datetime;

use crate::common::TestRunner;
use deepwell::constants::SYSTEM_USER_ID;
use deepwell::error::prelude::*;
use deepwell::license::License;
use deepwell::models::audit_log::{self, Entity as AuditLog};
use deepwell::models::known_user;
use deepwell::models::role::Model as RoleModel;
use deepwell::models::user_role;
use deepwell::models::wikidot_user;
use deepwell::services::SessionService;
use deepwell::services::page::{CreatePage, PageService};
use deepwell::services::site::{BootstrapNewSite, CreateSite, SiteService};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::{Action, Permission, Reference, RelationType, Resource, UserType};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde_json::{Value as JsonValue, json};
use std::borrow::Cow;

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[tokio::test]
async fn ordinary_user_joins_an_open_local_site_then_creates_a_page() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let join_slug = format!("system:join-{n}");
    let editable = run_endpoint!(runner, site_get, json!({"site": "scpaiueouiuiuiui"}),)
        .expect("seeded editable site should exist")
        .site;
    let mirror = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded mirror site should exist")
        .site;
    if PageService::get_optional(
        runner.context(),
        editable.site_id,
        Reference::Slug(Cow::Owned(join_slug.clone())),
    )
    .await
    .expect("self-join fixture lookup should succeed")
    .is_none()
    {
        PageService::create(
            runner.context(),
            CreatePage {
                site_id: editable.site_id,
                wikitext: "[[module Join]]".to_owned(),
                title: "Join this site".to_owned(),
                alt_title: None,
                secondary_title: None,
                tags: Vec::new(),
                slug: join_slug.clone(),
                layout: None,
                revision_comments: "Create self-join test fixture".to_owned(),
                user_id: SYSTEM_USER_ID,
                bypass_filter: true,
                confirm_redirect: false,
                ip_address: common::IP_ADDRESS,
            },
        )
        .await
        .expect("self-join fixture should be created");
    }
    let user_id = create_test_user(&runner, n, "self-join").await;
    let pending_user_id = create_test_user(&runner, n, "pending").await;
    let banned_user_id = create_test_user(&runner, n, "banned").await;
    let user_session_token = SessionService::create(
        runner.context(),
        CreateSession {
            user_id,
            ip_address: common::IP_ADDRESS,
            user_agent: "editable-site membership vertical slice".to_owned(),
            restricted: false,
        },
    )
    .await
    .expect("ordinary user session should be created");
    RelationService::create(
        runner.context(),
        RelationType::SiteApplication,
        RelationObject::Site(editable.site_id),
        RelationObject::User(pending_user_id),
        pending_user_id,
        &json!({}),
    )
    .await
    .expect("pending actor should have an application relation");
    RelationService::create(
        runner.context(),
        RelationType::SiteBan,
        RelationObject::Site(editable.site_id),
        RelationObject::User(banned_user_id),
        SYSTEM_USER_ID,
        &SiteBanData {
            banned_until: None,
            public_reason: "membership actor matrix".to_owned(),
            private_reason: String::new(),
            age_requirement_ban: false,
        },
    )
    .await
    .expect("banned actor should have a ban relation");

    runner.set_request_context(RequestContext {
        user_id: Some(user_id),
        site_id: Some(editable.site_id),
        ..Default::default()
    });
    let join_view = run_endpoint!(
        runner,
        page_view,
        json!({
            "site_id": editable.site_id,
            "session_token": user_session_token.clone(),
            "route": {"slug": join_slug.clone(), "extra": ""},
            "locales": ["en-US", "en"],
        }),
    );
    let GetPageViewOutput::Found {
        page: join_page,
        page_revision: join_revision,
        compiled_body_html,
        membership_actions,
        ..
    } = join_view
    else {
        panic!("editable site should serve its seeded self-join route");
    };
    assert!(compiled_body_html.contains("WIKIDOT.page.listeners.join"));
    let membership_actions = serde_json::to_value(membership_actions).unwrap();
    assert_eq!(membership_actions.as_array().unwrap().len(), 1);
    let join_action = &membership_actions[0];
    assert_eq!(join_action["type"], "join");
    assert_eq!(join_action["page_id"], join_page.page_id);
    assert_eq!(join_action["revision_id"], join_revision.revision_id);
    assert_eq!(join_action["index"], 0);
    assert_eq!(
        join_action["fingerprint"].as_str().unwrap().len(),
        32,
        "saved Join actions must carry only an opaque server registry binding",
    );

    let anonymous_join_view = run_endpoint!(
        runner,
        page_view,
        json!({
            "site_id": editable.site_id,
            "session_token": null,
            "route": {"slug": join_slug.clone(), "extra": ""},
            "locales": ["en-US", "en"],
        }),
    );
    let GetPageViewOutput::Found {
        compiled_body_html,
        membership_actions,
        ..
    } = anonymous_join_view
    else {
        panic!("anonymous viewer should receive the public self-join page");
    };
    assert!(compiled_body_html.contains("WIKIDOT.page.listeners.join"));
    assert!(
        membership_actions.is_empty(),
        "anonymous Join DOM must remain inert until an authenticated actor has a bound action",
    );

    for (actor, expected) in [
        (None, JoinActorState::Anonymous),
        (Some(user_id), JoinActorState::Eligible),
        (Some(pending_user_id), JoinActorState::Pending),
        (Some(banned_user_id), JoinActorState::Banned),
    ] {
        runner.set_request_context(RequestContext {
            user_id: actor,
            site_id: Some(editable.site_id),
            ..Default::default()
        });
        assert_eq!(
            MembershipService::actor_state(runner.context(), editable.site_id, actor,)
                .await
                .expect("membership actor state should resolve"),
            expected,
        );
        let preview = run_endpoint!(
            runner,
            wikidot_page_preview,
            json!({
                "site_id": editable.site_id,
                "title": "Membership actor state",
                "wikitext": "[[module Join]]",
            }),
        );
        assert_eq!(
            preview.body.contains("WIKIDOT.page.listeners.join"),
            matches!(
                expected,
                JoinActorState::Anonymous | JoinActorState::Eligible
            ),
            "Join visibility should match actor state {expected:?}",
        );
        assert!(
            preview.membership_actions.is_empty(),
            "PagePreview must never issue a saved-page Join action binding",
        );
    }

    runner.set_request_context(RequestContext {
        user_id: Some(user_id),
        site_id: Some(editable.site_id),
        page_reference: Some(Reference::Slug(Cow::Owned(join_slug.clone()))),
        ..Default::default()
    });
    let join_request = json!({
        "page_id": join_action["page_id"],
        "last_revision_id": join_action["revision_id"],
        "action_index": join_action["index"],
        "action_fingerprint": join_action["fingerprint"],
        "actor": SYSTEM_USER_ID,
        "site_id": mirror.site_id,
        "policy": "closed",
        "token": "not-authority",
        "ip_address": common::IP_ADDRESS,
    });
    let forged = run_endpoint_err!(
        runner,
        membership_join,
        json!({
            "page_id": join_action["page_id"],
            "last_revision_id": join_action["revision_id"],
            "action_index": join_action["index"],
            "action_fingerprint": "00000000000000000000000000000000",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(forged, ErrorType::PermissionDenied);

    let decoy_slug = format!("system:join-decoy-{n}");
    let decoy = PageService::create(
        runner.context(),
        CreatePage {
            site_id: editable.site_id,
            wikitext: "[[module Join]]".to_owned(),
            title: "Decoy join page".to_owned(),
            alt_title: None,
            secondary_title: None,
            tags: Vec::new(),
            slug: decoy_slug,
            layout: None,
            revision_comments: "Create self-join decoy fixture".to_owned(),
            user_id: SYSTEM_USER_ID,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("decoy join fixture should be created");
    let cross_page = run_endpoint_err!(
        runner,
        membership_join,
        json!({
            "page_id": decoy.page_id,
            "last_revision_id": decoy.revision_id,
            "action_index": join_action["index"],
            "action_fingerprint": join_action["fingerprint"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(cross_page, ErrorType::PermissionDenied);

    let joined = run_endpoint!(runner, membership_join, join_request.clone(),);
    assert_eq!(joined, MembershipJoinOutcome::Joined);
    assert_eq!(
        MembershipService::actor_state(
            runner.context(),
            editable.site_id,
            Some(user_id),
        )
        .await
        .expect("joined actor state should resolve"),
        JoinActorState::Member,
    );
    let repeated = run_endpoint!(runner, membership_join, join_request.clone(),);
    assert_eq!(repeated, MembershipJoinOutcome::AlreadyMember);
    for _ in 0..8 {
        let repeated = run_endpoint!(runner, membership_join, join_request.clone(),);
        assert_eq!(repeated, MembershipJoinOutcome::AlreadyMember);
    }
    let throttled = run_endpoint_err!(runner, membership_join, join_request.clone(),);
    assert_contains_error!(throttled, ErrorType::PermissionDenied);
    let throttled_again =
        run_endpoint_err!(runner, membership_join, join_request.clone(),);
    assert_contains_error!(throttled_again, ErrorType::PermissionDenied);
    let role_names = RoleService::get_all_roles_for_user_and_site(
        runner.context(),
        GetUserRolesInput {
            site_id: editable.site_id,
            user_id: Some(user_id),
            page_reference: None,
        },
    )
    .await
    .expect("joined actor roles should resolve")
    .into_iter()
    .map(|role| role.name)
    .collect::<Vec<_>>();
    assert!(role_names.iter().any(|name| name == "member"));
    assert!(!role_names.iter().any(|name| name == "admin"));

    let page_slug = format!("component:membership-vertical-{n}");
    runner.set_request_context(RequestContext {
        user_id: Some(user_id),
        site_id: Some(editable.site_id),
        page_reference: Some(Reference::Slug(Cow::Owned(page_slug.clone()))),
        ..Default::default()
    });
    let created = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": editable.site_id,
            "wikitext": "Membership vertical slice",
            "title": "Membership vertical slice",
            "alt_title": null,
            "slug": page_slug,
            "layout": "wikidot",
            "revision_comments": "membership vertical slice",
            "user_id": user_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(created.page_id > 0);

    runner.set_request_context(RequestContext {
        user_id: Some(user_id),
        site_id: Some(editable.site_id),
        ..Default::default()
    });
    let joined_view = run_endpoint!(
        runner,
        page_view,
        json!({
            "site_id": editable.site_id,
            "session_token": user_session_token,
            "route": {"slug": join_slug.clone(), "extra": ""},
            "locales": ["en-US", "en"],
        }),
    );
    let GetPageViewOutput::Found {
        compiled_body_html,
        membership_actions,
        ..
    } = joined_view
    else {
        panic!("joined user should still be able to view the self-join route");
    };
    assert!(!compiled_body_html.contains("WIKIDOT.page.listeners.join"));
    assert!(membership_actions.is_empty());

    runner.set_request_context(RequestContext {
        user_id: Some(user_id),
        site_id: Some(mirror.site_id),
        page_reference: Some(Reference::Slug(Cow::Owned(join_slug.clone()))),
        ..Default::default()
    });
    let mirror_error = run_endpoint_err!(runner, membership_join, join_request,);
    assert_contains_error!(mirror_error, ErrorType::PermissionDenied);

    assert_eq!(
        MembershipService::policy(&editable),
        MembershipPolicy::Open,
        "a locally created site with no gated membership route is open to self-join",
    );
    assert_eq!(
        MembershipService::policy(&mirror),
        MembershipPolicy::Closed,
        "imported mirror sites must remain closed",
    );
}

fn next_n() -> u64 {
    FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed)
}

struct RoleFixture {
    site_id: i64,
    user_id: i64,
    target_user_id: i64,
    n: u64,
}

impl RoleFixture {
    async fn setup(runner: &mut TestRunner) -> Self {
        let n = next_n();

        let site = SiteService::create(
            runner.context(),
            CreateSite {
                slug: format!("role-test-{n}"),
                name: format!("Role test site {n}"),
                tagline: String::new(),
                description: format!("Role test site {n}"),
                default_page: None,
                layout: None,
                license: License::CcBySa40,
                locale: String::from("en"),
                ip_address: common::IP_ADDRESS,
                access_policy: Default::default(),
            },
            None,
        )
        .await
        .expect("Failed to create test site");

        let user_id = create_test_user(runner, n, "actor").await;
        let target_user_id = create_test_user(runner, n, "target").await;
        grant_role_management(runner, site.site_id, user_id, n).await;

        runner.set_request_context(RequestContext {
            user_id: Some(user_id),
            ..Default::default()
        });

        RoleFixture {
            site_id: site.site_id,
            user_id,
            target_user_id,
            n,
        }
    }
}

async fn bootstrap_role_fixture_site(runner: &TestRunner, fixture: &RoleFixture) {
    SiteService::bootstrap_site(
        runner.context(),
        BootstrapNewSite {
            site_id: fixture.site_id,
            creator_user_id: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("role fixture site should bootstrap");
}

async fn insert_wikidot_roster_user(
    runner: &TestRunner,
    user_id: i32,
    name: &str,
    slug: &str,
) {
    known_user::ActiveModel {
        user_id: Set(i64::from(user_id)),
    }
    .insert(runner.context().transaction())
    .await
    .expect("known_user roster fixture should insert");

    wikidot_user::ActiveModel {
        user_id: Set(user_id),
        created_at: Set(datetime!(2008-07-19 21:26:10 UTC)),
        fetched_at: Set(datetime!(2026-08-13 00:00:00 UTC)),
        is_deleted: Set(false),
        name: Set(Some(name.to_owned())),
        slug: Set(Some(slug.to_owned())),
        avatar_s3_hash: Set(None),
        real_name: Set(None),
        gender: Set(None),
        birthday: Set(None),
        location: Set(None),
        biography: Set(None),
        website: Set(None),
        karma: Set(0),
        is_pro: Set(false),
    }
    .insert(runner.context().transaction())
    .await
    .expect("wikidot_user roster fixture should insert");
}

async fn create_test_user(runner: &TestRunner, n: u64, label: &str) -> i64 {
    crate::common::create_verified_user(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Role Test User {n} {label}"),
            email: format!("role-test-{n}-{label}@email.com"),
            locales: vec![str!("en")],
            password: String::from("password-fixture"),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to create test user")
    .user_id
}

async fn grant_role_management(runner: &TestRunner, site_id: i64, user_id: i64, n: u64) {
    let role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: format!("Role Manager {n}"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to create role manager role");

    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id,
            user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Accepted(SYSTEM_USER_ID),
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("Failed to create site member for role manager");

    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id,
            role_reference: Reference::Id(role.role_id),
            expected_role_revision: role.revision,
            new_permissions: vec![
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
            ],
            cascade_removals: false,
            updating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to grant role manager permissions");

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
    .expect("Failed to grant role manager role to user");
}

async fn filter_violation_count_for_values(
    runner: &TestRunner,
    values: &[&str],
) -> usize {
    let rows = AuditLog::find()
        .filter(audit_log::Column::EventType.eq("filter.violation"))
        .all(runner.context().transaction())
        .await
        .expect("filter violation audit rows should load");

    rows.into_iter()
        .filter(|row| {
            let Some(metadata) = row.extra_string_1.as_deref() else {
                return false;
            };
            let Ok(metadata) = serde_json::from_str::<JsonValue>(metadata) else {
                return false;
            };
            metadata
                .get("value")
                .and_then(JsonValue::as_str)
                .is_some_and(|value| values.contains(&value))
        })
        .count()
}

async fn create_role_via_service_bypassing_endpoint_validation(
    runner: &TestRunner,
    site_id: i64,
    name: &str,
    parent_role_id: Option<i64>,
) -> RoleModel {
    RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: str!(name),
            description: None,
            is_virtual: false,
            parent_role_id,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("Failed to create role")
}

async fn set_role_perms(
    runner: &TestRunner,
    site_id: i64,
    role_id: i64,
    actions: &[&str],
    cascade: bool,
) {
    let permissions: Vec<_> = actions
        .iter()
        .map(|a| json!({ "resource_type": "page", "resource_category": null, "action": a }))
        .collect();
    let expected_role_revision =
        RoleService::get(runner.context(), site_id, role_id.into())
            .await
            .expect("role revision should load")
            .revision;
    run_endpoint!(
        runner,
        role_update_permissions,
        json!({
            "site_id": site_id,
            "role_reference": role_id,
            "expected_role_revision": expected_role_revision,
            "new_permissions": permissions,
            "cascade_removals": cascade,
            "updating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
}

async fn reparent_role(
    runner: &TestRunner,
    site_id: i64,
    role_id: i64,
    new_parent_id: i64,
) {
    run_endpoint!(
        runner,
        role_reparent,
        json!({
            "site_id": site_id,
            "role_id": role_id,
            "new_parent_id": new_parent_id,
            "reparenting_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
}

#[tokio::test]
async fn role_create_and_list() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let err = run_endpoint_err!(
        runner,
        role_create,
        json!({
            "site_id": f.site_id,
            "name": "Moderation Lead",
            "description": "A moderator role",
            "parent_role_id": -1,
            "creating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_contains_error!(err, ErrorType::RoleNotFound);

    let root_role = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Top Level",
        None,
    )
    .await;

    let role = run_endpoint!(
        runner,
        role_create,
        json!({
            "site_id": f.site_id,
            "name": "Moderation Lead",
            "description": "A moderator role",
            "parent_role_id": root_role.role_id,
            "creating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_eq!(role.name, "Moderation Lead");
    assert_eq!(role.description, "A moderator role");
    assert!(!role.is_virtual);

    let roles = run_endpoint!(runner, list_site_roles, json!({ "site_id": f.site_id }));
    let get = roles
        .iter()
        .find(|r| r.role_id == role.role_id)
        .expect("Created role not found in site role listing");
    assert_eq!(get.role_id, role.role_id);
    assert_eq!(get.name, "Moderation Lead");
}

#[tokio::test]
async fn role_update_info() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let role = create_role_via_service_bypassing_endpoint_validation(
        &runner, f.site_id, "OldName", None,
    )
    .await;

    let updated = run_endpoint!(
        runner,
        role_update_info,
        json!({
            "site_id": f.site_id,
            "role_id": role.role_id,
            "expected_role_revision": role.revision,
            "name": "NewName",
            "description": "New description",
            "updating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_eq!(updated.role_id, role.role_id);
    assert_eq!(updated.name, "NewName");
    assert_eq!(updated.description, "New description");
}

#[tokio::test]
async fn reserved_role_names_are_rejected_on_create_and_rename_without_filter_audit() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;
    let parent = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Validation Parent",
        None,
    )
    .await;
    let exact_reserved_names = [
        "root",
        "member",
        "guest",
        "registered",
        "anonymous",
        "everyone",
        "page-author",
        "banned",
        "admin",
        "moderator",
        "staff",
    ];
    let normalized_variants = [
        "ADMIN",
        "\tadmin  ",
        "STAFF",
        "ｓｔａｆｆ",
        "ａｄｍｉｎ",
        "𝐚𝐝𝐦𝐢𝐧",
        " PAGE \tAUTHOR ",
        "page\nauthor",
    ];
    let reserved_inputs = exact_reserved_names
        .iter()
        .chain(normalized_variants.iter())
        .copied()
        .collect::<Vec<_>>();
    let filter_count_before =
        filter_violation_count_for_values(&runner, &reserved_inputs).await;

    for name in &reserved_inputs {
        let err = run_endpoint_err!(
            runner,
            role_create,
            json!({
                "site_id": f.site_id,
                "name": name,
                "description": "Reserved-name validation probe",
                "parent_role_id": parent.role_id,
                "creating_user_id": SYSTEM_USER_ID,
                "ip_address": common::IP_ADDRESS,
            }),
        );
        assert_contains_error!(err, ErrorType::RoleNameReserved);
        assert_no_error!(err, ErrorType::FilterViolation { .. });
    }

    let role = run_endpoint!(
        runner,
        role_create,
        json!({
            "site_id": f.site_id,
            "name": "Community Moderator",
            "description": "Similar but non-confusable custom role",
            "parent_role_id": parent.role_id,
            "creating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(role.name, "Community Moderator");

    for name in &reserved_inputs {
        let err = run_endpoint_err!(
            runner,
            role_update_info,
            json!({
                "site_id": f.site_id,
                "role_id": role.role_id,
                "expected_role_revision": role.revision,
                "name": name,
                "description": role.description.clone(),
                "updating_user_id": SYSTEM_USER_ID,
                "ip_address": common::IP_ADDRESS,
            }),
        );
        assert_contains_error!(err, ErrorType::RoleNameReserved);
        assert_no_error!(err, ErrorType::FilterViolation { .. });
    }

    let updated = run_endpoint!(
        runner,
        role_update_info,
        json!({
            "site_id": f.site_id,
            "role_id": role.role_id,
            "expected_role_revision": role.revision,
            "name": "Community Operations",
            "description": role.description.clone(),
            "updating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(updated.name, "Community Operations");

    let filter_count_after =
        filter_violation_count_for_values(&runner, &reserved_inputs).await;
    assert_eq!(
        filter_count_after, filter_count_before,
        "reserved-name validation must not write filter-violation audit evidence",
    );
}

#[tokio::test]
async fn reserved_role_names_protect_builtin_roles_from_rename() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;
    let editable = run_endpoint!(runner, site_get, json!({"site": "scpaiueouiuiuiui"}))
        .expect("seeded editable site should exist")
        .site;
    grant_role_management(&runner, editable.site_id, f.user_id, next_n()).await;
    runner.set_request_context(RequestContext {
        user_id: Some(f.user_id),
        ..Default::default()
    });

    for (current_name, attempted_name) in [
        ("admin", "Site Operations"),
        ("admin", "moderator"),
        ("moderator", "Moderation Team"),
        ("staff", "Operations Staff"),
    ] {
        let role = RoleService::get(
            runner.context(),
            editable.site_id,
            Reference::Slug(Cow::Borrowed(current_name)),
        )
        .await
        .expect("seeded built-in role should exist");
        let err = run_endpoint_err!(
            runner,
            role_update_info,
            json!({
                "site_id": editable.site_id,
                "role_id": role.role_id,
                "expected_role_revision": role.revision,
                "name": attempted_name,
                "description": role.description.clone(),
                "updating_user_id": SYSTEM_USER_ID,
                "ip_address": common::IP_ADDRESS,
            }),
        );
        assert_contains_error!(err, ErrorType::RoleNameReserved);
        assert_no_error!(err, ErrorType::FilterViolation { .. });

        let reloaded =
            RoleService::get(runner.context(), editable.site_id, role.role_id.into())
                .await
                .expect("built-in role should reload after a rejected rename");
        assert_eq!(reloaded.name, current_name);
        assert_eq!(reloaded.revision, role.revision);
    }
}

#[tokio::test]
async fn platform_owned_role_provisioning_can_create_reserved_names() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let role = RoleService::create_platform_owned(
        runner.context(),
        InternalCreateRoleInput {
            site_id: f.site_id,
            name: str!("everyone"),
            description: Some(str!("Platform-provisioned virtual role")),
            is_virtual: true,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("platform-owned provisioning should create a reserved system role");

    assert_eq!(role.name, "everyone");
    assert!(role.is_virtual);
}

#[tokio::test]
async fn provisioned_seed_roles_have_no_user_reserved_name_collisions() {
    let runner = TestRunner::setup().await;
    let role_templates = serde_json::from_str::<Vec<JsonValue>>(include_str!(
        "../../../seeder/roles.json"
    ))
    .expect("seed role templates should parse");
    let canonical_names = role_templates
        .iter()
        .map(|template| {
            template["name"]
                .as_str()
                .expect("seed role template name should be a string")
                .to_owned()
        })
        .collect::<Vec<_>>();
    let sites = serde_json::from_str::<Vec<JsonValue>>(include_str!(
        "../../../seeder/sites.json"
    ))
    .expect("seed site templates should parse");
    let mut collisions = Vec::new();

    for site_template in &sites {
        let slug = site_template["slug"]
            .as_str()
            .expect("seed site slug should be a string");
        let site = run_endpoint!(runner, site_get, json!({ "site": slug }))
            .expect("seed site should be provisioned")
            .site;
        let roles = RoleService::get_all_roles_for_site(runner.context(), site.site_id)
            .await
            .expect("provisioned site roles should load");
        for role in roles {
            if is_reserved_role_name(&role.name)
                && !canonical_names
                    .iter()
                    .any(|canonical| canonical == &role.name)
            {
                collisions.push(format!(
                    "{slug} role ID {} {:?} normalizes to {:?}",
                    role.role_id,
                    role.name,
                    normalize_role_name_for_reservation(&role.name),
                ));
            }
        }
    }

    assert!(
        collisions.is_empty(),
        "active user-created role names collide with the reserved namespace: {collisions:?}",
    );
}

#[tokio::test]
async fn role_mutations_require_request_actor_with_role_edit_permission() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;
    let root_role = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Top Level",
        None,
    )
    .await;
    let other_root = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "OtherRoot",
        None,
    )
    .await;
    let child_role = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Child",
        Some(root_role.role_id),
    )
    .await;

    runner.set_request_context(RequestContext::default());
    let err = run_endpoint_err!(
        runner,
        role_update_info,
        json!({
            "site_id": f.site_id,
            "role_id": root_role.role_id,
            "expected_role_revision": root_role.revision,
            "name": "AnonymousRename",
            "description": "Anonymous rename",
            "updating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::NotAuthenticated);

    let n = next_n();
    let unauthorized_user_id = create_test_user(&runner, n, "unauthorized-edit").await;
    runner.set_request_context(RequestContext {
        user_id: Some(unauthorized_user_id),
        ..Default::default()
    });

    let err = run_endpoint_err!(
        runner,
        role_create,
        json!({
            "site_id": f.site_id,
            "name": "UnauthorizedModerator",
            "description": "Should not be created",
            "parent_role_id": root_role.role_id,
            "creating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::PermissionDenied);

    let err = run_endpoint_err!(
        runner,
        role_update_permissions,
        json!({
            "site_id": f.site_id,
            "role_reference": root_role.role_id,
            "expected_role_revision": root_role.revision,
            "new_permissions": [
                { "resource_type": "page", "resource_category": null, "action": "view" },
            ],
            "cascade_removals": false,
            "updating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::PermissionDenied);

    let err = run_endpoint_err!(
        runner,
        role_reparent,
        json!({
            "site_id": f.site_id,
            "role_id": child_role.role_id,
            "new_parent_id": other_root.role_id,
            "reparenting_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::PermissionDenied);

    let err = run_endpoint_err!(
        runner,
        role_delete,
        json!({
            "site_id": f.site_id,
            "role_id": child_role.role_id,
            "deleting_user_id": SYSTEM_USER_ID,
            "reparent_children": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::PermissionDenied);

    let roles = run_endpoint!(runner, list_site_roles, json!({ "site_id": f.site_id }));
    assert!(
        roles
            .iter()
            .all(|role| role.name != "UnauthorizedModerator"),
        "Unauthorized role_create should not insert a role"
    );
    assert!(
        roles.iter().any(|role| role.role_id == child_role.role_id),
        "Unauthorized role_delete should not delete the child role"
    );
}

#[tokio::test]
async fn role_update_permissions_revision_guard_serializes_stale_writes() {
    let mut runner = TestRunner::setup().await;
    let RoleFixture {
        user_id, site_id, ..
    } = RoleFixture::setup(&mut runner).await;
    let role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id,
            name: str!("revision guarded role"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("revision guarded role should be created");
    runner.set_request_context(RequestContext {
        user_id: Some(user_id),
        site_id: Some(site_id),
        ..Default::default()
    });

    let role_id = role.role_id;
    let view =
        json!({"resource_type": "page", "resource_category": null, "action": "view"});
    let edit =
        json!({"resource_type": "page", "resource_category": null, "action": "edit"});
    let permission_params = |expected_role_revision: i64, permissions: Vec<JsonValue>| {
        json!({
            "site_id": site_id,
            "role_reference": role_id,
            "expected_role_revision": expected_role_revision,
            "new_permissions": permissions,
            "cascade_removals": false,
            "updating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        })
    };
    let read_actions = || async {
        let permissions = run_endpoint!(
            runner,
            get_role_permissions,
            json!({
                "site_id": site_id,
                "role_reference": role_id,
                "human_readable_categories": false,
            }),
        );
        let mut actions: Vec<String> = permissions
            .iter()
            .map(|permission| permission.action.to_string())
            .collect();
        actions.sort();
        actions
    };
    let audit_actions = || async {
        let rows = AuditLog::find()
            .filter(audit_log::Column::EventType.eq("role.update_permissions"))
            .filter(audit_log::Column::ExtraId1.eq(role_id))
            .order_by_asc(audit_log::Column::EventId)
            .all(runner.context().transaction())
            .await
            .expect("permission audit rows should load");
        rows.iter()
            .map(|row| {
                let parse = |value: &Option<String>| {
                    let mut actions: Vec<String> =
                        serde_json::from_str::<Vec<JsonValue>>(
                            value.as_deref().unwrap_or("[]"),
                        )
                        .expect("audit permission data should parse")
                        .iter()
                        .map(|permission| {
                            permission["action"]
                                .as_str()
                                .expect("audit permission action should be a string")
                                .to_string()
                        })
                        .collect();
                    actions.sort();
                    actions
                };
                (parse(&row.extra_string_1), parse(&row.extra_string_2))
            })
            .collect::<Vec<_>>()
    };

    run_endpoint!(
        runner,
        role_update_permissions,
        permission_params(role.revision, vec![view.clone()]),
    );
    assert_eq!(read_actions().await, vec![str!("view")]);
    assert_eq!(
        audit_actions().await,
        vec![(Vec::<String>::new(), vec![str!("view")])]
    );

    let stale = run_endpoint_err!(
        runner,
        role_update_permissions,
        permission_params(role.revision, vec![edit.clone()]),
    );
    assert_contains_error!(
        stale,
        ErrorType::RoleRevisionConflict {
            expected_revision: 0,
            current_revision: 1,
        }
    );
    assert_eq!(read_actions().await, vec![str!("view")]);
    assert_eq!(audit_actions().await.len(), 1);

    let reloaded_revision = RoleService::get(runner.context(), site_id, role_id.into())
        .await
        .expect("role should reload after the refused stale write")
        .revision;
    assert_eq!(reloaded_revision, 1);
    run_endpoint!(
        runner,
        role_update_permissions,
        permission_params(reloaded_revision, vec![view.clone(), edit.clone()]),
    );
    assert_eq!(read_actions().await, vec![str!("edit"), str!("view")]);
    assert_eq!(
        audit_actions().await,
        vec![
            (Vec::<String>::new(), vec![str!("view")]),
            (vec![str!("view")], vec![str!("edit"), str!("view")]),
        ]
    );
}

#[tokio::test]
async fn role_update_permissions_respect_hierarchy() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let parent = create_role_via_service_bypassing_endpoint_validation(
        &runner, f.site_id, "Parent", None,
    )
    .await;
    set_role_perms(&runner, f.site_id, parent.role_id, &["view", "edit"], false).await;

    let child = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Child",
        Some(parent.role_id),
    )
    .await;
    set_role_perms(&runner, f.site_id, child.role_id, &["view"], false).await;

    let err = run_endpoint_err!(
        runner,
        role_update_permissions,
        json!({
            "site_id": f.site_id,
            "role_reference": child.role_id,
            "expected_role_revision": child.revision + 1,
            "new_permissions": [
                { "resource_type": "page", "resource_category": null, "action": "view" },
                { "resource_type": "page", "resource_category": null, "action": "create" },
            ],
            "cascade_removals": false,
            "updating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_contains_error!(err, ErrorType::RoleHierarchyViolation { .. });

    set_role_perms(&runner, f.site_id, child.role_id, &["view", "edit"], false).await;

    let err = run_endpoint_err!(
        runner,
        role_update_permissions,
        json!({
            "site_id": f.site_id,
            "role_reference": parent.role_id,
            "expected_role_revision": parent.revision + 1,
            "new_permissions": [
                { "resource_type": "page", "resource_category": null, "action": "edit" },
            ],
            "cascade_removals": false,
            "updating_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::RoleHierarchyViolation { .. });

    set_role_perms(&runner, f.site_id, parent.role_id, &["edit"], true).await;

    let perms = run_endpoint!(
        runner,
        get_role_permissions,
        json!({
            "site_id": f.site_id,
            "role_reference": child.role_id,
            "human_readable_categories": false,
        }),
    );
    assert_eq!(
        perms.len(),
        1,
        "Expected child role to have 1 permission after cascading removal"
    );
}

#[tokio::test]
async fn role_delete() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let role_a = create_role_via_service_bypassing_endpoint_validation(
        &runner, f.site_id, "Role A", None,
    )
    .await;
    let role_b = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Role B",
        Some(role_a.role_id),
    )
    .await;
    let _role_c = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Role C",
        Some(role_b.role_id),
    )
    .await;

    let err = run_endpoint_err!(
        runner,
        role_delete,
        json!({
            "site_id": f.site_id,
            "role_id": role_b.role_id,
            "deleting_user_id": SYSTEM_USER_ID,
            "reparent_children": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_contains_error!(err, ErrorType::DeleteRoleWithChildren);

    let deleted = run_endpoint!(
        runner,
        role_delete,
        json!({
            "site_id": f.site_id,
            "role_id": role_b.role_id,
            "deleting_user_id": SYSTEM_USER_ID,
            "reparent_children": true,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(deleted.role_id, role_b.role_id);
    assert!(
        deleted.deleted_at.is_some(),
        "Deleted role should have deleted_at timestamp set"
    );

    let roles = run_endpoint!(runner, list_site_roles, json!({ "site_id": f.site_id }),);
    assert!(
        roles.iter().all(|r| r.role_id != role_b.role_id),
        "Deleted role should not appear in site role listing"
    );

    let role_c = run_endpoint!(
        runner,
        role_get,
        json!({
            "site_id": f.site_id,
            "role_reference": "Role C",
        }),
    );

    assert_eq!(
        role_c.parent_role_id,
        Some(role_a.role_id),
        "Role C should now be a child of Role A after reparenting"
    );

    let err = run_endpoint_err!(
        runner,
        role_delete,
        json!({
            "site_id": f.site_id,
            "role_id": role_a.role_id,
            "deleting_user_id": SYSTEM_USER_ID,
            "reparent_children": true,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::DeleteRoleWithChildren);
}

#[tokio::test]
async fn grant_and_revoke_role() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let role = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Membership Fixture",
        None,
    )
    .await;

    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id: f.site_id,
            user_id: f.target_user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Accepted(SYSTEM_USER_ID),
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("Failed to create site member for target user");

    let user_role = run_endpoint!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": role.role_id,
            "assigning_user_id": SYSTEM_USER_ID,
            "expires_at": null,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_eq!(user_role.user_id, f.target_user_id);
    assert_eq!(user_role.role_id, role.role_id);
    assert_eq!(user_role.assigned_by, f.user_id);

    let user_roles = run_endpoint!(
        runner,
        get_user_roles,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
        }),
    );
    assert_eq!(user_roles.len(), 1);
    assert_eq!(user_roles[0].role_id, role.role_id);

    let revoked = run_endpoint!(
        runner,
        revoke_role_from_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": role.role_id,
            "revoking_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert!(
        revoked.deleted_at.is_some(),
        "UserRole assignment should be deleted after revoking"
    );

    let user_roles = run_endpoint!(
        runner,
        get_user_roles,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
        }),
    );
    assert_eq!(
        user_roles.len(),
        0,
        "User should have no roles after revocation"
    );
}

#[tokio::test]
async fn role_assignment_and_membership_require_role_assign() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;
    let role = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Membership Fixture",
        None,
    )
    .await;

    let membership_metadata = json!({
        "accepted": {
            "cause": "accepted",
            "user_id": f.user_id,
        },
    });

    runner.set_request_context(RequestContext::default());
    let err = run_endpoint_err!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": role.role_id,
            "assigning_user_id": SYSTEM_USER_ID,
            "expires_at": null,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::NotAuthenticated);

    let err = run_endpoint_err!(
        runner,
        membership_set,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "metadata": membership_metadata.clone(),
            "created_by": SYSTEM_USER_ID,

            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::NotAuthenticated);

    let n = next_n();
    let unauthorized_user_id = create_test_user(&runner, n, "unauthorized-assign").await;
    runner.set_request_context(RequestContext {
        user_id: Some(unauthorized_user_id),
        ..Default::default()
    });

    let err = run_endpoint_err!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": role.role_id,
            "assigning_user_id": SYSTEM_USER_ID,
            "expires_at": null,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::PermissionDenied);

    let err = run_endpoint_err!(
        runner,
        membership_set,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "metadata": membership_metadata.clone(),
            "created_by": SYSTEM_USER_ID,

            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::PermissionDenied);

    runner.set_request_context(RequestContext {
        user_id: Some(f.user_id),
        ..Default::default()
    });

    run_endpoint!(
        runner,
        membership_set,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "metadata": membership_metadata.clone(),
            "created_by": SYSTEM_USER_ID,

            "ip_address": common::IP_ADDRESS,
        }),
    );

    let user_role = run_endpoint!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": role.role_id,
            "assigning_user_id": SYSTEM_USER_ID,
            "expires_at": null,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(user_role.assigned_by, f.user_id);

    let membership = run_endpoint!(
        runner,
        membership_get,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
        }),
    )
    .expect("site membership should have been created");
    assert_eq!(membership.created_by, f.user_id);

    runner.set_request_context(RequestContext::default());

    let err = run_endpoint_err!(
        runner,
        revoke_role_from_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": role.role_id,
            "revoking_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::NotAuthenticated);

    let err = run_endpoint_err!(
        runner,
        membership_remove,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "removed_by": SYSTEM_USER_ID,

            "ip_address": common::IP_ADDRESS,
            "reason": "test membership removal",
        }),
    );
    assert_contains_error!(err, ErrorType::NotAuthenticated);

    runner.set_request_context(RequestContext {
        user_id: Some(unauthorized_user_id),
        ..Default::default()
    });

    let err = run_endpoint_err!(
        runner,
        revoke_role_from_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": role.role_id,
            "revoking_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::PermissionDenied);

    let err = run_endpoint_err!(
        runner,
        membership_remove,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "removed_by": SYSTEM_USER_ID,

            "ip_address": common::IP_ADDRESS,
            "reason": "test membership removal",
        }),
    );
    assert_contains_error!(err, ErrorType::PermissionDenied);

    let user_roles = run_endpoint!(
        runner,
        get_user_roles,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
        }),
    );
    assert!(
        user_roles
            .iter()
            .any(|user_role| user_role.role_id == role.role_id),
        "Unauthorized revoke_role_from_user should not revoke the role"
    );

    let membership = run_endpoint!(
        runner,
        membership_get,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
        }),
    );
    assert!(
        membership.is_some(),
        "Unauthorized membership_remove should not remove membership"
    );

    runner.set_request_context(RequestContext {
        user_id: Some(f.user_id),
        ..Default::default()
    });

    let removed = run_endpoint!(
        runner,
        membership_remove,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "removed_by": SYSTEM_USER_ID,

            "ip_address": common::IP_ADDRESS,
            "reason": "test membership removal",
        }),
    );
    assert_eq!(removed.deleted_by, Some(f.user_id));
}

#[tokio::test]
async fn role_reparent_and_revoke_validate_role_site() {
    let mut runner = TestRunner::setup().await;
    let site_a = RoleFixture::setup(&mut runner).await;
    let site_a_role = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        site_a.site_id,
        "Site A Role",
        None,
    )
    .await;

    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id: site_a.site_id,
            user_id: site_a.target_user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Accepted(SYSTEM_USER_ID),
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("Failed to create site member for target user");

    let granted = run_endpoint!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": site_a.site_id,
            "user_id": site_a.target_user_id,
            "role_id": site_a_role.role_id,
            "assigning_user_id": SYSTEM_USER_ID,
            "expires_at": null,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(granted.assigned_by, site_a.user_id);

    let site_b = RoleFixture::setup(&mut runner).await;
    let site_b_parent = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        site_b.site_id,
        "Site B Parent",
        None,
    )
    .await;

    let err = run_endpoint_err!(
        runner,
        role_reparent,
        json!({
            "site_id": site_b.site_id,
            "role_id": site_a_role.role_id,
            "new_parent_id": site_b_parent.role_id,
            "reparenting_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::Role);

    let unchanged = run_endpoint!(
        runner,
        role_get,
        json!({
            "site_id": site_a.site_id,
            "role_reference": site_a_role.role_id,
        }),
    );
    assert_eq!(unchanged.parent_role_id, None);

    let err = run_endpoint_err!(
        runner,
        revoke_role_from_user,
        json!({
            "site_id": site_b.site_id,
            "user_id": site_a.target_user_id,
            "role_id": site_a_role.role_id,
            "revoking_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(err, ErrorType::RevokeUserRole);

    let user_roles = run_endpoint!(
        runner,
        get_user_roles,
        json!({
            "site_id": site_a.site_id,
            "user_id": site_a.target_user_id,
        }),
    );
    assert!(
        user_roles
            .iter()
            .any(|user_role| user_role.role_id == site_a_role.role_id),
        "Cross-site revoke_role_from_user should not revoke the role"
    );
}

#[tokio::test]
async fn role_grant_expiration() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let role = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Membership Fixture",
        None,
    )
    .await;

    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id: f.site_id,
            user_id: f.target_user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Accepted(SYSTEM_USER_ID),
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("Failed to create site member for target user");

    let expired = run_endpoint!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": role.role_id,
            "assigning_user_id": SYSTEM_USER_ID,
            "expires_at": now().format(&Rfc3339).unwrap(),
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert!(
        expired.expires_at.is_some(),
        "Expired role should have expires_at timestamp set"
    );

    let user_roles = run_endpoint!(
        runner,
        get_user_roles,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
        }),
    );
    assert_eq!(
        user_roles.len(),
        0,
        "Expired role should not show up in user's roles"
    );
}

#[tokio::test]
async fn role_reparent() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let parent = create_role_via_service_bypassing_endpoint_validation(
        &runner, f.site_id, "Parent", None,
    )
    .await;
    set_role_perms(&runner, f.site_id, parent.role_id, &["view", "edit"], false).await;

    let child = create_role_via_service_bypassing_endpoint_validation(
        &runner, f.site_id, "Child", None,
    )
    .await;
    set_role_perms(&runner, f.site_id, child.role_id, &["view"], false).await;

    reparent_role(&runner, f.site_id, child.role_id, parent.role_id).await;

    let roles = run_endpoint!(runner, list_site_roles, json!({ "site_id": f.site_id }),);
    let child_record = roles
        .iter()
        .find(|r| r.role_id == child.role_id)
        .expect("Child role not found in listing");
    assert_eq!(
        child_record.parent_role_id,
        Some(parent.role_id),
        "Child should now have parent set"
    );
}

#[tokio::test]
async fn role_reparent_deleted_parent_rejected() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let deleted_parent = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Deleted Parent",
        None,
    )
    .await;
    set_role_perms(
        &runner,
        f.site_id,
        deleted_parent.role_id,
        &["view", "edit"],
        false,
    )
    .await;

    let child = create_role_via_service_bypassing_endpoint_validation(
        &runner, f.site_id, "Child", None,
    )
    .await;
    set_role_perms(&runner, f.site_id, child.role_id, &["view"], false).await;

    run_endpoint!(
        runner,
        role_delete,
        json!({
            "site_id": f.site_id,
            "role_id": deleted_parent.role_id,
            "deleting_user_id": SYSTEM_USER_ID,
            "reparent_children": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let err = run_endpoint_err!(
        runner,
        role_reparent,
        json!({
            "site_id": f.site_id,
            "role_id": child.role_id,
            "new_parent_id": deleted_parent.role_id,
            "reparenting_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_contains_error!(err, ErrorType::RoleNotFound);

    let roles = run_endpoint!(runner, list_site_roles, json!({ "site_id": f.site_id }),);
    let child_record = roles
        .iter()
        .find(|r| r.role_id == child.role_id)
        .expect("Child role not found in listing");
    assert_eq!(
        child_record.parent_role_id, None,
        "Child should not be parented under a deleted role"
    );
}

#[tokio::test]
async fn role_reparent_cycle_rejected() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let role_a = create_role_via_service_bypassing_endpoint_validation(
        &runner, f.site_id, "RoleA", None,
    )
    .await;
    set_role_perms(&runner, f.site_id, role_a.role_id, &["view"], false).await;

    let role_b = create_role_via_service_bypassing_endpoint_validation(
        &runner, f.site_id, "RoleB", None,
    )
    .await;
    set_role_perms(&runner, f.site_id, role_b.role_id, &["view"], false).await;

    reparent_role(&runner, f.site_id, role_a.role_id, role_b.role_id).await;

    let err = run_endpoint_err!(
        runner,
        role_reparent,
        json!({
            "site_id": f.site_id,
            "role_id": role_a.role_id,
            "new_parent_id": role_a.role_id,
            "reparenting_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_contains_error!(err, ErrorType::CyclicRoleViolation { .. });

    let err = run_endpoint_err!(
        runner,
        role_reparent,
        json!({
            "site_id": f.site_id,
            "role_id": role_b.role_id,
            "new_parent_id": role_a.role_id,
            "reparenting_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_contains_error!(err, ErrorType::CyclicRoleViolation { .. });
}

#[tokio::test]
async fn role_reparent_subset_violation_rejected() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;

    let smaller = create_role_via_service_bypassing_endpoint_validation(
        &runner, f.site_id, "Parent", None,
    )
    .await;
    set_role_perms(&runner, f.site_id, smaller.role_id, &["view"], false).await;

    let bigger = create_role_via_service_bypassing_endpoint_validation(
        &runner, f.site_id, "Child", None,
    )
    .await;
    set_role_perms(&runner, f.site_id, bigger.role_id, &["view", "edit"], false).await;

    let err = run_endpoint_err!(
        runner,
        role_reparent,
        json!({
            "site_id": f.site_id,
            "role_id": bigger.role_id,
            "new_parent_id": smaller.role_id,
            "reparenting_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    assert_contains_error!(err, ErrorType::RoleHierarchyViolation { .. });

    reparent_role(&runner, f.site_id, smaller.role_id, bigger.role_id).await;
}

#[tokio::test]
async fn member_list_is_authorized_windowed_and_includes_join_state_and_roles() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;
    let role = create_role_via_service_bypassing_endpoint_validation(
        &runner,
        f.site_id,
        "Membership Fixture",
        None,
    )
    .await;
    let membership_metadata = json!({
        "accepted": {
            "cause": "accepted",
            "user_id": f.user_id,
        },
    });

    runner.set_request_context(RequestContext {
        user_id: Some(f.user_id),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        membership_set,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "metadata": membership_metadata,
            "created_by": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    run_endpoint!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": role.role_id,
            "assigning_user_id": SYSTEM_USER_ID,
            "expires_at": null,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let first_page = run_endpoint!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "offset": 0,
            "limit": 1,
        }),
    );
    assert_eq!(first_page.total, 2);
    assert_eq!(first_page.members.len(), 1);
    assert_eq!(first_page.offset, 0);
    assert_eq!(first_page.limit, 1);

    let second_page = run_endpoint!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "offset": 1,
            "limit": 1,
        }),
    );
    assert_eq!(second_page.total, 2);
    assert_eq!(second_page.members.len(), 1);
    let target = &second_page.members[0];
    assert_eq!(target.user_id, f.target_user_id);
    assert!(!target.user_name.as_deref().unwrap_or_default().is_empty());
    assert!(!target.user_slug.as_deref().unwrap_or_default().is_empty());
    assert_eq!(
        target.accepted,
        SiteMemberAccepted::Accepted(f.user_id),
        "the roster should expose the stored membership acceptance state",
    );
    assert_eq!(target.roles.len(), 1);
    assert_eq!(target.roles[0].role_id, role.role_id);
    assert_eq!(target.roles[0].name, "Membership Fixture");

    let filtered = run_endpoint!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "offset": 0,
            "limit": 25,
        }),
    );
    assert_eq!(filtered.total, 1);
    assert_eq!(filtered.members[0].user_id, f.target_user_id);

    runner.set_request_context(RequestContext::default());
    let error = run_endpoint_err!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "offset": 0,
            "limit": 25,
        }),
    );
    assert_contains_error!(error, ErrorType::NotAuthenticated);

    let error = run_endpoint_err!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "search": "target",
            "offset": 0,
            "limit": 25,
        }),
    );
    assert_contains_error!(error, ErrorType::NotAuthenticated);

    let n = next_n();
    let unauthorized_user_id = create_test_user(&runner, n, "member-list-denied").await;
    runner.set_request_context(RequestContext {
        user_id: Some(unauthorized_user_id),
        ..Default::default()
    });
    let error = run_endpoint_err!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "offset": 0,
            "limit": 25,
        }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    let error = run_endpoint_err!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "search": "target",
            "offset": 0,
            "limit": 25,
        }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);
}

#[tokio::test]
async fn member_list_search_matches_four_forms_and_hides_nonmembers() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;
    let n = f.n;
    runner.set_request_context(RequestContext {
        user_id: Some(f.user_id),
        ..Default::default()
    });
    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id: f.site_id,
            user_id: f.target_user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::SelfJoined,
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("search target membership should insert");

    let target_slug = normalize_slug_without_category_separator(format!(
        "Role Test User {} target",
        f.n
    ));
    for search in [
        f.target_user_id.to_string(),
        target_slug.clone(),
        format!("role-test-user-{}-tar", f.n),
        format!("USER {} TARG", f.n),
    ] {
        let result = run_endpoint!(
            runner,
            membership_list,
            json!({
                "site_id": f.site_id,
                "user_id": null,
                "search": search,
                "offset": 0,
                "limit": 25,
            }),
        );
        assert_eq!(
            result.total, 1,
            "search {search:?} should match exactly one member"
        );
        assert_eq!(result.members.len(), 1);
        assert_eq!(result.members[0].user_id, f.target_user_id);
    }

    let negative = run_endpoint!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "search": format!("no-such-roster-member-{}", n),
            "offset": 0,
            "limit": 25,
        }),
    );
    assert_eq!(negative.total, 0);
    assert!(negative.members.is_empty());

    let escaped_wildcards = run_endpoint!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "search": "%",
            "offset": 0,
            "limit": 25,
        }),
    );
    assert_eq!(escaped_wildcards.total, 0);
    assert!(escaped_wildcards.members.is_empty());

    let broad_search = format!("Role Test User {}", f.n);
    let first_page = run_endpoint!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "search": broad_search,
            "offset": 0,
            "limit": 1,
        }),
    );
    let second_page = run_endpoint!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "search": format!("Role Test User {}", f.n),
            "offset": 1,
            "limit": 1,
        }),
    );
    assert_eq!(first_page.total, 2);
    assert_eq!(second_page.total, 2);
    assert_eq!(first_page.members.len(), 1);
    assert_eq!(second_page.members.len(), 1);
    assert_eq!(first_page.members[0].user_id, f.user_id);
    assert_eq!(second_page.members[0].user_id, f.target_user_id);
    let page_ids = [
        first_page.members[0].user_id,
        second_page.members[0].user_id,
    ];
    assert_eq!(
        page_ids
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        2
    );

    let outsider_id = create_test_user(&runner, n, "outsider").await;
    let outsider_slug =
        normalize_slug_without_category_separator(format!("Role Test User {n} outsider"));
    for search in [
        outsider_id.to_string(),
        outsider_slug,
        format!("Role Test User {n} OUTSIDER"),
    ] {
        let result = run_endpoint!(
            runner,
            membership_list,
            json!({
                "site_id": f.site_id,
                "user_id": null,
                "search": search,
                "offset": 0,
                "limit": 25,
            }),
        );
        assert_eq!(
            result.total, 0,
            "nonmember search {search:?} must disclose nothing"
        );
        assert!(result.members.is_empty());
    }
}

#[tokio::test]
async fn member_list_search_tombstones_deleted_members() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;
    let n = f.n;
    let deleted_user_id = create_test_user(&runner, n, "deleted").await;
    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id: f.site_id,
            user_id: deleted_user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::SelfJoined,
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("deleted-member fixture should insert");
    UserService::delete(
        runner.context(),
        Reference::Id(deleted_user_id),
        SYSTEM_USER_ID,
        common::IP_ADDRESS,
    )
    .await
    .expect("deleted-member fixture should delete");

    runner.set_request_context(RequestContext {
        user_id: Some(f.user_id),
        ..Default::default()
    });
    let result = run_endpoint!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": null,
            "search": format!("role-test-user-{n}-del"),
            "offset": 0,
            "limit": 25,
        }),
    );
    assert_eq!(result.total, 1);
    assert_eq!(result.members.len(), 1);
    assert_eq!(result.members[0].user_id, deleted_user_id);
    assert_eq!(result.members[0].user_name, None);
    assert_eq!(result.members[0].user_slug, None);
    assert_eq!(result.members[0].accepted, SiteMemberAccepted::SelfJoined);
}

#[tokio::test]
async fn member_list_search_includes_imported_wikidot_members() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;
    let n = f.n;
    let wikidot_user_id = 1_800_000_000i32 + n as i32;
    let wikidot_name = format!("Imported Roster Person {n}");
    let wikidot_slug = format!("imported-roster-person-{n}");
    insert_wikidot_roster_user(&runner, wikidot_user_id, &wikidot_name, &wikidot_slug)
        .await;
    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id: f.site_id,
            user_id: i64::from(wikidot_user_id),
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Imported,
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("imported-member fixture should insert");

    runner.set_request_context(RequestContext {
        user_id: Some(f.user_id),
        ..Default::default()
    });
    for search in [
        format!("imported-roster-person-{n}"),
        "imported-roster-pe".to_string(),
        format!("ROSTER PERSON {n}"),
    ] {
        let result = run_endpoint!(
            runner,
            membership_list,
            json!({
                "site_id": f.site_id,
                "user_id": null,
                "search": search,
                "offset": 0,
                "limit": 25,
            }),
        );
        assert_eq!(
            result.total, 1,
            "imported-member search {search:?} should match"
        );
        assert_eq!(result.members[0].user_id, i64::from(wikidot_user_id));
        assert_eq!(
            result.members[0].user_name.as_deref(),
            Some(wikidot_name.as_str())
        );
        assert_eq!(
            result.members[0].user_slug.as_deref(),
            Some(wikidot_slug.as_str())
        );
        assert_eq!(result.members[0].accepted, SiteMemberAccepted::Imported);
    }
}

async fn create_site_member_for_test(runner: &TestRunner, site_id: i64, user_id: i64) {
    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id,
            user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Accepted(SYSTEM_USER_ID),
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("test site member should be created");
}

#[tokio::test]
async fn staff_marker_grants_no_authority_by_itself() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;
    bootstrap_role_fixture_site(&runner, &f).await;
    let staff_role = RoleService::get(
        runner.context(),
        f.site_id,
        Reference::Slug(Cow::Borrowed("staff")),
    )
    .await
    .expect("new sites should bootstrap the staff marker");
    let member_role = RoleService::get(
        runner.context(),
        f.site_id,
        Reference::Slug(Cow::Borrowed("member")),
    )
    .await
    .expect("new sites should bootstrap the member role");
    assert_eq!(staff_role.name, "staff");
    assert!(!staff_role.is_virtual);
    assert_eq!(staff_role.parent_role_id, Some(member_role.role_id));
    assert!(
        PermissionService::get_permissions_for_role(
            runner.context(),
            deepwell::services::role::GetRolePermissionsInput {
                site_id: f.site_id,
                role_reference: Reference::Id(staff_role.role_id),
                human_readable_categories: false,
            },
        )
        .await
        .expect("staff role permissions should load")
        .is_empty(),
        "the staff marker itself must not carry permission rows",
    );

    let staff_permission_update = PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id: f.site_id,
            role_reference: Reference::Id(staff_role.role_id),
            expected_role_revision: staff_role.revision,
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
    .await;
    assert!(
        staff_permission_update.is_err(),
        "the staff marker must remain permissionless",
    );
    assert!(
        PermissionService::get_permissions_for_role(
            runner.context(),
            deepwell::services::role::GetRolePermissionsInput {
                site_id: f.site_id,
                role_reference: Reference::Id(staff_role.role_id),
                human_readable_categories: false,
            },
        )
        .await
        .expect("staff role permissions should reload")
        .is_empty(),
    );

    let n = next_n();
    let ordinary_user_id = create_test_user(&runner, n, "ordinary").await;
    let staff_user_id = create_test_user(&runner, n, "staff-only").await;
    let staff_power_user_id = create_test_user(&runner, n, "staff-power").await;
    for user_id in [ordinary_user_id, staff_user_id, staff_power_user_id] {
        create_site_member_for_test(&runner, f.site_id, user_id).await;
    }
    for user_id in [staff_user_id, staff_power_user_id] {
        RoleService::grant_role_to_user(
            runner.context(),
            GrantUserRoleInput {
                user_id,
                role_id: staff_role.role_id,
                site_id: f.site_id,
                assigning_user_id: SYSTEM_USER_ID,
                expires_at: None,
                ip_address: common::IP_ADDRESS,
            },
        )
        .await
        .expect("staff marker should be assignable");
    }

    let ordinary_permissions = PermissionService::get_permissions_for_user(
        runner.context(),
        Some(ordinary_user_id),
        f.site_id,
        None,
    )
    .await
    .expect("ordinary member permissions should load");
    let staff_permissions = PermissionService::get_permissions_for_user(
        runner.context(),
        Some(staff_user_id),
        f.site_id,
        None,
    )
    .await
    .expect("staff member permissions should load");
    assert_eq!(
        staff_permissions, ordinary_permissions,
        "the marker alone must add nothing to an ordinary member's permission set",
    );

    for (label, user_id) in [
        ("ordinary", ordinary_user_id),
        ("staff-only", staff_user_id),
    ] {
        runner.set_request_context(RequestContext {
            user_id: Some(user_id),
            site_id: Some(f.site_id),
            ..Default::default()
        });
        let denied = run_endpoint_err!(
            runner,
            moderation_review_list,
            json!({"site_id": f.site_id, "status": "open"}),
        );
        assert_contains_error!(denied, ErrorType::PermissionDenied);
        let denied = run_endpoint_err!(
            runner,
            audit_log_list,
            json!({"query": {"scope": "site", "site_id": f.site_id, "limit": 1}}),
        );
        assert_contains_error!(denied, ErrorType::PermissionDenied);
        let denied = run_endpoint_err!(
            runner,
            page_create,
            json!({
                "site_id": f.site_id,
                "wikitext": "marker authorization probe",
                "title": "marker authorization probe",
                "alt_title": null,
                "slug": format!("staff-marker-denied-{n}-{label}"),
                "layout": "wikidot",
                "revision_comments": "staff marker test",
                "user_id": user_id,
                "bypass_filter": true,
                "ip_address": common::IP_ADDRESS,
            }),
        );
        assert_contains_error!(denied, ErrorType::PermissionDenied);
    }

    let operations_role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id: f.site_id,
            name: str!("Operations Authority"),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("real authority role should be created");
    PermissionService::update_permissions_for_role(
        runner.context(),
        UpdateRolePermissionsInput {
            site_id: f.site_id,
            role_reference: Reference::Id(operations_role.role_id),
            expected_role_revision: operations_role.revision,
            new_permissions: vec![
                Permission {
                    resource_type: Resource::Site,
                    resource_category: None,
                    action: Action::Edit,
                },
                Permission {
                    resource_type: Resource::Filter,
                    resource_category: None,
                    action: Action::Bypass,
                },
            ],
            cascade_removals: false,
            updating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("real authority permissions should be stored");
    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            user_id: staff_power_user_id,
            role_id: operations_role.role_id,
            site_id: f.site_id,
            assigning_user_id: SYSTEM_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("real authority role should be assignable beside staff");

    let power_permissions = PermissionService::get_permissions_for_user(
        runner.context(),
        Some(staff_power_user_id),
        f.site_id,
        None,
    )
    .await
    .expect("combined role permissions should load");
    let mut expected_permissions = ordinary_permissions;
    expected_permissions.insert(Permission {
        resource_type: Resource::Site,
        resource_category: None,
        action: Action::Edit,
    });
    expected_permissions.insert(Permission {
        resource_type: Resource::Filter,
        resource_category: None,
        action: Action::Bypass,
    });
    assert_eq!(
        power_permissions, expected_permissions,
        "staff plus a real role must equal that role's permissions and ordinary membership, no more",
    );

    runner.set_request_context(RequestContext {
        user_id: Some(staff_power_user_id),
        site_id: Some(f.site_id),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        moderation_review_list,
        json!({"site_id": f.site_id, "status": "open"}),
    );
    run_endpoint!(
        runner,
        audit_log_list,
        json!({"query": {"scope": "site", "site_id": f.site_id, "limit": 1}}),
    );
    let created = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": f.site_id,
            "wikitext": "marker authorization probe",
            "title": "marker authorization probe",
            "alt_title": null,
            "slug": format!("staff-marker-allowed-{n}"),
            "layout": "wikidot",
            "revision_comments": "staff marker test",
            "user_id": staff_power_user_id,
            "bypass_filter": true,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(created.page_id > 0);
}

#[tokio::test]
async fn staff_marker_is_assignable_and_removable_through_existing_role_endpoints() {
    let mut runner = TestRunner::setup().await;
    let f = RoleFixture::setup(&mut runner).await;
    bootstrap_role_fixture_site(&runner, &f).await;
    create_site_member_for_test(&runner, f.site_id, f.target_user_id).await;
    let staff_role = RoleService::get(
        runner.context(),
        f.site_id,
        Reference::Slug(Cow::Borrowed("staff")),
    )
    .await
    .expect("staff marker should exist");
    runner.set_request_context(RequestContext {
        user_id: Some(f.user_id),
        site_id: Some(f.site_id),
        ..Default::default()
    });

    run_endpoint!(
        runner,
        grant_role_to_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": staff_role.role_id,
            "assigning_user_id": SYSTEM_USER_ID,
            "expires_at": null,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let filtered = run_endpoint!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "offset": 0,
            "limit": 25,
        }),
    );
    assert!(
        filtered.members[0]
            .roles
            .iter()
            .any(|role| role.role_id == staff_role.role_id && role.name == "staff"),
        "the member roster should show the staff assignment",
    );

    run_endpoint!(
        runner,
        revoke_role_from_user,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "role_id": staff_role.role_id,
            "revoking_user_id": SYSTEM_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let filtered = run_endpoint!(
        runner,
        membership_list,
        json!({
            "site_id": f.site_id,
            "user_id": f.target_user_id,
            "offset": 0,
            "limit": 25,
        }),
    );
    assert!(
        filtered.members[0]
            .roles
            .iter()
            .all(|role| role.role_id != staff_role.role_id),
        "the member roster should no longer show staff after revocation",
    );
}

#[tokio::test]
async fn migrated_seed_staff_role_preserves_existing_roles_and_assignments() {
    let runner = TestRunner::setup().await;
    let editable = run_endpoint!(runner, site_get, json!({"site": "scpaiueouiuiuiui"}))
        .expect("seeded editable site should exist")
        .site;
    let roles = RoleService::get_all_roles_for_site(runner.context(), editable.site_id)
        .await
        .expect("seeded roles should load");
    for name in [
        "root",
        "admin",
        "moderator",
        "member",
        "guest",
        "registered",
        "anonymous",
        "everyone",
        "page-author",
        "staff",
    ] {
        assert!(
            roles.iter().any(|role| role.name == name),
            "seeded role {name} should remain present",
        );
    }

    let staff = roles
        .iter()
        .find(|role| role.name == "staff")
        .expect("migration or bootstrap should provide staff");
    let member = roles
        .iter()
        .find(|role| role.name == "member")
        .expect("member role should remain present");
    assert!(!staff.is_virtual);
    assert_eq!(staff.parent_role_id, Some(member.role_id));
    assert!(
        PermissionService::get_permissions_for_role(
            runner.context(),
            deepwell::services::role::GetRolePermissionsInput {
                site_id: editable.site_id,
                role_reference: Reference::Id(staff.role_id),
                human_readable_categories: false,
            },
        )
        .await
        .expect("staff permissions should load")
        .is_empty(),
    );

    let staff_assignments = user_role::Entity::find()
        .filter(user_role::Column::RoleId.eq(staff.role_id))
        .filter(user_role::Column::DeletedAt.is_null())
        .all(runner.context().transaction())
        .await
        .expect("staff assignments should load");
    assert!(
        staff_assignments.is_empty(),
        "the migration must not grant the marker to anyone automatically",
    );

    let admin = roles
        .iter()
        .find(|role| role.name == "admin")
        .expect("admin role should remain present");
    let admin_assignments = user_role::Entity::find()
        .filter(user_role::Column::RoleId.eq(admin.role_id))
        .filter(user_role::Column::DeletedAt.is_null())
        .all(runner.context().transaction())
        .await
        .expect("admin assignments should load");
    assert!(
        !admin_assignments.is_empty(),
        "pre-existing admin assignments should remain after the insert-only staff migration",
    );
}
