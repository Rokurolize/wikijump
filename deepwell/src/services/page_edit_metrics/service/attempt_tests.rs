/*
 * services/page_edit_metrics/service/attempt_tests.rs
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
use crate::services::context::test_database::TestDatabase;
use crate::services::page_edit_metrics::PageEditDeniedReason;
use time::OffsetDateTime;

const SELECT: &str = "FROM \"page_edit_denied_attempt\"";
const INSERT: &str = "INSERT INTO \"page_edit_denied_attempt\"";

fn attempt(slug: &str, seconds: i64) -> page_edit_denied_attempt::Model {
    page_edit_denied_attempt::Model {
        attempt_id: 4,
        site_id: 1,
        page_id: None,
        slug: slug.to_owned(),
        user_id: None,
        reason: "banned".to_owned(),
        source_ip_hash: None,
        attempted_at: OffsetDateTime::UNIX_EPOCH + Duration::seconds(seconds),
    }
}

fn view(slug: &str, seconds: i64) -> PageEditDeniedAttemptView {
    PageEditDeniedAttemptView {
        attempt_id: 4,
        site_id: 1,
        page_id: None,
        slug: slug.to_owned(),
        user_id: None,
        reason: "banned".to_owned(),
        attempted_at: OffsetDateTime::UNIX_EPOCH + Duration::seconds(seconds),
    }
}

fn denied(slug: &str, reason: PageEditDeniedReason) -> RecordPageEditDeniedInput {
    RecordPageEditDeniedInput {
        site_id: 1,
        page_id: Some(10),
        slug: slug.to_owned(),
        user_id: Some(3),
        reason,
        source_ip: Some("203.0.113.9".parse().unwrap()),
    }
}

#[test]
fn a_tie_is_broken_by_the_latest_attempt_and_then_by_slug() {
    let with_page = page_edit_denied_attempt::Model {
        page_id: Some(11),
        ..attempt("busy", 90)
    };
    let attempts = [
        attempt("busy", 100),
        with_page,
        attempt("late", 60),
        attempt("early-b", 50),
        attempt("early-a", 50),
    ];
    let metrics = aggregate_denied_targets(&attempts, 10);
    assert_eq!(
        metrics
            .iter()
            .map(|metric| metric.slug.as_str())
            .collect::<Vec<_>>(),
        ["busy", "late", "early-a", "early-b"],
    );
    assert_eq!(metrics[0].page_id, Some(11));
    assert_eq!(metrics[0].unique_users, 0);
    assert_eq!(metrics[0].last_attempted_at.unix_timestamp(), 100);
    assert_eq!(aggregate_denied_targets(&attempts, 1).len(), 1);
}

#[tokio::test]
async fn a_denied_attempt_keeps_its_reason_and_only_the_hash_of_the_address() {
    let runtime = TestDatabase::new()
        .rows(INSERT, [attempt("scp-173", 100)])
        .start()
        .await;
    let ctx = runtime.ctx();
    for (reason, stored) in [
        (PageEditDeniedReason::PageLocked, "'page_locked'"),
        (
            PageEditDeniedReason::PermissionDenied,
            "'permission_denied'",
        ),
        (
            PageEditDeniedReason::CategoryRestricted,
            "'category_restricted'",
        ),
        (PageEditDeniedReason::SiteBlocked, "'site_blocked'"),
        (PageEditDeniedReason::Banned, "'banned'"),
        (PageEditDeniedReason::Other, "'other'"),
    ] {
        let input = denied("  scp-173 ", reason);
        let recorded = PageEditMetricsService::record_denied_attempt(&ctx, input)
            .await
            .unwrap();
        assert_eq!(recorded, view("scp-173", 100));
        assert_eq!(runtime.count([INSERT, "'scp-173'", stored]), 1);
    }
    let hash = text_hash_to_hex(&k12_hash(b"203.0.113.9")).to_string();
    assert_eq!(runtime.count([INSERT, hash.as_str()]), 6);
    assert_eq!(runtime.count("203.0.113.9"), 0);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            let input = denied("scp-173", PageEditDeniedReason::Other);
            PageEditMetricsService::record_denied_attempt(ctx, input).await
        })
        .await;
    assert_eq!(failed, 1);
}

#[tokio::test]
async fn an_attempt_needs_a_slug_of_1_to_256_bytes() {
    let runtime = TestDatabase::new()
        .rows(INSERT, [attempt("scp-173", 100)])
        .start()
        .await;
    let ctx = runtime.ctx();
    for slug in ["", "   ", "a".repeat(257).as_str()] {
        let input = denied(slug, PageEditDeniedReason::Other);
        let error = PageEditMetricsService::record_denied_attempt(&ctx, input)
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
    }
    assert_eq!(runtime.count(INSERT), 0);
    let longest = denied(&"a".repeat(256), PageEditDeniedReason::Other);
    PageEditMetricsService::record_denied_attempt(&ctx, longest)
        .await
        .unwrap();
    assert_eq!(runtime.count(INSERT), 1);
}

#[tokio::test]
async fn site_metrics_look_back_between_a_day_and_a_year() {
    for (lookback_days, days) in
        [(None, 30), (Some(0), 1), (Some(7), 7), (Some(999), 365)]
    {
        let runtime = TestDatabase::new()
            .rows(SELECT, [attempt("scp-173", 100)])
            .start()
            .await;
        let query = PageEditTargetMetricsQuery {
            site_id: 1,
            lookback_days,
            limit: None,
        };
        let cutoff_day = || {
            let day = (now() - Duration::days(days)).date();
            format!("\"attempted_at\" >= '{day}")
        };
        let before = cutoff_day();
        let metrics =
            PageEditMetricsService::site_target_metrics(&runtime.ctx(), query.clone())
                .await
                .unwrap();
        let after = cutoff_day();
        assert_eq!(metrics[0].slug, "scp-173");
        assert!(
            runtime.count([SELECT, "\"site_id\" = 1", before.as_str()])
                + runtime.count([SELECT, "\"site_id\" = 1", after.as_str()])
                > 0
        );
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                PageEditMetricsService::site_target_metrics(ctx, query.clone()).await
            })
            .await;
        assert_eq!(failed, 1);
    }
}

#[tokio::test]
async fn site_metrics_list_between_1_and_200_pages() {
    let attempts = (0..201).map(|page| attempt(&format!("page-{page}"), 100));
    let runtime = TestDatabase::new().rows(SELECT, attempts).start().await;
    for (limit, listed) in [(None, 50), (Some(0), 1), (Some(999), 200)] {
        let query = PageEditTargetMetricsQuery {
            site_id: 1,
            lookback_days: None,
            limit,
        };
        let metrics = PageEditMetricsService::site_target_metrics(&runtime.ctx(), query)
            .await
            .unwrap();
        assert_eq!(metrics.len(), listed);
    }
}

#[tokio::test]
async fn recent_attempts_can_be_limited_to_one_page() {
    for (slug, limit, slug_filters, sql_limit) in [
        (Some(" scp-173 "), None, 1, "LIMIT 50"),
        (Some("  "), Some(0), 0, "LIMIT 1"),
        (None, Some(999), 0, "LIMIT 200"),
    ] {
        let runtime = TestDatabase::new()
            .rows(SELECT, [attempt("scp-173", 100)])
            .start()
            .await;
        let attempts =
            PageEditMetricsService::list_recent_attempts(&runtime.ctx(), 1, slug, limit)
                .await
                .unwrap();
        assert_eq!(attempts, [view("scp-173", 100)]);
        assert_eq!(runtime.count("\"slug\" = 'scp-173'"), slug_filters);
        assert!(runtime.statements()[1].ends_with(sql_limit));
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                PageEditMetricsService::list_recent_attempts(ctx, 1, slug, limit).await
            })
            .await;
        assert_eq!(failed, 1);
    }
}
