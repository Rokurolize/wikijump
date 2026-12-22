/*
 * tests/integration_c/template.rs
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
use deepwell::constants::ADMIN_USER_ID;
use deepwell::services::RequestContext;
use deepwell::services::forum_post::CreateForumPost;
use deepwell::services::page::{CreatePageOutput, GetPageOutput};
use deepwell::services::view::GetPageViewOutput;
use deepwell::services::{ForumPostService, ForumThreadService, PageService};
use deepwell::types::Reference;
use serde_json::json;
use std::borrow::Cow;

fn set_page_actor(runner: &mut TestRunner, site_id: i64, slug: &str) {
    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: Some(Reference::Slug(Cow::Owned(slug.to_owned()))),
    });
}

async fn test_site_id(runner: &TestRunner) -> i64 {
    run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site
        .site_id
}

async fn create_page_with_fields(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    title: &str,
    wikitext: &str,
    tags: &[&str],
) -> CreatePageOutput {
    set_page_actor(runner, site_id, slug);
    let output = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": wikitext,
            "title": title,
            "alt_title": null,
            "slug": slug,
            "tags": tags,
            "layout": "wikidot",
            "revision_comments": "category template contract fixture",
            "user_id": ADMIN_USER_ID,
            "bypass_filter": true,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        output.parser_errors.is_empty(),
        "unexpected parser errors on {slug} (source {} bytes): {:?}",
        wikitext.len(),
        output.parser_errors,
    );
    output
}

async fn create_page(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    wikitext: &str,
) -> CreatePageOutput {
    create_page_with_fields(runner, site_id, slug, slug, wikitext, &[]).await
}

async fn get_page(runner: &TestRunner, site_id: i64, slug: &str) -> GetPageOutput {
    run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": site_id,
            "page": slug,
            "details": {
                "wikitext": true,
                "compiled_html": true,
            },
        }),
    )
    .expect("fixture page should exist")
}

fn compiled_html(page: &GetPageOutput) -> &str {
    page.compiled_body_html
        .as_deref()
        .expect("compiled HTML should be requested")
}

fn assert_in_order(haystack: &str, expected: &[&str]) {
    let mut start = 0;
    for needle in expected {
        let offset = haystack[start..].find(needle).unwrap_or_else(|| {
            panic!("missing marker {needle:?} in compiled HTML:\n{haystack}")
        });
        start += offset + needle.len();
    }
}

async fn rerender_page(
    runner: &mut TestRunner,
    site_id: i64,
    category_id: i64,
    page_id: i64,
    slug: &str,
) {
    set_page_actor(runner, site_id, slug);
    run_endpoint!(
        runner,
        page_rerender,
        json!({
            "site_id": site_id,
            "category_id": category_id,
            "page_id": page_id,
        }),
    );
}

#[tokio::test]
async fn exact_category_templates_wrap_render_input_but_not_stored_source() {
    const ROOT_PAGE: &str = "template-contract-root-page";
    const NAMED_WITHOUT_TEMPLATE: &str = "template-contract-plain:page";
    const NAMED_TEMPLATE: &str = "template-contract-exact:_template";
    const NAMED_PAGE: &str = "template-contract-exact:page";

    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;

    let global_template = create_page(
        &mut runner,
        site_id,
        "_template",
        "GLOBAL_BEFORE\n%%content%%\nGLOBAL_AFTER",
    )
    .await;
    let root = create_page(&mut runner, site_id, ROOT_PAGE, "ROOT_BODY").await;
    let plain =
        create_page(&mut runner, site_id, NAMED_WITHOUT_TEMPLATE, "PLAIN_BODY").await;
    let category_template = create_page(
        &mut runner,
        site_id,
        NAMED_TEMPLATE,
        "CATEGORY_V1_BEFORE\n%%content%%\nCATEGORY_V1_AFTER",
    )
    .await;
    let named = create_page(&mut runner, site_id, NAMED_PAGE, "NAMED_BODY").await;

    let root_page = get_page(&runner, site_id, ROOT_PAGE).await;
    assert_eq!(root_page.page_id, root.page_id);
    assert_eq!(root_page.wikitext.as_deref(), Some("ROOT_BODY"));
    assert_in_order(
        compiled_html(&root_page),
        &["GLOBAL_BEFORE", "ROOT_BODY", "GLOBAL_AFTER"],
    );

    let plain_page = get_page(&runner, site_id, NAMED_WITHOUT_TEMPLATE).await;
    assert_eq!(plain_page.page_id, plain.page_id);
    assert_eq!(plain_page.wikitext.as_deref(), Some("PLAIN_BODY"));
    assert!(compiled_html(&plain_page).contains("PLAIN_BODY"));
    assert!(!compiled_html(&plain_page).contains("GLOBAL_BEFORE"));

    let named_page = get_page(&runner, site_id, NAMED_PAGE).await;
    assert_eq!(named_page.page_id, named.page_id);
    assert_eq!(named_page.wikitext.as_deref(), Some("NAMED_BODY"));
    assert_in_order(
        compiled_html(&named_page),
        &["CATEGORY_V1_BEFORE", "NAMED_BODY", "CATEGORY_V1_AFTER"],
    );
    assert!(!compiled_html(&named_page).contains("GLOBAL_BEFORE"));

    let global_template_page = get_page(&runner, site_id, "_template").await;
    assert_eq!(global_template_page.page_id, global_template.page_id);
    assert_eq!(
        global_template_page.wikitext.as_deref(),
        Some("GLOBAL_BEFORE\n%%content%%\nGLOBAL_AFTER"),
    );
    assert!(!compiled_html(&global_template_page).contains("ROOT_BODY"));

    let category_template_page = get_page(&runner, site_id, NAMED_TEMPLATE).await;
    assert_eq!(category_template_page.page_id, category_template.page_id);
    assert_eq!(
        category_template_page.wikitext.as_deref(),
        Some("CATEGORY_V1_BEFORE\n%%content%%\nCATEGORY_V1_AFTER"),
    );
    assert!(!compiled_html(&category_template_page).contains("GLOBAL_BEFORE"));
}

#[tokio::test]
async fn template_edit_and_deletion_change_existing_page_on_rerender() {
    const TEMPLATE: &str = "template-contract-update:_template";
    const PAGE: &str = "template-contract-update:page";

    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    let template = create_page(
        &mut runner,
        site_id,
        TEMPLATE,
        "CATEGORY_V1_BEFORE\n%%content%%\nCATEGORY_V1_AFTER",
    )
    .await;
    let page = create_page(&mut runner, site_id, PAGE, "UNCHANGED_BODY").await;

    set_page_actor(&mut runner, site_id, TEMPLATE);
    let edit_lease_2 = common::acquire_page_edit_lease(
        &runner,
        site_id,
        &serde_json::json!(TEMPLATE),
        ADMIN_USER_ID,
    )
    .await;
    let edited = run_endpoint!(
        runner,
        page_edit,
        json!({
            "lease": edit_lease_2,
            "site_id": site_id,
            "page": TEMPLATE,
            "last_revision_id": template.revision_id,
            "revision_comments": "update category template contract fixture",
            "user_id": ADMIN_USER_ID,
            "wikitext": "CATEGORY_V2_BEFORE\n%%content%%\nCATEGORY_V2_AFTER",
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("template edit should create a revision");

    let page_before_rerender = get_page(&runner, site_id, PAGE).await;
    rerender_page(
        &mut runner,
        site_id,
        page_before_rerender.page_category_id,
        page.page_id,
        PAGE,
    )
    .await;
    let page_after_edit = get_page(&runner, site_id, PAGE).await;
    assert_eq!(page_after_edit.wikitext.as_deref(), Some("UNCHANGED_BODY"));
    assert_in_order(
        compiled_html(&page_after_edit),
        &["CATEGORY_V2_BEFORE", "UNCHANGED_BODY", "CATEGORY_V2_AFTER"],
    );
    assert!(!compiled_html(&page_after_edit).contains("CATEGORY_V1_BEFORE"));

    set_page_actor(&mut runner, site_id, TEMPLATE);
    run_endpoint!(
        runner,
        page_delete,
        json!({
            "site_id": site_id,
            "page": TEMPLATE,
            "last_revision_id": edited.revision_id,
            "revision_comments": "delete category template contract fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    rerender_page(
        &mut runner,
        site_id,
        page_after_edit.page_category_id,
        page.page_id,
        PAGE,
    )
    .await;
    let page_after_delete = get_page(&runner, site_id, PAGE).await;
    assert_eq!(
        page_after_delete.wikitext.as_deref(),
        Some("UNCHANGED_BODY")
    );
    assert!(compiled_html(&page_after_delete).contains("UNCHANGED_BODY"));
    assert!(!compiled_html(&page_after_delete).contains("CATEGORY_V2_BEFORE"));
}

#[tokio::test]
async fn category_template_sections_escapes_and_hidden_pages_contract() {
    const TEMPLATE: &str = "template-split-contract:_template";
    const PAGE: &str = "template-split-contract:page";
    const ESCAPED: &str = "template-split-contract:escaped";
    const HIDDEN: &str = "template-split-contract:_secret";

    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    create_page(
        &mut runner,
        site_id,
        TEMPLATE,
        "P=[%%content{1}%%] Q=[%%content{2}%%] R=[%%content{3}%%] RAW=[%%content%%]",
    )
    .await;
    create_page(&mut runner, site_id, PAGE, "AAA\n====\nBBB\n=====\nCCC").await;
    create_page(
        &mut runner,
        site_id,
        ESCAPED,
        "ESC_A\n@@====@@\nESC_B\n==== \nESC_C\n====\nESC_D",
    )
    .await;
    create_page(&mut runner, site_id, HIDDEN, "HIDDEN_BODY").await;

    let page = get_page(&runner, site_id, PAGE).await;
    let html = compiled_html(&page);
    assert_in_order(html, &["P=[AAA]", "Q=[BBB]", "R=[CCC]"]);
    assert!(html.contains("RAW=[AAA"), "{html}");
    assert!(html.contains("CCC]"), "{html}");

    let escaped = get_page(&runner, site_id, ESCAPED).await;
    let escaped_html = compiled_html(&escaped);
    assert_in_order(
        escaped_html,
        &["P=[ESC_A", "ESC_B", "ESC_C] Q=[ESC_D] R=[]"],
    );
    assert!(
        !escaped_html.contains("P=[ESC_A</p><p>ESC_B"),
        "{escaped_html}"
    );
    assert!(!escaped_html.contains("Q=[ESC_B"), "{escaped_html}");

    let hidden = get_page(&runner, site_id, HIDDEN).await;
    let hidden_html = compiled_html(&hidden);
    assert!(hidden_html.contains("HIDDEN_BODY"), "{hidden_html}");
    assert!(!hidden_html.contains("P=["), "{hidden_html}");
}

#[tokio::test]
async fn category_template_default_content_is_excluded_from_rendering() {
    const TEMPLATE: &str = "template-default-render:_template";
    const PAGE: &str = "template-default-render:page";

    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    create_page(
        &mut runner,
        site_id,
        TEMPLATE,
        "WRAP_BEFORE\n%%content%%\nWRAP_AFTER\n====\nDEFAULT_ONLY",
    )
    .await;
    create_page(&mut runner, site_id, PAGE, "PAGE_BODY").await;

    let page = get_page(&runner, site_id, PAGE).await;
    let html = compiled_html(&page);
    assert_in_order(html, &["WRAP_BEFORE", "PAGE_BODY", "WRAP_AFTER"]);
    assert!(!html.contains("DEFAULT_ONLY"), "{html}");
}

#[tokio::test]
async fn category_template_variables_contract() {
    const TEMPLATE: &str = "template-vars-contract:_template";
    const PARENT: &str = "template-vars-contract:parent";
    const TARGET: &str = "template-vars-contract:target";
    const BODY: &str =
        "FIRST PARAGRAPH LINE\n\nSECOND PARAGRAPH\n====\nSECTION_TWO_CONTENT";
    const TEMPLATE_SOURCE: &str = concat!(
        "FULLNAME=[%%fullname%%]|",
        "NAME=[%%name%%]|",
        "CATEGORY=[%%category%%]|",
        "TITLE=[%%title%%]|",
        "TITLE_LINKED=%%title_linked%%|",
        "LINK=%%link%%|",
        "CREATED_AT=%%created_at%%|",
        "CREATED_AT_FMT=%%created_at|%Y%%|",
        "CREATED_BY=[%%created_by%%]|",
        "CREATED_BY_UNIX=[%%created_by_unix%%]|",
        "CREATED_BY_LINKED=%%created_by_linked%%|",
        "UPDATED_AT=%%updated_at%%|",
        "UPDATED_BY=[%%updated_by%%]|",
        "UPDATED_BY_UNIX=[%%updated_by_unix%%]|",
        "UPDATED_BY_LINKED=%%updated_by_linked%%|",
        "COMMENTED_AT=%%commented_at%%|",
        "COMMENTED_BY=[%%commented_by%%]|",
        "COMMENTED_BY_UNIX=[%%commented_by_unix%%]|",
        "COMMENTED_BY_LINKED=%%commented_by_linked%%|",
        "PARENT_NAME=[%%parent_name%%]|",
        "PARENT_CATEGORY=[%%parent_category%%]|",
        "PARENT_FULLNAME=[%%parent_fullname%%]|",
        "PARENT_TITLE=[%%parent_title%%]|",
        "PARENT_TITLE_LINKED=%%parent_title_linked%%|",
        "CONTENT=[%%content%%]|",
        "CONTENT1=[%%content{1}%%]|",
        "CONTENT2=[%%content{2}%%]|",
        "SUMMARY=[%%summary%%]|",
        "FIRST_PARAGRAPH=[%%first_paragraph%%]|",
        "TAGS=[%%tags%%]|",
        "TAGS_LINKED=%%tags_linked%%|",
        "TAGS_LINKED_PFX=%%tags_linked|/custom/%%|",
        "HIDDEN_TAGS=[%%_tags%%]|",
        "HIDDEN_TAGS_LINKED=%%_tags_linked%%|",
        "CHILDREN=[%%children%%]|",
        "COMMENTS=[%%comments%%]|",
        "SIZE=[%%size%%]|",
        "RATING=[%%rating%%]|",
        "RATING_VOTES=[%%rating_votes%%]|",
        "REVISIONS=[%%revisions%%]|",
        "SITE_TITLE=[%%site_title%%]|",
        "SITE_NAME=[%%site_name%%]|",
        "SITE_DOMAIN=[%%site_domain%%]",
    );

    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    create_page(&mut runner, site_id, TEMPLATE, TEMPLATE_SOURCE).await;
    create_page_with_fields(
        &mut runner,
        site_id,
        PARENT,
        "Parent Display Title",
        "PARENT_BODY",
        &[],
    )
    .await;
    create_page_with_fields(
        &mut runner,
        site_id,
        TARGET,
        "Target Display Title",
        BODY,
        &["visible-tag", "_hidden-tag"],
    )
    .await;

    set_page_actor(&mut runner, site_id, TARGET);
    run_endpoint!(
        runner,
        parent_set,
        json!({
            "site_id": site_id,
            "parent": PARENT,
            "child": TARGET,
        }),
    )
    .expect("parent relation should be created");

    let target_model =
        PageService::get(runner.context(), site_id, Reference::from(TARGET))
            .await
            .expect("target page should exist for discussion fixture");
    let thread = ForumThreadService::get_or_create_page_discussion(
        runner.context(),
        &target_model,
        ADMIN_USER_ID,
        "Target discussion",
    )
    .await
    .expect("page discussion thread should be created");
    ForumPostService::create(
        runner.context(),
        CreateForumPost {
            forum_thread_id: thread.forum_thread_id,
            parent_post_id: None,
            user_id: ADMIN_USER_ID,
            title: "Comment".to_owned(),
            wikitext: "COMMENT_BODY".to_owned(),
            comments: "template variable comment fixture".to_owned(),
            from_wikidot: false,
        },
    )
    .await
    .expect("page discussion comment should be created");

    let target_before_rerender = get_page(&runner, site_id, TARGET).await;
    rerender_page(
        &mut runner,
        site_id,
        target_before_rerender.page_category_id,
        target_before_rerender.page_id,
        TARGET,
    )
    .await;
    let target = get_page(&runner, site_id, TARGET).await;
    let html = compiled_html(&target);
    for expected in [
        "FULLNAME=[template-vars-contract:target]|",
        "NAME=[target]|",
        "CATEGORY=[template-vars-contract]|",
        "TITLE=[Target Display Title]|",
    ] {
        assert!(html.contains(expected), "missing {expected:?} in:\n{html}");
    }
    assert!(
        html.contains(r#"href="/template-vars-contract:target""#),
        "{html}"
    );
    assert!(html.contains("Target Display Title"), "{html}");
    assert!(
        html.contains("test.wikidot.com/template-vars-contract:target"),
        "{html}"
    );
    assert!(
        html.contains("CREATED_AT=<span class=\"odate time_"),
        "{html}"
    );
    assert!(
        html.contains("CREATED_AT_FMT=<span class=\"odate time_"),
        "{html}"
    );
    assert!(html.contains("format_%25Y"), "{html}");
    assert!(!html.contains("%%created_"), "{html}");
    assert!(!html.contains("%%updated_"), "{html}");
    assert!(!html.contains("%%commented_"), "{html}");
    assert!(html.contains("CREATED_BY=["), "{html}");
    assert!(!html.contains("CREATED_BY=[]"), "{html}");
    assert!(!html.contains("CREATED_BY_UNIX=[]"), "{html}");
    assert!(
        html.contains("CREATED_BY_LINKED=<span class=\"printuser avatarhover\"><a"),
        "{html}"
    );
    assert!(
        html.contains("UPDATED_BY_LINKED=<span class=\"printuser avatarhover\"><a"),
        "{html}"
    );
    assert!(
        html.contains("COMMENTED_AT=<span class=\"odate time_"),
        "{html}"
    );
    assert!(html.contains("COMMENTED_BY=[Administrator]|"), "{html}");
    assert!(
        html.contains("COMMENTED_BY_UNIX=[administrator]|"),
        "{html}"
    );
    assert!(
        html.contains("COMMENTED_BY_LINKED=<span class=\"printuser avatarhover\"><a"),
        "{html}"
    );
    assert!(html.contains("PARENT_NAME=[parent]|"), "{html}");
    assert!(
        html.contains("PARENT_CATEGORY=[template-vars-contract]|"),
        "{html}"
    );
    assert!(
        html.contains("PARENT_FULLNAME=[template-vars-contract:parent]|"),
        "{html}"
    );
    assert!(
        html.contains("PARENT_TITLE=[Parent Display Title]|"),
        "{html}"
    );
    assert!(html.contains("PARENT_TITLE_LINKED=<a"), "{html}");
    assert!(
        html.contains(r#"href="/template-vars-contract:parent""#),
        "{html}"
    );
    assert!(html.contains("CONTENT1=[FIRST PARAGRAPH LINE"), "{html}");
    assert!(html.contains("CONTENT2=[SECTION_TWO_CONTENT]|"), "{html}");
    assert!(html.contains("SUMMARY=[FIRST PARAGRAPH LINE"), "{html}");
    assert!(
        html.contains("FIRST_PARAGRAPH=[FIRST PARAGRAPH LINE]|"),
        "{html}"
    );
    assert!(html.contains("TAGS=[visible-tag]|"), "{html}");
    assert!(html.contains("TAGS_LINKED=<a"), "{html}");
    assert!(
        html.contains(r#"href="/system:page-tags/tag/visible-tag""#),
        "{html}"
    );
    assert!(html.contains(r#"href="/custom/visible-tag""#), "{html}");
    assert!(html.contains("HIDDEN_TAGS=[_hidden-tag]|"), "{html}");
    assert!(
        html.contains(r#"href="/system:page-tags/tag/_hidden-tag""#),
        "{html}"
    );
    assert!(html.contains("CHILDREN=[0]|"), "{html}");
    assert!(html.contains("COMMENTS=[1]|"), "{html}");
    let expected_size = BODY.chars().count();
    assert!(html.contains(&format!("SIZE=[{expected_size}]|")), "{html}");
    assert!(html.contains("RATING=[0]|"), "{html}");
    assert!(html.contains("RATING_VOTES=[0]|"), "{html}");
    assert!(html.contains("REVISIONS=["), "{html}");
    assert!(!html.contains("REVISIONS=[]"), "{html}");
    assert!(!html.contains("SITE_TITLE=[]"), "{html}");
    assert!(html.contains("SITE_NAME=[test]|"), "{html}");
    assert!(html.contains("SITE_DOMAIN=[test.wikidot.com]"), "{html}");
    assert!(!html.contains("%%"), "{html}");

    let parent_page = get_page(&runner, site_id, PARENT).await;
    rerender_page(
        &mut runner,
        site_id,
        parent_page.page_category_id,
        parent_page.page_id,
        PARENT,
    )
    .await;
    let parent_page = get_page(&runner, site_id, PARENT).await;
    let parent_html = compiled_html(&parent_page);
    assert!(parent_html.contains("CHILDREN=[1]|"), "{parent_html}");
    assert!(parent_html.contains("COMMENTED_BY=[]|"), "{parent_html}");
    assert!(
        parent_html.contains("CREATED_BY=[Administrator]|"),
        "{parent_html}"
    );
    assert!(parent_html.contains("REVISIONS=[1]|"), "{parent_html}");
}

#[tokio::test]
async fn missing_page_blueprint_resolves_404_page_name() {
    const RESERVED_TEMPLATE: &str = "template-404-contract:_404";
    const SLUG: &str = "template-404-contract:a-great-new-page";
    const UNDERSCORE_SLUG: &str = "template-404-contract:under_score-name";

    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    create_page(
        &mut runner,
        site_id,
        RESERVED_TEMPLATE,
        "OOPS [%%404_page_name%%]|[[button edit]]",
    )
    .await;

    for (slug, expected) in [
        (SLUG, "OOPS [A Great New Page]|"),
        (UNDERSCORE_SLUG, "OOPS [Under Score Name]|"),
    ] {
        let output = run_endpoint!(
            runner,
            page_view,
            json!({
                "site_id": site_id,
                "session_token": null,
                "route": { "slug": slug, "extra": "" },
                "locales": ["en-US", "en"],
            }),
        );
        match output {
            GetPageViewOutput::Missing {
                compiled_body_html, ..
            } => {
                assert!(
                    compiled_body_html.contains(expected),
                    "missing {expected:?} in missing-page HTML:\n{compiled_body_html}"
                );
                assert!(!compiled_body_html.contains("%%404_page_name%%"));
            }
            other => panic!("expected missing-page view, got {other:?}"),
        }
    }
}
