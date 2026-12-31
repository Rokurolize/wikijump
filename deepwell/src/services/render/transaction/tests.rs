/*
 * services/render/transaction/tests.rs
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
use crate::services::context::test_database::TestDatabase;
use crate::services::context::test_state::state_with_database;
use sea_orm::DatabaseConnection;
use sea_orm::sqlx;
use sea_orm::sqlx::error::{DatabaseError, ErrorKind};
use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

/// The error PostgreSQL reports with this SQLSTATE.
#[derive(Debug)]
struct ServerError(&'static str);

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SQLSTATE {}", self.0)
    }
}

impl std::error::Error for ServerError {}

impl DatabaseError for ServerError {
    fn message(&self) -> &str {
        self.0
    }

    fn code(&self) -> Option<Cow<'_, str>> {
        Some(self.0.into())
    }

    fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
        self
    }

    fn as_error_mut(&mut self) -> &mut (dyn std::error::Error + Send + Sync + 'static) {
        self
    }

    fn into_error(self: Box<Self>) -> Box<dyn std::error::Error + Send + Sync> {
        self
    }

    fn kind(&self) -> ErrorKind {
        ErrorKind::Other
    }
}

fn server_error(sqlstate: &'static str) -> RuntimeErr {
    let error = sqlx::Error::Database(Box::new(ServerError(sqlstate)));
    RuntimeErr::SqlxError(Arc::new(error))
}

fn render_failure(cause: DbErr) -> Exn<Error> {
    Err::<(), _>(cause)
        .or_raise(|| Error::new("failed to save the page", ErrorType::Page))
        .unwrap_err()
}

#[test]
fn only_a_lock_timeout_marks_a_render_as_blocked() {
    for (cause, blocked) in [
        (DbErr::Query(server_error("55P03")), true),
        (DbErr::Exec(server_error("55P03")), true),
        (DbErr::Exec(server_error("40P01")), false),
        (
            DbErr::Query(RuntimeErr::SqlxError(Arc::new(sqlx::Error::PoolClosed))),
            false,
        ),
        (DbErr::Custom("55P03".to_owned()), false),
    ] {
        let case = format!("{cause:?}");
        let error = render_failure(cause);
        assert!(!is_render_lock_blocked(&error), "{case}");

        let classified = classify_render_lock_error(error);
        assert_eq!(is_render_lock_blocked(&classified), blocked, "{case}");
        let message = if blocked {
            "render transaction exceeded its database lock timeout"
        } else {
            "failed to save the page"
        };
        assert_eq!(classified.message, message, "{case}");
    }
}

#[test]
fn a_blocked_render_is_classified_once() {
    let once =
        classify_render_lock_error(render_failure(DbErr::Query(server_error("55P03"))));
    let before = format!("{once:?}");
    let twice = classify_render_lock_error(once);
    assert_eq!(format!("{twice:?}"), before);
}

#[tokio::test]
async fn render_transactions_start_with_a_lock_timeout_of_at_least_a_millisecond() {
    let runtime = TestDatabase::new().start().await;
    let timeout = runtime.state.config.render_lock_timeout.as_millis();
    begin_render_transaction(&runtime.state).await.unwrap();
    begin_render_ahead_transaction(&runtime.state)
        .await
        .unwrap();
    apply_render_lock_timeout(&runtime.transaction, Duration::ZERO)
        .await
        .unwrap();
    apply_render_lock_timeout(&runtime.transaction, Duration::MAX)
        .await
        .unwrap();

    let configured = runtime
        .statements()
        .into_iter()
        .filter(|sql| sql.starts_with("SELECT"))
        .collect::<Vec<_>>();
    let lock_timeout =
        |value: String| format!("SELECT set_config('lock_timeout', '{value}', true)");
    assert_eq!(
        configured,
        [
            lock_timeout(timeout.to_string()),
            format!(
                "{}, set_config('synchronous_commit', 'off', true)",
                lock_timeout(timeout.to_string())
            ),
            lock_timeout("1".to_owned()),
            lock_timeout(i64::MAX.to_string()),
        ]
    );
}

#[tokio::test]
async fn a_transaction_that_cannot_start_or_be_configured_is_an_error() {
    let disconnected = state_with_database(DatabaseConnection::default()).await;
    let refusing = TestDatabase::new().fails("set_config").start().await;
    let configuring = "failed to configure the render transaction";
    for (state, message, ahead_message) in [
        (
            &disconnected,
            "failed to begin render transaction",
            "failed to begin render-ahead transaction",
        ),
        (&refusing.state, configuring, configuring),
    ] {
        let error = begin_render_transaction(state).await.unwrap_err();
        assert_eq!(error.message, message);
        let error = begin_render_ahead_transaction(state).await.unwrap_err();
        assert_eq!(error.message, ahead_message);
    }
}
