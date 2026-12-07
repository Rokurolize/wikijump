/*
 * tests/page/metadata_overrides.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::*;

async fn overrides_for_test_revision(
    runner: &TestRunner,
    revision_id: i64,
) -> (Option<String>, Option<String>) {
    let revision = PageRevisionTable::find_by_id(revision_id)
        .one(runner.context().transaction())
        .await
        .expect("override revision query should succeed")
        .expect("override revision should exist");
    (revision.override_title, revision.override_description)
}

async fn edit_overrides_test_page(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    last_revision_id: i64,
    wikitext: &str,
) -> deepwell::services::page::EditPageOutput {
    set_mutation_request_context(
        runner,
        ADMIN_USER_ID,
        site_id,
        Reference::Slug(Cow::Owned(slug.to_owned())),
    );
    let lease =
        common::acquire_page_edit_lease(runner, site_id, &json!(slug), ADMIN_USER_ID)
            .await;
    run_endpoint!(
        runner,
        page_edit,
        json!({
            "lease": lease,
            "site_id": site_id,
            "page": slug,
            "last_revision_id": last_revision_id,
            "revision_comments": "edit metadata override fixture",
            "user_id": ADMIN_USER_ID,
            "wikitext": wikitext,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("metadata override fixture edit should create a revision")
}

#[tokio::test]
async fn metadata_overrides_revision_lifecycle_and_rollback() {
    const SLUG: &str = "fixture-metadata-overrides-lifecycle";
    const ALPHA_SOURCE: &str = "Visible body.\n[[module Overrides title=\"Listing Title Alpha\" description=\"Alpha description.\"]]\n";
    const BETA_SOURCE: &str = "Visible body.\n[[module Description]]\nBeta **description** text.\n[[/module]]\n";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;

    let created = create_listpages_test_page(
        &mut runner,
        site_id,
        SLUG,
        "Canonical Override Lifecycle",
        "Visible body.",
    )
    .await;
    assert_eq!(
        overrides_for_test_revision(&runner, created).await,
        (None, None)
    );

    let alpha =
        edit_overrides_test_page(&mut runner, site_id, SLUG, created, ALPHA_SOURCE).await;
    assert_eq!(
        overrides_for_test_revision(&runner, alpha.revision_id).await,
        (
            Some("Listing Title Alpha".to_owned()),
            Some("Alpha description.".to_owned()),
        ),
    );
    let alpha_html = load_listpages_test_compiled_html(&runner, site_id, SLUG).await;
    assert!(alpha_html.contains("Visible body."), "{alpha_html}");
    assert!(!alpha_html.contains("Listing Title Alpha"), "{alpha_html}");
    assert!(!alpha_html.contains("Alpha description"), "{alpha_html}");
    assert!(!alpha_html.contains("[[module Overrides"), "{alpha_html}");

    let beta = edit_overrides_test_page(
        &mut runner,
        site_id,
        SLUG,
        alpha.revision_id,
        BETA_SOURCE,
    )
    .await;
    assert_eq!(
        overrides_for_test_revision(&runner, beta.revision_id).await,
        (None, Some("Beta description text.".to_owned())),
    );

    set_mutation_request_context(
        &mut runner,
        ADMIN_USER_ID,
        site_id,
        Reference::Slug(Cow::Borrowed(SLUG)),
    );
    let rolled_back = run_endpoint!(
        runner,
        page_rollback,
        json!({
            "site_id": site_id,
            "page": SLUG,
            "last_revision_id": beta.revision_id,
            "revision_number": 1,
            "revision_comments": "rollback metadata override fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("metadata override rollback should create a revision");
    assert_eq!(
        overrides_for_test_revision(&runner, rolled_back.revision_id).await,
        (
            Some("Listing Title Alpha".to_owned()),
            Some("Alpha description.".to_owned()),
        ),
    );

    let removed = edit_overrides_test_page(
        &mut runner,
        site_id,
        SLUG,
        rolled_back.revision_id,
        "Visible body.",
    )
    .await;
    assert_eq!(
        overrides_for_test_revision(&runner, removed.revision_id).await,
        (None, None),
    );
}

#[tokio::test]
async fn listpages_and_article_view_consume_metadata_overrides() {
    const TARGET_SLUG: &str = "fixture-metadata-overrides-target";
    const HOLDER_SLUG: &str = "fixture-metadata-overrides-listing";
    const TAG: &str = "verification-metadata-overrides";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;

    let target_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        TARGET_SLUG,
        "Canonical Target Title",
        "Fallback summary body.\n[[module Overrides title=\"Listing **Override** [Title]\" description=\"Override **description** text.\"]]\n",
    )
    .await;
    set_listpages_test_tags(&mut runner, site_id, TARGET_SLUG, target_revision, &[TAG])
        .await;
    let target_page_for_tags = run_endpoint!(
        runner,
        page_get,
        json!({"site_id": site_id, "page": TARGET_SLUG}),
    )
    .expect("metadata override target should exist before meta-tag setup");
    run_endpoint!(
        runner,
        page_meta_tag_set,
        json!({
            "site_id": site_id,
            "page_id": target_page_for_tags.page_id,
            "name": "description",
            "content": "mutable site description",
            "all_pages": true,
        }),
    );

    create_listpages_test_page(
        &mut runner,
        site_id,
        HOLDER_SLUG,
        "Metadata Override Listing",
        &format!(
            "[[module ListPages name=\"{TARGET_SLUG}\" tags=\"+{TAG}\" separate=\"no\" wrapper=\"no\"]]\n%%title%%|%%title_linked%%|%%description%%|%%summary%%\n[[/module]]"
        ),
    )
    .await;

    let html = load_listpages_test_compiled_html(&runner, site_id, HOLDER_SLUG).await;
    assert!(html.contains("Listing **Override** [Title]"), "{html}");
    assert!(html.contains("Override **description** text."), "{html}");
    assert!(html.contains("Fallback summary body."), "{html}");
    assert!(!html.contains("Canonical Target Title"), "{html}");

    let article = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": TARGET_SLUG, "extra": ""},
            "locales": ["en-US", "en"],
        }),
    );
    let GetArticleViewOutput {
        page: GetPageViewOutput::Found { meta_tags, .. },
        ..
    } = article
    else {
        panic!("override target should produce a Found article view");
    };
    assert_eq!(
        meta_tags
            .iter()
            .filter(|tag| tag.name == "description")
            .map(|tag| tag.content.as_str())
            .collect::<Vec<_>>(),
        vec!["Override **description** text."],
    );

    let target_page = run_endpoint!(
        runner,
        page_get,
        json!({"site_id": site_id, "page": TARGET_SLUG}),
    )
    .expect("metadata override target should exist");
    let edited = edit_overrides_test_page(
        &mut runner,
        site_id,
        TARGET_SLUG,
        target_page.revision_id,
        "Fallback summary body.\n[[module Overrides title=\"Edited **Override** [Title]\" description=\"Edited **override** description.\"]]\n",
    )
    .await;
    assert!(edited.revision_id > target_page.revision_id);
    let holder_page = run_endpoint!(
        runner,
        page_get,
        json!({"site_id": site_id, "page": HOLDER_SLUG}),
    )
    .expect("metadata override listing holder should exist");
    run_endpoint!(
        runner,
        page_rerender,
        json!({
            "site_id": site_id,
            "category_id": holder_page.page_category_id,
            "page_id": holder_page.page_id,
        }),
    );

    let edited_html =
        load_listpages_test_compiled_html(&runner, site_id, HOLDER_SLUG).await;
    assert!(
        edited_html.contains("Edited **Override** [Title]"),
        "{edited_html}"
    );
    assert!(
        edited_html.contains("Edited **override** description."),
        "{edited_html}",
    );
    assert!(
        !edited_html.contains("Listing **Override** [Title]"),
        "{edited_html}"
    );
    assert!(
        !edited_html.contains("Override **description** text."),
        "{edited_html}",
    );

    edit_overrides_test_page(
        &mut runner,
        site_id,
        TARGET_SLUG,
        edited.revision_id,
        "Fallback summary body.",
    )
    .await;
    run_endpoint!(
        runner,
        page_rerender,
        json!({
            "site_id": site_id,
            "category_id": holder_page.page_category_id,
            "page_id": holder_page.page_id,
        }),
    );
    let removed_html =
        load_listpages_test_compiled_html(&runner, site_id, HOLDER_SLUG).await;
    assert!(
        removed_html.contains("Canonical Target Title"),
        "{removed_html}"
    );
    assert!(
        removed_html.contains("Fallback summary body."),
        "{removed_html}"
    );
    assert!(
        !removed_html.contains("Edited **Override** [Title]"),
        "{removed_html}"
    );
    assert!(
        !removed_html.contains("Edited **override** description."),
        "{removed_html}",
    );
}

#[tokio::test]
async fn quoted_module_close_does_not_swallow_override_content() {
    const SLUG: &str = "fixture-metadata-overrides-quoted-close";
    const SOURCE: &str = "Before paragraph.\n[[module Overrides title=\"Quoted Close Title\" description=\"Quoted close description.\"]]\nMiddle paragraph that must remain visible.\n> [[/module]]\nTrailing text after quoted close.";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;
    let revision = create_listpages_test_page(
        &mut runner,
        site_id,
        SLUG,
        "Quoted Close Canonical",
        SOURCE,
    )
    .await;

    assert_eq!(
        overrides_for_test_revision(&runner, revision).await,
        (
            Some("Quoted Close Title".to_owned()),
            Some("Quoted close description.".to_owned()),
        ),
    );

    let html = load_listpages_test_compiled_html(&runner, site_id, SLUG).await;
    assert!(html.contains("Before paragraph."), "{html}");
    assert!(
        html.contains("Middle paragraph that must remain visible."),
        "{html}"
    );
    assert!(html.contains("Trailing text after quoted close."), "{html}");
    assert!(!html.contains("[[module Overrides"), "{html}");

    let article = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": SLUG, "extra": ""},
            "locales": ["en-US", "en"],
        }),
    );
    let GetArticleViewOutput {
        page: GetPageViewOutput::Found { meta_tags, .. },
        ..
    } = article
    else {
        panic!("quoted-close override page should produce a Found article view");
    };
    assert_eq!(
        meta_tags
            .iter()
            .filter(|tag| tag.name == "description")
            .map(|tag| tag.content.as_str())
            .collect::<Vec<_>>(),
        vec!["Quoted close description."],
    );
}

#[tokio::test]
async fn malformed_metadata_override_modules_fail_closed() {
    const SLUG: &str = "fixture-metadata-overrides-malformed";
    const SOURCE: &str = "Visible body.\n[[module Overrides title=bare description=\"Unsafe hidden value\"]]\n";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;
    let revision = create_listpages_test_page(
        &mut runner,
        site_id,
        SLUG,
        "Malformed Override Target",
        SOURCE,
    )
    .await;

    assert_eq!(
        overrides_for_test_revision(&runner, revision).await,
        (None, None)
    );
    let html = load_listpages_test_compiled_html(&runner, site_id, SLUG).await;
    assert!(html.contains("Visible body."), "{html}");
    assert!(!html.contains("Unsafe hidden value"), "{html}");

    runner.set_request_context(RequestContext {
        site_id: Some(site_id),
        ..Default::default()
    });
    let syntax_only = run_endpoint!(
        runner,
        wikidot_page_preview,
        json!({
            "site_id": site_id,
            "title": "metadata override syntax-only preview",
            "wikitext": "[[module Overrides title=\"Syntax-only hidden value\"]]",
            "syntax_only": true,
        }),
    );
    assert!(
        syntax_only
            .body
            .contains("[[module Overrides title=&quot;Syntax-only hidden value&quot;]]"),
        "{}",
        syntax_only.body,
    );
}
