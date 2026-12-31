use crate::common::{self, TestRunner};
use deepwell::api::ServerState;
use deepwell::models::moderation_review_item::{self, Entity as ModerationReviewItem};
use deepwell::services::ServiceContext;
use deepwell::services::audit::{AuditEvent, AuditService};
use deepwell::services::shared_ip_registration::{
    SharedIpRegistrationAlert, SharedIpRegistrationService,
};
use deepwell::services::user::CreateUser;
use deepwell::types::UserType;
use futures::future::join_all;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseBackend, DatabaseTransaction, EntityTrait,
    QueryFilter, Statement, TransactionTrait,
};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Barrier;
use tokio::time::{sleep, timeout};

const CONCURRENT_REGISTRATIONS: usize = 16;
const WATCHDOG: Duration = Duration::from_secs(120);

/// Tests run in parallel against one database and commit, so every address is fresh.
fn fresh_ip() -> IpAddr {
    let [a, b, c, d]: [u16; 4] = rand::random();
    IpAddr::V6(Ipv6Addr::new(0x2001, 0x0db8, 0x5a1e, a, b, c, d, 1))
}

async fn begin(state: &ServerState) -> DatabaseTransaction {
    state
        .database
        .begin()
        .await
        .expect("shared IP race transaction should begin")
}

async fn commit(txn: DatabaseTransaction) {
    txn.commit()
        .await
        .expect("shared IP race transaction should commit");
}

/// Creates `count` committed users, each registered from its own fresh address so
/// that creating them raises no shared IP alert, then records an account creation
/// for every one of them from `shared_ip`, as if they had all registered there.
async fn users_registered_from(
    state: &ServerState,
    shared_ip: IpAddr,
    count: usize,
) -> Vec<i64> {
    let mut user_ids = Vec::with_capacity(count);
    for _ in 0..count {
        let txn = begin(state).await;
        let tag = cuid2::cuid();
        let user = common::create_verified_user(
            &ServiceContext::new(state, &txn),
            CreateUser {
                user_type: UserType::Regular,
                name: format!("Shared IP Race {tag}"),
                email: format!("shared-ip-race-{tag}@example.invalid"),
                locales: vec!["en".to_owned()],
                password: common::generate_test_password(),
                bypass_filter: true,
                bypass_email_verification: true,
                override_user_id: None,
                passcode: None,
                ip_address: fresh_ip(),
            },
        )
        .await
        .expect("shared IP race fixture user should be created");
        commit(txn).await;
        user_ids.push(user.user_id);
    }

    let txn = begin(state).await;
    let ctx = ServiceContext::new(state, &txn);
    for &user_id in &user_ids {
        AuditService::log(&ctx, shared_ip, AuditEvent::UserCreate { user_id })
            .await
            .expect("shared IP account creation should be audited");
    }
    drop(ctx);
    commit(txn).await;
    user_ids
}

async fn check(
    state: &ServerState,
    txn: &DatabaseTransaction,
    user_id: i64,
    shared_ip: IpAddr,
) -> SharedIpRegistrationAlert {
    SharedIpRegistrationService::check_and_notify(
        &ServiceContext::new(state, txn),
        user_id,
        shared_ip,
    )
    .await
    .expect("shared IP check should not fail the registration")
    .expect("an address with other accounts should raise an alert")
}

/// Runs one check in its own committed transaction, after `start`.
async fn check_committed(
    state: &ServerState,
    user_id: i64,
    shared_ip: IpAddr,
    start: &Barrier,
) -> SharedIpRegistrationAlert {
    let txn = begin(state).await;
    start.wait().await;
    let alert = check(state, &txn, user_id, shared_ip).await;
    commit(txn).await;
    alert
}

async fn open_items(
    state: &ServerState,
    user_ids: &[i64],
) -> Vec<moderation_review_item::Model> {
    let object_ids: Vec<String> = user_ids.iter().map(ToString::to_string).collect();
    ModerationReviewItem::find()
        .filter(moderation_review_item::Column::ItemType.eq("shared_ip_registration"))
        .filter(moderation_review_item::Column::Status.eq("open"))
        .filter(moderation_review_item::Column::ObjectId.is_in(object_ids))
        .all(&state.database)
        .await
        .expect("open shared IP review items should be listed")
}

/// Waits until another backend is blocked on a lock `txn` holds.
async fn wait_until_blocking(state: &ServerState, txn: &DatabaseTransaction) {
    let pid: i32 = txn
        .query_one_raw(Statement::from_string(
            DatabaseBackend::Postgres,
            "SELECT pg_backend_pid() AS pid",
        ))
        .await
        .expect("backend pid query should succeed")
        .expect("backend pid query should return a row")
        .try_get("", "pid")
        .expect("backend pid should decode");
    loop {
        let blocked: bool = state
            .database
            .query_one_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid))) AS blocked",
                [pid.into()],
            ))
            .await
            .expect("blocked backend query should succeed")
            .expect("blocked backend query should return a row")
            .try_get("", "blocked")
            .expect("blocked backend flag should decode");
        if blocked {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
}

/// The second registration looks for the open item before the first one commits,
/// so it cannot see it, and then waits on the first insert. It must join that item
/// once the first commits, not fail on the open-item unique index.
#[tokio::test]
async fn a_registration_waiting_on_an_uncommitted_alert_joins_it() {
    let runner = TestRunner::setup().await;
    let state = Arc::clone(runner.state());
    let shared_ip = fresh_ip();
    let users = users_registered_from(&state, shared_ip, 2).await;

    let first_txn = begin(&state).await;
    let first = check(&state, &first_txn, users[0], shared_ip).await;

    let second = {
        let state = Arc::clone(&state);
        let second_user = users[1];
        tokio::spawn(async move {
            let txn = begin(&state).await;
            let alert = check(&state, &txn, second_user, shared_ip).await;
            commit(txn).await;
            alert
        })
    };
    timeout(WATCHDOG, wait_until_blocking(&state, &first_txn))
        .await
        .expect("the second registration should wait on the first alert");
    commit(first_txn).await;
    let second = timeout(WATCHDOG, second)
        .await
        .expect("the second registration should finish")
        .expect("the second registration task should not panic");

    assert_eq!(second.review_item_id, first.review_item_id);
    assert_eq!(second.other_user_ids, vec![users[0]]);
    assert_eq!(second.total_account_count, 2);

    let items = open_items(&state, &users).await;
    assert_eq!(items.len(), 1, "{items:#?}");
    assert_eq!(items[0].review_item_id, first.review_item_id);
    assert_eq!(items[0].occurrence_count, 2);
    assert_eq!(items[0].object_id, users[1].to_string());
}

#[tokio::test]
async fn simultaneous_registrations_from_one_address_all_succeed_on_one_item() {
    let runner = TestRunner::setup().await;
    let state = Arc::clone(runner.state());
    let shared_ip = fresh_ip();
    let users = users_registered_from(&state, shared_ip, CONCURRENT_REGISTRATIONS).await;

    let start = Barrier::new(CONCURRENT_REGISTRATIONS);
    let alerts = timeout(
        WATCHDOG,
        join_all(
            users
                .iter()
                .map(|&user_id| check_committed(&state, user_id, shared_ip, &start)),
        ),
    )
    .await
    .expect("simultaneous registrations should finish");

    let review_item_id = alerts[0].review_item_id;
    for (alert, &user_id) in alerts.iter().zip(&users) {
        assert_eq!(alert.review_item_id, review_item_id);
        assert_eq!(alert.user_id, user_id);
        assert_eq!(alert.total_account_count, CONCURRENT_REGISTRATIONS as u64);
        assert!(!alert.other_user_ids.contains(&user_id));
    }

    let items = open_items(&state, &users).await;
    assert_eq!(items.len(), 1, "{items:#?}");
    assert_eq!(items[0].review_item_id, review_item_id);
    assert_eq!(items[0].occurrence_count, CONCURRENT_REGISTRATIONS as i64);
}

#[tokio::test]
async fn a_resolved_alert_leaves_room_for_a_new_open_one() {
    let runner = TestRunner::setup().await;
    let state = Arc::clone(runner.state());
    let shared_ip = fresh_ip();
    let users = users_registered_from(&state, shared_ip, 3).await;

    let txn = begin(&state).await;
    let first = check(&state, &txn, users[1], shared_ip).await;
    commit(txn).await;

    state
        .database
        .execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE moderation_review_item \
             SET status = 'resolved', resolved_at = NOW(), \
                 resolution_outcome = 'no_action', resolved_by = $2 \
             WHERE review_item_id = $1",
            [first.review_item_id.into(), users[0].into()],
        ))
        .await
        .expect("the first alert should be resolved");

    let txn = begin(&state).await;
    let second = check(&state, &txn, users[2], shared_ip).await;
    commit(txn).await;

    assert_ne!(second.review_item_id, first.review_item_id);
    let items = open_items(&state, &users).await;
    assert_eq!(items.len(), 1, "{items:#?}");
    assert_eq!(items[0].review_item_id, second.review_item_id);
    assert_eq!(items[0].occurrence_count, 1);
    assert_eq!(items[0].object_id, users[2].to_string());
}
