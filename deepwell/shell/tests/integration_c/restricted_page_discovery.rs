/*
 * tests/integration_c/restricted_page_discovery.rs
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

use crate::common::{IP_ADDRESS, TestRunner};
use cuid2::cuid;
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::services::page::CreatePage;
use deepwell::services::recommendation::RecommendedPage;
use deepwell::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::{
    GetRolePermissionsInput, RoleService, UpdateRolePermissionsInput,
};
use deepwell::services::search::SearchResult;
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::{
    CategoryService, PageService, PermissionService, RequestContext,
};
use deepwell::types::{Action, Permission, Reference, Resource, UserType};
use ftml::layout::Layout;
use sea_orm::{ConnectionTrait, Statement};
use serde_json::json;

const RESTRICTED_POLICIES: [&str; 3] = ["author-or-staff", "members-only", "staff-only"];

fn act_as(runner: &mut TestRunner, user_id: Option<i64>) {
    runner.set_request_context(RequestContext {
        session: None,
        user_id,
        site_id: None,
        page_reference: None,
    });
}

async fn create_site(runner: &mut TestRunner, token: &str, access_policy: &str) -> i64 {
    act_as(runner, Some(ADMIN_USER_ID));
    run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("discovery-{token}"),
            "name": format!("Discovery {token}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": null,
            "license": "cc0",
            "locale": "en",
            "ip_address": IP_ADDRESS,
            "access_policy": access_policy,
        }),
    )
    .site_id
}

async fn create_user(runner: &TestRunner, token: &str, label: &str) -> i64 {
    UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("{label} {token}"),
            email: format!("{label}-{token}@example.com"),
            locales: vec![String::from("en")],
            password: String::from("password-fixture"),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .expect("fixture user should be created")
    .user_id
}

async fn join_site(runner: &TestRunner, site_id: i64, user_id: i64) {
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
        IP_ADDRESS,
    )
    .await
    .expect("fixture user should join the site");
}

async fn create_page(
    runner: &TestRunner,
    site_id: i64,
    author: i64,
    slug: &str,
    title: &str,
    wikitext: &str,
) -> i64 {
    let tags = ["euclid", "statue"];
    create_tagged_page(runner, site_id, author, slug, title, wikitext, &tags).await
}

async fn create_tagged_page(
    runner: &TestRunner,
    site_id: i64,
    author: i64,
    slug: &str,
    title: &str,
    wikitext: &str,
    tags: &[&str],
) -> i64 {
    PageService::create(
        runner.context(),
        CreatePage {
            site_id,
            wikitext: wikitext.to_owned(),
            title: title.to_owned(),
            alt_title: None,
            secondary_title: None,
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            slug: slug.to_owned(),
            layout: Some(Layout::Wikidot),
            revision_comments: String::from("create discovery fixture"),
            user_id: author,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .expect("fixture page should be created")
    .page_id
}

async fn set_visibility(runner: &TestRunner, site_id: i64, page_id: i64, policy: &str) {
    run_endpoint!(
        runner,
        page_set_visibility_policy,
        json!({
            "site_id": site_id,
            "page_id": page_id,
            "visibility_policy": policy,
            "user_id": ADMIN_USER_ID,
            "ip_address": IP_ADDRESS,
        }),
    );
}

/// Leaves viewing the category to administrators and to the authors of its pages.
async fn close_category(runner: &TestRunner, site_id: i64, slug: &str) {
    let ctx = runner.context();
    let category_id = CategoryService::get_or_create(ctx, site_id, slug)
        .await
        .expect("fixture category should exist")
        .category_id;
    // A role can hold only what its parent holds, and the first two are ancestors.
    for name in ["root", "admin", "page-author"] {
        let role = RoleService::get(ctx, site_id, name.into())
            .await
            .expect("baseline role should exist");
        let mut new_permissions = PermissionService::get_permissions_for_role(
            ctx,
            GetRolePermissionsInput {
                site_id,
                role_reference: Reference::Id(role.role_id),
                human_readable_categories: false,
            },
        )
        .await
        .expect("role permissions should load");
        new_permissions.push(Permission {
            resource_type: Resource::Page,
            resource_category: Some(Reference::Id(category_id)),
            action: Action::View,
        });
        PermissionService::update_permissions_for_role(
            ctx,
            UpdateRolePermissionsInput {
                site_id,
                role_reference: Reference::Id(role.role_id),
                expected_role_revision: role.revision,
                new_permissions,
                cascade_removals: false,
                updating_user_id: SYSTEM_USER_ID,
                ip_address: IP_ADDRESS,
            },
        )
        .await
        .expect("fixture permissions should be stored");
    }
}

async fn restrict_source(runner: &TestRunner, site_id: i64, page_id: i64) {
    run_endpoint!(
        runner,
        page_set_restrictions,
        json!({
            "site_id": site_id,
            "page_id": page_id,
            "source_restricted": true,
            "history_restricted": false,
            "user_id": ADMIN_USER_ID,
            "ip_address": IP_ADDRESS,
        }),
    );
}

async fn upvote(runner: &TestRunner, page_id: i64, user_id: i64) {
    let transaction = runner.context().transaction();
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "INSERT INTO page_vote (from_wikidot, page_id, user_id, value) VALUES (false, $1, $2, 1)",
            [page_id.into(), user_id.into()],
        ))
        .await
        .expect("fixture vote should be stored");
}

async fn attribute_page(runner: &TestRunner, site_id: i64, page_id: i64, author: i64) {
    run_endpoint!(
        runner,
        page_attribution_update,
        json!({
            "site_id": site_id,
            "page": page_id,
            "updated_by": ADMIN_USER_ID,
            "attributions": [{
                "user_id": author,
                "metadata": {
                    "attribution_type": "author",
                    "attribution_date": "2026-12-31",
                },
            }],
        }),
    );
}

/// Creates one public page plus one page per restricted visibility policy.
async fn create_pages_per_policy(
    runner: &TestRunner,
    site_id: i64,
    token: &str,
    author: i64,
) {
    for policy in ["default"].into_iter().chain(RESTRICTED_POLICIES) {
        let slug = format!("{token}-{policy}");
        let page_id =
            create_page(runner, site_id, author, &slug, &slug, "ordinary text").await;
        attribute_page(runner, site_id, page_id, author).await;
        if policy != "default" {
            set_visibility(runner, site_id, page_id, policy).await;
        }
    }
}

struct Viewers {
    author: i64,
    member: i64,
    outsider: i64,
}

impl Viewers {
    async fn create(runner: &TestRunner, site_id: i64, token: &str) -> Self {
        let author = create_user(runner, token, "author").await;
        let member = create_user(runner, token, "member").await;
        let outsider = create_user(runner, token, "outsider").await;
        join_site(runner, site_id, author).await;
        join_site(runner, site_id, member).await;
        Viewers {
            author,
            member,
            outsider,
        }
    }

    fn expected_policies(&self) -> [(Option<i64>, &'static [&'static str]); 5] {
        [
            (None, &["default"]),
            (Some(self.outsider), &["default"]),
            (Some(self.member), &["default", "members-only"]),
            (
                Some(self.author),
                &["author-or-staff", "default", "members-only"],
            ),
            (
                Some(ADMIN_USER_ID),
                &["author-or-staff", "default", "members-only", "staff-only"],
            ),
        ]
    }
}

fn expected_slugs(token: &str, policies: &[&str]) -> Vec<String> {
    policies
        .iter()
        .map(|policy| format!("{token}-{policy}"))
        .collect()
}

fn sorted(slugs: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut slugs = slugs.into_iter().collect::<Vec<_>>();
    slugs.sort();
    slugs
}

async fn similar(runner: &TestRunner, site_id: i64, page_id: i64) -> Vec<String> {
    let pages: Vec<RecommendedPage> = run_endpoint!(
        runner,
        page_recommendations_similar,
        json!({"site_id": site_id, "page_id": page_id}),
    );
    sorted(pages.into_iter().map(|page| page.slug))
}

async fn recommended(runner: &TestRunner, site_id: i64, user_id: i64) -> Vec<String> {
    let pages: Vec<RecommendedPage> = run_endpoint!(
        runner,
        page_recommendations_for_user,
        json!({"site_id": site_id, "user_id": user_id}),
    );
    sorted(pages.into_iter().map(|page| page.slug))
}

async fn search(runner: &TestRunner, site_id: i64, query: &str) -> Vec<SearchResult> {
    run_endpoint!(
        runner,
        wikidot_search_site,
        json!({"site_id": site_id, "query": query}),
    )
    .results
}

async fn suggestions(
    runner: &TestRunner,
    site_id: i64,
    kind: &str,
    query: &str,
) -> Vec<String> {
    sorted(
        run_endpoint!(
            runner,
            autocomplete_query,
            json!({"site_id": site_id, "kind": kind, "query": query}),
        )
        .suggestions
        .into_iter()
        .map(|suggestion| suggestion.value),
    )
}

#[tokio::test]
async fn similar_pages_follow_the_viewers_page_access() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    let viewers = Viewers::create(&runner, site_id, &token).await;
    let seed =
        create_page(&runner, site_id, viewers.author, "seed", "Seed", "seed").await;
    create_pages_per_policy(&runner, site_id, &token, viewers.author).await;

    for (viewer, policies) in viewers.expected_policies() {
        act_as(&mut runner, viewer);
        assert_eq!(
            similar(&runner, site_id, seed).await,
            expected_slugs(&token, policies),
            "viewer {viewer:?}",
        );
    }

    act_as(&mut runner, Some(ADMIN_USER_ID));
    set_visibility(&runner, site_id, seed, "staff-only").await;
    act_as(&mut runner, None);
    assert!(
        similar(&runner, site_id, seed).await.is_empty(),
        "a closed page must not disclose its tags through similar pages",
    );
}

#[tokio::test]
async fn similar_pages_are_empty_for_outsiders_of_a_private_site() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "private").await;
    let member = create_user(&runner, &token, "member").await;
    join_site(&runner, site_id, member).await;
    let seed = create_page(&runner, site_id, ADMIN_USER_ID, "seed", "Seed", "seed").await;
    create_page(&runner, site_id, ADMIN_USER_ID, "other", "Other", "other").await;

    act_as(&mut runner, Some(member));
    assert_eq!(similar(&runner, site_id, seed).await, ["other"]);
    act_as(&mut runner, None);
    assert!(similar(&runner, site_id, seed).await.is_empty());
}

#[tokio::test]
async fn personal_recommendations_follow_the_viewers_page_access() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    let viewers = Viewers::create(&runner, site_id, &token).await;
    let liked =
        create_page(&runner, site_id, ADMIN_USER_ID, "liked", "Liked", "liked").await;
    create_pages_per_policy(&runner, site_id, &token, ADMIN_USER_ID).await;
    upvote(&runner, liked, viewers.outsider).await;
    upvote(&runner, liked, viewers.member).await;

    act_as(&mut runner, Some(viewers.outsider));
    assert_eq!(
        recommended(&runner, site_id, viewers.outsider).await,
        expected_slugs(&token, &["default"]),
    );
    act_as(&mut runner, Some(viewers.member));
    assert_eq!(
        recommended(&runner, site_id, viewers.member).await,
        expected_slugs(&token, &["default", "members-only"]),
    );
    act_as(&mut runner, Some(ADMIN_USER_ID));
    assert_eq!(
        recommended(&runner, site_id, viewers.outsider).await,
        expected_slugs(
            &token,
            &["author-or-staff", "default", "members-only", "staff-only"],
        ),
        "an administrator sees the pages open to an administrator",
    );
}

#[tokio::test]
async fn page_search_follows_visibility_policies() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    let viewers = Viewers::create(&runner, site_id, &token).await;
    create_pages_per_policy(&runner, site_id, &token, viewers.author).await;

    for (viewer, policies) in viewers.expected_policies() {
        act_as(&mut runner, viewer);
        let found = search(&runner, site_id, "ordinary").await;
        assert_eq!(
            sorted(found.into_iter().map(|result| result.slug)),
            expected_slugs(&token, policies),
            "viewer {viewer:?}",
        );
    }
}

#[tokio::test]
async fn page_search_keeps_restricted_sources_closed() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    let closed = create_page(
        &runner,
        site_id,
        ADMIN_USER_ID,
        "vault",
        "Lantern Vault",
        "[!-- passphrase marigold --] visible lantern text",
    )
    .await;
    create_page(
        &runner,
        site_id,
        ADMIN_USER_ID,
        "garden",
        "Garden",
        "an open lantern page",
    )
    .await;
    restrict_source(&runner, site_id, closed).await;

    let staff = search(&runner, site_id, "marigold").await;
    assert_eq!(staff.len(), 1);
    assert!(staff[0].snippet.contains("passphrase"));

    act_as(&mut runner, None);
    for query in ["marigold", "mari*ld", "\"passphrase marigold\""] {
        let leaked = search(&runner, site_id, query).await;
        assert!(leaked.is_empty(), "{query} disclosed {leaked:?}");
    }

    let by_title = search(&runner, site_id, "vault").await;
    assert_eq!(by_title.len(), 1);
    assert_eq!(by_title[0].slug, "vault");
    assert_eq!(by_title[0].snippet, "");

    let excluded = search(&runner, site_id, "vault -marigold").await;
    assert_eq!(
        excluded.len(),
        1,
        "an exclusion must not test the closed source: {excluded:?}",
    );

    let lanterns = search(&runner, site_id, "lantern").await;
    let garden = lanterns
        .iter()
        .find(|result| result.slug == "garden")
        .expect("the open page should match");
    assert!(garden.snippet.contains("open"));
    let vault = lanterns
        .iter()
        .find(|result| result.slug == "vault")
        .expect("the closed page should match by its title");
    assert_eq!(vault.snippet, "");
}

#[tokio::test]
async fn page_search_term_dropping_ignores_closed_pages() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    create_page(&runner, site_id, ADMIN_USER_ID, "garden", "Garden", "roses").await;
    let staff_only = create_page(
        &runner,
        site_id,
        ADMIN_USER_ID,
        "staff",
        "Staff",
        "zeppelin",
    )
    .await;
    let closed = create_page(
        &runner,
        site_id,
        ADMIN_USER_ID,
        "vault",
        "Vault",
        "quicksilver",
    )
    .await;
    set_visibility(&runner, site_id, staff_only, "staff-only").await;
    restrict_source(&runner, site_id, closed).await;

    act_as(&mut runner, None);
    let slugs = |results: Vec<SearchResult>| {
        results
            .into_iter()
            .map(|result| result.slug)
            .collect::<Vec<_>>()
    };
    let baseline = slugs(search(&runner, site_id, "garden absentword").await);
    for hidden in ["zeppelin", "quicksilver"] {
        assert_eq!(
            slugs(search(&runner, site_id, &format!("garden {hidden}")).await),
            baseline,
            "{hidden} must look like a word no page contains",
        );
    }
}

#[tokio::test]
async fn tag_search_follows_visibility_policies() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    let viewers = Viewers::create(&runner, site_id, &token).await;
    create_pages_per_policy(&runner, site_id, &token, viewers.author).await;

    for (viewer, policies) in viewers.expected_policies() {
        act_as(&mut runner, viewer);
        let found = run_endpoint!(
            runner,
            site_tag_search,
            json!({"site_id": site_id, "query": "+euclid"}),
        );
        assert_eq!(found.total, policies.len(), "viewer {viewer:?}");
        assert_eq!(
            sorted(found.pages.into_iter().map(|page| page.slug)),
            expected_slugs(&token, policies),
            "viewer {viewer:?}",
        );
    }
}

#[tokio::test]
async fn page_autocomplete_follows_visibility_policies() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    let viewers = Viewers::create(&runner, site_id, &token).await;
    create_pages_per_policy(&runner, site_id, &token, viewers.author).await;

    for (viewer, policies) in viewers.expected_policies() {
        act_as(&mut runner, viewer);
        assert_eq!(
            suggestions(&runner, site_id, "pages", &token).await,
            expected_slugs(&token, policies),
            "viewer {viewer:?}",
        );
    }
}

#[tokio::test]
async fn category_autocomplete_is_empty_for_outsiders_of_a_private_site() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "private").await;
    let viewers = Viewers::create(&runner, site_id, &token).await;
    create_page(
        &runner,
        site_id,
        ADMIN_USER_ID,
        "dossier:one",
        "Dossier",
        "text",
    )
    .await;

    for (viewer, expected) in [
        (Some(viewers.member), vec!["dossier"]),
        (Some(viewers.outsider), vec![]),
        (None, vec![]),
    ] {
        act_as(&mut runner, viewer);
        assert_eq!(
            suggestions(&runner, site_id, "categories", "doss").await,
            expected,
            "viewer {viewer:?}",
        );
    }
}

#[tokio::test]
async fn page_search_term_dropping_ignores_closed_categories() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    let viewers = Viewers::create(&runner, site_id, &token).await;
    let admin = ADMIN_USER_ID;
    create_page(&runner, site_id, admin, "garden", "Garden", "roses").await;
    let slug = "secret:airship";
    let airship = create_page(&runner, site_id, admin, slug, "Airship", "zeppelin").await;
    attribute_page(&runner, site_id, airship, viewers.author).await;
    close_category(&runner, site_id, "secret").await;

    let found = async |runner: &TestRunner, query: &str| {
        search(runner, site_id, query)
            .await
            .into_iter()
            .map(|result| result.slug)
            .collect::<Vec<_>>()
    };
    // The required word finds the garden, and a further word narrows the search
    // only when some page contains it. "backwards" stands only in the source of the
    // `_admin` page that every site starts with.
    for viewer in [None, Some(viewers.outsider), Some(viewers.member)] {
        act_as(&mut runner, viewer);
        assert!(found(&runner, "zeppelin").await.is_empty(), "{viewer:?}");
        for word in ["absentword", "zeppelin", "backwards"] {
            assert_eq!(
                found(&runner, &format!("+roses {word}")).await,
                ["garden"],
                "{word} must look like a word no page contains to {viewer:?}",
            );
        }
    }
    act_as(&mut runner, Some(admin));
    assert!(found(&runner, "+roses backwards").await.is_empty());
    act_as(&mut runner, Some(viewers.author));
    assert_eq!(found(&runner, "zeppelin").await, ["secret:airship"]);
    assert!(found(&runner, "+roses zeppelin").await.is_empty());
}

#[tokio::test]
async fn tag_and_category_autocomplete_ignore_closed_pages() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    let viewers = Viewers::create(&runner, site_id, &token).await;
    for (slug, tag) in [
        ("zq-open:one", "zq-open"),
        ("zq-staff:one", "zq-staff"),
        ("zq-closed:one", "zq-closed"),
        ("zq-closed:two", "zq-shared"),
        ("zq-open:two", "zq-shared"),
    ] {
        let page_id = create_tagged_page(
            &runner,
            site_id,
            ADMIN_USER_ID,
            slug,
            slug,
            "text",
            &[tag],
        )
        .await;
        if tag == "zq-staff" {
            set_visibility(&runner, site_id, page_id, "staff-only").await;
        }
        if tag == "zq-closed" {
            attribute_page(&runner, site_id, page_id, viewers.author).await;
        }
    }
    for slug in ["zq-empty", "zq-vacant"] {
        CategoryService::get_or_create(runner.context(), site_id, slug)
            .await
            .expect("fixture category should be created");
    }
    close_category(&runner, site_id, "zq-closed").await;
    close_category(&runner, site_id, "zq-vacant").await;

    let public = (
        ["zq-open", "zq-shared"].as_slice(),
        ["zq-empty", "zq-open"].as_slice(),
    );
    for (viewer, (tags, categories)) in [
        (None, public),
        (Some(viewers.outsider), public),
        (Some(viewers.member), public),
        (
            Some(viewers.author),
            (
                ["zq-closed", "zq-open", "zq-shared"].as_slice(),
                ["zq-closed", "zq-empty", "zq-open"].as_slice(),
            ),
        ),
        (
            Some(ADMIN_USER_ID),
            (
                ["zq-closed", "zq-open", "zq-shared", "zq-staff"].as_slice(),
                ["zq-closed", "zq-empty", "zq-open", "zq-staff", "zq-vacant"].as_slice(),
            ),
        ),
    ] {
        act_as(&mut runner, viewer);
        assert_eq!(
            suggestions(&runner, site_id, "tags", "zq").await,
            tags,
            "tags for {viewer:?}",
        );
        assert_eq!(
            suggestions(&runner, site_id, "categories", "zq").await,
            categories,
            "categories for {viewer:?}",
        );
    }
}
