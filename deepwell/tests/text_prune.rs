/*
 * tests/text_prune.rs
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
};
use deepwell::config::{Config, Secrets};
use deepwell::constants::ADMIN_USER_ID;
use deepwell::services::text::TextPruneOutcome;
use deepwell::services::{ServiceContext, TextService};
use sea_orm::{ConnectionTrait, DatabaseTransaction, Statement, TransactionTrait, Value};
use std::num::{NonZeroU16, NonZeroU64};
use std::time::{Duration, Instant};
use uuid::Uuid;

fn contiguous_hashes(count: usize) -> (Vec<u8>, Vec<Vec<u8>>) {
    let seed = Uuid::new_v4();
    let mut base = vec![0xff; 12];
    base.extend(&seed.as_bytes()[..2]);
    let mut cursor = base.clone();
    cursor.extend([0, 0]);
    let hashes = (1..=count)
        .map(|index| {
            let mut hash = base.clone();
            hash.extend([0, index as u8]);
            hash
        })
        .collect();
    (cursor, hashes)
}

async fn build_state(label: &str, batch_rows: u16, scan_rows: u64) -> ServerState {
    let namespace = format!("rsmq-text-prune-{label}-{}", Uuid::new_v4().simple());
    let mut config = Config::integration_testing();
    config.job_prune_text_batch_rows = NonZeroU16::new(batch_rows).unwrap();
    config.job_prune_text_scan_rows = NonZeroU64::new(scan_rows).unwrap();
    config.job_prune_text_run_time = Duration::from_secs(20);
    build_server_state_without_workers_with_job_queue_namespace(
        config,
        Secrets::load_for_test(),
        &namespace,
    )
    .await
    .expect("isolated text-prune state should build")
}

async fn insert_text_rows(state: &ServerState, hashes: &[Vec<u8>]) {
    for hash in hashes {
        state
            .database
            .execute_raw(Statement::from_sql_and_values(
                state.database.get_database_backend(),
                "INSERT INTO text (hash, contents) VALUES ($1, $2)",
                [
                    Value::from(hash.clone()),
                    Value::from(format!("text prune fixture {}", hex::encode(hash))),
                ],
            ))
            .await
            .expect("fixture text row should insert");
    }
}

async fn set_prune_cursor(state: &ServerState, cursor: Option<Vec<u8>>) {
    state
        .database
        .execute_raw(Statement::from_sql_and_values(
            state.database.get_database_backend(),
            "UPDATE text_prune_state SET resume_after = $1 WHERE id = 0",
            [Value::Bytes(cursor)],
        ))
        .await
        .expect("prune cursor should be written");
}

async fn prune_cursor(state: &ServerState) -> Option<Vec<u8>> {
    state
        .database
        .query_one_raw(Statement::from_string(
            state.database.get_database_backend(),
            "SELECT resume_after FROM text_prune_state WHERE id = 0",
        ))
        .await
        .expect("prune cursor should be read")
        .expect("prune cursor row should exist")
        .try_get("", "resume_after")
        .expect("prune cursor should be nullable bytes")
}

async fn text_exists(state: &ServerState, hash: &[u8]) -> bool {
    state
        .database
        .query_one_raw(Statement::from_sql_and_values(
            state.database.get_database_backend(),
            "SELECT EXISTS (SELECT 1 FROM text WHERE hash = $1) AS present",
            [Value::from(hash.to_vec())],
        ))
        .await
        .expect("text row existence should be read")
        .expect("existence row should be returned")
        .try_get("", "present")
        .expect("existence should be boolean")
}

async fn run_prune(state: ServerState) -> TextPruneOutcome {
    let txn = state
        .database
        .begin()
        .await
        .expect("prune execution transaction should begin");
    let outcome = {
        let ctx = ServiceContext::new(&state, &txn);
        TextService::prune(&ctx)
            .await
            .expect("text prune should execute")
    };
    txn.commit()
        .await
        .expect("prune execution transaction should commit");
    outcome
}

async fn acquire_test_lock(state: &ServerState) -> DatabaseTransaction {
    let txn = state
        .database
        .begin()
        .await
        .expect("test serialization transaction should begin");
    txn.execute_raw(Statement::from_string(
        txn.get_database_backend(),
        "SELECT pg_advisory_xact_lock(hashtextextended('wikijump-text-prune-test', 0))",
    ))
    .await
    .expect("test serialization lock should be acquired");
    txn
}

async fn prune_lock_is_free(state: &ServerState) -> bool {
    let txn = state
        .database
        .begin()
        .await
        .expect("advisory-lock probe transaction should begin");
    let acquired = txn
        .query_one_raw(Statement::from_string(
            txn.get_database_backend(),
            "SELECT pg_try_advisory_xact_lock(hashtextextended('wikijump-text-prune', 0)) AS acquired",
        ))
        .await
        .expect("advisory lock should be probed")
        .expect("advisory lock probe should return a row")
        .try_get::<bool>("", "acquired")
        .expect("advisory lock probe should be boolean");
    txn.commit()
        .await
        .expect("advisory-lock probe transaction should commit");
    acquired
}

#[tokio::test]
async fn prune_batches_scan_budget_and_resume_cursor() {
    let state = build_state("budget", 2, 3).await;
    let _serialization = acquire_test_lock(&state).await;
    let (cursor, hashes) = contiguous_hashes(5);
    insert_text_rows(&state, &hashes).await;
    set_prune_cursor(&state, Some(cursor)).await;

    let first = run_prune(state.clone()).await;
    assert_eq!(
        first,
        TextPruneOutcome::Completed {
            scanned_rows: 3,
            deleted_rows: 3,
            batches: 2,
            scan_completed: false,
        },
    );
    assert_eq!(prune_cursor(&state).await, Some(hashes[2].clone()));
    for hash in &hashes[..3] {
        assert!(!text_exists(&state, hash).await);
    }
    for hash in &hashes[3..] {
        assert!(text_exists(&state, hash).await);
    }

    let second = run_prune(state.clone()).await;
    assert_eq!(
        second,
        TextPruneOutcome::Completed {
            scanned_rows: 2,
            deleted_rows: 2,
            batches: 2,
            scan_completed: true,
        },
    );
    assert_eq!(prune_cursor(&state).await, None);
    for hash in &hashes {
        assert!(!text_exists(&state, hash).await);
    }
}

#[tokio::test]
async fn prune_rechecks_references_that_commit_during_batch_locking() {
    let state = build_state("race", 10, 100).await;
    let _serialization = acquire_test_lock(&state).await;
    let (cursor, hashes) = contiguous_hashes(2);
    let target = hashes[0].clone();
    let compiled = hashes[1].clone();
    insert_text_rows(&state, &hashes).await;
    set_prune_cursor(&state, Some(cursor)).await;

    let reference_txn = state
        .database
        .begin()
        .await
        .expect("reference transaction should begin");
    let external_seed = Uuid::new_v4().simple().to_string();
    let external_id = format!("draft-prune-race-{}", &external_seed[..7]);
    reference_txn
        .execute_raw(Statement::from_sql_and_values(
            reference_txn.get_database_backend(),
            "INSERT INTO message_draft (external_id, user_id, recipients, subject, wikitext_hash, compiled_hash, compiled_at, compiled_generator) VALUES ($1, $2, '[]', $3, $4, $5, now(), 'text-prune-test')",
            [
                Value::from(external_id),
                Value::from(ADMIN_USER_ID),
                Value::from("text prune race fixture"),
                Value::from(target.clone()),
                Value::from(compiled.clone()),
            ],
        ))
        .await
        .expect("referencing draft should insert");

    let prune_task = tokio::spawn(run_prune(state.clone()));
    let started = Instant::now();
    loop {
        if prune_task.is_finished() {
            let outcome = prune_task.await.expect("prune task should not panic");
            panic!("prune finished before contending for the reference: {outcome:?}");
        }
        if !prune_lock_is_free(&state).await {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "prune synchronization watchdog expired; treat as a hang or inconclusive result",
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    reference_txn
        .commit()
        .await
        .expect("referencing draft should commit");

    let outcome = prune_task.await.expect("prune task should not panic");
    assert!(matches!(outcome, TextPruneOutcome::Completed { .. }));
    assert!(text_exists(&state, &target).await);
    assert!(text_exists(&state, &compiled).await);
}

#[tokio::test]
async fn prune_is_a_successful_noop_when_single_flight_lock_is_held() {
    let state = build_state("single-flight", 10, 100).await;
    let _serialization = acquire_test_lock(&state).await;
    let (_, hashes) = contiguous_hashes(1);
    insert_text_rows(&state, &hashes).await;

    let blocking_txn = state
        .database
        .begin()
        .await
        .expect("blocking advisory-lock transaction should begin");
    blocking_txn
        .execute_raw(Statement::from_string(
            blocking_txn.get_database_backend(),
            "SELECT pg_advisory_xact_lock(hashtextextended('wikijump-text-prune', 0))",
        ))
        .await
        .expect("blocking advisory lock should be acquired");

    let outcome = run_prune(state.clone()).await;
    assert_eq!(outcome, TextPruneOutcome::LockHeld);
    assert!(text_exists(&state, &hashes[0]).await);

    blocking_txn
        .commit()
        .await
        .expect("blocking advisory-lock transaction should commit");
}
