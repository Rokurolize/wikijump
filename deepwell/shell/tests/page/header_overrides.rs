/*
 * tests/page/header_overrides.rs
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

async fn header_overrides_for_test_revision(
    runner: &TestRunner,
    revision_id: i64,
) -> (Option<String>, Option<String>) {
    let revision = PageRevisionTable::find_by_id(revision_id)
        .one(runner.context().transaction())
        .await
        .expect("header override revision query should succeed")
        .expect("header override revision should exist");
    (revision.override_header_main, revision.override_header_sub)
}

async fn edit_header_test_page(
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
            "revision_comments": "edit header override fixture",
            "user_id": ADMIN_USER_ID,
            "wikitext": wikitext,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("header override fixture edit should create a revision")
}

#[tokio::test]
async fn header_module_revision_lifecycle_and_rollback() {
    const SLUG: &str = "fixture-header-overrides-lifecycle";
    const ALPHA_SOURCE: &str = "Visible body.\n[[module Header main=\"SCP Foundation\" sub=\"Secure, Contain, Protect\"]]\n";
    const BETA_SOURCE: &str = "Visible body.\n[[module Header sub=\"Only sub\"]]\n";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;

    let created = create_listpages_test_page(
        &mut runner,
        site_id,
        SLUG,
        "Canonical Header Lifecycle",
        "Visible body.",
    )
    .await;
    assert_eq!(
        header_overrides_for_test_revision(&runner, created).await,
        (None, None)
    );

    let alpha =
        edit_header_test_page(&mut runner, site_id, SLUG, created, ALPHA_SOURCE).await;
    assert_eq!(
        header_overrides_for_test_revision(&runner, alpha.revision_id).await,
        (
            Some("SCP Foundation".to_owned()),
            Some("Secure, Contain, Protect".to_owned()),
        ),
    );
    let alpha_html = load_listpages_test_compiled_html(&runner, site_id, SLUG).await;
    assert!(alpha_html.contains("Visible body."), "{alpha_html}");
    assert!(!alpha_html.contains("SCP Foundation"), "{alpha_html}");
    assert!(
        !alpha_html.contains("Secure, Contain, Protect"),
        "{alpha_html}"
    );
    assert!(!alpha_html.contains("[[module Header"), "{alpha_html}");

    let beta =
        edit_header_test_page(&mut runner, site_id, SLUG, alpha.revision_id, BETA_SOURCE)
            .await;
    assert_eq!(
        header_overrides_for_test_revision(&runner, beta.revision_id).await,
        (None, Some("Only sub".to_owned())),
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
            "revision_comments": "rollback header override fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("header override rollback should create a revision");
    assert_eq!(
        header_overrides_for_test_revision(&runner, rolled_back.revision_id).await,
        (
            Some("SCP Foundation".to_owned()),
            Some("Secure, Contain, Protect".to_owned()),
        ),
    );

    let removed = edit_header_test_page(
        &mut runner,
        site_id,
        SLUG,
        rolled_back.revision_id,
        "Visible body.",
    )
    .await;
    assert_eq!(
        header_overrides_for_test_revision(&runner, removed.revision_id).await,
        (None, None),
    );
}

#[tokio::test]
async fn header_module_article_view_exposes_override_on_target_page_only() {
    const TARGET_SLUG: &str = "fixture-header-overrides-target";
    const SIBLING_SLUG: &str = "fixture-header-overrides-sibling";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;

    create_listpages_test_page(
        &mut runner,
        site_id,
        TARGET_SLUG,
        "Target",
        "Body.\n[[module Header main=\"Page Main\" sub=\"Page Sub\"]]\n",
    )
    .await;
    create_listpages_test_page(
        &mut runner,
        site_id,
        SIBLING_SLUG,
        "Sibling",
        "Sibling body.",
    )
    .await;

    let target = run_endpoint!(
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
        page: GetPageViewOutput::Found { page_revision, .. },
        ..
    } = target
    else {
        panic!("target should produce a Found article view");
    };
    assert_eq!(
        page_revision.override_header_main.as_deref(),
        Some("Page Main")
    );
    assert_eq!(
        page_revision.override_header_sub.as_deref(),
        Some("Page Sub")
    );

    let sibling = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": SIBLING_SLUG, "extra": ""},
            "locales": ["en-US", "en"],
        }),
    );
    let GetArticleViewOutput {
        page:
            GetPageViewOutput::Found {
                page_revision: sibling_revision,
                ..
            },
        ..
    } = sibling
    else {
        panic!("sibling should produce a Found article view");
    };
    assert_eq!(sibling_revision.override_header_main, None);
    assert_eq!(sibling_revision.override_header_sub, None);
}

#[tokio::test]
async fn malformed_header_module_fails_closed() {
    const SLUG: &str = "fixture-header-overrides-malformed";
    const SOURCE: &str =
        "Visible body.\n[[module Header main=bare sub=\"Unsafe hidden value\"]]\n";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;
    let revision = create_listpages_test_page(
        &mut runner,
        site_id,
        SLUG,
        "Malformed Header Target",
        SOURCE,
    )
    .await;

    assert_eq!(
        header_overrides_for_test_revision(&runner, revision).await,
        (None, None)
    );
    let html = load_listpages_test_compiled_html(&runner, site_id, SLUG).await;
    assert!(html.contains("Visible body."), "{html}");
    assert!(!html.contains("Unsafe hidden value"), "{html}");
}
