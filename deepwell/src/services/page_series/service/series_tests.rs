/*
 * services/page_series/service/series_tests.rs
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
use crate::error::exn_any_error;
use crate::services::context::test_database::TestDatabase;
use crate::services::context::test_state::sample_page;
use time::OffsetDateTime;

fn series() -> PageSeriesModel {
    PageSeriesModel {
        page_series_id: 3,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        site_id: 1,
        slug: str!("canon-arc"),
        title: str!("Canon Arc"),
        description: str!("A story"),
        created_by_user_id: 1,
    }
}

fn entry(page_id: i64, position: i32) -> page_series_entry::Model {
    page_series_entry::Model {
        page_series_entry_id: page_id + 20,
        created_at: OffsetDateTime::UNIX_EPOCH,
        page_series_id: 3,
        page_id,
        position,
        label: None,
        added_by_user_id: 1,
    }
}

fn part(page_id: i64) -> page::Model {
    page::Model {
        page_id,
        slug: format!("part-{page_id}"),
        ..sample_page()
    }
}

fn series_with(entries: &[(i64, i32)]) -> TestDatabase {
    let entries = entries
        .iter()
        .map(|&(page_id, position)| entry(page_id, position));
    TestDatabase::new()
        .rows("FROM \"page_series\"", [series()])
        .rows("FROM \"page_series_entry\"", entries)
        .rows("FROM \"page\"", [11, 12, 13, 14].map(part))
        .rows("INSERT INTO \"page_series_entry\"", [entry(14, 5)])
        .rows("UPDATE \"page_series_entry\"", [entry(11, 1)])
        .rows("UPDATE \"page_series\"", [series()])
}

fn new_series(slug: &str, title: &str) -> CreatePageSeries {
    CreatePageSeries {
        site_id: 1,
        slug: slug.to_owned(),
        title: title.to_owned(),
        description: str!("A story"),
        created_by_user_id: 1,
    }
}

fn append(page_id: i64) -> AppendPageToSeries {
    AppendPageToSeries {
        site_id: 1,
        page_series_id: 3,
        page_id,
        label: Some(str!("Finale")),
        user_id: 1,
    }
}

fn reorder(ordered_page_ids: &[i64]) -> ReorderPageSeries {
    ReorderPageSeries {
        site_id: 1,
        page_series_id: 3,
        ordered_page_ids: ordered_page_ids.to_vec(),
    }
}

const DELETE_SERIES: DeletePageSeries = DeletePageSeries {
    site_id: 1,
    page_series_id: 3,
};

fn members(detail: &PageSeriesDetail) -> Vec<(i64, &str, i32)> {
    detail
        .entries
        .iter()
        .map(|entry| (entry.page_id, entry.slug.as_str(), entry.position))
        .collect()
}

#[tokio::test]
async fn a_new_series_is_stored_under_its_normalized_slug_and_trimmed_title() {
    let runtime = TestDatabase::new()
        .rows("INSERT INTO \"page_series\"", [series()])
        .start()
        .await;
    let created = PageSeriesService::create(
        &runtime.ctx(),
        new_series("Canon Arc", "  Canon Arc "),
    )
    .await
    .unwrap();
    assert_eq!(created, PageSeriesSummary::from(series()));
    assert_eq!(
        (created.page_series_id, created.slug.as_str()),
        (3, "canon-arc")
    );
    assert_eq!(
        runtime.count([
            "INSERT INTO \"page_series\"",
            "1, 'canon-arc', 'Canon Arc', 'A story', 1)",
        ]),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageSeriesService::create(ctx, new_series("canon-arc", "Canon Arc")).await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn a_series_without_a_slug_or_title_is_refused_before_any_query() {
    let runtime = TestDatabase::new().start().await;
    for (slug, title) in [("", "Canon Arc"), ("canon-arc", "  ")] {
        let error = PageSeriesService::create(&runtime.ctx(), new_series(slug, title))
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
    }
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[tokio::test]
async fn a_series_with_a_taken_slug_is_refused() {
    let runtime = series_with(&[]).start().await;
    let error =
        PageSeriesService::create(&runtime.ctx(), new_series("canon-arc", "Canon Arc"))
            .await
            .unwrap_err();
    assert_eq!(error.error_type, ErrorType::PageSeriesExists);
    assert_eq!(runtime.count("INSERT"), 0);
}

#[tokio::test]
async fn a_series_lists_its_pages_and_skips_missing_ones() {
    let runtime = series_with(&[(12, 1), (99, 2), (11, 3)]).start().await;
    let find = || GetPageSeries {
        site_id: 1,
        slug: str!("Canon Arc"),
    };
    let detail = PageSeriesService::get(&runtime.ctx(), find())
        .await
        .unwrap();
    assert_eq!(detail.summary, PageSeriesSummary::from(series()));
    assert_eq!(members(&detail), [(12, "part-12", 1), (11, "part-11", 3)]);
    assert_eq!(
        runtime.count(["FROM \"page_series\"", "\"slug\" = 'canon-arc'"]),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageSeriesService::get(ctx, find()).await
        })
        .await;
    assert_eq!(failed, 3);
}

#[tokio::test]
async fn an_empty_series_needs_no_page_lookup() {
    let runtime = series_with(&[]).start().await;
    let find = GetPageSeries {
        site_id: 1,
        slug: str!("canon-arc"),
    };
    let detail = PageSeriesService::get(&runtime.ctx(), find).await.unwrap();
    assert!(detail.entries.is_empty());
    assert_eq!(runtime.count("FROM \"page\""), 0);
}

#[tokio::test]
async fn an_unknown_series_is_reported_as_not_found() {
    let runtime = TestDatabase::new().start().await;
    let ctx = runtime.ctx();
    let find = GetPageSeries {
        site_id: 1,
        slug: str!("canon-arc"),
    };
    let by_slug = PageSeriesService::get(&ctx, find).await.unwrap_err();
    assert_eq!(by_slug.error_type, ErrorType::PageSeriesNotFound);
    let by_id = PageSeriesService::delete(&ctx, DELETE_SERIES)
        .await
        .unwrap_err();
    assert_eq!(by_id.error_type, ErrorType::PageSeriesNotFound);
    assert_eq!(runtime.count("DELETE"), 0);
}

#[tokio::test]
async fn the_series_of_a_site_are_listed_by_slug() {
    let other = PageSeriesModel {
        page_series_id: 4,
        slug: str!("tale-hub"),
        ..series()
    };
    let runtime = TestDatabase::new()
        .rows("FROM \"page_series\"", [series(), other])
        .start()
        .await;
    let listed = PageSeriesService::list(&runtime.ctx(), ListPageSeries { site_id: 1 })
        .await
        .unwrap();
    let slugs = listed.iter().map(|s| s.slug.as_str()).collect::<Vec<_>>();
    assert_eq!(slugs, ["canon-arc", "tale-hub"]);
    assert_eq!(
        runtime.count(["\"site_id\" = 1", "ORDER BY \"page_series\".\"slug\" ASC"]),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageSeriesService::list(ctx, ListPageSeries { site_id: 1 }).await
        })
        .await;
    assert_eq!(failed, 1);
}

#[tokio::test]
async fn an_appended_page_takes_the_position_after_the_last_one() {
    let runtime = series_with(&[(11, 1), (12, 4)]).start().await;
    let detail = PageSeriesService::append_page(&runtime.ctx(), append(14))
        .await
        .unwrap();
    assert_eq!(members(&detail), [(11, "part-11", 1), (12, "part-12", 4)]);
    assert_eq!(
        runtime.count([
            "INSERT INTO \"page_series_entry\"",
            "3, 14, 5, 'Finale', 1)",
        ]),
        1
    );
    assert_eq!(
        runtime.count("UPDATE \"page_series\" SET \"updated_at\" = '"),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageSeriesService::append_page(ctx, append(14)).await
        })
        .await;
    assert_eq!(failed, 7);
}

#[tokio::test]
async fn a_page_is_appended_only_if_it_exists_and_is_not_yet_a_member() {
    let runtime = series_with(&[(11, 1)]).start().await;
    let member = PageSeriesService::append_page(&runtime.ctx(), append(11))
        .await
        .unwrap_err();
    assert_eq!(member.error_type, ErrorType::BadRequest);
    assert_eq!(runtime.count("INSERT"), 0);

    let runtime = TestDatabase::new()
        .rows("FROM \"page_series\"", [series()])
        .start()
        .await;
    let missing = PageSeriesService::append_page(&runtime.ctx(), append(14))
        .await
        .unwrap_err();
    assert_eq!(missing.error_type, ErrorType::PageSeries);
    assert!(exn_any_error(&missing, |error| {
        error.error_type == ErrorType::PageNotFound
    }));
    assert_eq!(runtime.count("INSERT"), 0);
}

#[tokio::test]
async fn reordering_clears_the_old_positions_before_assigning_the_new_ones() {
    let runtime = series_with(&[(11, 1), (12, 2), (13, 3)]).start().await;
    let detail = PageSeriesService::reorder(&runtime.ctx(), reorder(&[13, 11, 12]))
        .await
        .unwrap();
    assert_eq!(detail.summary, PageSeriesSummary::from(series()));
    assert_eq!(detail.entries.len(), 3);

    let updates = runtime
        .statements()
        .into_iter()
        .filter(|sql| sql.starts_with("UPDATE \"page_series_entry\""))
        .collect::<Vec<_>>();
    let expected = [(31, -1), (32, -2), (33, -3), (33, 1), (31, 2), (32, 3)];
    assert_eq!(updates.len(), expected.len());
    for (sql, (entry_id, position)) in updates.iter().zip(expected) {
        assert!(sql.contains(&format!("SET \"position\" = {position} WHERE")));
        assert!(sql.contains(&format!("\"page_series_entry_id\" = {entry_id}")));
    }

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageSeriesService::reorder(ctx, reorder(&[13, 11, 12])).await
        })
        .await;
    assert_eq!(failed, 11);
}

#[tokio::test]
async fn an_order_that_drops_a_member_changes_nothing() {
    let runtime = series_with(&[(11, 1), (12, 2)]).start().await;
    for order in [&[11][..], &[11, 13]] {
        let error = PageSeriesService::reorder(&runtime.ctx(), reorder(order))
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
    }
    assert_eq!(runtime.count("UPDATE"), 0);
}

#[tokio::test]
async fn removing_a_page_closes_the_gap_it_leaves() {
    let runtime = series_with(&[(11, 1), (13, 3)]).start().await;
    let remove = || RemovePageFromSeries {
        site_id: 1,
        page_series_id: 3,
        page_id: 12,
    };
    PageSeriesService::remove_page(&runtime.ctx(), remove())
        .await
        .unwrap();
    assert_eq!(
        runtime.count([
            "DELETE FROM \"page_series_entry\"",
            "\"page_series_id\" = 3",
            "\"page_id\" = 12",
        ]),
        1
    );
    assert_eq!(runtime.count("UPDATE"), 1);
    assert_eq!(
        runtime.count([
            "SET \"position\" = 2 WHERE",
            "\"page_series_entry_id\" = 33"
        ]),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageSeriesService::remove_page(ctx, remove()).await
        })
        .await;
    assert_eq!(failed, 6);
}

#[tokio::test]
async fn deleting_a_series_tells_whether_a_row_went_away() {
    for (affected, deleted) in [(1, true), (0, false)] {
        let runtime = TestDatabase::new()
            .affects("DELETE FROM \"page_series\"", affected)
            .rows("FROM \"page_series\"", [series()])
            .start()
            .await;
        assert_eq!(
            PageSeriesService::delete(&runtime.ctx(), DELETE_SERIES)
                .await
                .unwrap(),
            deleted
        );
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                PageSeriesService::delete(ctx, DELETE_SERIES).await
            })
            .await;
        assert_eq!(failed, 2);
    }
}

async fn navigate(
    ctx: &ServiceContext<'_>,
    page_id: i64,
) -> Result<Vec<PageSeriesNavigation>> {
    let input = GetPageSeriesNavigation {
        site_id: 1,
        page_id,
    };
    PageSeriesService::get_navigation(ctx, input).await
}

#[tokio::test]
async fn navigation_names_the_neighbours_of_a_page_in_each_series() {
    let runtime = series_with(&[(11, 1), (12, 2), (13, 3)]).start().await;
    let navs = navigate(&runtime.ctx(), 12).await.unwrap();
    assert_eq!(navs.len(), 1);
    assert_eq!(navs[0].series_slug, "canon-arc");
    assert_eq!((navs[0].position, navs[0].total), (2, 3));
    assert_eq!(navs[0].previous.as_ref().unwrap().slug, "part-11");
    assert_eq!(navs[0].next.as_ref().unwrap().slug, "part-13");
    assert!(navigate(&runtime.ctx(), 99).await.unwrap().is_empty());

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| navigate(ctx, 12).await)
        .await;
    assert_eq!(failed, 4);

    let runtime = TestDatabase::new().start().await;
    assert!(navigate(&runtime.ctx(), 12).await.unwrap().is_empty());
    assert_eq!(runtime.count("FROM \"page_series\""), 0);
}
