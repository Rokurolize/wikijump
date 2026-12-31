/*
 * tests/integration_c/render_ahead.rs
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

use deepwell::api::{
    ServerState, build_server_state_without_workers_with_job_queue_namespace,
    promote_render_ahead, run_render_ahead,
};
use deepwell::config::{Config, Secrets};
use deepwell::constants::ADMIN_USER_ID;
use deepwell::services::page::{CreatePage, PageService};
use deepwell::services::{PageRevisionService, ServiceContext, SiteService, TextService};
use deepwell::types::Reference;
use redis::AsyncCommands;
use sea_orm::{ConnectionTrait, Statement, TransactionTrait, Value};
use serde_json::Value as JsonValue;
use std::borrow::Cow;
use std::env;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};
use uuid::Uuid;

const TEST_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 84));
const STALE_GENERATOR: &str = "ftml v0.0.0; deepwell-render/v0";
const STALE_BODY: &str = "RENDER_AHEAD_STALE_BODY";

struct Fixture {
    state: ServerState,
    namespace: String,
    site_id: i64,
    page_id: i64,
    marker: String,
}

#[derive(Debug, PartialEq, Eq)]
struct ServedRevision {
    generator: String,
    updated_at: Option<String>,
    body: String,
}

impl Fixture {
    async fn new(label: &str) -> Self {
        Self::new_with_body(label, "").await
    }

    async fn new_with_body(label: &str, body_suffix: &str) -> Self {
        Self::new_on_site("test", label, body_suffix, None).await
    }

    async fn new_with_lock_timeout(label: &str, lock_timeout: Duration) -> Self {
        Self::new_on_site("test", label, "", Some(lock_timeout)).await
    }

    async fn new_on_site(
        site_slug: &str,
        label: &str,
        body_suffix: &str,
        lock_timeout: Option<Duration>,
    ) -> Self {
        let namespace = format!("rsmq-render-ahead-{label}-{}", Uuid::new_v4().simple());
        let mut config = Config::integration_testing();
        if let Some(lock_timeout) = lock_timeout {
            config.render_lock_timeout = lock_timeout;
        }
        let state = build_server_state_without_workers_with_job_queue_namespace(
            config,
            Secrets::load_for_test(),
            &namespace,
        )
        .await
        .expect("isolated render-ahead state should build");
        let marker = format!("RENDER_AHEAD_SOURCE_{}", Uuid::new_v4().simple());

        let txn = state
            .database
            .begin()
            .await
            .expect("fixture transaction should begin");
        let (site_id, page_id) = {
            let ctx = ServiceContext::new(&state, &txn);
            let site_id =
                SiteService::get(&ctx, Reference::Slug(Cow::Borrowed(site_slug)))
                    .await
                    .expect("seeded test site should exist")
                    .site_id;
            let page_id = PageService::create(
                &ctx,
                CreatePage {
                    site_id,
                    wikitext: format!("{marker}\n{body_suffix}"),
                    title: String::from("Render ahead fixture"),
                    alt_title: None,
                    secondary_title: None,
                    tags: Vec::new(),
                    slug: format!("render-ahead-{label}-{}", Uuid::new_v4().simple()),
                    layout: None,
                    revision_comments: String::from("render-ahead fixture"),
                    user_id: ADMIN_USER_ID,
                    bypass_filter: true,
                    confirm_redirect: false,
                    ip_address: TEST_IP,
                },
            )
            .await
            .expect("fixture page should be created")
            .page_id;
            let stale_body = TextService::create(&ctx, STALE_BODY.to_owned())
                .await
                .expect("stale body should be stored");
            let revision = PageRevisionService::get_latest(&ctx, site_id, page_id)
                .await
                .expect("fixture revision should exist");
            txn.execute_raw(Statement::from_sql_and_values(
                txn.get_database_backend(),
                "UPDATE page_revision SET compiled_generator = $1, compiled_body_html_hash = $2 WHERE revision_id = $3",
                [
                    Value::from(STALE_GENERATOR),
                    Value::from(stale_body.to_vec()),
                    Value::from(revision.revision_id),
                ],
            ))
            .await
            .expect("fixture revision should be made stale");
            (site_id, page_id)
        };
        txn.commit()
            .await
            .expect("fixture transaction should commit");

        Self {
            state,
            namespace,
            site_id,
            page_id,
            marker,
        }
    }

    async fn render_ahead(&self, dry_run: bool) -> JsonValue {
        let page_ids = self.page_id.to_string();
        run_render_ahead(&self.state, |name| match name {
            "DEEPWELL_RENDER_AHEAD_PAGE_IDS" => Some(page_ids.clone()),
            "DEEPWELL_RENDER_AHEAD_CONCURRENCY" => Some(String::from("1")),
            "DEEPWELL_RENDER_AHEAD_DRY_RUN" => Some(dry_run.to_string()),
            _ => None,
        })
        .await
        .expect("render-ahead should run")
    }

    async fn served(&self) -> ServedRevision {
        let txn = self
            .state
            .database
            .begin()
            .await
            .expect("inspection transaction should begin");
        let ctx = ServiceContext::new(&self.state, &txn);
        let revision = PageRevisionService::get_latest(&ctx, self.site_id, self.page_id)
            .await
            .expect("fixture revision should exist");
        let body = TextService::get(&ctx, &revision.compiled_body_html_hash)
            .await
            .expect("served body should exist");
        ServedRevision {
            generator: revision.compiled_generator,
            updated_at: revision.updated_at.map(|value| value.to_string()),
            body,
        }
    }

    async fn ahead_rows(&self) -> i64 {
        self.state
            .database
            .query_one_raw(Statement::from_sql_and_values(
                self.state.database.get_database_backend(),
                "SELECT COUNT(*) AS rows FROM page_revision_render_ahead WHERE page_id = $1",
                [Value::from(self.page_id)],
            ))
            .await
            .expect("ahead rows should be counted")
            .expect("count row should be returned")
            .try_get("", "rows")
            .expect("count should be an integer")
    }

    async fn invalidate_ahead_row(&self) {
        self.state
            .database
            .execute_raw(Statement::from_sql_and_values(
                self.state.database.get_database_backend(),
                "UPDATE page_revision_render_ahead SET compiled_generator = 'invalidated-for-lock-test' WHERE page_id = $1",
                [Value::from(self.page_id)],
            ))
            .await
            .expect("ahead row should be invalidated");
    }

    async fn lock_ahead_row(&self) -> sea_orm::DatabaseTransaction {
        let txn = self
            .state
            .database
            .begin()
            .await
            .expect("locking transaction should begin");
        txn.execute_raw(Statement::from_sql_and_values(
            txn.get_database_backend(),
            "UPDATE page_revision_render_ahead SET rendered_at = NOW() WHERE page_id = $1",
            [Value::from(self.page_id)],
        ))
        .await
        .expect("locking transaction should lock the ahead row");
        txn
    }

    async fn touch_served_revision(&self) {
        self.state
            .database
            .execute_raw(Statement::from_sql_and_values(
                self.state.database.get_database_backend(),
                "UPDATE page_revision SET updated_at = COALESCE(updated_at, NOW()) + INTERVAL '1 second' WHERE revision_id = (SELECT latest_revision_id FROM page WHERE page_id = $1)",
                [Value::from(self.page_id)],
            ))
            .await
            .expect("served revision should be touched");
    }

    async fn cleanup(self) {
        let redis_url =
            env::var("REDIS_URL").expect("REDIS_URL must be set for integration tests");
        let client =
            redis::Client::open(redis_url).expect("failed to construct Redis client");
        let mut connection = client
            .get_multiplexed_async_connection()
            .await
            .expect("failed to connect to Redis for cleanup");
        let keys: Vec<String> = redis::cmd("KEYS")
            .arg(format!("{}:*", self.namespace))
            .query_async(&mut connection)
            .await
            .expect("failed to list test Redis keys");
        if !keys.is_empty() {
            let _: usize = connection
                .del(keys)
                .await
                .expect("failed to delete test Redis keys");
        }
    }
}

fn count(summary: &JsonValue, field: &str) -> i64 {
    summary[field]
        .as_i64()
        .unwrap_or_else(|| panic!("summary field {field} should be a count: {summary}"))
}

#[tokio::test]
async fn render_ahead_reports_listpages_link_to_as_link_graph_reader() {
    let fixture = Fixture::new_with_body(
        "link-to-reader",
        "[[module ListPages category=\"*\" link_to=\".\" separate=\"no\" wrapper=\"no\"]]\n%%title%%\n[[/module]]",
    )
    .await;

    let summary = fixture.render_ahead(false).await;
    assert_eq!(count(&summary, "rendered"), 1, "{summary}");
    assert_eq!(count(&summary, "failed"), 0, "{summary}");
    assert_eq!(
        summary["link_reader_page_ids"],
        serde_json::json!([fixture.page_id]),
        "a ListPages link_to render must be revisited after link updates: {summary}"
    );

    fixture.cleanup().await;
}

#[tokio::test]
async fn render_ahead_lock_timeout_is_classified_and_bounded() {
    let fixture =
        Fixture::new_with_lock_timeout("lock-timeout", Duration::from_millis(250)).await;
    let first = fixture.render_ahead(false).await;
    assert_eq!(count(&first, "rendered"), 1, "{first}");
    assert_eq!(count(&first, "failed"), 0, "{first}");
    fixture.invalidate_ahead_row().await;

    let blocker = fixture.lock_ahead_row().await;
    let started = Instant::now();
    let summary =
        tokio::time::timeout(Duration::from_secs(120), fixture.render_ahead(false))
            .await
            .expect(
                "render-ahead watchdog expired; treat as a hang or inconclusive result",
            );
    let elapsed = started.elapsed();
    blocker
        .rollback()
        .await
        .expect("locking transaction should roll back");

    assert_eq!(count(&summary, "rendered"), 0, "{summary}");
    assert_eq!(count(&summary, "failed"), 1, "{summary}");
    assert_eq!(count(&summary, "stale_without_valid_ahead"), 1, "{summary}");
    assert_eq!(
        summary["lock_blocked_page_ids"],
        serde_json::json!([fixture.page_id]),
        "the typed lock-blocked classification must name every blocked page: {summary}",
    );
    assert!(
        elapsed < Duration::from_secs(3),
        "a 250ms test lock timeout must bound the wait; elapsed: {elapsed:?}",
    );
    let failure = summary["failures"]
        .as_array()
        .and_then(|failures| failures.first())
        .unwrap_or_else(|| {
            panic!("the blocked page should have failure detail: {summary}")
        });
    assert_eq!(
        failure["lock_blocked"],
        serde_json::json!(true),
        "{summary}"
    );
    let error = failure["error"]
        .as_str()
        .expect("failure error should be text");
    assert!(
        error.contains("render transaction exceeded its database lock timeout"),
        "typed lock-blocked frame missing from failure detail: {error}",
    );
    assert!(
        error.contains("canceling statement due to lock timeout"),
        "PostgreSQL lock-timeout detail missing from failure detail: {error}",
    );

    let recovered = fixture.render_ahead(false).await;
    assert_eq!(count(&recovered, "rendered"), 1, "{recovered}");
    assert_eq!(count(&recovered, "failed"), 0, "{recovered}");
    assert_eq!(
        recovered["lock_blocked_page_ids"],
        serde_json::json!([]),
        "{recovered}",
    );

    fixture.cleanup().await;
}

#[tokio::test]
async fn render_ahead_is_served_only_after_promotion() {
    let fixture = Fixture::new("promote").await;
    let before = fixture.served().await;
    assert_eq!(before.generator, STALE_GENERATOR);
    assert_eq!(before.body, STALE_BODY);

    let summary = fixture.render_ahead(false).await;
    assert_eq!(count(&summary, "candidates"), 1, "{summary}");
    assert_eq!(count(&summary, "rendered"), 1, "{summary}");
    assert_eq!(count(&summary, "failed"), 0, "{summary}");
    assert_eq!(count(&summary, "stale_without_valid_ahead"), 0, "{summary}");
    assert_eq!(
        summary["link_reader_page_ids"],
        serde_json::json!([]),
        "a literal-only page must not be classified as a link graph reader: {summary}",
    );
    assert_eq!(
        fixture.served().await,
        before,
        "the serving build's revision must not change before promotion",
    );
    assert_eq!(fixture.ahead_rows().await, 1);

    let rerun = fixture.render_ahead(false).await;
    assert_eq!(
        count(&rerun, "candidates"),
        0,
        "a page with a valid ahead row is not rendered again: {rerun}",
    );

    let promotion = promote_render_ahead(&fixture.state, Some(&[fixture.page_id]))
        .await
        .expect("promotion should run");
    assert_eq!(promotion.promoted, 1, "{promotion:?}");
    assert_eq!(promotion.discarded, 0, "{promotion:?}");
    assert_eq!(promotion.site_ids, vec![fixture.site_id]);

    let after = fixture.served().await;
    assert_eq!(after.generator, promotion.compiled_generator);
    assert_ne!(after.generator, STALE_GENERATOR);
    assert!(
        after.body.contains(&fixture.marker),
        "promotion must serve the ahead render: {}",
        after.body,
    );
    assert_eq!(fixture.ahead_rows().await, 0, "promoted rows are removed");

    let repeat = promote_render_ahead(&fixture.state, Some(&[fixture.page_id]))
        .await
        .expect("a repeated promotion should run");
    assert_eq!(repeat.promoted, 0, "promotion is idempotent: {repeat:?}");

    fixture.cleanup().await;
}

#[tokio::test]
async fn render_ahead_rows_do_not_replace_a_revision_rerendered_since() {
    let fixture = Fixture::new("superseded").await;
    let summary = fixture.render_ahead(false).await;
    assert_eq!(count(&summary, "rendered"), 1, "{summary}");

    fixture.touch_served_revision().await;
    let promotion = promote_render_ahead(&fixture.state, Some(&[fixture.page_id]))
        .await
        .expect("promotion should run");
    assert_eq!(promotion.promoted, 0, "{promotion:?}");
    assert_eq!(promotion.discarded, 1, "{promotion:?}");
    let served = fixture.served().await;
    assert_eq!(served.generator, STALE_GENERATOR);
    assert_eq!(served.body, STALE_BODY);

    let retry = fixture.render_ahead(false).await;
    assert_eq!(
        count(&retry, "candidates"),
        1,
        "the superseded page is rendered again: {retry}",
    );
    let promotion = promote_render_ahead(&fixture.state, Some(&[fixture.page_id]))
        .await
        .expect("promotion should run");
    assert_eq!(promotion.promoted, 1, "{promotion:?}");

    fixture.cleanup().await;
}

#[tokio::test]
async fn render_ahead_dry_run_renders_nothing() {
    let fixture = Fixture::new("dry-run").await;
    let summary = fixture.render_ahead(true).await;
    assert_eq!(count(&summary, "candidates"), 1, "{summary}");
    assert_eq!(count(&summary, "rendered"), 0, "{summary}");
    assert_eq!(count(&summary, "stale_without_valid_ahead"), 1, "{summary}");
    assert_eq!(fixture.ahead_rows().await, 0);

    fixture.cleanup().await;
}

#[tokio::test]
async fn render_ahead_retries_unblocked_pages_after_batch_rollback() {
    check_group_rollback("").await;
}

#[tokio::test]
async fn render_ahead_retries_linked_pages_after_batch_rollback() {
    check_group_rollback("[https://example.invalid/batch-link Target]").await;
}

async fn check_group_rollback(body: &str) {
    let first = Fixture::new_on_site(
        "test",
        "batch-first",
        body,
        Some(Duration::from_millis(250)),
    )
    .await;
    let second = Fixture::new_with_body("batch-second", body).await;
    if !body.is_empty() {
        let row = first
            .state
            .database
            .query_one_raw(Statement::from_sql_and_values(
                first.state.database.get_database_backend(),
                "SELECT COUNT(DISTINCT page_id) AS linked FROM page_link WHERE page_id IN ($1, $2)",
                [Value::from(first.page_id), Value::from(second.page_id)],
            ))
            .await
            .expect("fixture links should be counted")
            .expect("count query should return a row");
        assert_eq!(row.try_get::<i64>("", "linked").unwrap(), 2);
    }
    let ids = format!("{},{}", first.page_id, second.page_id);
    let settings = |name: &str| match name {
        "DEEPWELL_RENDER_AHEAD_PAGE_IDS" => Some(ids.clone()),
        "DEEPWELL_RENDER_AHEAD_CONCURRENCY" => Some(String::from("1")),
        "DEEPWELL_RENDER_AHEAD_DRY_RUN" => Some(String::from("false")),
        _ => None,
    };
    let initial = run_render_ahead(&first.state, settings).await.unwrap();
    assert_eq!(count(&initial, "rendered"), 2, "{initial}");
    first.invalidate_ahead_row().await;
    second.invalidate_ahead_row().await;
    let blocker = second.lock_ahead_row().await;
    let retried = run_render_ahead(&first.state, settings).await.unwrap();
    blocker.rollback().await.unwrap();
    assert_eq!(count(&retried, "rendered"), 1, "{retried}");
    assert_eq!(
        retried["lock_blocked_page_ids"],
        serde_json::json!([second.page_id])
    );
    let recovered = run_render_ahead(&first.state, settings).await.unwrap();
    assert_eq!(count(&recovered, "rendered"), 1, "{recovered}");
    assert_eq!(
        count(&recovered, "stale_without_valid_ahead"),
        0,
        "{recovered}"
    );
    first.cleanup().await;
    second.cleanup().await;
}

#[tokio::test]
async fn render_ahead_batch_keeps_each_sites_source_and_revision() {
    let first = Fixture::new("bulk-first").await;
    let second = Fixture::new_on_site("scpaiueouiuiuiui", "bulk-second", "", None).await;
    assert_ne!(first.site_id, second.site_id);
    let ids = [first.page_id, second.page_id];
    let summary = run_render_ahead(&first.state, |name| match name {
        "DEEPWELL_RENDER_AHEAD_PAGE_IDS" => Some(format!("{},{}", ids[1], ids[0])),
        "DEEPWELL_RENDER_AHEAD_DRY_RUN" => Some(String::from("false")),
        _ => None,
    })
    .await
    .unwrap();
    assert_eq!(count(&summary, "rendered"), 2, "{summary}");
    let promotion = promote_render_ahead(&first.state, Some(&ids))
        .await
        .unwrap();
    assert_eq!(promotion.promoted, 2);
    let a = first.served().await;
    let b = second.served().await;
    assert!(a.body.contains(&first.marker) && !a.body.contains(&second.marker));
    assert!(b.body.contains(&second.marker) && !b.body.contains(&first.marker));
    first.cleanup().await;
    second.cleanup().await;
}

#[tokio::test]
async fn render_ahead_batched_promotion_updates_multiple_sites_and_discards_superseded() {
    let first = Fixture::new("batched-first").await;
    let second =
        Fixture::new_on_site("scpaiueouiuiuiui", "batched-second", "", None).await;
    let superseded = Fixture::new("batched-superseded").await;
    let ids = [first.page_id, second.page_id, superseded.page_id];
    let summary = run_render_ahead(&first.state, |name| match name {
        "DEEPWELL_RENDER_AHEAD_PAGE_IDS" => {
            Some(format!("{},{},{}", ids[0], ids[1], ids[2]))
        }
        "DEEPWELL_RENDER_AHEAD_DRY_RUN" => Some(String::from("false")),
        _ => None,
    })
    .await
    .unwrap();
    assert_eq!(count(&summary, "rendered"), 3, "{summary}");
    superseded.touch_served_revision().await;

    let promotion = deepwell_core::services::render::RenderAheadService::promote_batched(
        &first.state,
        Some(&ids),
        2,
        2,
    )
    .await
    .expect("batched promotion should succeed");
    let mut expected_sites = vec![first.site_id, second.site_id];
    expected_sites.sort_unstable();
    assert_eq!(promotion.promoted, 2, "{promotion:?}");
    assert_eq!(promotion.discarded, 1, "{promotion:?}");
    assert_eq!(promotion.site_ids, expected_sites, "{promotion:?}");
    assert!(first.served().await.body.contains(&first.marker));
    assert!(second.served().await.body.contains(&second.marker));
    assert_eq!(superseded.served().await.generator, STALE_GENERATOR);
    assert_eq!(first.ahead_rows().await, 0);
    assert_eq!(second.ahead_rows().await, 0);
    assert_eq!(superseded.ahead_rows().await, 0);

    let repeat = deepwell_core::services::render::RenderAheadService::promote_batched(
        &first.state,
        Some(&ids),
        2,
        2,
    )
    .await
    .expect("repeated batched promotion should succeed");
    assert_eq!(repeat.promoted, 0);
    assert_eq!(repeat.discarded, 0);
    assert!(repeat.site_ids.is_empty());

    first.cleanup().await;
    second.cleanup().await;
    superseded.cleanup().await;
}
