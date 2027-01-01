/*
 * services/render/transaction.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::error::{Exn, exn_any_db_error, exn_any_error};
use crate::runtime::ServerState;
use sea_orm::{
    ConnectionTrait, DatabaseBackend, DatabaseTransaction, DbErr, RuntimeErr, Statement,
    TransactionTrait, Value,
};
use std::time::Duration;

const POSTGRES_LOCK_TIMEOUT_SQLSTATE: &str = "55P03";

pub(crate) async fn begin_render_transaction(
    state: &ServerState,
) -> Result<DatabaseTransaction> {
    let txn = state.database.begin().await.or_raise(|| {
        Error::new("failed to begin render transaction", ErrorType::Render)
    })?;
    apply_render_lock_timeout(&txn, state.config.render_lock_timeout).await?;
    Ok(txn)
}

pub(crate) async fn apply_render_lock_timeout(
    txn: &DatabaseTransaction,
    timeout: Duration,
) -> Result<()> {
    configure_render_transaction(
        txn,
        timeout,
        "SELECT set_config('lock_timeout', $1, true)",
    )
    .await
}

pub(crate) async fn begin_render_ahead_transaction(
    state: &ServerState,
) -> Result<DatabaseTransaction> {
    let txn = state.database.begin().await.or_raise(|| {
        Error::new(
            "failed to begin render-ahead transaction",
            ErrorType::Render,
        )
    })?;
    configure_render_transaction(
        &txn,
        state.config.render_lock_timeout,
        "SELECT set_config('lock_timeout', $1, true), set_config('synchronous_commit', 'off', true)",
    ).await?;
    Ok(txn)
}

async fn configure_render_transaction(
    txn: &DatabaseTransaction,
    timeout: Duration,
    sql: &'static str,
) -> Result<()> {
    let milliseconds = i64::try_from(timeout.as_millis())
        .unwrap_or(i64::MAX)
        .max(1);
    txn.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        sql,
        [Value::from(milliseconds.to_string())],
    ))
    .await
    .or_raise(|| {
        Error::new(
            "failed to configure the render transaction",
            ErrorType::Render,
        )
    })?;
    Ok(())
}

pub(crate) fn classify_render_lock_error(error: Exn<Error>) -> Exn<Error> {
    if is_render_lock_blocked(&error)
        || !exn_any_db_error(&error, is_lock_timeout_db_error)
    {
        error
    } else {
        error.raise(Error::new(
            "render transaction exceeded its database lock timeout",
            ErrorType::RenderLockBlocked,
        ))
    }
}

pub(crate) fn is_render_lock_blocked(error: &Exn<Error>) -> bool {
    exn_any_error(error, |error| {
        matches!(&error.error_type, ErrorType::RenderLockBlocked)
    })
}

fn is_lock_timeout_db_error(error: &DbErr) -> bool {
    let sqlx_error = match error {
        DbErr::Query(RuntimeErr::SqlxError(error))
        | DbErr::Exec(RuntimeErr::SqlxError(error)) => error.as_ref(),
        _ => return false,
    };
    sqlx_error.as_database_error().is_some_and(|error| {
        error.code().as_deref() == Some(POSTGRES_LOCK_TIMEOUT_SQLSTATE)
    })
}

#[cfg(test)]
mod tests;
