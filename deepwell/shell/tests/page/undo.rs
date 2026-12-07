/*
 * tests/page/undo.rs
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

async fn create_undo_fixture(
    runner: &mut TestRunner,
    label: &str,
) -> (i64, deepwell::services::page::CreatePageOutput) {
    let site = run_endpoint!(runner, site_get, json!({"site": "scpaiueouiuiuiui"}))
        .expect("editable authoring site should exist")
        .site;
    let slug = format!("undo-{label}-{}", cuid());
    set_mutation_request_context(
        runner,
        ADMIN_USER_ID,
        site.site_id,
        Reference::Slug(Cow::Owned(slug.clone())),
    );
    let page = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site.site_id,
            "wikitext": "start\nmiddle old\nend\n",
            "title": "Undo fixture",
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "create undo fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    (site.site_id, page)
}

async fn edit_wikitext(
    runner: &TestRunner,
    site_id: i64,
    page_id: i64,
    last_revision_id: i64,
    wikitext: &str,
) -> deepwell::services::page::EditPageOutput {
    let lease =
        common::acquire_page_edit_lease(runner, site_id, &json!(page_id), ADMIN_USER_ID)
            .await;
    run_endpoint!(
        runner,
        page_edit,
        json!({
            "lease": lease,
            "site_id": site_id,
            "page": page_id,
            "last_revision_id": last_revision_id,
            "revision_comments": "edit undo fixture",
            "user_id": ADMIN_USER_ID,
            "wikitext": wikitext,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("fixture edit should create a revision")
}

async fn revision_wikitext(
    runner: &TestRunner,
    site_id: i64,
    page_id: i64,
    revision_number: i32,
) -> serde_json::Value {
    let revision = run_endpoint!(
        runner,
        page_revision_get,
        json!({
            "site_id": site_id,
            "page_id": page_id,
            "revision_number": revision_number,
            "details": {"wikitext": true},
        }),
    )
    .expect("revision should exist");
    serde_json::to_value(revision).expect("revision serializes")
}

#[tokio::test]
async fn page_undo_reverses_target_revision_and_preserves_nonoverlapping_later_edits() {
    let mut runner = TestRunner::setup().await;
    let (site_id, page) = create_undo_fixture(&mut runner, "clean").await;
    let first = edit_wikitext(
        &runner,
        site_id,
        page.page_id,
        page.revision_id,
        "start\nmiddle new\nend\n",
    )
    .await;
    let second = edit_wikitext(
        &runner,
        site_id,
        page.page_id,
        first.revision_id,
        "start\nmiddle new\nend\nlater\n",
    )
    .await;

    let undo = run_endpoint!(
        runner,
        page_undo,
        json!({
            "site_id": site_id,
            "page": page.page_id,
            "last_revision_id": second.revision_id,
            "revision_number": 1,
            "revision_comments": "undo middle edit",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("clean undo should create a revision");
    assert!(undo.revision_id > second.revision_id);

    let revision = revision_wikitext(&runner, site_id, page.page_id, 3).await;
    assert_eq!(revision["revision_type"], "undo");
    assert_eq!(revision["wikitext"], "start\nmiddle old\nend\nlater\n");
    let page_output = run_endpoint!(
        runner,
        page_get,
        json!({"site_id": site_id, "page": page.page_id}),
    );
    assert_eq!(
        page_output
            .expect("fixture page should exist")
            .revision_type,
        PageRevisionType::Undo
    );
}

#[tokio::test]
async fn page_undo_rejects_conflicting_or_creation_revisions() {
    let mut runner = TestRunner::setup().await;
    let (site_id, page) = create_undo_fixture(&mut runner, "conflict").await;
    let first = edit_wikitext(
        &runner,
        site_id,
        page.page_id,
        page.revision_id,
        "start\nmiddle new\nend\n",
    )
    .await;
    let second = edit_wikitext(
        &runner,
        site_id,
        page.page_id,
        first.revision_id,
        "start\nmiddle newer\nend\n",
    )
    .await;

    for revision_number in [0, 1] {
        let error = run_endpoint_err!(
            runner,
            page_undo,
            json!({
                "site_id": site_id,
                "page": page.page_id,
                "last_revision_id": second.revision_id,
                "revision_number": revision_number,
                "revision_comments": "conflicting undo",
                "user_id": ADMIN_USER_ID,
                "ip_address": common::IP_ADDRESS,
            }),
        );
        assert_contains_error!(error, ErrorType::PageUndoConflict);
    }

    set_mutation_request_context(
        &mut runner,
        UNKNOWN_USER_ID,
        site_id,
        Reference::Id(page.page_id),
    );
    let error = run_endpoint_err!(
        runner,
        page_undo,
        json!({
            "site_id": site_id,
            "page": page.page_id,
            "last_revision_id": second.revision_id,
            "revision_number": 1,
            "revision_comments": "denied undo",
            "user_id": UNKNOWN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);
}

async fn edit_title(
    runner: &TestRunner,
    site_id: i64,
    page_id: i64,
    last_revision_id: i64,
    title: &str,
) -> deepwell::services::page::EditPageOutput {
    let lease =
        common::acquire_page_edit_lease(runner, site_id, &json!(page_id), ADMIN_USER_ID)
            .await;
    run_endpoint!(
        runner,
        page_edit,
        json!({
            "lease": lease,
            "site_id": site_id,
            "page": page_id,
            "last_revision_id": last_revision_id,
            "revision_comments": "change undo fixture title",
            "user_id": ADMIN_USER_ID,
            "title": title,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("fixture title edit should create a revision")
}

#[tokio::test]
async fn page_undo_reverts_target_scalar_changes_and_rejects_later_scalar_conflicts() {
    let mut runner = TestRunner::setup().await;
    let (site_id, page) = create_undo_fixture(&mut runner, "scalar").await;
    let lease = common::acquire_page_edit_lease(
        &runner,
        site_id,
        &json!(page.page_id),
        ADMIN_USER_ID,
    )
    .await;
    let first = run_endpoint!(
        runner,
        page_edit,
        json!({
            "lease": lease,
            "site_id": site_id,
            "page": page.page_id,
            "last_revision_id": page.revision_id,
            "revision_comments": "change scalar fixture fields",
            "user_id": ADMIN_USER_ID,
            "wikitext": "start\nmiddle new\nend\n",
            "title": "Changed title",
            "alt_title": "Changed alt title",
            "tags": ["alpha", "beta"],
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("scalar fixture edit should create a revision");
    let second = edit_wikitext(
        &runner,
        site_id,
        page.page_id,
        first.revision_id,
        "start\nmiddle new\nend\nlater\n",
    )
    .await;

    run_endpoint!(
        runner,
        page_undo,
        json!({
            "site_id": site_id,
            "page": page.page_id,
            "last_revision_id": second.revision_id,
            "revision_number": 1,
            "revision_comments": "undo scalar and middle edits",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("clean scalar undo should create a revision");

    let page_output = run_endpoint!(
        runner,
        page_get,
        json!({"site_id": site_id, "page": page.page_id, "details": {"wikitext": true}}),
    )
    .expect("scalar fixture page should exist");
    assert_eq!(page_output.title, "Undo fixture");
    assert_eq!(page_output.alt_title, None);
    assert!(page_output.tags.is_empty());
    assert_eq!(
        page_output.wikitext.as_deref(),
        Some("start\nmiddle old\nend\nlater\n")
    );

    let (conflict_site_id, conflict_page) =
        create_undo_fixture(&mut runner, "scalar-conflict").await;
    assert_eq!(conflict_site_id, site_id);
    let first = edit_title(
        &runner,
        site_id,
        conflict_page.page_id,
        conflict_page.revision_id,
        "Target title",
    )
    .await;
    let second = edit_title(
        &runner,
        site_id,
        conflict_page.page_id,
        first.revision_id,
        "Later title",
    )
    .await;
    let error = run_endpoint_err!(
        runner,
        page_undo,
        json!({
            "site_id": site_id,
            "page": conflict_page.page_id,
            "last_revision_id": second.revision_id,
            "revision_number": 1,
            "revision_comments": "conflicting scalar undo",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(error, ErrorType::PageUndoConflict);
}
