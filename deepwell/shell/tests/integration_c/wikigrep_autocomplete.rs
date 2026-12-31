use crate::common::{IP_ADDRESS, TestRunner};
use cuid2::cuid;
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::services::page::CreatePage;
use deepwell::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::wikigrep::WikigrepOutput;
use deepwell::services::{PageService, RequestContext};
use deepwell::types::UserType;
use ftml::layout::Layout;
use serde_json::{Value as JsonValue, json};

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
    let site_id = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": format!("grep-{access_policy}-{token}"),
            "name": format!("Grep {token}"),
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
    .site_id;
    site_id
}

async fn create_page(
    runner: &TestRunner,
    site_id: i64,
    slug: &str,
    wikitext: &str,
    tags: &[&str],
) -> i64 {
    PageService::create(
        runner.context(),
        CreatePage {
            site_id,
            wikitext: wikitext.to_owned(),
            title: format!("Title of {slug}"),
            alt_title: None,
            secondary_title: None,
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            slug: slug.to_owned(),
            layout: Some(Layout::Wikidot),
            revision_comments: String::from("create wikigrep fixture"),
            user_id: ADMIN_USER_ID,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .expect("fixture page should be created")
    .page_id
}

async fn grep(
    runner: &TestRunner,
    site_id: i64,
    pattern: &str,
    options: JsonValue,
) -> WikigrepOutput {
    let mut params = json!({"site_id": site_id, "pattern": pattern});
    params
        .as_object_mut()
        .unwrap()
        .extend(options.as_object().unwrap().clone());
    run_endpoint!(runner, wikigrep_search, params)
}

fn slugs(output: &WikigrepOutput) -> Vec<&str> {
    output
        .results
        .iter()
        .map(|page| page.slug.as_str())
        .collect()
}

async fn suggestions(
    runner: &TestRunner,
    site_id: i64,
    kind: &str,
    query: &str,
) -> Vec<String> {
    run_endpoint!(
        runner,
        autocomplete_query,
        json!({"site_id": site_id, "kind": kind, "query": query}),
    )
    .suggestions
    .into_iter()
    .map(|suggestion| suggestion.value)
    .collect()
}

#[tokio::test]
async fn wikigrep_reads_current_sources_and_applies_its_filters() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    let source = format!("before\nThe {token} statue\nafter");
    create_page(
        &runner,
        site_id,
        "grep-main",
        &source,
        &["euclid", "statue"],
    )
    .await;
    create_page(&runner, site_id, "theme:grep", &source, &["theme"]).await;
    create_page(&runner, site_id, "_hidden:grep", &source, &[]).await;
    create_page(&runner, site_id, "grep-other", "nothing here", &["euclid"]).await;

    act_as(&mut runner, None);
    let pattern = token.to_uppercase();
    let found = grep(&runner, site_id, &pattern, json!({"context_lines": 1})).await;
    assert_eq!(slugs(&found), ["grep-main", "theme:grep"]);
    assert_eq!(found.total_matches, 2);
    let page = &found.results[0];
    assert_eq!(page.category, "_default");
    assert_eq!(page.title, "Title of grep-main");
    assert_eq!(page.matches[0].line_number, 2);
    assert_eq!(page.matches[0].before_context, ["before"]);
    assert_eq!(page.matches[0].after_context, ["after"]);

    for (options, expected) in [
        (json!({"case_sensitive": true}), vec![]),
        (json!({"categories": ["Theme"]}), vec!["theme:grep"]),
        (json!({"tags": ["Euclid"]}), vec!["grep-main"]),
        (
            json!({"tags": ["euclid", "theme"]}),
            vec!["grep-main", "theme:grep"],
        ),
        (
            json!({"include_hidden_categories": true}),
            vec!["_hidden:grep", "grep-main", "theme:grep"],
        ),
    ] {
        let output = grep(&runner, site_id, &pattern, options.clone()).await;
        assert_eq!(slugs(&output), expected, "{options}");
    }
}

#[tokio::test]
async fn wikigrep_hides_sources_the_viewer_cannot_read() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    let restricted = create_page(&runner, site_id, "grep-restricted", &token, &[]).await;
    let staff_only = create_page(&runner, site_id, "grep-staff", &token, &[]).await;
    create_page(&runner, site_id, "grep-visible", &token, &[]).await;
    run_endpoint!(
        runner,
        page_set_restrictions,
        json!({
            "site_id": site_id,
            "page_id": restricted,
            "source_restricted": true,
            "history_restricted": false,
            "user_id": ADMIN_USER_ID,
            "ip_address": IP_ADDRESS,
        }),
    );
    run_endpoint!(
        runner,
        page_set_visibility_policy,
        json!({
            "site_id": site_id,
            "page_id": staff_only,
            "visibility_policy": "staff-only",
            "user_id": ADMIN_USER_ID,
            "ip_address": IP_ADDRESS,
        }),
    );

    let staff = grep(&runner, site_id, &token, json!({})).await;
    assert_eq!(
        slugs(&staff),
        ["grep-restricted", "grep-staff", "grep-visible"]
    );

    act_as(&mut runner, None);
    let anonymous = grep(&runner, site_id, &token, json!({})).await;
    assert_eq!(slugs(&anonymous), ["grep-visible"]);
    assert_eq!(anonymous.total_matches, 1);
}

#[tokio::test]
async fn private_sites_give_outsiders_no_sources_members_or_tags() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "private").await;
    create_page(&runner, site_id, "grep-private", &token, &["statue"]).await;
    assert_eq!(
        suggestions(&runner, site_id, "tags", "sta").await,
        ["statue"]
    );

    act_as(&mut runner, None);
    assert_eq!(
        grep(&runner, site_id, &token, json!({}))
            .await
            .pages_scanned,
        0
    );
    for kind in ["members", "tags"] {
        assert!(suggestions(&runner, site_id, kind, "a").await.is_empty());
    }
}

#[tokio::test]
async fn autocomplete_suggests_members_and_tags_shortest_first() {
    let mut runner = TestRunner::setup().await;
    let token = cuid();
    let site_id = create_site(&mut runner, &token, "open").await;
    create_page(&runner, site_id, "tagged-one", "one", &["stat", "statue"]).await;
    create_page(&runner, site_id, "tagged-two", "two", &["statue", "euclid"]).await;
    let member = UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Grepper {token}"),
            email: format!("grepper-{token}@example.com"),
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
    .expect("fixture member should be created");
    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id,
            user_id: member.user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::SelfJoined,
            },
            created_by: SYSTEM_USER_ID,
        },
        IP_ADDRESS,
    )
    .await
    .expect("fixture member should join the site");

    act_as(&mut runner, None);
    assert_eq!(
        suggestions(&runner, site_id, "tags", "STA").await,
        ["stat", "statue"],
    );
    assert!(
        suggestions(&runner, site_id, "tags", "keter")
            .await
            .is_empty()
    );
    assert_eq!(
        suggestions(&runner, site_id, "members", &format!("grepper-{token}")).await,
        [member.slug],
    );
}
