/*
 * tests/integration_b/page_restriction.rs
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
use deepwell::error::ErrorType;
use deepwell::license::License;
use deepwell::services::RequestContext;
use deepwell::services::page::{CreatePage, PageService, SetPageRestrictions};
use deepwell::services::permission::{PermissionCache, PermissionService};
use deepwell::services::role::{
    GrantUserRoleInput, InternalCreateRoleInput, RoleService, UpdateRolePermissionsInput,
};
use deepwell::services::session::{CreateSession, SessionService};
use deepwell::services::site::{CreateSite, SiteService};
use deepwell::services::user::CreateUser;
use deepwell::services::view::GetPageViewOutput;
use deepwell::types::{Action, Permission, Reference, Resource, UserType};
use ftml::layout::Layout;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use str_macro::str;

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_n() -> u64 {
    FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed)
}

struct Fixture {
    site_id: i64,
    page_id: i64,
    page_slug: String,
    include_host_slug: String,
    viewer_user_id: i64,
    viewer_token: String,
    editor_token: String,
    admin_user_id: i64,
    admin_token: String,
}

async fn create_user(runner: &TestRunner, n: u64, label: &str) -> i64 {
    crate::common::create_verified_user(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Page Restriction {n} {label}"),
            email: format!("page-restriction-{n}-{label}@example.invalid"),
            locales: vec![str!("en")],
            password: String::from("page-restriction-test-password"),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("test user should be created")
    .user_id
}

async fn create_session(runner: &TestRunner, user_id: i64) -> String {
    SessionService::create(
        runner.context(),
        CreateSession {
            user_id,
            ip_address: common::IP_ADDRESS,
            user_agent: str!("page-restriction-test"),
            restricted: false,
        },
    )
    .await
    .expect("test session should be created")
}

async fn grant_role(
    runner: &TestRunner,
    site_id: i64,
    user_id: i64,
    name: &str,
    permissions: Vec<Permission<'static>>,
) {
    let ctx = runner.context();
    let role = RoleService::create(
        ctx,
        InternalCreateRoleInput {
            site_id,
            name: name.to_owned(),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("test role should be created");
    PermissionService::update_permissions_for_role(
        ctx,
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
    .expect("role permissions should be set");
    RoleService::grant_role_to_user(
        ctx,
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
    .expect("role should be granted");
}

async fn setup_fixture(runner: &TestRunner) -> Fixture {
    let ctx = runner.context();
    let n = next_n();

    let site = SiteService::create(
        ctx,
        CreateSite {
            slug: format!("page-restriction-{n}"),
            name: format!("Page restriction site {n}"),
            tagline: String::new(),
            description: format!("Page restriction site {n}"),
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
    .expect("test site should be created");
    let site_id = site.site_id;

    let everyone_role = RoleService::create_platform_owned(
        ctx,
        InternalCreateRoleInput {
            site_id,
            name: "everyone".to_owned(),
            description: None,
            is_virtual: true,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("virtual everyone role should be created");
    PermissionService::update_permissions_for_role(
        ctx,
        UpdateRolePermissionsInput {
            site_id,
            role_reference: Reference::Id(everyone_role.role_id),
            expected_role_revision: everyone_role.revision,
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
    .expect("everyone view permission should be granted for include fixtures");
    PermissionCache::invalidate_site(ctx, site_id)
        .await
        .expect("everyone permission grant should invalidate the cache");

    let viewer_user_id = create_user(runner, n, "viewer").await;
    let editor_user_id = create_user(runner, n, "editor").await;
    let admin_user_id = create_user(runner, n, "admin").await;

    grant_role(
        runner,
        site_id,
        viewer_user_id,
        &format!("PageRestrictionViewer{n}"),
        vec![Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::View,
        }],
    )
    .await;
    grant_role(
        runner,
        site_id,
        editor_user_id,
        &format!("PageRestrictionEditor{n}"),
        vec![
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
        ],
    )
    .await;
    grant_role(
        runner,
        site_id,
        admin_user_id,
        &format!("PageRestrictionAdmin{n}"),
        vec![
            Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            },
            Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::BypassLock,
            },
        ],
    )
    .await;

    let page_slug = format!("page-restriction-target-{n}");
    let page = PageService::create(
        ctx,
        CreatePage {
            site_id,
            wikitext: String::from("RESTRICTED-SOURCE-SENTINEL"),
            title: String::from("Page restriction target"),
            alt_title: None,
            secondary_title: None,
            tags: Vec::new(),
            slug: page_slug.clone(),
            layout: Some(Layout::Wikidot),
            revision_comments: String::from("page restriction fixture"),
            user_id: SYSTEM_USER_ID,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("target page should be created");

    let include_host_slug = format!("page-restriction-include-host-{n}");
    PageService::create(
        ctx,
        CreatePage {
            site_id,
            wikitext: format!("Before\n[[include {page_slug}]]\nAfter"),
            title: String::from("Page restriction include host"),
            alt_title: None,
            secondary_title: None,
            tags: Vec::new(),
            slug: include_host_slug.clone(),
            layout: Some(Layout::Wikidot),
            revision_comments: String::from("page restriction include fixture"),
            user_id: SYSTEM_USER_ID,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("include host page should be created");

    let page_model = PageService::get(ctx, site_id, Reference::Id(page.page_id))
        .await
        .expect("target page should load");
    assert!(
        PermissionService::check_user_can_view_page(
            ctx,
            Some(viewer_user_id),
            &page_model
        )
        .await
        .expect("viewer permission check should resolve"),
        "fixture target must be viewable by the plain viewer",
    );

    Fixture {
        site_id,
        page_id: page.page_id,
        page_slug,
        include_host_slug,
        viewer_user_id,
        viewer_token: create_session(runner, viewer_user_id).await,
        editor_token: create_session(runner, editor_user_id).await,
        admin_user_id,
        admin_token: create_session(runner, admin_user_id).await,
    }
}

async fn set_restrictions(
    runner: &TestRunner,
    fixture: &Fixture,
    source_restricted: bool,
    history_restricted: bool,
) {
    PageService::set_restrictions(
        runner.context(),
        SetPageRestrictions {
            site_id: fixture.site_id,
            page_id: fixture.page_id,
            source_restricted,
            history_restricted,
            user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("page restrictions should be stored");
}

fn request_as(runner: &mut TestRunner, fixture: &Fixture, user_id: Option<i64>) {
    runner.set_request_context(RequestContext {
        user_id,
        site_id: Some(fixture.site_id),
        page_reference: Some(Reference::Id(fixture.page_id)),
        ..Default::default()
    });
}

async fn article_view(
    runner: &mut TestRunner,
    fixture: &Fixture,
    slug: &str,
    session_token: Option<&str>,
) -> GetPageViewOutput {
    article_view_route(runner, fixture, slug, "", session_token).await
}

async fn article_view_route(
    runner: &mut TestRunner,
    fixture: &Fixture,
    slug: &str,
    extra: &str,
    session_token: Option<&str>,
) -> GetPageViewOutput {
    runner.set_request_context(RequestContext {
        site_id: Some(fixture.site_id),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": fixture.site_id,
            "session_token": session_token,
            "locales": ["en"],
            "route": {"slug": slug, "extra": extra},
        }),
    )
    .page
}

fn found_wikitext(output: &GetPageViewOutput) -> (&str, bool, bool) {
    let GetPageViewOutput::Found {
        wikitext,
        can_view_source,
        can_view_history,
        ..
    } = output
    else {
        panic!("expected a found page view, got {output:?}");
    };
    (wikitext, *can_view_source, *can_view_history)
}

#[tokio::test]
async fn source_and_history_restrictions_gate_article_and_revision_reads() {
    let mut runner = TestRunner::setup().await;
    let fixture = setup_fixture(&runner).await;

    let viewer_before = article_view(
        &mut runner,
        &fixture,
        &fixture.page_slug,
        Some(&fixture.viewer_token),
    )
    .await;
    let (wikitext, can_view_source, can_view_history) = found_wikitext(&viewer_before);
    assert_eq!(wikitext, "RESTRICTED-SOURCE-SENTINEL");
    assert!(can_view_source);
    assert!(can_view_history);

    set_restrictions(&runner, &fixture, true, true).await;

    let viewer_after = article_view(
        &mut runner,
        &fixture,
        &fixture.page_slug,
        Some(&fixture.viewer_token),
    )
    .await;
    let (wikitext, can_view_source, can_view_history) = found_wikitext(&viewer_after);
    assert_eq!(wikitext, "");
    assert!(!can_view_source);
    assert!(!can_view_history);

    let viewer = article_view(
        &mut runner,
        &fixture,
        &fixture.page_slug,
        Some(&fixture.viewer_token),
    )
    .await;
    let (wikitext, can_view_source, can_view_history) = found_wikitext(&viewer);
    assert_eq!(wikitext, "");
    assert!(!can_view_source);
    assert!(!can_view_history);

    let admin = article_view(
        &mut runner,
        &fixture,
        &fixture.page_slug,
        Some(&fixture.admin_token),
    )
    .await;
    let (wikitext, can_view_source, can_view_history) = found_wikitext(&admin);
    assert_eq!(wikitext, "RESTRICTED-SOURCE-SENTINEL");
    assert!(can_view_source);
    assert!(can_view_history);

    request_as(&mut runner, &fixture, Some(fixture.viewer_user_id));
    let error = run_endpoint_err!(
        runner,
        page_revision_range,
        json!({
            "site_id": fixture.site_id,
            "page_id": fixture.page_id,
            "revision_number": -1,
            "revision_direction": "before",
            "limit": 10,
            "details": {"wikitext": true},
        }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    request_as(&mut runner, &fixture, Some(fixture.admin_user_id));
    let revisions = run_endpoint!(
        runner,
        page_revision_range,
        json!({
            "site_id": fixture.site_id,
            "page_id": fixture.page_id,
            "revision_number": -1,
            "revision_direction": "before",
            "limit": 10,
            "details": {"wikitext": true},
        }),
    );
    assert!(!revisions.is_empty());
    assert_eq!(
        revisions[0].wikitext.as_deref(),
        Some("RESTRICTED-SOURCE-SENTINEL")
    );

    request_as(&mut runner, &fixture, Some(fixture.viewer_user_id));
    let error = run_endpoint_err!(
        runner,
        page_revision_diff,
        json!({
            "site_id": fixture.site_id,
            "page_id": fixture.page_id,
            "from_revision_number": 0,
            "to_revision_number": 0,
        }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    request_as(&mut runner, &fixture, Some(fixture.admin_user_id));
    let _diff = run_endpoint!(
        runner,
        page_revision_diff,
        json!({
            "site_id": fixture.site_id,
            "page_id": fixture.page_id,
            "from_revision_number": 0,
            "to_revision_number": 0,
        }),
    );
}

#[tokio::test]
async fn source_restriction_omits_revision_and_page_output_source_without_hiding_history_metadata()
 {
    let mut runner = TestRunner::setup().await;
    let fixture = setup_fixture(&runner).await;
    set_restrictions(&runner, &fixture, true, false).await;

    request_as(&mut runner, &fixture, Some(fixture.viewer_user_id));
    let revision = run_endpoint!(
        runner,
        page_revision_get,
        json!({
            "site_id": fixture.site_id,
            "page_id": fixture.page_id,
            "revision_number": 0,
            "details": {"wikitext": true, "compiled_html": false},
        }),
    )
    .expect("history metadata should remain available when only source is restricted");
    assert!(revision.wikitext.is_none());

    let page = run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": fixture.site_id,
            "page": fixture.page_id,
            "details": {"wikitext": true, "compiled_html": false},
            "session_token": fixture.viewer_token,
        }),
    )
    .expect("page_get should still return the page");
    assert!(page.wikitext.is_none());

    request_as(&mut runner, &fixture, Some(fixture.admin_user_id));
    let admin_revision = run_endpoint!(
        runner,
        page_revision_get,
        json!({
            "site_id": fixture.site_id,
            "page_id": fixture.page_id,
            "revision_number": 0,
            "details": {"wikitext": true, "compiled_html": false},
        }),
    )
    .expect("bypass users should read the revision");
    assert_eq!(
        admin_revision.wikitext.as_deref(),
        Some("RESTRICTED-SOURCE-SENTINEL")
    );

    runner.set_request_context(RequestContext {
        site_id: Some(fixture.site_id),
        ..Default::default()
    });
    let admin_page = run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": fixture.site_id,
            "page": fixture.page_id,
            "details": {"wikitext": true, "compiled_html": false},
            "session_token": fixture.admin_token,
        }),
    )
    .expect("page_get should return the page for bypass users");
    assert_eq!(
        admin_page.wikitext.as_deref(),
        Some("RESTRICTED-SOURCE-SENTINEL")
    );
}

#[tokio::test]
async fn restricted_source_cannot_be_included_and_becomes_includable_after_unrestriction()
{
    let mut runner = TestRunner::setup().await;
    let fixture = setup_fixture(&runner).await;

    let host_before = article_view(
        &mut runner,
        &fixture,
        &fixture.include_host_slug,
        Some(&fixture.viewer_token),
    )
    .await;
    let GetPageViewOutput::Found {
        compiled_body_html, ..
    } = &host_before
    else {
        panic!("expected a found include host view");
    };
    assert!(
        compiled_body_html.contains("RESTRICTED-SOURCE-SENTINEL"),
        "the include host should render the included source before restriction"
    );

    set_restrictions(&runner, &fixture, true, true).await;

    let host_after = article_view(
        &mut runner,
        &fixture,
        &fixture.include_host_slug,
        Some(&fixture.viewer_token),
    )
    .await;
    let GetPageViewOutput::Found {
        compiled_body_html, ..
    } = &host_after
    else {
        panic!("expected a found include host view");
    };
    assert!(
        !compiled_body_html.contains("RESTRICTED-SOURCE-SENTINEL"),
        "a restricted source must not be included: {compiled_body_html}"
    );
    assert!(
        compiled_body_html.contains("Included page"),
        "the include should render Wikidot's missing-include message: {compiled_body_html}"
    );

    let host_admin = article_view(
        &mut runner,
        &fixture,
        &fixture.include_host_slug,
        Some(&fixture.admin_token),
    )
    .await;
    let GetPageViewOutput::Found {
        compiled_body_html, ..
    } = &host_admin
    else {
        panic!("expected a found include host view");
    };
    assert!(
        !compiled_body_html.contains("RESTRICTED-SOURCE-SENTINEL"),
        "a restricted source must not be included even for page-lock bypass holders: {compiled_body_html}"
    );
    assert!(
        compiled_body_html.contains("Included page"),
        "the include refusal does not depend on the viewer's permissions: {compiled_body_html}"
    );

    set_restrictions(&runner, &fixture, false, false).await;

    let host_restored = article_view(
        &mut runner,
        &fixture,
        &fixture.include_host_slug,
        Some(&fixture.viewer_token),
    )
    .await;
    let GetPageViewOutput::Found {
        compiled_body_html, ..
    } = &host_restored
    else {
        panic!("expected a found include host view");
    };
    assert!(
        compiled_body_html.contains("RESTRICTED-SOURCE-SENTINEL"),
        "the include should render again after unrestricted: {compiled_body_html}"
    );
}

#[tokio::test]
async fn restricted_source_is_omitted_from_the_edit_route_without_bypass() {
    let mut runner = TestRunner::setup().await;
    let fixture = setup_fixture(&runner).await;

    let editor_before = article_view_route(
        &mut runner,
        &fixture,
        &fixture.page_slug,
        "/edit",
        Some(&fixture.editor_token),
    )
    .await;
    let (wikitext, can_view_source, _) = found_wikitext(&editor_before);
    assert_eq!(wikitext, "RESTRICTED-SOURCE-SENTINEL");
    assert!(can_view_source);

    set_restrictions(&runner, &fixture, true, true).await;

    let editor_after = article_view_route(
        &mut runner,
        &fixture,
        &fixture.page_slug,
        "/edit",
        Some(&fixture.editor_token),
    )
    .await;
    let (wikitext, can_view_source, _) = found_wikitext(&editor_after);
    assert_eq!(
        wikitext, "",
        "Page/Edit without Page/BypassLock must not receive restricted source",
    );
    assert!(!can_view_source);

    let admin_after = article_view_route(
        &mut runner,
        &fixture,
        &fixture.page_slug,
        "/edit",
        Some(&fixture.admin_token),
    )
    .await;
    let (wikitext, can_view_source, _) = found_wikitext(&admin_after);
    assert_eq!(wikitext, "RESTRICTED-SOURCE-SENTINEL");
    assert!(can_view_source);
}

#[tokio::test]
async fn restriction_mutation_requires_lock_bypass_permission() {
    let mut runner = TestRunner::setup().await;
    let fixture = setup_fixture(&runner).await;

    request_as(&mut runner, &fixture, Some(fixture.viewer_user_id));
    let error = run_endpoint_err!(
        runner,
        page_set_restrictions,
        json!({
            "site_id": fixture.site_id,
            "page_id": fixture.page_id,
            "source_restricted": true,
            "history_restricted": false,
            "user_id": fixture.viewer_user_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    request_as(&mut runner, &fixture, Some(fixture.admin_user_id));
    run_endpoint!(
        runner,
        page_set_restrictions,
        json!({
            "site_id": fixture.site_id,
            "page_id": fixture.page_id,
            "source_restricted": true,
            "history_restricted": false,
            "user_id": fixture.admin_user_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let page = PageService::get(
        runner.context(),
        fixture.site_id,
        Reference::Id(fixture.page_id),
    )
    .await
    .expect("restricted page should load");
    assert!(page.source_restricted);
    assert!(!page.history_restricted);
    assert!(
        page.updated_at.is_some(),
        "the setter should advance the page update time"
    );
}
