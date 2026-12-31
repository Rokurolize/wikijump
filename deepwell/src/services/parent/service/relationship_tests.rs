/*
 * services/parent/service/relationship_tests.rs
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

use super::*;
use crate::error::exn_any_error;
use crate::services::context::PostCommitAction;
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{inserted_id_row, sample_page};
use sea_orm::MockRow;
use time::OffsetDateTime;

const LIVE_PAGES: &str = "SELECT \"page\".\"page_id\" FROM \"page\"";

fn edge(parent_page_id: i64, child_page_id: i64) -> PageParentModel {
    PageParentModel {
        parent_page_id,
        child_page_id,
        created_at: OffsetDateTime::UNIX_EPOCH,
    }
}

fn with_pages(cyclic: bool) -> TestDatabase {
    let hub = PageModel {
        page_id: 12,
        slug: str!("hub"),
        ..sample_page()
    };
    TestDatabase::new()
        .rows(["FROM \"page\"", "\"page_id\" = 10"], [sample_page()])
        .rows(["FROM \"page\"", "\"page_id\" = 12"], [hub])
        .rows("AS cyclic", [row([("cyclic", Value::from(cyclic))])])
        .rows("INSERT INTO \"page_parent\"", [edge(12, 10)])
}

fn hub_over_sample() -> ParentDescription<'static> {
    ParentDescription {
        site_id: 1,
        parent: Reference::Id(12),
        child: Reference::Id(10),
    }
}

fn queued_actions(ctx: &ServiceContext<'_>) -> Vec<PostCommitAction> {
    ctx.drain_post_commit_actions_vec().unwrap()
}

fn rerenders_the_hub(action: &PostCommitAction) -> bool {
    matches!(action, PostCommitAction::RerenderPage { id, .. } if id.page_id == 12)
}

fn id_rows(ids: &[i64]) -> Vec<MockRow> {
    ids.iter()
        .map(|&id| inserted_id_row("page_id", id))
        .collect()
}

#[tokio::test]
async fn setting_a_parent_locks_both_pages_and_rerenders_the_parent() {
    let runtime = with_pages(false).start().await;
    let ctx = runtime.ctx();
    let created = ParentService::create(&ctx, hub_over_sample())
        .await
        .unwrap();
    assert_eq!(created, Some(edge(12, 10)));
    let actions = queued_actions(&ctx);
    assert_eq!(actions.len(), 1);
    assert!(rerenders_the_hub(&actions[0]));
    assert_eq!(runtime.count(["pg_advisory_xact_lock", "ARRAY[$1, $2]"]), 1);
    assert_eq!(
        runtime.count(["INSERT INTO \"page_parent\"", "VALUES (12, 10)"]),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            ParentService::create(ctx, hub_over_sample()).await
        })
        .await;
    assert_eq!(failed, 6);
}

#[tokio::test]
async fn setting_an_existing_parent_again_changes_nothing() {
    let runtime = with_pages(false)
        .rows("FROM \"page_parent\"", [edge(12, 10)])
        .start()
        .await;
    let ctx = runtime.ctx();
    let created = ParentService::create(&ctx, hub_over_sample())
        .await
        .unwrap();
    assert_eq!(created, None);
    assert!(queued_actions(&ctx).is_empty());
    assert_eq!(runtime.count("INSERT"), 0);
}

#[tokio::test]
async fn a_parent_that_would_close_a_cycle_is_refused() {
    let runtime = with_pages(true).start().await;
    let ctx = runtime.ctx();
    let error = ParentService::create(&ctx, hub_over_sample())
        .await
        .unwrap_err();
    assert_eq!(error.error_type, ErrorType::PageParent);
    assert_eq!(
        error.message,
        "Setting parent 12 for page 10 creates a cycle"
    );
    assert!(queued_actions(&ctx).is_empty());
    assert_eq!(runtime.count("INSERT"), 0);
}

#[tokio::test]
async fn a_page_cannot_be_its_own_parent_or_have_a_missing_one() {
    let runtime = with_pages(false).start().await;
    let own_parent = ParentDescription {
        parent: Reference::Id(10),
        ..hub_over_sample()
    };
    let error = ParentService::create(&runtime.ctx(), own_parent)
        .await
        .unwrap_err();
    assert_eq!(error.error_type, ErrorType::BadRequest);

    let missing_parent = ParentDescription {
        parent: Reference::from("missing"),
        ..hub_over_sample()
    };
    let error = ParentService::create(&runtime.ctx(), missing_parent)
        .await
        .unwrap_err();
    assert_eq!(error.error_type, ErrorType::PageParent);
    assert!(exn_any_error(&error, |error| {
        error.error_type == ErrorType::PageNotFound
    }));
    assert_eq!(runtime.count("pg_advisory_xact_lock"), 0);
}

#[tokio::test]
async fn a_parent_metadata_revision_needs_both_pages() {
    let runtime = with_pages(false).start().await;
    for (child, parent) in [(10, 99), (99, 12)] {
        let error = ParentService::record_parent_metadata_revision(
            &runtime.ctx(),
            1,
            Reference::Id(child),
            Reference::Id(parent),
            1,
        )
        .await
        .unwrap_err();
        assert_eq!(error.error_type, ErrorType::PageRevision);
        assert!(exn_any_error(&error, |error| {
            error.error_type == ErrorType::PageNotFound
        }));
    }
    assert_eq!(runtime.count("INSERT"), 0);
}

#[tokio::test]
async fn removing_a_parent_rerenders_it_only_if_the_edge_existed() {
    for affected in [1, 0] {
        let runtime = with_pages(false)
            .affects("DELETE FROM \"page_parent\"", affected)
            .start()
            .await;
        let ctx = runtime.ctx();
        let removed = ParentService::remove(&ctx, hub_over_sample())
            .await
            .unwrap();
        assert_eq!(removed.was_deleted, affected == 1);
        let actions = queued_actions(&ctx);
        assert_eq!(actions.len() as u64, affected);
        assert!(actions.iter().all(rerenders_the_hub));
        assert_eq!(
            runtime.count([
                "DELETE FROM \"page_parent\"",
                "\"parent_page_id\" = 12",
                "\"child_page_id\" = 10",
            ]),
            1
        );

        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                ParentService::remove(ctx, hub_over_sample()).await
            })
            .await;
        assert_eq!(failed, 3);
    }
}

#[tokio::test]
async fn one_relationship_can_be_looked_up() {
    for relationship in [Some(edge(12, 10)), None] {
        let runtime = with_pages(false)
            .rows("FROM \"page_parent\"", relationship.clone())
            .start()
            .await;
        assert_eq!(
            ParentService::get_optional(&runtime.ctx(), hub_over_sample())
                .await
                .unwrap(),
            relationship
        );
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                ParentService::get_optional(ctx, hub_over_sample()).await
            })
            .await;
        assert_eq!(failed, 3);
    }
}

#[tokio::test]
async fn children_and_parents_leave_out_deleted_pages() {
    let runtime = TestDatabase::new()
        .rows(LIVE_PAGES, id_rows(&[10, 12, 14]))
        .rows(["FROM \"page\"", "\"slug\" = 'sample'"], [sample_page()])
        .rows(
            ["FROM \"page_parent\"", "\"parent_page_id\" = 10"],
            [edge(10, 13), edge(10, 14)],
        )
        .rows(
            ["FROM \"page_parent\"", "\"child_page_id\" = 10"],
            [edge(12, 10), edge(11, 10)],
        )
        .start()
        .await;
    let sample = || Reference::from("sample");
    let ctx = runtime.ctx();
    let children = ParentService::get_children(&ctx, 1, sample())
        .await
        .unwrap();
    assert_eq!(children, [edge(10, 14)]);
    let parents = ParentService::get_parents(&ctx, 1, sample()).await.unwrap();
    assert_eq!(parents, [edge(12, 10)]);
    assert_eq!(
        runtime.count([LIVE_PAGES, "\"page\".\"deleted_at\" IS NULL"]),
        2
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            ParentService::get_children(ctx, 1, sample()).await
        })
        .await;
    assert_eq!(failed, 3);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            ParentService::get_parents(ctx, 1, sample()).await
        })
        .await;
    assert_eq!(failed, 3);
}

#[tokio::test]
async fn parents_of_many_pages_come_with_two_queries() {
    let runtime = TestDatabase::new()
        .rows(LIVE_PAGES, id_rows(&[10, 11, 12]))
        .rows(
            ["FROM \"page_parent\"", "\"child_page_id\" IN (10, 11, 15)"],
            [edge(12, 10), edge(12, 11), edge(11, 10), edge(13, 11)],
        )
        .start()
        .await;
    let ctx = runtime.ctx();
    let grouped = ParentService::get_parents_batch(&ctx, &[10, 11, 15])
        .await
        .unwrap();
    assert_eq!(
        grouped,
        BTreeMap::from([
            (10, vec![edge(12, 10), edge(11, 10)]),
            (11, vec![edge(12, 11)]),
            (15, Vec::new()),
        ])
    );
    let flat = ParentService::get_parents_multi(&ctx, vec![10, 11, 15])
        .await
        .unwrap();
    assert_eq!(flat, [edge(12, 10), edge(12, 11), edge(11, 10)]);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            ParentService::get_parents_batch(ctx, &[10, 11, 15]).await
        })
        .await;
    assert_eq!(failed, 2);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            ParentService::get_parents_multi(ctx, vec![10, 11, 15]).await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn pages_without_parents_need_no_check_for_live_pages() {
    let runtime = TestDatabase::new().start().await;
    let ctx = runtime.ctx();
    let grouped = ParentService::get_parents_batch(&ctx, &[]).await.unwrap();
    assert!(grouped.is_empty());
    assert_eq!(runtime.statements(), ["BEGIN"]);
    let flat = ParentService::get_parents_multi(&ctx, vec![10])
        .await
        .unwrap();
    assert!(flat.is_empty());
    assert_eq!(runtime.count("FROM \"page_parent\""), 1);
    assert_eq!(runtime.count("FROM \"page\""), 0);
}

#[tokio::test]
async fn outdating_parents_rerenders_live_ones_and_reports_failed_queries() {
    let live_parent = row([
        ("0", Value::from(12_i64)),
        ("1", Value::from(1_i64)),
        ("2", Value::from(5_i64)),
    ]);
    let runtime = TestDatabase::new()
        .rows("FROM \"page_parent\"", id_rows(&[12]))
        .rows("FROM \"page\"", [live_parent])
        .start()
        .await;
    let ctx = runtime.ctx();
    ParentService::outdate_parents(&ctx, 10).await.unwrap();
    let actions = queued_actions(&ctx);
    assert_eq!(actions.len(), 1);
    assert!(rerenders_the_hub(&actions[0]));
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            ParentService::outdate_parents(ctx, 10).await
        })
        .await;
    assert_eq!(failed, 2);
}

fn graph_page(page_id: i64, slug: &str) -> MockRow {
    row([
        ("0", Value::from(page_id)),
        ("1", Value::from(slug)),
        ("2", Value::from(page_id + 10)),
    ])
}

#[tokio::test]
async fn a_graph_names_pages_by_title_and_falls_back_to_the_slug() {
    let title = row([("0", Value::from(20_i64)), ("1", Value::from("Sample"))]);
    let edges = [(12, 10), (10, 14)].map(|(parent, child): (i64, i64)| {
        row([("0", Value::from(parent)), ("1", Value::from(child))])
    });
    let runtime = TestDatabase::new()
        .rows(
            "FROM \"page\"",
            [
                graph_page(10, "sample"),
                graph_page(12, "hub"),
                graph_page(14, "leaf"),
            ],
        )
        .rows("FROM \"page_revision\"", [title])
        .rows("FROM \"page_parent\"", edges)
        .start()
        .await;
    let build = async |max_nodes| {
        let both = PageGraphDirection::Both;
        ParentService::get_graph(&runtime.ctx(), 1, 10, both, None, max_nodes)
            .await
            .unwrap()
    };
    let graph = build(0).await;
    let nodes = graph
        .nodes
        .iter()
        .map(|node| (node.page_id, node.title.as_str(), node.depth))
        .collect::<Vec<_>>();
    assert_eq!(nodes, [(12, "hub", -1), (10, "Sample", 0), (14, "leaf", 1)]);
    assert_eq!(graph.edges.len(), 2);
    assert!(!graph.truncated);

    let limited = build(2).await;
    assert_eq!(limited.nodes.len(), 2);
    assert!(limited.truncated);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            let down = PageGraphDirection::Down;
            ParentService::get_graph(ctx, 1, 10, down, NonZeroU32::new(1), 0).await
        })
        .await;
    assert_eq!(failed, 3);
}

#[tokio::test]
async fn the_graph_of_a_site_without_pages_is_empty() {
    let runtime = TestDatabase::new().start().await;
    let down = PageGraphDirection::Down;
    let graph = ParentService::get_graph(&runtime.ctx(), 1, 10, down, None, 0)
        .await
        .unwrap();
    assert!(graph.nodes.is_empty());
    assert!(!graph.truncated);
    assert_eq!(runtime.statements().len(), 2);
}

#[tokio::test]
async fn a_graph_scans_at_most_five_thousand_pages_and_says_so() {
    let runtime = TestDatabase::new()
        .rows(
            "FROM \"page\"",
            (1..=5001).map(|page_id| graph_page(page_id, "page")),
        )
        .start()
        .await;
    let down = PageGraphDirection::Down;
    let graph = ParentService::get_graph(&runtime.ctx(), 1, 5000, down, None, 0)
        .await
        .unwrap();
    assert_eq!(graph.nodes.len(), 1);
    assert!(graph.truncated);
    assert_eq!(runtime.count(["FROM \"page\"", "LIMIT 5001"]), 1);
    assert_eq!(runtime.count(["FROM \"page_parent\"", " 5000)"]), 1);
    assert_eq!(runtime.count(["FROM \"page_parent\"", " 5001"]), 0);
}
