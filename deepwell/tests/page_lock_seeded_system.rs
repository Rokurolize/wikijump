#[macro_use]
mod common;

use self::common::TestRunner;
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::error::ErrorType;
use deepwell::models::page_lock::{Column as PageLockColumn, Entity as PageLockTable};
use deepwell::services::ServiceContext;
use deepwell::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::{GrantUserRoleInput, RoleService};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::{PageLockType, Reference};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::json;
use std::borrow::Cow;
use std::net::{IpAddr, Ipv6Addr};

const SEED_IP: IpAddr = IpAddr::V6(Ipv6Addr::LOCALHOST);

async fn create_regular_user(runner: &TestRunner, label: &str) -> i64 {
    let output = UserService::create(
        runner.context(),
        CreateUser {
            user_type: deepwell::types::UserType::Regular,
            name: format!("seeded-lock-{label}"),
            email: format!("seeded-lock-{label}@example.invalid"),
            password: "seeded-lock-test-password-1234".to_owned(),
            locales: vec![String::from("en")],
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: SEED_IP,
        },
    )
    .await
    .expect("test user should be created");
    output.user_id
}

async fn add_member(runner: &TestRunner, site_id: i64, user_id: i64) {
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
        SEED_IP,
    )
    .await
    .expect("site member should be created");
}

async fn grant_member_role(runner: &TestRunner, site_id: i64, user_id: i64) {
    let roles = RoleService::get_all_roles_for_site(runner.context(), site_id)
        .await
        .expect("roles should load");
    let member = roles
        .iter()
        .find(|role| role.name == "member")
        .expect("member role should exist");
    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            site_id,
            user_id,
            role_id: member.role_id,
            assigning_user_id: SYSTEM_USER_ID,
            expires_at: None,
            ip_address: SEED_IP,
        },
    )
    .await
    .expect("member role should be granted");
}

async fn active_lock_for_page(
    runner: &TestRunner,
    page_id: i64,
) -> Option<deepwell::models::page_lock::Model> {
    PageLockTable::find()
        .filter(PageLockColumn::PageId.eq(page_id))
        .filter(PageLockColumn::DeletedAt.is_null())
        .one(runner.context().transaction())
        .await
        .expect("lock lookup should succeed")
}

#[tokio::test]
async fn seeded_system_page_has_lock_and_ordinary_editor_denied() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;

    let page = run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": site_id,
            "page": "system:page-tags",
        }),
    )
    .expect("seeded system page should exist");

    let lock = active_lock_for_page(&runner, page.page_id)
        .await
        .expect("seeded system page should have an active lock");
    assert_eq!(lock.lock_type, PageLockType::PermissionOnly);
    assert_eq!(lock.user_id, SYSTEM_USER_ID);
    assert_eq!(lock.reason, "System-generated page lock");

    let user_id = create_regular_user(&runner, "ordinary").await;
    add_member(&runner, site_id, user_id).await;
    grant_member_role(&runner, site_id, user_id).await;

    runner.set_request_context(deepwell::services::RequestContext {
        session: None,
        user_id: Some(user_id),
        site_id: Some(site_id),
        page_reference: Some(Reference::Slug(Cow::Borrowed("system:page-tags"))),
    });
    let error = run_endpoint_err!(
        runner,
        page_edit,
        json!({
            "site_id": site_id,
            "page": "system:page-tags",
            "last_revision_id": page.revision_id,
            "revision_comments": "ordinary edit attempt",
            "user_id": user_id,
            "wikitext": "vandalism",
            "ip_address": SEED_IP,
        }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);
}

#[tokio::test]
async fn lock_authority_can_lift_seeded_lock_and_edit() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;
    let page = run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": site_id,
            "page": "system:members",
        }),
    )
    .expect("seeded system page should exist");

    runner.set_request_context(deepwell::services::RequestContext {
        session: None,
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: Some(Reference::Slug(Cow::Borrowed("system:members"))),
    });

    run_endpoint!(
        runner,
        page_lock_remove,
        json!({
            "page": "system:members",
            "ip_address": SEED_IP,
        }),
    );

    let edit_lease = common::acquire_page_edit_lease(
        &runner,
        site_id,
        &serde_json::json!(page.page_id),
        ADMIN_USER_ID,
    )
    .await;
    let edit = run_endpoint!(
        runner,
        page_edit,
        json!({
            "lease": edit_lease,
            "site_id": site_id,
            "page": page.page_id,
            "last_revision_id": page.revision_id,
            "revision_comments": "edit after lift",
            "user_id": ADMIN_USER_ID,
            "wikitext": "updated by admin after lifting seeded lock",
            "ip_address": SEED_IP,
        }),
    );
    assert!(edit.is_some(), "edit should succeed after lock lift");
}

#[tokio::test]
async fn non_system_page_has_no_seeded_lock() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;

    runner.set_request_context(deepwell::services::RequestContext {
        session: None,
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: Some(Reference::Slug(Cow::Borrowed(
            "regular-page-no-seeded-lock",
        ))),
    });

    let created = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": "regular content",
            "title": "Regular Page",
            "alt_title": null,
            "slug": "regular-page-no-seeded-lock",
            "layout": "wikidot",
            "revision_comments": "create regular page",
            "user_id": ADMIN_USER_ID,
            "ip_address": SEED_IP,
        }),
    );

    let lock = active_lock_for_page(&runner, created.page_id).await;
    assert!(
        lock.is_none(),
        "non-system page should not be seeded-locked"
    );
}

#[tokio::test]
async fn bootstrapped_site_creates_seeded_system_page_locks() {
    let runner = TestRunner::setup().await;
    let ctx: &ServiceContext<'_> = runner.context();
    let ip: IpAddr = "127.0.0.1".parse().expect("ip");

    let output = deepwell::services::site::SiteService::create(
        ctx,
        deepwell::services::site::CreateSite {
            slug: "seeded-lock-bootstrap".to_owned(),
            name: "Seeded Lock Bootstrap".to_owned(),
            tagline: "tagline".to_owned(),
            description: "description".to_owned(),
            default_page: None,
            layout: None,
            license: deepwell::types::License::CcBySa40,
            locale: "en".to_owned(),
            ip_address: ip,
            access_policy: Default::default(),
        },
        None,
    )
    .await
    .expect("site should be created");

    deepwell::services::site::SiteService::bootstrap_site(
        ctx,
        deepwell::services::site::BootstrapNewSite {
            site_id: output.site_id,
            creator_user_id: Some(ADMIN_USER_ID),
            ip_address: ip,
        },
    )
    .await
    .expect("site bootstrap should succeed");

    for slug in [
        "nav:side",
        "nav:top",
        "search:site",
        "admin:manage",
        "_admin",
        "system:join",
        "system:members",
        "system:recent-changes",
        "system:page-tags",
        "system:list-all-pages",
    ] {
        let page = deepwell::services::page::PageService::get(
            ctx,
            output.site_id,
            Reference::Slug(Cow::Borrowed(slug)),
        )
        .await
        .unwrap_or_else(|err| panic!("bootstrapped page {slug} missing: {err}"));
        let lock = active_lock_for_page(&runner, page.page_id).await;
        let lock =
            lock.unwrap_or_else(|| panic!("bootstrapped page {slug} should be locked"));
        assert_eq!(lock.lock_type, PageLockType::PermissionOnly);
        assert_eq!(lock.user_id, SYSTEM_USER_ID);
        assert_eq!(lock.reason, "System-generated page lock");
    }

    let start = deepwell::services::page::PageService::get(
        ctx,
        output.site_id,
        Reference::Slug(Cow::Borrowed("start")),
    )
    .await
    .expect("start page should exist");
    assert!(
        active_lock_for_page(&runner, start.page_id).await.is_none(),
        "start page should not be seeded-locked"
    );
}
