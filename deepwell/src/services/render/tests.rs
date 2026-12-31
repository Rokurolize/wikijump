/*
 * services/render/tests.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program.  If not, see <http://www.gnu.org/licenses/>.
 */

use super::*;
use crate::services::context::test_database::{
    REDIS_ONE, TestDatabase, TestRuntime, row,
};
use crate::services::context::test_state::{
    sample_category, sample_page, sample_revision, sample_text, state_with_database,
};
use sea_orm::{
    DatabaseConnection, DatabaseConnectionType, DbBackend, DbErr, ExecResult,
    MockDatabaseConnection, MockDatabaseTrait, MockRow, QueryResult, Statement,
    Transaction,
};
use std::collections::{BTreeMap, HashMap};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

const CANDIDATES: &str = "AS has_blocks";
const STALE: &str = "COUNT(*) AS stale";

fn getter(values: &[(&'static str, &'static str)]) -> impl FnMut(&str) -> Option<String> {
    let values: HashMap<_, _> = values.iter().copied().collect();
    move |name| values.get(name).map(|value| (*value).to_owned())
}

/// Runs one test of this module again in its own process, because a test cannot
/// change the environment or the input it runs with.
fn rerun(test: &str, environment: &[(&str, &str)]) -> Output {
    Command::new(std::env::current_exe().unwrap())
        .args([
            &format!("services::render::tests::{test}"),
            "--exact",
            "--nocapture",
        ])
        .envs(environment.iter().copied())
        .env("RENDER_TEST_CHILD", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn is_child() -> bool {
    std::env::var_os("RENDER_TEST_CHILD").is_some()
}

#[test]
fn compiled_styles_are_read_from_every_saved_format() {
    assert_eq!(
        decode_compiled_styles(r#"["a {}", "b {}"]"#).unwrap(),
        ["a {}", "b {}"]
    );
    assert_eq!(
        decode_compiled_styles("{}").unwrap_err().to_string(),
        "saved presentation is missing its version"
    );
}

#[test]
fn an_action_reports_the_summary_it_serialized() {
    let output = RenderRuntimeActionOutput::new(
        BTreeMap::from([("rendered", 3)]),
        false,
        "unused",
    )
    .unwrap();
    assert_eq!(output.serialized_body(), r#"{"rendered":3}"#);
    assert_eq!(output.body, serde_json::json!({ "rendered": 3 }));
    assert!(!output.success);

    let error = RenderRuntimeActionOutput::new(
        BTreeMap::from([((1, 2), 3)]),
        true,
        "failed to serialize the summary",
    )
    .unwrap_err();
    assert_eq!(error.message, "failed to serialize the summary");
}

#[test]
fn every_action_reads_its_settings_from_the_environment() {
    if is_child() {
        println!(
            "{:?}",
            RenderAheadRuntimeAction::from_env().map_err(|e| e.to_string())
        );
        println!(
            "{:?}",
            CorpusRenderFinalizerRuntimeAction::from_env().map_err(|e| e.to_string())
        );
        println!(
            "{:?}",
            CorpusRenderInventoryRuntimeAction::from_env().map_err(|e| e.to_string())
        );
        println!(
            "{:?}",
            RenderReplayRuntimeAction::from_env().map_err(|e| e.to_string())
        );
        return;
    }
    let printed = |environment: &[(&str, &str)]| {
        let output = rerun(
            "every_action_reads_its_settings_from_the_environment",
            environment,
        );
        String::from_utf8(output.stdout).unwrap()
    };

    let configured = printed(&[
        ("DEEPWELL_RENDER_AHEAD_BATCH_SIZE", "31"),
        ("DEEPWELL_RENDER_BATCH_SIZE", "32"),
        ("DEEPWELL_RENDER_INVENTORY_IMPORT_RUN_ID", "33"),
        ("DEEPWELL_REPLAY_IMPORT_RUN_ID", "34"),
    ]);
    for settings in [
        "Ok(RenderAheadRuntimeAction { settings: RenderAheadSettings { batch_size: 31,",
        "Ok(CorpusRenderFinalizerRuntimeAction { settings: RenderFinalizerSettings {",
        " batch_size: 32,",
        "Ok(CorpusRenderInventoryRuntimeAction { settings: RenderInventorySettings { import_run_id: Some(33),",
        "Ok(RenderReplayRuntimeAction { settings: RenderReplaySettings { import_run_id: Some(34),",
    ] {
        assert!(configured.contains(settings), "{settings}\n{configured}");
    }

    let rejected = printed(&[
        ("DEEPWELL_RENDER_AHEAD_BATCH_SIZE", "none"),
        ("DEEPWELL_RENDER_BATCH_SIZE", "none"),
        ("DEEPWELL_RENDER_INVENTORY_IMPORT_RUN_ID", "none"),
        ("DEEPWELL_REPLAY_IMPORT_RUN_ID", "none"),
    ]);
    assert_eq!(rejected.matches("Err(").count(), 4, "{rejected}");
}

#[test]
fn a_replay_worker_without_a_request_exits_with_a_failure() {
    if is_child() {
        println!("exit code {}", run_render_replay_worker_action());
        return;
    }
    let output = rerun(
        "a_replay_worker_without_a_request_exits_with_a_failure",
        &[],
    );
    let printed = String::from_utf8(output.stdout).unwrap();
    let logged = String::from_utf8(output.stderr).unwrap();
    assert!(printed.contains("exit code 2"), "{printed}");
    assert!(logged.contains("render-replay worker failed: "), "{logged}");
}

#[test]
fn a_getter_replaces_the_environment() {
    let ahead = RenderAheadRuntimeAction::from_getter(getter(&[(
        "DEEPWELL_RENDER_AHEAD_CONCURRENCY",
        "3",
    )]))
    .unwrap();
    assert_eq!(ahead.settings.concurrency, 3);
    let finalizer = CorpusRenderFinalizerRuntimeAction::from_getter(getter(&[(
        "DEEPWELL_RENDER_CONCURRENCY",
        "4",
    )]))
    .unwrap();
    assert_eq!(finalizer.settings.concurrency, 4);
}

#[tokio::test]
async fn actions_without_an_import_run_report_an_empty_summary() {
    let runtime = TestDatabase::new()
        .rows(STALE, [row([("stale", 4_i64.into())])])
        .start()
        .await;
    let state = &runtime.state;

    let ahead = RenderAheadRuntimeAction::from_getter(getter(&[]))
        .unwrap()
        .run(state)
        .await
        .unwrap();
    assert!(ahead.success);
    assert_eq!(ahead.body["action"], "render-ahead");
    assert_eq!(ahead.body["dry_run"], true);
    assert_eq!(ahead.body["stale_without_valid_ahead"], 4);

    let finalizer = CorpusRenderFinalizerRuntimeAction::from_getter(getter(&[]))
        .unwrap()
        .run(state)
        .await
        .unwrap();
    assert!(finalizer.success);
    assert_eq!(finalizer.body["action"], "render-finalize");
    assert_eq!(finalizer.body["candidates"], 0);

    let inventory = CorpusRenderInventoryRuntimeAction {
        settings: RenderInventorySettings::from_env().unwrap(),
    }
    .run(state)
    .await
    .unwrap();
    assert!(!inventory.success);
    assert_eq!(inventory.body["run_exists"], false);

    let replay = RenderReplayRuntimeAction::from_env().unwrap();
    let artifacts = replay.settings.artifact_dir.clone();
    let output = replay.run(state).await.unwrap();
    assert_eq!(output.body["gate_passed"], output.success);
    assert_eq!(output.body["candidates"], 0);
    assert!(artifacts.join("observations.jsonl").is_file());
    std::fs::remove_dir_all(artifacts).unwrap();
}

#[tokio::test]
async fn a_failed_action_is_an_error() {
    let runtime = TestDatabase::new().fails("SELECT").start().await;
    let state = &runtime.state;
    let ahead = RenderAheadRuntimeAction::from_getter(getter(&[])).unwrap();
    let finalizer = CorpusRenderFinalizerRuntimeAction::from_getter(getter(&[])).unwrap();
    for (error, message) in [
        (
            ahead.run(state).await.unwrap_err(),
            "failed to select render-ahead candidates",
        ),
        (
            finalizer.run(state).await.unwrap_err(),
            "failed to select latest render-finalize import run",
        ),
        (
            promote_render_ahead_output(state, None).await.unwrap_err(),
            "failed to promote render-ahead output",
        ),
    ] {
        assert_eq!(error.message, message);
    }
}

fn candidate(page_id: i64) -> MockRow {
    row([
        ("page_id", page_id.into()),
        ("site_id", 1_i64.into()),
        ("page_category_id", 5_i64.into()),
        ("has_blocks", false.into()),
        ("has_links", false.into()),
    ])
}

/// Pages 10 and 11 of a site imported from Wikidot wait for a render, but the
/// revision of page 11 cannot be read.
async fn waiting_pages(source: &str) -> TestRuntime {
    let page = |page_id| crate::models::page::Model {
        page_id,
        from_wikidot: true,
        ..sample_page()
    };
    let revision = crate::models::page_revision::Model {
        from_wikidot: true,
        wikitext_hash: sample_text(source).hash,
        ..sample_revision()
    };
    TestDatabase::new()
        .redis(REDIS_ONE)
        .rows(
            [CANDIDATES, "page.page_id > 0"],
            [candidate(10), candidate(11)],
        )
        .rows(STALE, [row([("stale", 1_i64.into())])])
        .rows("JOIN LATERAL", [revision.clone()])
        .rows(["FROM \"page_revision\"", "\"page_id\" = 10"], [revision])
        .rows("FROM \"text\"", [sample_text(source)])
        .rows(["FROM \"page\"", "IN (10, 11)"], [page(10), page(11)])
        .rows(["FROM \"page\"", "\"page_id\" = 10"], [page(10)])
        .rows("FROM \"page_category\"", [sample_category("_default")])
        .rows("FROM \"site\"", [wikidot_site("sample-site", None)])
        .rows(
            "SELECT page_id, site_id, page_category_id FROM page",
            [candidate(10), candidate(11)],
        )
        .rows(
            "imported_rating",
            [10_i64, 11].map(|page_id| {
                row([
                    ("page_id", page_id.into()),
                    ("initial_score", 0_i64.into()),
                    ("imported_rating", None::<i64>.into()),
                    ("local_score", 3_i64.into()),
                    ("exists", false.into()),
                ])
            }),
        )
        .affects("INSERT", 1)
        .start()
        .await
}

fn render_settings() -> RenderAheadSettings {
    RenderAheadSettings {
        dry_run: false,
        trace: true,
        concurrency: 1,
        ..RenderAheadSettings::from_getter(|_| None).unwrap()
    }
}

#[tokio::test]
async fn render_ahead_stages_each_page_that_renders_and_reports_the_others() {
    let runtime = waiting_pages("[[module Backlinks]]").await;
    let summary = RenderAheadService::run(&runtime.state, render_settings())
        .await
        .unwrap();
    let summary = serde_json::to_value(summary).unwrap();
    assert_eq!(summary["candidates"], 2);
    assert_eq!(summary["rendered"], 1, "{}", summary["failures"]);
    assert_eq!(summary["failed_page_ids"], serde_json::json!([11]));
    assert_eq!(summary["lock_blocked_page_ids"], serde_json::json!([]));
    assert_eq!(summary["link_reader_page_ids"], serde_json::json!([10]));
    assert_eq!(summary["stale_without_valid_ahead"], 1);
    assert_eq!(summary["slowest_renders"][0]["page_id"], 10);
    assert_ne!(summary["trace_timings"], serde_json::json!({}));
    let failure = &summary["failures"][0];
    assert_eq!(failure["page_id"], 11);
    assert_eq!(failure["lock_blocked"], false);
    assert!(
        failure["error"]
            .as_str()
            .unwrap()
            .contains("failed to render ahead page ID 11 in category ID 5 on site ID 1"),
        "{failure}"
    );

    assert_eq!(runtime.count("INSERT INTO page_revision_render_ahead"), 1);
    assert_eq!(runtime.count("COMMIT"), 1);
    assert_eq!(runtime.count("ROLLBACK"), 2);
}

/// A connection that lists page 10 for rendering and then goes away.
#[derive(Debug)]
struct LostConnection {
    listed: bool,
}

type DbResult<T> = std::result::Result<T, DbErr>;

impl MockDatabaseTrait for LostConnection {
    fn execute(&mut self, _: usize, _: Statement) -> DbResult<ExecResult> {
        Err(DbErr::Custom("connection lost".to_owned()))
    }

    fn query(&mut self, _: usize, statement: Statement) -> DbResult<Vec<QueryResult>> {
        let rows = if std::mem::replace(&mut self.listed, true) {
            Vec::new()
        } else {
            vec![candidate(10)]
        };
        sea_orm::MockDatabase::new(DbBackend::Postgres)
            .append_query_results([rows])
            .query(0, statement)
    }

    fn begin(&mut self) {
        panic!("connection lost")
    }

    fn commit(&mut self) {}

    fn rollback(&mut self) {}

    fn drain_transaction_log(&mut self) -> Vec<Transaction> {
        Vec::new()
    }

    fn get_database_backend(&self) -> DbBackend {
        DbBackend::Postgres
    }

    fn ping(&self) -> DbResult<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_render_task_that_panics_ends_the_run_with_an_error() {
    let connection = MockDatabaseConnection::new(LostConnection { listed: false });
    let database: DatabaseConnection =
        DatabaseConnectionType::MockDatabaseConnection(Arc::new(connection)).into();
    let state = state_with_database(database).await;
    let error = RenderAheadService::run(&state, render_settings())
        .await
        .unwrap_err();
    assert_eq!(error.message, "failed to count render-ahead stragglers");
}
