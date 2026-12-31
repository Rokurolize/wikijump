/*
 * services/user/test_support.rs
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

use crate::error::prelude::{ErrorType, Result};
use crate::runtime::ServerStateInner;
use crate::services::ServiceContext;
use crate::services::context::RequestContext;
use crate::services::context::test_state::state_with_database;
use redis::aio::MultiplexedConnection;
use redis::{AsyncConnectionConfig, FromRedisValue, RedisConnectionInfo};
use sea_orm::{
    DatabaseConnection, DbBackend, DbErr, IntoMockRow, MockDatabase, MockExecResult,
    MockRow, TransactionTrait, Value,
};
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncWriteExt, DuplexStream};

const TRANSACTION_CONTROL: [&str; 5] =
    ["BEGIN", "COMMIT", "ROLLBACK", "SAVEPOINT", "RELEASE"];

#[derive(Clone, Debug)]
enum Answer {
    Rows(Vec<MockRow>),
    Affected(u64),
    Failure { reads: bool },
}

async fn serve_redis(
    mut stream: DuplexStream,
    replies: Vec<&'static [u8]>,
    commands: Arc<Mutex<Vec<String>>>,
) {
    let mut decoder = Default::default();
    let mut answered = 0;
    while let Ok(command) =
        redis::parse_redis_value_async(&mut decoder, &mut stream).await
    {
        let command = Vec::<String>::from_redis_value(command).unwrap().join(" ");
        // The client introduces itself before the first real command.
        if command.starts_with("CLIENT ") {
            stream.write_all(b"+OK\r\n").await.unwrap();
            continue;
        }
        commands.lock().unwrap().push(command);
        let reply = replies[answered.min(replies.len() - 1)];
        answered += 1;
        stream.write_all(reply).await.unwrap();
    }
}

/// The database's answers to the statements of one service call, in the order the call issues them.
#[derive(Clone, Debug)]
pub(crate) struct Script {
    answers: Vec<Answer>,
    redis_replies: Vec<&'static [u8]>,
    redis_commands: Arc<Mutex<Vec<String>>>,
    request: RequestContext,
    configure: fn(&mut ServerStateInner),
}

impl Default for Script {
    fn default() -> Self {
        Self {
            answers: Vec::new(),
            redis_replies: vec![b"+OK\r\n"],
            redis_commands: Arc::default(),
            request: RequestContext::default(),
            configure: |_| (),
        }
    }
}

impl Script {
    pub(crate) fn rows<M: IntoMockRow>(
        mut self,
        rows: impl IntoIterator<Item = M>,
    ) -> Self {
        let rows = rows.into_iter().map(IntoMockRow::into_mock_row).collect();
        self.answers.push(Answer::Rows(rows));
        self
    }

    pub(crate) fn no_rows(self) -> Self {
        self.rows(Vec::<MockRow>::new())
    }

    /// Answers with one row that holds only `column`, as `COUNT` and `INSERT ... RETURNING` do.
    pub(crate) fn value(self, column: &'static str, value: impl Into<Value>) -> Self {
        self.rows([BTreeMap::from([(column, value.into())])])
    }

    /// Answers a statement that reports only the number of rows it changed.
    pub(crate) fn affected(mut self, rows: u64) -> Self {
        self.answers.push(Answer::Affected(rows));
        self
    }

    /// Answers Redis commands in order, repeating the last reply once the others are used up.
    pub(crate) fn redis(mut self, replies: &[&'static [u8]]) -> Self {
        self.redis_replies = replies.to_vec();
        self
    }

    /// The commands sent to Redis by every run of this script and its copies so far.
    pub(crate) fn redis_commands(&self) -> Vec<String> {
        self.redis_commands.lock().unwrap().clone()
    }

    /// Changes the server state, such as its config, before each run.
    pub(crate) fn configure(mut self, configure: fn(&mut ServerStateInner)) -> Self {
        self.configure = configure;
        self
    }

    pub(crate) fn request(mut self, request: RequestContext) -> Self {
        self.request = request;
        self
    }

    /// The same script up to `index`, where the database fails instead of answering.
    pub(crate) fn failing_at(&self, index: usize) -> Self {
        let mut answers = self.answers[..=index].to_vec();
        let reads = matches!(answers[index], Answer::Rows(_));
        answers[index] = Answer::Failure { reads };
        Self {
            answers,
            ..self.clone()
        }
    }

    fn connection(&self) -> DatabaseConnection {
        let offline = || DbErr::Custom(str!("database offline"));
        self.answers
            .iter()
            .cloned()
            .fold(
                MockDatabase::new(DbBackend::Postgres),
                |database, answer| match answer {
                    Answer::Rows(rows) => database.append_query_results([rows]),
                    Answer::Affected(rows_affected) => {
                        database.append_exec_results([MockExecResult {
                            last_insert_id: 0,
                            rows_affected,
                        }])
                    }
                    Answer::Failure { reads: true } => {
                        database.append_query_errors([offline()])
                    }
                    Answer::Failure { reads: false } => {
                        database.append_exec_errors([offline()])
                    }
                },
            )
            .into_connection()
    }

    async fn redis_connection(&self) -> MultiplexedConnection {
        let (client, server) = tokio::io::duplex(64 * 1024);
        let commands = Arc::clone(&self.redis_commands);
        tokio::spawn(serve_redis(server, self.redis_replies.clone(), commands));
        let (connection, driver) = MultiplexedConnection::new_with_config(
            &RedisConnectionInfo::default(),
            client,
            AsyncConnectionConfig::default(),
        )
        .await
        .unwrap();
        tokio::spawn(driver);
        connection
    }

    /// Runs `call` and returns its output with the statements it sent, after checking that it sent exactly one statement per scripted answer.
    pub(crate) async fn run<T>(
        &self,
        call: impl AsyncFnOnce(&ServiceContext<'_>) -> T,
    ) -> (T, Vec<String>) {
        log::set_max_level(log::LevelFilter::Trace);
        let database = self.connection();
        let mut state = state_with_database(database.clone()).await;
        let server = Arc::get_mut(&mut state).expect("the state is not shared yet");
        server.redis = self.redis_connection().await;
        (self.configure)(server);
        let transaction = database.begin().await.unwrap();
        let ctx =
            ServiceContext::new(&state, &transaction).with_request(self.request.clone());
        let output = call(&ctx).await;
        drop(ctx);
        transaction.commit().await.unwrap();

        let statements: Vec<String> = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| !TRANSACTION_CONTROL.iter().any(|word| sql.starts_with(word)))
            .collect();
        assert_eq!(statements.len(), self.answers.len(), "{statements:#?}");
        (output, statements)
    }

    /// Checks that a database failure at any statement stops the call there and surfaces as `expected`.
    pub(crate) async fn assert_failures_surface<T: Debug>(
        &self,
        expected: ErrorType,
        call: impl AsyncFn(&ServiceContext<'_>) -> Result<T>,
    ) {
        for index in 0..self.answers.len() {
            let (output, statements) = self.failing_at(index).run(&call).await;
            let error = output.expect_err("a database failure must not be ignored");
            assert_eq!(error.error_type, expected, "after {statements:#?}");
        }
    }
}
