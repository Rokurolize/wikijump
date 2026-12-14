/*
 * tests/integration_b/page_milestones.rs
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
use cuid2::cuid;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::services::RequestContext;
use deepwell::services::page::GetPageMilestonesOutput;
use deepwell::types::Reference;
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde_json::json;
use std::borrow::Cow;

fn set_actor(runner: &mut TestRunner, user_id: Option<i64>, site_id: i64) {
    runner.set_request_context(RequestContext {
        user_id,
        site_id: Some(site_id),
        ..Default::default()
    });
}

fn set_page_actor(
    runner: &mut TestRunner,
    user_id: i64,
    site_id: i64,
    page: Reference<'static>,
) {
    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(user_id),
        site_id: Some(site_id),
        page_reference: Some(page),
    });
}

async fn create_page(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    title: &str,
) -> (i64, i64) {
    set_page_actor(
        runner,
        ADMIN_USER_ID,
        site_id,
        Reference::Slug(Cow::Owned(slug.to_owned())),
    );
    let page = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": format!("Milestone fixture for {title}."),
            "title": title,
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "create page milestone fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    (page.page_id, page.revision_id)
}

async fn delete_page(
    runner: &mut TestRunner,
    site_id: i64,
    page_id: i64,
    last_revision_id: i64,
) -> i64 {
    set_page_actor(runner, ADMIN_USER_ID, site_id, Reference::Id(page_id));
    let deleted = run_endpoint!(
        runner,
        page_delete,
        json!({
            "site_id": site_id,
            "page": page_id,
            "last_revision_id": last_revision_id,
            "revision_comments": "delete page milestone fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let deleted =
        serde_json::to_value(deleted).expect("deletion output should serialize");
    deleted["revision_id"]
        .as_i64()
        .expect("deletion output should carry the deletion revision id")
}

async fn restore_page(runner: &mut TestRunner, site_id: i64, page_id: i64) -> i64 {
    set_page_actor(runner, ADMIN_USER_ID, site_id, Reference::Id(page_id));
    let restored = run_endpoint!(
        runner,
        page_restore,
        json!({
            "site_id": site_id,
            "page_id": page_id,
            "revision_comments": "restore page milestone fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let restored =
        serde_json::to_value(restored).expect("restoration output should serialize");
    restored["revision_id"]
        .as_i64()
        .expect("restoration output should carry the resurrection revision id")
}

async fn milestones(
    runner: &mut TestRunner,
    user_id: Option<i64>,
    site_id: i64,
    slug: &str,
    sort: Option<&str>,
) -> Vec<GetPageMilestonesOutput> {
    set_actor(runner, user_id, site_id);
    let mut params = json!({"site_id": site_id, "slug": slug});
    if let Some(sort) = sort {
        params["sort"] = json!(sort);
    }
    run_endpoint!(runner, page_milestones, params)
}

#[tokio::test]
async fn page_milestones_orders_incarnations_by_creation_and_deletion() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site;
    let site_id = site.site_id;
    let slug = format!("fixture-page-milestones-{}", cuid());

    let (first_page_id, first_revision_id) =
        create_page(&mut runner, site_id, &slug, "Milestone First").await;
    delete_page(&mut runner, site_id, first_page_id, first_revision_id).await;
    let (second_page_id, second_revision_id) =
        create_page(&mut runner, site_id, &slug, "Milestone Second").await;
    delete_page(&mut runner, site_id, second_page_id, second_revision_id).await;
    let resurrection_revision_id =
        restore_page(&mut runner, site_id, first_page_id).await;

    let by_creation =
        milestones(&mut runner, Some(ADMIN_USER_ID), site_id, &slug, None).await;
    assert_eq!(
        by_creation
            .iter()
            .map(|milestone| milestone.page_id)
            .collect::<Vec<_>>(),
        vec![first_page_id, second_page_id],
        "creation order must list the older restored incarnation first",
    );
    assert_eq!(by_creation[0].title, "Milestone First");
    assert_eq!(by_creation[1].title, "Milestone Second");
    assert_eq!(
        by_creation[0].latest_revision_id,
        Some(resurrection_revision_id)
    );
    assert!(
        by_creation[0].page_deleted_at.is_none(),
        "the restored incarnation must be live",
    );
    assert!(
        by_creation[1].page_deleted_at.is_some(),
        "the newer incarnation is deleted",
    );
    assert!(
        by_creation[0].page_created_at <= by_creation[1].page_created_at,
        "creation order must be non-decreasing by creation timestamp",
    );
    assert!(
        by_creation
            .iter()
            .all(|milestone| milestone.site_id == site_id),
    );

    let by_deletion = milestones(
        &mut runner,
        Some(ADMIN_USER_ID),
        site_id,
        &slug,
        Some("deletion"),
    )
    .await;
    assert_eq!(
        by_deletion
            .iter()
            .map(|milestone| milestone.page_id)
            .collect::<Vec<_>>(),
        vec![second_page_id, first_page_id],
        "deletion order must list deleted incarnations first and the live one last",
    );
    assert!(
        by_deletion[0].page_deleted_at.is_some(),
        "the deleted incarnation carries its deletion timestamp",
    );
    assert!(
        by_deletion[1].page_deleted_at.is_none(),
        "the live incarnation has no deletion timestamp",
    );
}

#[tokio::test]
async fn page_milestones_hides_deleted_incarnations_without_delete_permission() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site;
    let site_id = site.site_id;
    let slug = format!("fixture-page-milestones-access-{}", cuid());

    let (deleted_page_id, deleted_revision_id) =
        create_page(&mut runner, site_id, &slug, "Milestone Deleted").await;
    delete_page(&mut runner, site_id, deleted_page_id, deleted_revision_id).await;
    let (live_page_id, _) =
        create_page(&mut runner, site_id, &slug, "Milestone Live").await;

    let visible_to_admin =
        milestones(&mut runner, Some(ADMIN_USER_ID), site_id, &slug, None).await;
    assert_eq!(
        visible_to_admin
            .iter()
            .map(|milestone| milestone.page_id)
            .collect::<Vec<_>>(),
        vec![deleted_page_id, live_page_id],
        "administrators may see the deleted incarnation",
    );

    let visible_to_anonymous = milestones(&mut runner, None, site_id, &slug, None).await;
    assert_eq!(
        visible_to_anonymous
            .iter()
            .map(|milestone| milestone.page_id)
            .collect::<Vec<_>>(),
        vec![live_page_id],
        "anonymous callers see only the live incarnation",
    );
    assert!(visible_to_anonymous[0].page_deleted_at.is_none());

    set_page_actor(
        &mut runner,
        ADMIN_USER_ID,
        site_id,
        Reference::Id(live_page_id),
    );
    run_endpoint!(
        runner,
        page_delete,
        json!({
            "site_id": site_id,
            "page": live_page_id,
            "last_revision_id": visible_to_admin[1]
                .latest_revision_id
                .expect("live milestone has a latest revision"),
            "revision_comments": "delete page milestone live fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let visible_to_anonymous = milestones(&mut runner, None, site_id, &slug, None).await;
    assert!(
        visible_to_anonymous.is_empty(),
        "anonymous callers see no milestones once every incarnation is deleted",
    );
}

#[tokio::test]
async fn page_milestones_excludes_foreign_snapshot_pages() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site;
    let site_id = site.site_id;
    let tag = cuid();
    let own_slug = format!("fixture-milestones-own-{tag}");
    let foreign_slug = format!("fixture-milestones-foreign-{tag}");

    let (own_page_id, _) =
        create_page(&mut runner, site_id, &own_slug, "Own Milestone").await;
    let (foreign_page_id, _) =
        create_page(&mut runner, site_id, &foreign_slug, "Foreign Milestone").await;

    let run_id = async |runner: &mut TestRunner, branch: &str, source: &str| {
        runner
            .context()
            .transaction()
            .query_one_raw(Statement::from_string(
                DatabaseBackend::Postgres,
                format!(
                    "INSERT INTO wikidot_corpus_import_run (site_id, source_branch, source_site, manifest_sha256, manifest_row_count, complete_inventory, state, summary) VALUES ({site_id}, '{branch}', '{source}', decode(repeat('00', 32), 'hex'), 1, FALSE, 'done', '{{}}'::jsonb) RETURNING import_run_id",
                ),
            ))
            .await
            .expect("import run fixture should insert")
            .expect("import run should return its ID")
            .try_get::<i64>("", "import_run_id")
            .expect("import run ID should be readable")
    };
    let own_run_id = run_id(&mut runner, "milestone-own-branch", "test").await;
    let foreign_run_id = run_id(
        &mut runner,
        "milestone-foreign-branch",
        "milestone-foreign-site",
    )
    .await;

    let snapshot = async |runner: &mut TestRunner,
                          page_id: i64,
                          branch: &str,
                          source: &str,
                          run: i64| {
        let source_entity_id = uuid::Uuid::new_v4();
        runner
            .context()
            .transaction()
            .execute_raw(Statement::from_string(
                DatabaseBackend::Postgres,
                format!(
                    "INSERT INTO wikidot_page_snapshot (page_id, source_branch, source_site, source_entity_id, source_fullname, source_created_at, source_updated_at, source_revision_count, imported_rating, comments, source_sha256, meta_sha256, meta_json, last_import_run_id) VALUES ({page_id}, '{branch}', '{source}', '{source_entity_id}', '{source}', NOW(), NOW(), 1, 0, 0, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), '{{}}'::jsonb, {run})",
                ),
            ))
            .await
            .expect("snapshot fixture should insert");
    };
    snapshot(
        &mut runner,
        own_page_id,
        "milestone-own-branch",
        "test",
        own_run_id,
    )
    .await;
    snapshot(
        &mut runner,
        foreign_page_id,
        "milestone-foreign-branch",
        "milestone-foreign-site",
        foreign_run_id,
    )
    .await;

    let own_milestones =
        milestones(&mut runner, Some(ADMIN_USER_ID), site_id, &own_slug, None).await;
    assert_eq!(
        own_milestones
            .iter()
            .map(|milestone| milestone.page_id)
            .collect::<Vec<_>>(),
        vec![own_page_id],
        "pages snapshotted from the site itself remain milestones",
    );

    let foreign_milestones = milestones(
        &mut runner,
        Some(ADMIN_USER_ID),
        site_id,
        &foreign_slug,
        None,
    )
    .await;
    assert!(
        foreign_milestones.is_empty(),
        "a page that is only a foreign include snapshot is not a site milestone",
    );
}

#[tokio::test]
async fn page_milestones_returns_no_entries_for_an_unknown_slug() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site;

    let unknown_slug = format!("fixture-page-milestones-unknown-{}", cuid());
    let entries = milestones(
        &mut runner,
        Some(ADMIN_USER_ID),
        site.site_id,
        &unknown_slug,
        None,
    )
    .await;
    assert!(entries.is_empty());
}
