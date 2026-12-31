/*
 * services/outdate/queue_tests.rs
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
use crate::services::context::PostCommitAction;
use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
use crate::services::context::test_state::{
    inserted_id_row, sample_category, sample_page, sample_site,
};
use crate::services::page_revision::RerenderType;
use sea_orm::{MockRow, Value};
use time::OffsetDateTime;

fn page_at(page_id: i64, slug: &str) -> page::Model {
    page::Model {
        page_id,
        slug: slug.to_owned(),
        ..sample_page()
    }
}

fn connection_from(from_page_id: i64) -> page_connection::Model {
    page_connection::Model {
        from_page_id,
        to_page_id: 10,
        connection_type: ConnectionType::Link,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        count: 1,
    }
}

fn navigation_row(page_id: i64) -> MockRow {
    row([
        ("site_id", Value::from(1_i64)),
        ("page_category_id", Value::from(5_i64)),
        ("page_id", Value::from(page_id)),
    ])
}

fn with_pages<const N: usize>(database: TestDatabase, ids: [i64; N]) -> TestDatabase {
    ids.into_iter().fold(database, |database, id| {
        let by_id = format!("\"page_id\" = {id}");
        database.rows(
            ["FROM \"page\"", by_id.as_str()],
            [page_at(id, &format!("page-{id}"))],
        )
    })
}

fn page_id(page_id: i64) -> PageId {
    PageId {
        site_id: 1,
        category_id: 5,
        page_id,
    }
}

fn rerender(id: i64, depth: u32) -> PostCommitAction {
    PostCommitAction::RerenderPage {
        id: page_id(id),
        depth: RerenderDepth(depth),
        r#type: RerenderType::Full,
    }
}

fn rerender_navigation(id: i64, depth: u32) -> PostCommitAction {
    PostCommitAction::RerenderPage {
        id: page_id(id),
        depth: RerenderDepth(depth),
        r#type: RerenderType::NavigationOnly,
    }
}

fn rerender_immediately(id: PageId) -> PostCommitAction {
    PostCommitAction::RerenderPageImmediate {
        id,
        depth: RerenderDepth(1),
        r#type: RerenderType::Full,
    }
}

fn sorted(actions: impl IntoIterator<Item = PostCommitAction>) -> Vec<String> {
    let mut actions: Vec<String> = actions
        .into_iter()
        .map(|action| format!("{action:?}"))
        .collect();
    actions.sort_unstable();
    actions
}

fn queued(ctx: &ServiceContext<'_>) -> Vec<String> {
    sorted(ctx.drain_post_commit_actions_vec().unwrap())
}

/// Page 10 is a category's template and navigation page, and other pages link to it, include it and refer to its slug from before it existed.
async fn referenced_page() -> TestRuntime {
    let database = TestDatabase::new()
        .rows(
            "FROM \"page_connection_missing\"",
            [31, 10].map(|id| inserted_id_row("0", id)),
        )
        .rows(
            ["FROM \"page_connection\"", "\"to_page_id\" IN (40)"],
            [33, 31].map(|id| inserted_id_row("0", id)),
        )
        .rows(
            ["FROM \"page_connection\"", "'include-messy'"],
            [32, 10].map(connection_from),
        )
        .rows(
            ["FROM \"page_connection\"", "'link'"],
            [34, 10].map(connection_from),
        )
        .rows(
            [
                "FROM \"page_category\"",
                "\"top_bar_page\" = 'fragment:_template'",
            ],
            [inserted_id_row("0", 5)],
        )
        .rows(
            ["FROM \"page_category\"", "\"slug\" = 'fragment'"],
            [sample_category("fragment")],
        )
        .rows(
            ["FROM \"page\"", "\"deleted_at\" IS NOT NULL"],
            [inserted_id_row("0", 40)],
        )
        .rows(
            ["FROM \"page\"", "ORDER BY"],
            [
                page_at(10, "fragment:_template"),
                page_at(35, "fragment:article"),
            ],
        )
        .rows(
            [
                "SELECT \"page\".\"page_id\" FROM \"page\"",
                "\"page_category_id\" = 5",
            ],
            [inserted_id_row("0", 36)],
        )
        .rows("FROM \"site\"", [sample_site()]);
    with_pages(database, [31, 32, 33, 34, 35]).start().await
}

#[tokio::test]
async fn creating_a_page_rerenders_each_referrer_once_and_includers_first() {
    let runtime = referenced_page().await;
    let cases = [
        (
            0,
            sorted([
                rerender_immediately(page_id(31)),
                rerender_immediately(page_id(32)),
                rerender_immediately(page_id(33)),
                rerender(34, 1),
                rerender(35, 1),
                rerender_navigation(36, 1),
            ]),
        ),
        (
            1,
            sorted([
                rerender(31, 2),
                rerender(32, 2),
                rerender(33, 2),
                rerender(34, 2),
                rerender(35, 2),
                rerender_navigation(36, 2),
            ]),
        ),
    ];
    for (depth, expected) in cases {
        let ctx = runtime.ctx();
        OutdateService::process_page_create(
            &ctx,
            1,
            10,
            "fragment:_template",
            RerenderDepth(depth),
        )
        .await
        .unwrap();
        assert_eq!(queued(&ctx), expected);
    }
    assert_eq!(runtime.count(["FROM \"page\"", "\"page_id\" = 10"]), 0);
}

#[tokio::test]
async fn creating_a_page_reports_every_database_failure() {
    let runtime = referenced_page().await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            OutdateService::process_page_create(
                ctx,
                1,
                10,
                "fragment:_template",
                RerenderDepth::default(),
            )
            .await
        })
        .await;
    assert_eq!(failed, 15);
}

#[tokio::test]
async fn deleting_a_default_template_that_is_the_site_side_bar_leaves_its_links_alone() {
    let database = TestDatabase::new()
        .rows(
            ["FROM \"page_category\"", "\"slug\" = '_default'"],
            [sample_category("_default")],
        )
        .rows(
            ["FROM \"page\"", "ORDER BY"],
            [page_at(10, "_template"), page_at(35, "article")],
        )
        .rows(
            "SELECT \"page\".\"site_id\", \"page\".\"page_category_id\"",
            [36, 37].map(navigation_row),
        )
        .rows(
            "FROM \"site\"",
            [crate::models::site::Model {
                side_bar_page: str!("_template"),
                ..sample_site()
            }],
        );
    let runtime = with_pages(database, [35]).start().await;
    let delete = async |ctx: &ServiceContext<'_>| {
        OutdateService::process_page_delete(
            ctx,
            1,
            10,
            "_template",
            RerenderDepth::default(),
        )
        .await
    };

    let ctx = runtime.ctx();
    delete(&ctx).await.unwrap();
    assert_eq!(
        queued(&ctx),
        sorted([
            rerender(35, 1),
            rerender_navigation(36, 1),
            rerender_navigation(37, 1),
        ]),
    );
    assert_eq!(runtime.count("FROM \"page_connection\""), 0);
    assert_eq!(runtime.assert_every_failure_is_reported(delete).await, 5);
}

#[tokio::test]
async fn moving_a_page_outdates_the_navigation_of_both_slugs() {
    let database = TestDatabase::new()
        .rows(
            ["FROM \"page_connection\"", "'include-messy'"],
            [connection_from(32)],
        )
        .rows(
            ["FROM \"page_connection\"", "'link'"],
            [connection_from(34)],
        )
        .rows(
            ["FROM \"page_category\"", "\"side_bar_page\" = 'nav:old'"],
            [inserted_id_row("0", 5)],
        )
        .rows(
            "SELECT \"page\".\"site_id\", \"page\".\"page_category_id\"",
            [navigation_row(36)],
        )
        .rows(
            [
                "SELECT \"page\".\"page_id\" FROM \"page\"",
                "\"page_category_id\" = 5",
            ],
            [inserted_id_row("0", 37)],
        )
        .rows("FROM \"site\"", [sample_site()]);
    let runtime = with_pages(database, [32, 34]).start().await;
    let rename = async |ctx: &ServiceContext<'_>| {
        OutdateService::process_page_move(
            ctx,
            1,
            10,
            "nav:old",
            "nav:top",
            RerenderDepth::default(),
        )
        .await
    };

    let ctx = runtime.ctx();
    rename(&ctx).await.unwrap();
    assert_eq!(
        queued(&ctx),
        sorted([
            rerender_immediately(page_id(32)),
            rerender(34, 1),
            rerender_navigation(36, 1),
            rerender_navigation(37, 1),
        ]),
    );
    assert_eq!(runtime.assert_every_failure_is_reported(rename).await, 12);
}

#[tokio::test]
async fn deleted_and_missing_pages_are_not_rerendered() {
    let runtime = TestDatabase::new()
        .rows("FROM \"page_connection\"", [32, 33].map(connection_from))
        .rows(
            ["FROM \"page\"", "\"page_id\" = 32"],
            [page::Model {
                deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
                ..page_at(32, "deleted")
            }],
        )
        .start()
        .await;
    for depth in [0, 1] {
        let ctx = runtime.ctx();
        OutdateService::outdate_outgoing_includes(&ctx, 10, RerenderDepth(depth))
            .await
            .unwrap();
        assert_eq!(queued(&ctx), Vec::<String>::new());
    }
    assert_eq!(runtime.count(["FROM \"page\"", "\"page_id\" = 32"]), 2);
    assert_eq!(runtime.count(["FROM \"page\"", "\"page_id\" = 33"]), 2);
}

#[tokio::test]
async fn changing_include_visibility_rerenders_consumers_and_invalidates_their_sites() {
    let consumer = |page_id: i64, site_id: i64, category_id: i64| {
        row([
            ("0", Value::from(page_id)),
            ("1", Value::from(site_id)),
            ("2", Value::from(category_id)),
        ])
    };
    let runtime = TestDatabase::new()
        .rows(
            "FROM \"page_connection\"",
            [consumer(31, 1, 5), consumer(32, 2, 6), consumer(33, 1, 5)],
        )
        .start()
        .await;
    for (target, targets_sql, spares_own_site) in [
        (Some(10), "\"to_page_id\" = 10", false),
        (None, "\"to_page_id\" IN (SELECT", true),
    ] {
        let ctx = runtime.ctx();
        OutdateService::outdate_include_visibility(&ctx, 1, target)
            .await
            .unwrap();
        let sql = runtime.statements().pop().unwrap();
        assert!(sql.contains(targets_sql), "{sql}");
        assert_eq!(sql.contains("\"site_id\" <> 1"), spares_own_site, "{sql}");
        assert_eq!(
            queued(&ctx),
            sorted([
                PostCommitAction::PublicContentSite { site_id: 1 },
                PostCommitAction::PublicContentSite { site_id: 2 },
                rerender_immediately(page_id(31)),
                rerender_immediately(PageId {
                    site_id: 2,
                    category_id: 6,
                    page_id: 32,
                }),
                rerender_immediately(page_id(33)),
            ]),
        );
    }
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            OutdateService::outdate_include_visibility(ctx, 1, None).await
        })
        .await;
    assert_eq!(failed, 1);
}

#[tokio::test]
async fn changed_site_navigation_reaches_only_categories_that_inherit_it() {
    let runtime = TestDatabase::new()
        .rows("FROM \"page\"", [36, 37].map(navigation_row))
        .start()
        .await;
    let change = async |ctx: &ServiceContext<'_>, top_bar: bool, side_bar: bool| {
        OutdateService::outdate_changed_site_navigation(
            ctx,
            1,
            top_bar,
            side_bar,
            RerenderDepth(2),
        )
        .await
    };

    let ctx = runtime.ctx();
    change(&ctx, false, false).await.unwrap();
    assert_eq!(queued(&ctx), Vec::<String>::new());
    assert_eq!(runtime.statements(), ["BEGIN"]);

    for (top_bar, side_bar) in [(true, false), (false, true), (true, true)] {
        let ctx = runtime.ctx();
        change(&ctx, top_bar, side_bar).await.unwrap();
        let sql = runtime.statements().pop().unwrap();
        assert_eq!(sql.contains("\"top_bar_page\" IS NULL"), top_bar, "{sql}");
        assert_eq!(sql.contains("\"side_bar_page\" IS NULL"), side_bar, "{sql}");
        assert_eq!(
            queued(&ctx),
            sorted([rerender_navigation(36, 3), rerender_navigation(37, 3)]),
        );
    }
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| change(ctx, true, true).await)
        .await;
    assert_eq!(failed, 1);
}
