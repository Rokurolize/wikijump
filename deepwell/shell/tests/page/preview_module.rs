/*
 * tests/page/preview_module.rs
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

async fn preview_for_test_revision(
    runner: &TestRunner,
    revision_id: i64,
) -> Option<String> {
    PageRevisionTable::find_by_id(revision_id)
        .one(runner.context().transaction())
        .await
        .expect("preview revision query should succeed")
        .expect("preview revision should exist")
        .preview
}

async fn edit_preview_test_page(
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
            "revision_comments": "edit Preview module fixture",
            "user_id": ADMIN_USER_ID,
            "wikitext": wikitext,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("Preview module fixture edit should create a revision")
}

#[tokio::test]
async fn preview_module_revision_lifecycle_and_rollback() {
    const SLUG: &str = "fixture-preview-module-lifecycle";
    const ALPHA_SOURCE: &str =
        "Visible body.\n[[module Preview]]\nAlpha **beta** & gamma.\n[[/module]]\n";
    const BETA_SOURCE: &str =
        "Visible body.\n[[module Preview]]\nBeta replacement preview.\n[[/module]]\n";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;

    let created = create_listpages_test_page(
        &mut runner,
        site_id,
        SLUG,
        "Preview Module Lifecycle",
        "Visible body.",
    )
    .await;
    assert_eq!(preview_for_test_revision(&runner, created).await, None);

    let alpha =
        edit_preview_test_page(&mut runner, site_id, SLUG, created, ALPHA_SOURCE).await;
    assert_eq!(
        preview_for_test_revision(&runner, alpha.revision_id)
            .await
            .as_deref(),
        Some("Alpha beta & gamma."),
    );
    let alpha_html = load_listpages_test_compiled_html(&runner, site_id, SLUG).await;
    assert!(alpha_html.contains("Visible body."), "{alpha_html}");
    assert!(!alpha_html.contains("Alpha beta"), "{alpha_html}");
    assert!(!alpha_html.contains("[[module Preview"), "{alpha_html}");

    let beta = edit_preview_test_page(
        &mut runner,
        site_id,
        SLUG,
        alpha.revision_id,
        BETA_SOURCE,
    )
    .await;
    assert_eq!(
        preview_for_test_revision(&runner, beta.revision_id)
            .await
            .as_deref(),
        Some("Beta replacement preview."),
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
            "revision_comments": "rollback Preview module fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("Preview module rollback should create a revision");
    assert_eq!(
        preview_for_test_revision(&runner, rolled_back.revision_id)
            .await
            .as_deref(),
        Some("Alpha beta & gamma."),
    );

    let removed = edit_preview_test_page(
        &mut runner,
        site_id,
        SLUG,
        rolled_back.revision_id,
        "Visible body.",
    )
    .await;
    assert_eq!(
        preview_for_test_revision(&runner, removed.revision_id).await,
        None
    );
}

#[tokio::test]
async fn listpages_prefers_stored_preview_and_keeps_fallback() {
    const TARGET_PREFIX: &str = "fixture-preview-target";
    const STORED_SLUG: &str = "fixture-preview-target-stored";
    const FALLBACK_SLUG: &str = "fixture-preview-target-fallback";
    const HOLDER_SLUG: &str = "fixture-preview-module-listing";
    const TAG: &str = "verification-preview-module";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;

    let stored_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        STORED_SLUG,
        "Preview Stored Target",
        "Fallback body text must not lead.\n[[module Preview]]\nStored **preview** plaintext for listings.\n[[/module]]\n",
    )
    .await;
    set_listpages_test_tags(&mut runner, site_id, STORED_SLUG, stored_revision, &[TAG])
        .await;
    let fallback_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        FALLBACK_SLUG,
        "Preview Fallback Target",
        "Fallback target plaintext.",
    )
    .await;
    set_listpages_test_tags(
        &mut runner,
        site_id,
        FALLBACK_SLUG,
        fallback_revision,
        &[TAG],
    )
    .await;

    create_listpages_test_page(
        &mut runner,
        site_id,
        HOLDER_SLUG,
        "Preview Module Listing",
        &format!(
            "[[module ListPages name=\"{TARGET_PREFIX}-*\" tags=\"+{TAG}\" order=\"name\" separate=\"no\" wrapper=\"no\"]]\n%%fullname%%|%%preview%%|%%preview(20)%%\n[[/module]]"
        ),
    )
    .await;

    let html = load_listpages_test_compiled_html(&runner, site_id, HOLDER_SLUG).await;
    assert!(html.contains("fixture-preview-target-stored|"), "{html}");
    assert!(
        html.contains("Stored preview plaintext for listings."),
        "{html}"
    );
    assert!(html.contains("Stored preview..."), "{html}");
    assert!(
        !html.contains("Fallback body text must not lead."),
        "{html}"
    );
    assert!(html.contains("fixture-preview-target-fallback|"), "{html}");
    assert!(html.contains("Fallback target plaintext."), "{html}");
    assert!(html.contains("Fallback target..."), "{html}");

    let stored_page = run_endpoint!(
        runner,
        page_get,
        json!({"site_id": site_id, "page": STORED_SLUG}),
    )
    .expect("stored Preview target should exist");
    let edited = edit_preview_test_page(
        &mut runner,
        site_id,
        STORED_SLUG,
        stored_page.revision_id,
        "Fallback body text must not lead.\n[[module Preview]]\nEdited stored preview text.\n[[/module]]\n",
    )
    .await;
    assert!(edited.revision_id > stored_page.revision_id);
    let holder_page = run_endpoint!(
        runner,
        page_get,
        json!({"site_id": site_id, "page": HOLDER_SLUG}),
    )
    .expect("Preview listing holder should exist");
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
        edited_html.contains("fixture-preview-target-stored|"),
        "{edited_html}"
    );
    assert!(
        edited_html.contains("Edited stored preview text."),
        "{edited_html}"
    );
    assert!(edited_html.contains("Edited stored..."), "{edited_html}");
    assert!(
        !edited_html.contains("Stored preview plaintext for listings."),
        "{edited_html}",
    );
}
