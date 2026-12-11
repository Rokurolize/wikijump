#[macro_use]
mod common;

use self::common::TestRunner;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::error::prelude::*;
use deepwell::models::role::{self, Entity as RoleTable};
use deepwell::services::RequestContext;
use deepwell::services::page::{CreatePage, PageService};
use deepwell::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::{GrantUserRoleInput, RoleService};
use deepwell::services::site::SiteService;
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::{Reference, SlugRuleKind, UserType};
use ftml::layout::Layout;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::json;
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use str_macro::str;

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);
const PASSWORD: &str = "password-fixture";

fn next_n() -> u64 {
    FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed)
}

async fn create_user(runner: &TestRunner, n: u64, label: &str) -> i64 {
    UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Slug Rule {n} {label}"),
            email: format!("slug-rule-{n}-{label}@email.com"),
            locales: vec![str!("en")],
            password: PASSWORD.to_owned(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("slug-rule test user should be created")
    .user_id
}

async fn grant_admin(runner: &TestRunner, site_id: i64, user_id: i64) {
    let admin_role = RoleTable::find()
        .filter(role::Column::SiteId.eq(site_id))
        .filter(role::Column::Name.eq("admin"))
        .one(runner.context().transaction())
        .await
        .expect("admin role lookup should succeed")
        .expect("admin role should exist");

    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id,
            user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Accepted(ADMIN_USER_ID),
            },
            created_by: ADMIN_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("admin should be a site member");

    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            site_id,
            user_id,
            role_id: admin_role.role_id,
            assigning_user_id: ADMIN_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("admin role should be granted");
}

async fn create_page_as(
    runner: &TestRunner,
    site_id: i64,
    user_id: i64,
    slug: &str,
) -> Result<deepwell::services::page::CreatePageOutput> {
    PageService::create(
        runner.context(),
        CreatePage {
            site_id,
            wikitext: format!("Content for {slug}"),
            title: format!("Title {slug}"),
            alt_title: None,
            secondary_title: None,
            tags: vec![],
            slug: str!(slug),
            layout: Some(Layout::Wikidot),
            revision_comments: str!("slug-rule fixture"),
            user_id,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
}

#[tokio::test]
async fn slug_rule_blacklist_blocks_matching_non_admin_creation() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id =
        SiteService::get(runner.context(), Reference::Slug(Cow::Borrowed("test")))
            .await
            .expect("seeded test site should exist")
            .site_id;
    let admin_id = create_user(&runner, n, "admin").await;
    let regular_id = create_user(&runner, n, "regular").await;
    grant_admin(&runner, site_id, admin_id).await;

    runner.set_request_context(RequestContext {
        user_id: Some(admin_id),
        ..Default::default()
    });
    let created = run_endpoint!(
        runner,
        slug_rule_create,
        json!({
            "site_id": site_id,
            "kind": "blacklist",
            "pattern": "scp-[6-9][0-9]{3}",
            "note": "Reserve future SCP series",
            "ip_address": common::IP_ADDRESS.to_string(),
        }),
    );
    assert_eq!(created.kind, SlugRuleKind::Blacklist);
    assert_eq!(created.pattern, "scp-[6-9][0-9]{3}");

    let blocked = create_page_as(&runner, site_id, regular_id, "scp-6000")
        .await
        .expect_err("blacklisted slug should be rejected");
    assert_contains_error!(blocked, ErrorType::PageSlugRuleBlocked);

    let allowed = create_page_as(&runner, site_id, regular_id, "scp-5999")
        .await
        .expect("non-matching slug should be allowed");
    assert_eq!(allowed.slug, "scp-5999");

    runner.teardown().await;
}

#[tokio::test]
async fn slug_rule_whitelist_allows_listed_and_blocks_unlisted() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id =
        SiteService::get(runner.context(), Reference::Slug(Cow::Borrowed("test")))
            .await
            .expect("seeded test site should exist")
            .site_id;
    let admin_id = create_user(&runner, n, "admin").await;
    let regular_id = create_user(&runner, n, "regular").await;
    grant_admin(&runner, site_id, admin_id).await;

    runner.set_request_context(RequestContext {
        user_id: Some(admin_id),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        slug_rule_create,
        json!({
            "site_id": site_id,
            "kind": "whitelist",
            "pattern": "scp-[0-5][0-9]{3}",
            "note": null,
            "ip_address": common::IP_ADDRESS.to_string(),
        }),
    );

    let allowed = create_page_as(&runner, site_id, regular_id, "scp-1234")
        .await
        .expect("whitelisted slug should be allowed");
    assert_eq!(allowed.slug, "scp-1234");

    let blocked = create_page_as(&runner, site_id, regular_id, "scp-6001")
        .await
        .expect_err("unlisted slug should be rejected when whitelist exists");
    assert_contains_error!(blocked, ErrorType::PageSlugRuleBlocked);

    runner.teardown().await;
}

#[tokio::test]
async fn slug_rule_moderator_bypasses_blacklist() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id =
        SiteService::get(runner.context(), Reference::Slug(Cow::Borrowed("test")))
            .await
            .expect("seeded test site should exist")
            .site_id;
    let admin_id = create_user(&runner, n, "admin").await;
    let moderator_id = create_user(&runner, n, "moderator").await;
    grant_admin(&runner, site_id, admin_id).await;
    grant_admin(&runner, site_id, moderator_id).await;

    runner.set_request_context(RequestContext {
        user_id: Some(admin_id),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        slug_rule_create,
        json!({
            "site_id": site_id,
            "kind": "blacklist",
            "pattern": "restricted-.*",
            "note": null,
            "ip_address": common::IP_ADDRESS.to_string(),
        }),
    );

    let created = create_page_as(&runner, site_id, moderator_id, "restricted-page")
        .await
        .expect("site admin/moderator should bypass slug rules");
    assert_eq!(created.slug, "restricted-page");

    runner.teardown().await;
}

#[tokio::test]
async fn slug_rule_invalid_regex_rejected_at_save_time() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id =
        SiteService::get(runner.context(), Reference::Slug(Cow::Borrowed("test")))
            .await
            .expect("seeded test site should exist")
            .site_id;
    let admin_id = create_user(&runner, n, "admin").await;
    grant_admin(&runner, site_id, admin_id).await;

    runner.set_request_context(RequestContext {
        user_id: Some(admin_id),
        ..Default::default()
    });
    let err = run_endpoint_err!(
        runner,
        slug_rule_create,
        json!({
            "site_id": site_id,
            "kind": "blacklist",
            "pattern": "[unclosed",
            "note": null,
            "ip_address": common::IP_ADDRESS.to_string(),
        }),
    );
    assert_contains_error!(err, ErrorType::SlugRuleRegexInvalid { .. });

    let rules = run_endpoint!(runner, slug_rule_list, json!({ "site_id": site_id }),);
    assert!(rules.rules.is_empty(), "invalid regex must not be saved");

    runner.teardown().await;
}

#[tokio::test]
async fn slug_rule_list_and_delete_rpc_surface() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id =
        SiteService::get(runner.context(), Reference::Slug(Cow::Borrowed("test")))
            .await
            .expect("seeded test site should exist")
            .site_id;
    let admin_id = create_user(&runner, n, "admin").await;
    grant_admin(&runner, site_id, admin_id).await;

    runner.set_request_context(RequestContext {
        user_id: Some(admin_id),
        ..Default::default()
    });
    let created = run_endpoint!(
        runner,
        slug_rule_create,
        json!({
            "site_id": site_id,
            "kind": "blacklist",
            "pattern": "temp-.*",
            "note": "temporary",
            "ip_address": common::IP_ADDRESS.to_string(),
        }),
    );

    let listed = run_endpoint!(runner, slug_rule_list, json!({ "site_id": site_id }));
    assert_eq!(listed.rules.len(), 1);
    assert_eq!(listed.rules[0].slug_rule_id, created.slug_rule_id);

    let deleted = run_endpoint!(
        runner,
        slug_rule_delete,
        json!({
            "slug_rule_id": created.slug_rule_id,
            "ip_address": common::IP_ADDRESS.to_string(),
        }),
    );
    assert!(deleted.deleted_at.is_some());

    let listed_after =
        run_endpoint!(runner, slug_rule_list, json!({ "site_id": site_id }));
    assert!(listed_after.rules.is_empty());

    runner.teardown().await;
}
