/*
 * tests/integration_a/cold_article_view_fast_path.rs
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
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::license::License;
use deepwell::models::page::Entity as PageTable;
use deepwell::models::page_revision::Entity as PageRevisionTable;
use deepwell::models::role_permission;
use deepwell::services::category::CategoryService;
use deepwell::services::page::{CreatePage, EditPage, EditPageBody, PageService};
use deepwell::services::page_revision::PageRevisionService;
use deepwell::services::permission::PermissionCache;
use deepwell::services::public_cache::PublicContentCache;
use deepwell::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::{GrantUserRoleInput, RoleService};
use deepwell::services::session::{CreateSession, SessionService};
use deepwell::services::site::{BootstrapNewSite, CreateSite, SiteService};
use deepwell::services::text::TextService;
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::view::{GetArticleViewOutput, GetPageViewOutput};
use deepwell::services::{RequestContext, ServiceContext};
use deepwell::types::{AccessPolicy, Action, Maybe, Reference, Resource, UserType};
use ftml::layout::Layout;
use sea_orm::{ActiveModelTrait, EntityTrait, IntoActiveModel, Set};
use serde_json::json;
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use time::Duration;

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_n() -> u64 {
    FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed)
}

async fn create_open_site(ctx: &ServiceContext<'_>, label: &str, n: u64) -> i64 {
    let site_id = SiteService::create(
        ctx,
        CreateSite {
            slug: format!("cold-fast-path-{label}-{n}"),
            name: format!("Cold fast path {label} {n}"),
            tagline: String::new(),
            description: format!("Cold fast path test site {label} {n}"),
            default_page: None,
            layout: None,
            license: License::CcBySa40,
            locale: String::from("en"),
            ip_address: common::IP_ADDRESS,
            access_policy: AccessPolicy::Open,
        },
        None,
    )
    .await
    .expect("test site should be created")
    .site_id;
    SiteService::bootstrap_site(
        ctx,
        BootstrapNewSite {
            site_id,
            creator_user_id: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("test site should be bootstrapped");
    site_id
}

async fn create_page(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    slug: &str,
    title: &str,
    wikitext: &str,
    user_id: i64,
) -> i64 {
    PageService::create(
        ctx,
        CreatePage {
            site_id,
            wikitext: wikitext.to_owned(),
            title: title.to_owned(),
            alt_title: None,
            secondary_title: None,
            tags: Vec::new(),
            slug: slug.to_owned(),
            layout: Some(Layout::Wikidot),
            revision_comments: String::from("cold fast path fixture"),
            user_id,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("fixture page should be created")
    .page_id
}

async fn attach_stored_sentinel(
    runner: &TestRunner,
    site_id: i64,
    page_id: i64,
    sentinel_html: &str,
    compiled_at_offset: Duration,
) {
    let revision = PageRevisionService::get_latest(runner.context(), site_id, page_id)
        .await
        .expect("latest revision should exist");
    let hash = TextService::create(runner.context(), sentinel_html.to_owned())
        .await
        .expect("sentinel HTML should be stored");
    let stored_revision = PageRevisionTable::find_by_id(revision.revision_id)
        .one(runner.context().transaction())
        .await
        .expect("revision lookup should succeed")
        .expect("revision row should exist");
    let mut active = stored_revision.into_active_model();
    active.compiled_body_html_hash = Set(hash.to_vec());
    active.compiled_at = Set(revision.compiled_at + compiled_at_offset);
    active
        .update(runner.context().transaction())
        .await
        .expect("sentinel compiled HTML should be updated");
}

async fn mark_page_from_wikidot(runner: &TestRunner, page_id: i64) {
    let page = PageTable::find_by_id(page_id)
        .one(runner.context().transaction())
        .await
        .expect("page lookup should succeed")
        .expect("page row should exist");
    let mut active = page.into_active_model();
    active.from_wikidot = Set(true);
    active
        .update(runner.context().transaction())
        .await
        .expect("page should be marked from_wikidot");
}

fn found_body(output: GetArticleViewOutput) -> String {
    let GetPageViewOutput::Found {
        compiled_body_html, ..
    } = output.page
    else {
        panic!("expected Found article view, got {:?}", output.page);
    };
    compiled_body_html
}

#[tokio::test]
async fn stored_body_fast_path_serves_static_and_self_listpages_includes_and_invalidates_on_edit()
 {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id = create_open_site(runner.context(), "static-inc", n).await;

    let backend_slug = format!("component:license-backend-{n}");
    let backend_id = create_page(
        runner.context(),
        site_id,
        &backend_slug,
        "License Backend",
        concat!(
            "[",
            r#"[div class="licensebox"]
"#,
            "[",
            r#"[module listpages range="."]]
> "%%title_linked%%" by {$author}, source https://example.test/%%fullname%%.
[[/module]]
[[/div]]"#
        ),
        SYSTEM_USER_ID,
    )
    .await;

    let wrapper_slug = format!("component:license-wrapper-{n}");
    create_page(
        runner.context(),
        site_id,
        &wrapper_slug,
        "License Wrapper",
        &format!(
            concat!(
                "[",
                "[include {backend_slug}\n|author={{$author}}\n|author=%%created_by%%]]"
            ),
            backend_slug = backend_slug,
        ),
        SYSTEM_USER_ID,
    )
    .await;

    let article_slug = format!("scp-static-{n}");
    let article_id = create_page(
        runner.context(),
        site_id,
        &article_slug,
        "Static Include Article",
        &format!(
            concat!(
                "Article body.\n\n",
                "[",
                "[include {wrapper_slug} | author=Moto42]]"
            ),
            wrapper_slug = wrapper_slug,
        ),
        SYSTEM_USER_ID,
    )
    .await;
    mark_page_from_wikidot(&runner, article_id).await;

    let sentinel = format!("<p>STORED_BODY_SENTINEL_{n}</p>");
    attach_stored_sentinel(
        &runner,
        site_id,
        article_id,
        &sentinel,
        Duration::seconds(5),
    )
    .await;

    runner.set_request_context(RequestContext {
        site_id: Some(site_id),
        ..Default::default()
    });
    let cold_output = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": article_slug, "extra": ""},
            "locales": ["en"],
        }),
    );
    assert_eq!(
        found_body(cold_output),
        sentinel,
        "static include + static self-only ListPages must serve stored compiled_body_html without re-rendering",
    );

    let updated_marker = format!("FRESH_INCLUDE_EDIT_{n}");
    let backend_revision =
        PageRevisionService::get_latest(runner.context(), site_id, backend_id)
            .await
            .expect("backend revision should exist");
    PageService::edit(
        runner.context(),
        EditPage {
            site_id,
            page: Reference::Id(backend_id),
            last_revision_id: backend_revision.revision_id,
            revision_comments: String::from("edit included backend"),
            user_id: SYSTEM_USER_ID,
            body: EditPageBody {
                wikitext: Maybe::Set(format!(
                    concat!("[", "[div class=\"licensebox\"]]\n{updated_marker}\n", "[", "[module listpages range=\".\"]]\n> \"%%title_linked%%\" by {{$author}}\n[[/module]]\n[[/div]]"),
                    updated_marker = updated_marker,
                )),
                ..Default::default()
            },
            ip_address: common::IP_ADDRESS,
            bypass_filter: true,
            confirm_redirect: false,
            lease: None,
            system_writer: true,
        },
    )
    .await
    .expect("included backend edit should succeed");
    PublicContentCache::invalidate_site(runner.context(), site_id)
        .await
        .expect("backend edit should invalidate the public content cache fence");

    attach_stored_sentinel(
        &runner,
        site_id,
        article_id,
        &sentinel,
        Duration::seconds(-30),
    )
    .await;

    let after_edit = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": article_slug, "extra": ""},
            "locales": ["en"],
        }),
    );
    let after_edit_html = found_body(after_edit);
    assert!(
        after_edit_html.contains(&updated_marker),
        "editing an included page newer than compiled_at must fall back to live render: {after_edit_html}",
    );
    assert!(
        !after_edit_html.contains(&sentinel),
        "stale stored sentinel must not be served after included page edit: {after_edit_html}",
    );

    runner.teardown().await;
}

#[tokio::test]
async fn stored_body_fast_path_rejects_dynamic_and_visibility_sensitive_includes() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id = create_open_site(runner.context(), "dyn-inc", n).await;

    let logged_out_marker = format!("LIVE_LOGGED_OUT_CONTENT_{n}");
    let logged_out_comp = format!("component:logged-out-{n}");
    create_page(
        runner.context(),
        site_id,
        &logged_out_comp,
        "LoggedOut Component",
        &format!(
            concat!("[", "[module LoggedOut]]\n{logged_out_marker}\n[[/module]]"),
            logged_out_marker = logged_out_marker,
        ),
        SYSTEM_USER_ID,
    )
    .await;

    let logged_out_holder = format!("holder-logged-out-{n}");
    let logged_out_holder_id = create_page(
        runner.context(),
        site_id,
        &logged_out_holder,
        "LoggedOut Holder",
        &format!(
            concat!("[", "[include {logged_out_comp}]]"),
            logged_out_comp = logged_out_comp,
        ),
        SYSTEM_USER_ID,
    )
    .await;

    let dynamic_rating_comp = format!("component:rating-box-{n}");
    create_page(
        runner.context(),
        site_id,
        &dynamic_rating_comp,
        "Dynamic Rating Component",
        "[[module ListPages range=\".\"]]\nSCORE=%%rating%%\n[[/module]]",
        SYSTEM_USER_ID,
    )
    .await;

    let dynamic_holder = format!("holder-rating-{n}");
    let dynamic_holder_id = create_page(
        runner.context(),
        site_id,
        &dynamic_holder,
        "Dynamic Rating Holder",
        &format!("[[include {dynamic_rating_comp}]]"),
        SYSTEM_USER_ID,
    )
    .await;

    let sentinel = format!("<p>MUST_NOT_SERVE_SENTINEL_{n}</p>");
    attach_stored_sentinel(
        &runner,
        site_id,
        logged_out_holder_id,
        &sentinel,
        Duration::seconds(5),
    )
    .await;
    attach_stored_sentinel(
        &runner,
        site_id,
        dynamic_holder_id,
        &sentinel,
        Duration::seconds(5),
    )
    .await;

    runner.set_request_context(RequestContext {
        site_id: Some(site_id),
        ..Default::default()
    });

    let logged_out_html = found_body(run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": logged_out_holder, "extra": ""},
            "locales": ["en"],
        }),
    ));
    assert!(
        logged_out_html.contains(&logged_out_marker),
        "included LoggedOut module must live-render for anonymous viewer: {logged_out_html}",
    );
    assert!(!logged_out_html.contains(&sentinel));

    let dynamic_html = found_body(run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": dynamic_holder, "extra": ""},
            "locales": ["en"],
        }),
    ));
    assert!(
        dynamic_html.contains("SCORE=0"),
        "included ListPages reading %%rating%% must live-render: {dynamic_html}",
    );
    assert!(!dynamic_html.contains(&sentinel));

    runner.teardown().await;
}

#[tokio::test]
async fn stored_body_fast_path_rejects_viewer_restricted_include_category() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id = create_open_site(runner.context(), "priv-inc", n).await;

    let private_category = format!("secretinc{n}");
    let category_id =
        CategoryService::get_or_create(runner.context(), site_id, &private_category)
            .await
            .expect("restricted category should be created")
            .category_id;
    let root_role = RoleService::get(
        runner.context(),
        site_id,
        Reference::Slug(Cow::Borrowed("root")),
    )
    .await
    .expect("root role should exist");
    role_permission::ActiveModel {
        role_id: Set(root_role.role_id),
        site_id: Set(site_id),
        resource_type: Set(Resource::Page),
        resource_category_id: Set(Some(category_id)),
        action: Set(Action::View),
        ..Default::default()
    }
    .insert(runner.context().transaction())
    .await
    .expect("root-only view permission should be inserted");
    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            site_id,
            user_id: ADMIN_USER_ID,
            role_id: root_role.role_id,
            assigning_user_id: SYSTEM_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("admin should receive root role");
    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id,
            user_id: ADMIN_USER_ID,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Accepted(SYSTEM_USER_ID),
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("admin should be a site member");
    PermissionCache::invalidate_site(runner.context(), site_id)
        .await
        .expect("permission cache should be invalidated");

    let secret_marker = format!("SECRET_INCLUDE_PAYLOAD_{n}");
    let secret_slug = format!("{private_category}:snippet");
    create_page(
        runner.context(),
        site_id,
        &secret_slug,
        "Secret Snippet",
        &secret_marker,
        SYSTEM_USER_ID,
    )
    .await;

    let holder_slug = format!("public-holder-{n}");
    let holder_id = create_page(
        runner.context(),
        site_id,
        &holder_slug,
        "Public Holder",
        &format!("Public prefix.\n\n[[include {secret_slug}]]"),
        SYSTEM_USER_ID,
    )
    .await;

    let leaky_sentinel = format!("<p>LEAKED_{secret_marker}</p>");
    attach_stored_sentinel(
        &runner,
        site_id,
        holder_id,
        &leaky_sentinel,
        Duration::seconds(5),
    )
    .await;

    runner.set_request_context(RequestContext {
        site_id: Some(site_id),
        ..Default::default()
    });
    let anon_html = found_body(run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": holder_slug, "extra": ""},
            "locales": ["en"],
        }),
    ));
    assert!(
        !anon_html.contains(&secret_marker),
        "anonymous viewer must never receive leaky stored body for restricted include: {anon_html}",
    );

    let admin_session = SessionService::create(
        runner.context(),
        CreateSession {
            user_id: ADMIN_USER_ID,
            ip_address: common::IP_ADDRESS,
            user_agent: String::from("cold article fast path integration test"),
            restricted: false,
        },
    )
    .await
    .expect("admin session should be created");
    let admin_html = found_body(run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": admin_session,
            "route": {"slug": holder_slug, "extra": ""},
            "locales": ["en"],
        }),
    ));
    assert!(
        !admin_html.contains(&secret_marker),
        "include resolution remains anonymous even for an authorized viewer: {admin_html}",
    );

    runner.teardown().await;
}

#[tokio::test]
async fn stored_body_fast_path_resolves_nested_cross_site_includes_at_the_callsite() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let root_site_id = create_open_site(runner.context(), "cross-root", n).await;
    let source_site_id = create_open_site(runner.context(), "cross-source", n).await;
    let source_site = SiteService::get(runner.context(), Reference::Id(source_site_id))
        .await
        .expect("source site should load");
    let source_slug = source_site.slug;

    let child_slug = format!("component:shared-child-{n}");
    let dynamic_marker = format!("CALLSITE_DYNAMIC_INCLUDE_{n}");
    create_page(
        runner.context(),
        root_site_id,
        &child_slug,
        "Callsite Child",
        &format!("[[module LoggedOut]]\n{dynamic_marker}\n[[/module]]"),
        SYSTEM_USER_ID,
    )
    .await;
    create_page(
        runner.context(),
        source_site_id,
        &child_slug,
        "Source Child",
        &format!("SOURCE_STATIC_CHILD_{n}"),
        SYSTEM_USER_ID,
    )
    .await;

    let wrapper_slug = format!("component:cross-wrapper-{n}");
    create_page(
        runner.context(),
        source_site_id,
        &wrapper_slug,
        "Cross Source Wrapper",
        &format!("[[include {child_slug}]]"),
        SYSTEM_USER_ID,
    )
    .await;

    let article_slug = format!("cross-callsite-{n}");
    let article_id = create_page(
        runner.context(),
        root_site_id,
        &article_slug,
        "Cross Callsite Article",
        &format!("[[include :{source_slug}:{wrapper_slug}]]"),
        SYSTEM_USER_ID,
    )
    .await;

    let sentinel = format!("<p>CROSS_CALLSITE_SENTINEL_{n}</p>");
    attach_stored_sentinel(
        &runner,
        root_site_id,
        article_id,
        &sentinel,
        Duration::seconds(5),
    )
    .await;

    runner.set_request_context(RequestContext {
        site_id: Some(root_site_id),
        ..Default::default()
    });
    let html = found_body(run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": root_site_id,
            "session_token": null,
            "route": {"slug": article_slug, "extra": ""},
            "locales": ["en"],
        }),
    ));
    assert!(
        html.contains(&dynamic_marker),
        "nested unqualified includes in a cross-site source must be analyzed at the original callsite: {html}",
    );
    assert!(
        !html.contains(&sentinel),
        "the target-site child must not make a dynamic callsite include look static: {html}",
    );

    runner.teardown().await;
}

#[tokio::test]
async fn listpages_created_by_sql_filter_matches_normalized_name_and_slug() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id = create_open_site(runner.context(), "author-sql", n).await;

    let username = format!("Staff.Author{n}");
    let user = UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: username.clone(),
            email: format!("cold-author-{n}@example.test"),
            locales: vec![String::from("en")],
            password: String::from("correct-horse-battery-staple-99"),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("test author should be created");

    let target_slug = format!("author-target-{n}");
    create_page(
        runner.context(),
        site_id,
        &target_slug,
        &format!("Target By {username}"),
        "Authored content.",
        user.user_id,
    )
    .await;

    let other_slug = format!("author-other-{n}");
    create_page(
        runner.context(),
        site_id,
        &other_slug,
        "Other Author Page",
        "System content.",
        SYSTEM_USER_ID,
    )
    .await;

    let hub_slug = format!("author-hub-{n}");
    create_page(
        runner.context(),
        site_id,
        &hub_slug,
        "Author Hub",
        "[[module ListPages created_by=\"=\" range=\"others\" separate=\"no\"]]\nITEM=%%fullname%%\n[[/module]]",
        user.user_id,
    )
    .await;

    runner.set_request_context(RequestContext {
        site_id: Some(site_id),
        ..Default::default()
    });
    let hub_html = found_body(run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": hub_slug, "extra": ""},
            "locales": ["en"],
        }),
    ));
    assert!(
        hub_html.contains(&format!("ITEM={target_slug}")),
        "SQL-filtered ListPages created_by=\"=\" must match pages by the same author: {hub_html}",
    );
    assert!(
        !hub_html.contains(&format!("ITEM={other_slug}")),
        "SQL-filtered ListPages created_by=\"=\" must exclude other authors: {hub_html}",
    );

    runner.teardown().await;
}
