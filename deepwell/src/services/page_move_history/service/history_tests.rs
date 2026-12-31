/*
 * services/page_move_history/service/history_tests.rs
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
use crate::models::role;
use crate::services::context::test_database::TestDatabase;
use crate::services::context::test_state::{
    sample_page, sample_revision, sample_role, sample_site,
};
use crate::types::Resource;
use time::OffsetDateTime;

const VIEW: (Resource, Action) = (Resource::Page, Action::View);
const DELETE: (Resource, Action) = (Resource::Page, Action::Delete);

fn moved(page_move_history_id: i64, page_id: i64) -> page_move_history::Model {
    page_move_history::Model {
        page_move_history_id,
        site_id: 1,
        page_id,
        revision_id: 20,
        moved_by_user_id: 3,
        moved_at: OffsetDateTime::UNIX_EPOCH,
        from_category_id: 5,
        from_slug: "old-home".to_owned(),
        to_category_id: 5,
        to_slug: "next-home".to_owned(),
    }
}

fn page_at(page_id: i64, slug: &str) -> page::Model {
    page::Model {
        page_id,
        slug: slug.to_owned(),
        latest_revision_id: Some(page_id * 10),
        ..sample_page()
    }
}

fn revision_of(page_id: i64) -> page_revision::Model {
    page_revision::Model {
        revision_id: page_id * 10,
        page_id,
        title: format!("Title {page_id}"),
        ..sample_revision()
    }
}

fn moves(database: TestDatabase) -> TestDatabase {
    let in_another_category = page::Model {
        page_category_id: 6,
        ..page_at(13, "old-home")
    };
    let deleted = page::Model {
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..page_at(12, "old-home")
    };
    database
        .rows("FROM \"site\"", [sample_site()])
        .rows(
            "FROM \"page_move_history\"",
            [moved(4, 10), moved(3, 11), moved(2, 12), moved(1, 13)],
        )
        .rows(
            "FROM \"page\"",
            [
                page_at(10, "new-home"),
                page_at(11, "old-home"),
                deleted,
                in_another_category,
            ],
        )
        .rows("FROM \"page_revision\"", [10, 11, 12, 13].map(revision_of))
}

async fn listed(database: TestDatabase, viewer_user_id: Option<i64>) -> Vec<i64> {
    let runtime = moves(database).start().await;
    PageMoveHistoryService::list_at_location(
        &runtime.ctx(),
        1,
        5,
        "old-home",
        viewer_user_id,
    )
    .await
    .unwrap()
    .entries
    .iter()
    .map(|entry| entry.page_id)
    .collect()
}

#[tokio::test]
async fn a_move_is_recorded_with_both_locations() {
    let runtime = TestDatabase::new()
        .rows("INSERT INTO \"page_move_history\"", [moved(1, 10)])
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageMoveHistoryService::record_move(
                ctx,
                RecordPageMove {
                    site_id: 1,
                    page_id: 10,
                    revision_id: 20,
                    moved_by_user_id: 3,
                    from_category_id: 5,
                    from_slug: "old-home",
                    to_category_id: 6,
                    to_slug: "next-home",
                },
            )
            .await
        })
        .await;
    assert_eq!(failed, 1);
    assert_eq!(
        runtime.count([
            "INSERT INTO \"page_move_history\"",
            "5, 'old-home', 6, 'next-home'",
        ]),
        1,
    );
}

#[tokio::test]
async fn the_history_shows_where_each_page_is_now_and_skips_pages_that_came_back() {
    let runtime = moves(TestDatabase::new().grants([VIEW, DELETE]))
        .start()
        .await;
    let history = PageMoveHistoryService::list_at_location(
        &runtime.ctx(),
        1,
        5,
        "old-home",
        Some(3),
    )
    .await
    .unwrap();
    assert!(!history.scan_exceeded);
    assert_eq!(
        history
            .entries
            .iter()
            .map(|entry| (
                entry.page_id,
                entry.current_slug.as_str(),
                entry.current_title.as_str(),
                entry.current_category_id,
                entry.deleted,
            ))
            .collect::<Vec<_>>(),
        [
            (10, "new-home", "Title 10", 5, false),
            (12, "old-home", "Title 12", 5, true),
            (13, "old-home", "Title 13", 6, false),
        ],
    );
    assert_eq!(history.entries[0].destination_slug, "next-home");
    assert_eq!(history.entries[0].moved_by_user_id, 3);
    assert_eq!(history.entries[0].moved_at, OffsetDateTime::UNIX_EPOCH);
    assert_eq!(
        runtime.count([
            "FROM \"page_move_history\"",
            "\"site_id\" = 1",
            "\"from_category_id\" = 5",
            "\"from_slug\" = 'old-home'",
            "LIMIT 501",
        ]),
        1,
    );
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageMoveHistoryService::list_at_location(ctx, 1, 5, "old-home", Some(3)).await
        })
        .await;
    assert!(failed >= 10, "{failed}");
}

#[tokio::test]
async fn viewers_see_only_the_pages_they_may_view_or_restore() {
    assert_eq!(
        listed(TestDatabase::new().grants([VIEW]), Some(3)).await,
        [10, 13]
    );
    assert_eq!(
        listed(TestDatabase::new().grants([DELETE]), Some(3)).await,
        [12]
    );
    assert!(listed(TestDatabase::new(), Some(3)).await.is_empty());
    let only_a_deleted_page = TestDatabase::new()
        .grants([DELETE])
        .rows("FROM \"page_move_history\"", [moved(2, 12)]);
    assert_eq!(listed(only_a_deleted_page, Some(3)).await, [12]);

    let guest = role::Model {
        name: "guest".to_owned(),
        is_virtual: true,
        ..sample_role()
    };
    let everything_for_guests = TestDatabase::new()
        .rows("FROM \"role\"", [guest])
        .grants([VIEW, DELETE]);
    assert_eq!(listed(everything_for_guests, None).await, [10, 13]);
}

#[tokio::test]
async fn only_the_newest_500_moves_are_scanned() {
    for (rows, scan_exceeded) in [(500, false), (501, true)] {
        let runtime = TestDatabase::new()
            .grants([VIEW])
            .rows("FROM \"site\"", [sample_site()])
            .rows(
                "FROM \"page_move_history\"",
                (0..rows).map(|id| moved(id, 10)),
            )
            .rows("FROM \"page\"", [page_at(10, "new-home")])
            .rows("FROM \"page_revision\"", [revision_of(10)])
            .start()
            .await;
        let history = PageMoveHistoryService::list_at_location(
            &runtime.ctx(),
            1,
            5,
            "old-home",
            Some(3),
        )
        .await
        .unwrap();
        assert_eq!(history.entries.len(), 500);
        assert_eq!(history.scan_exceeded, scan_exceeded);
    }
}

#[tokio::test]
async fn a_move_whose_page_or_title_is_missing_is_an_error() {
    let without_revision = page::Model {
        latest_revision_id: None,
        ..page_at(10, "new-home")
    };
    for (pages, revisions) in [
        (Vec::new(), Vec::new()),
        (vec![without_revision], vec![revision_of(10)]),
        (vec![page_at(10, "new-home")], Vec::new()),
    ] {
        let runtime = TestDatabase::new()
            .rows("FROM \"page_move_history\"", [moved(1, 10)])
            .rows("FROM \"page\"", pages)
            .rows("FROM \"page_revision\"", revisions)
            .start()
            .await;
        let error = PageMoveHistoryService::list_at_location(
            &runtime.ctx(),
            1,
            5,
            "old-home",
            Some(3),
        )
        .await
        .unwrap_err();
        assert_eq!(error.error_type, ErrorType::Page);
        assert_eq!(runtime.count("FROM \"role\""), 0);
    }
}
