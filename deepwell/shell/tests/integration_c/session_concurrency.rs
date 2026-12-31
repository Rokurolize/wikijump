use crate::common::{self, TestRunner};
use deepwell::api::ServerState;
use deepwell::models::session::{self, Entity as SessionTable};
use deepwell::services::ServiceContext;
use deepwell::services::session::{CreateSession, SessionService};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::{Reference, UserType};
use deepwell::utils::now;
use futures::future::join_all;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseBackend, DatabaseTransaction, EntityTrait,
    QueryFilter, Statement, TransactionTrait,
};
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;
use time::OffsetDateTime;
use tokio::sync::Barrier;
use tokio::time::{sleep, timeout};

const CONCURRENT_REQUESTS: usize = 20;
const WATCHDOG: Duration = Duration::from_secs(120);

async fn begin(state: &ServerState) -> DatabaseTransaction {
    state
        .database
        .begin()
        .await
        .expect("session race transaction should begin")
}

async fn commit(txn: DatabaseTransaction) {
    txn.commit()
        .await
        .expect("session race transaction should commit");
}

/// Tests run in parallel and commit, so each one registers its user from its own address.
async fn create_committed_user(state: &ServerState, last_octet: u8) -> i64 {
    let txn = begin(state).await;
    let tag = cuid2::cuid();
    let user = common::create_verified_user(
        &ServiceContext::new(state, &txn),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Session Race {tag}"),
            email: format!("session-race-{tag}@example.invalid"),
            locales: vec!["en".to_owned()],
            password: common::generate_test_password(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: Ipv4Addr::new(198, 51, 100, last_octet).into(),
        },
    )
    .await
    .expect("session race fixture user should be created");
    commit(txn).await;
    user.user_id
}

async fn delete_committed_user(state: &ServerState, user_id: i64) {
    let txn = begin(state).await;
    let ctx = ServiceContext::new(state, &txn);
    SessionService::invalidate_all(&ctx, user_id)
        .await
        .expect("session race fixture sessions should be deleted");
    UserService::delete(&ctx, Reference::Id(user_id), user_id, common::IP_ADDRESS)
        .await
        .expect("session race fixture user should be soft-deleted");
    drop(ctx);
    commit(txn).await;
}

/// Creates one session in its own committed transaction, after `start` when given.
async fn create_session(
    state: &ServerState,
    user_id: i64,
    restricted: bool,
    start: Option<&Barrier>,
) -> String {
    let txn = begin(state).await;
    if let Some(start) = start {
        start.wait().await;
    }
    let token = SessionService::create(
        &ServiceContext::new(state, &txn),
        CreateSession {
            user_id,
            ip_address: common::IP_ADDRESS,
            user_agent: "deepwell-session-race".to_owned(),
            restricted,
        },
    )
    .await
    .expect("session creation should succeed");
    commit(txn).await;
    token
}

async fn set_expiry(
    txn: &DatabaseTransaction,
    session_token: &str,
    expires_at: OffsetDateTime,
) {
    let result = SessionTable::update_many()
        .col_expr(session::Column::ExpiresAt, Expr::value(expires_at))
        .filter(session::Column::SessionToken.eq(session_token))
        .exec(txn)
        .await
        .expect("session expiry should be set");
    assert_eq!(result.rows_affected, 1);
}

async fn stored_expiry(state: &ServerState, session_token: &str) -> OffsetDateTime {
    SessionTable::find_by_id(session_token)
        .one(&state.database)
        .await
        .expect("session lookup should succeed")
        .expect("session should be stored")
        .expires_at
}

/// Looks the session up in its own committed transaction and returns the expiry it reports.
async fn look_up_expiry(
    state: &ServerState,
    session_token: &str,
    start: Option<&Barrier>,
) -> Option<OffsetDateTime> {
    let txn = begin(state).await;
    if let Some(start) = start {
        start.wait().await;
    }
    let session =
        SessionService::get_optional(&ServiceContext::new(state, &txn), session_token)
            .await
            .expect("session lookup should succeed");
    commit(txn).await;
    session.map(|session| session.expires_at)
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

#[tokio::test]
async fn concurrent_logins_keep_the_account_at_the_live_session_cap() {
    let runner = TestRunner::setup().await;
    let state = Arc::clone(runner.state());
    let user_id = create_committed_user(&state, 50).await;
    let mfa_token = create_session(&state, user_id, true, None).await;

    let start = Barrier::new(CONCURRENT_REQUESTS);
    let created = timeout(
        WATCHDOG,
        join_all(
            (0..CONCURRENT_REQUESTS)
                .map(|_| create_session(&state, user_id, false, Some(&start))),
        ),
    )
    .await
    .expect("concurrent logins should finish");

    let live = SessionTable::find()
        .filter(session::Column::UserId.eq(user_id))
        .filter(session::Column::ExpiresAt.gt(now()))
        .all(&state.database)
        .await
        .expect("live sessions should be listed");
    let newest = create_session(&state, user_id, false, None).await;
    let newest_expiry = look_up_expiry(&state, &newest, None).await;
    delete_committed_user(&state, user_id).await;

    assert_eq!(
        live.len() as u64,
        SessionService::MAX_LIVE_SESSIONS_PER_USER
    );
    assert!(
        live.iter()
            .any(|session| session.session_token == mfa_token && session.restricted),
        "a login burst must not evict the restricted session of a pending MFA flow",
    );
    assert!(
        live.iter()
            .filter(|session| !session.restricted)
            .all(|session| created.contains(&session.session_token)),
    );
    assert!(
        newest_expiry.is_some(),
        "a login after the burst must keep its own session",
    );
    runner.teardown().await;
}

#[tokio::test]
async fn delayed_extension_keeps_the_newer_expiry_and_the_session() {
    let runner = TestRunner::setup().await;
    let state = Arc::clone(runner.state());
    let user_id = create_committed_user(&state, 51).await;
    let token = create_session(&state, user_id, false, None).await;
    let lifetime = state.config.normal_session_duration;

    let aging = begin(&state).await;
    set_expiry(&aging, &token, now() + lifetime / 4).await;
    commit(aging).await;

    let newer = begin(&state).await;
    set_expiry(&newer, &token, now() + lifetime * 2).await;
    let (delayed, ()) = timeout(WATCHDOG, async {
        tokio::join!(look_up_expiry(&state, &token, None), async {
            wait_until_blocking(&state, &newer).await;
            commit(newer).await;
        })
    })
    .await
    .expect("delayed session extension should finish");
    let stored = stored_expiry(&state, &token).await;
    delete_committed_user(&state, user_id).await;

    assert!(
        stored > now() + lifetime,
        "a delayed extension must not shorten the session",
    );
    assert_eq!(delayed, Some(stored));
    runner.teardown().await;
}

#[tokio::test]
async fn concurrent_extensions_keep_the_latest_expiry() {
    let runner = TestRunner::setup().await;
    let state = Arc::clone(runner.state());
    let user_id = create_committed_user(&state, 52).await;
    let token = create_session(&state, user_id, false, None).await;
    let lifetime = state.config.normal_session_duration;

    let aging = begin(&state).await;
    set_expiry(&aging, &token, now() + lifetime / 4).await;
    commit(aging).await;

    let start = Barrier::new(CONCURRENT_REQUESTS);
    let reported = timeout(
        WATCHDOG,
        join_all(
            (0..CONCURRENT_REQUESTS)
                .map(|_| look_up_expiry(&state, &token, Some(&start))),
        ),
    )
    .await
    .expect("concurrent session extensions should finish");
    let stored = stored_expiry(&state, &token).await;
    delete_committed_user(&state, user_id).await;

    let reported: Vec<_> = reported.into_iter().flatten().collect();
    assert_eq!(
        reported.len(),
        CONCURRENT_REQUESTS,
        "every overlapping lookup must keep the session",
    );
    assert_eq!(reported.iter().max(), Some(&stored));
    assert!(stored > now() + lifetime / 2);
    runner.teardown().await;
}
