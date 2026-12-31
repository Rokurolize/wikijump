/*
 * services/context/test_database.rs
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

//! A database double that answers statements by what they ask instead of by the order in which they arrive.
//!
//! Each rule names SQL fragments, and the first rule whose fragments all occur in a statement answers it. Statements are compared with their values written in, so `"page_id" = 10` is a valid fragment. A statement that no rule matches is answered like an empty database: no rows, or zero rows affected.

use super::{RequestContext, ServiceContext};
use crate::error::prelude::Result;
use crate::models::role_permission;
use crate::runtime::ServerState;
use crate::services::context::test_state::{
    REDIS_EMPTY, sample_role, state_with_redis_reply,
};
use crate::types::{Action, Resource};
use sea_orm::sea_query::OptionEnum;
use sea_orm::{
    DatabaseConnection, DatabaseConnectionType, DatabaseTransaction, DbBackend, DbErr,
    ExecResult, IntoMockRow, MockDatabase, MockDatabaseConnection, MockDatabaseTrait,
    MockExecResult, MockRow, QueryResult, Statement, Transaction, TransactionTrait,
    Value,
};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

/// Redis replies `1` to every command, which a cached permission reads as "allowed".
pub(crate) const REDIS_ONE: &[u8] = b"$1\r\n1\r\n";
/// Redis refuses every command.
pub(crate) const REDIS_ERROR: &[u8] = b"-ERR redis is unavailable\r\n";

const INJECTED_FAILURE: &str = "injected database failure";

pub(crate) trait Fragments {
    fn fragments(self) -> Vec<String>;
}

impl Fragments for &str {
    fn fragments(self) -> Vec<String> {
        vec![self.to_owned()]
    }
}

impl<const N: usize> Fragments for [&str; N] {
    fn fragments(self) -> Vec<String> {
        self.map(str::to_owned).to_vec()
    }
}

#[derive(Debug, Clone)]
enum Answer {
    Rows(Vec<MockRow>),
    Affected(u64),
    Failure,
}

impl fmt::Display for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Answer::Rows(rows) => write!(f, "{} rows", rows.len()),
            Answer::Affected(count) => write!(f, "{count} affected"),
            Answer::Failure => write!(f, "failure"),
        }
    }
}

#[derive(Debug, Clone)]
struct Rule {
    fragments: Vec<String>,
    answer: Answer,
    uses_left: Option<usize>,
}

#[derive(Debug, Default)]
struct Shared {
    rules: Vec<Rule>,
    log: Vec<String>,
    statements: usize,
    fail_at: Option<usize>,
    failed: Option<String>,
}

impl Shared {
    fn answer(&mut self, sql: String) -> Answer {
        let index = self.statements;
        self.statements += 1;
        let answer = if self.fail_at == Some(index) {
            self.failed = Some(sql.clone());
            Answer::Failure
        } else {
            self.rules
                .iter_mut()
                .find(|rule| {
                    rule.uses_left != Some(0)
                        && rule.fragments.iter().all(|part| sql.contains(part))
                })
                .map_or(Answer::Rows(Vec::new()), |rule| {
                    rule.uses_left = rule.uses_left.map(|uses| uses - 1);
                    rule.answer.clone()
                })
        };
        println!("[{index}] {sql}\n    -> {answer}");
        self.log.push(sql);
        answer
    }
}

#[derive(Debug, Clone)]
struct Connection(Arc<Mutex<Shared>>);

impl MockDatabaseTrait for Connection {
    fn execute(&mut self, _: usize, statement: Statement) -> DbResult<ExecResult> {
        let rows_affected = match self.0.lock().unwrap().answer(statement.to_string()) {
            Answer::Affected(count) => count,
            Answer::Rows(rows) => rows.len() as u64,
            Answer::Failure => return Err(injected_failure()),
        };
        MockDatabase::new(DbBackend::Postgres)
            .append_exec_results([MockExecResult {
                last_insert_id: 0,
                rows_affected,
            }])
            .execute(0, statement)
    }

    fn query(&mut self, _: usize, statement: Statement) -> DbResult<Vec<QueryResult>> {
        let rows = match self.0.lock().unwrap().answer(statement.to_string()) {
            Answer::Rows(rows) => rows,
            Answer::Affected(_) => Vec::new(),
            Answer::Failure => return Err(injected_failure()),
        };
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([rows])
            .query(0, statement)
    }

    fn begin(&mut self) {
        self.0.lock().unwrap().log.push("BEGIN".to_owned());
    }

    fn commit(&mut self) {
        self.0.lock().unwrap().log.push("COMMIT".to_owned());
    }

    fn rollback(&mut self) {
        self.0.lock().unwrap().log.push("ROLLBACK".to_owned());
    }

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

type DbResult<T> = std::result::Result<T, DbErr>;

fn injected_failure() -> DbErr {
    DbErr::Custom(INJECTED_FAILURE.to_owned())
}

/// A row for a query that selects named columns rather than a whole entity.
///
/// `into_tuple` reads mock columns in alphabetical order of their names, so name tuple columns `"0"`, `"1"` and so on.
pub(crate) fn row<const N: usize>(columns: [(&str, Value); N]) -> MockRow {
    columns
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect::<BTreeMap<_, _>>()
        .into_mock_row()
}

/// A driver returns enum columns as text, but a mock row keeps the typed value, which the entity then cannot read.
fn stored_row(row: impl IntoMockRow) -> MockRow {
    row.into_mock_row()
        .into_column_value_tuples()
        .map(|(name, value)| match value {
            Value::Enum(OptionEnum::Some(label)) => (name, label.value.as_ref().into()),
            Value::Enum(OptionEnum::None(_)) => (name, Value::String(None)),
            value => (name, value),
        })
        .collect::<BTreeMap<_, _>>()
        .into_mock_row()
}

#[derive(Debug, Clone)]
pub(crate) struct TestDatabase {
    rules: Vec<Rule>,
    redis: &'static [u8],
    request: RequestContext,
}

impl TestDatabase {
    pub(crate) fn new() -> Self {
        TestDatabase {
            rules: Vec::new(),
            redis: REDIS_EMPTY,
            request: RequestContext::default(),
        }
    }

    fn rule(
        mut self,
        on: impl Fragments,
        answer: Answer,
        uses_left: Option<usize>,
    ) -> Self {
        self.rules.push(Rule {
            fragments: on.fragments(),
            answer,
            uses_left,
        });
        self
    }

    /// Answers every matching statement with these rows.
    pub(crate) fn rows<R: IntoMockRow>(
        self,
        on: impl Fragments,
        rows: impl IntoIterator<Item = R>,
    ) -> Self {
        let rows = rows.into_iter().map(stored_row).collect();
        self.rule(on, Answer::Rows(rows), None)
    }

    /// Answers the next matching statement with these rows, then leaves later ones to the rules after it.
    pub(crate) fn rows_once<R: IntoMockRow>(
        self,
        on: impl Fragments,
        rows: impl IntoIterator<Item = R>,
    ) -> Self {
        let rows = rows.into_iter().map(stored_row).collect();
        self.rule(on, Answer::Rows(rows), Some(1))
    }

    /// Reports this many affected rows for every matching statement that returns no rows.
    pub(crate) fn affects(self, on: impl Fragments, count: u64) -> Self {
        self.rule(on, Answer::Affected(count), None)
    }

    /// Fails every matching statement.
    pub(crate) fn fails(self, on: impl Fragments) -> Self {
        self.rule(on, Answer::Failure, None)
    }

    /// Gives every user one role that holds exactly these permissions, not limited to a category.
    pub(crate) fn grants<const N: usize>(
        self,
        permissions: [(Resource, Action); N],
    ) -> Self {
        let permissions =
            permissions.map(|(resource_type, action)| role_permission::Model {
                permission_id: 1,
                role_id: sample_role().role_id,
                site_id: sample_role().site_id,
                resource_type,
                resource_category_id: None,
                action,
            });
        self.rows::<role_permission::Model>(
            ["FROM \"role_permission\"", "\"action\" ="],
            [],
        )
        .rows("FROM \"role_permission\"", permissions)
        .rows("FROM \"role\"", [sample_role()])
    }

    pub(crate) fn redis(mut self, reply: &'static [u8]) -> Self {
        self.redis = reply;
        self
    }

    pub(crate) fn request(mut self, request: RequestContext) -> Self {
        self.request = request;
        self
    }

    /// Log arguments are evaluated from here on in the whole test process, as they are in production.
    pub(crate) async fn start(self) -> TestRuntime {
        log::set_max_level(log::LevelFilter::Trace);
        let shared = Arc::new(Mutex::new(Shared::default()));
        let database: DatabaseConnection =
            DatabaseConnectionType::MockDatabaseConnection(Arc::new(
                MockDatabaseConnection::new(Connection(shared.clone())),
            ))
            .into();
        let state = state_with_redis_reply(database.clone(), self.redis).await;
        let transaction = database.begin().await.unwrap();
        shared.lock().unwrap().rules.clone_from(&self.rules);
        TestRuntime {
            state,
            transaction,
            shared,
            scenario: self,
        }
    }
}

/// A running scenario. Its statements are printed, so a failing test shows what was asked and answered.
#[derive(Debug)]
pub(crate) struct TestRuntime {
    pub(crate) state: ServerState,
    pub(crate) transaction: DatabaseTransaction,
    shared: Arc<Mutex<Shared>>,
    scenario: TestDatabase,
}

impl TestRuntime {
    pub(crate) fn ctx(&self) -> ServiceContext<'_> {
        ServiceContext::new(&self.state, &self.transaction)
            .with_request(self.scenario.request.clone())
    }

    /// Every statement so far, with its values written in.
    pub(crate) fn statements(&self) -> Vec<String> {
        self.shared.lock().unwrap().log.clone()
    }

    /// How many statements so far contain all the fragments.
    pub(crate) fn count(&self, on: impl Fragments) -> usize {
        let fragments = on.fragments();
        self.statements()
            .iter()
            .filter(|sql| fragments.iter().all(|part| sql.contains(part)))
            .count()
    }

    fn restart(&self, fail_at: usize) {
        let mut shared = self.shared.lock().unwrap();
        *shared = Shared {
            rules: self.scenario.rules.clone(),
            fail_at: Some(fail_at),
            ..Default::default()
        };
    }

    /// Repeats the call with its first statement failing, then its second, and so on, and requires each failure to come back as an error that still carries the database's own.
    ///
    /// The call must succeed when nothing fails. Returns how many statements were failed.
    pub(crate) async fn assert_every_failure_is_reported<T>(
        &self,
        call: impl AsyncFn(&ServiceContext<'_>) -> Result<T>,
    ) -> usize {
        let swallowed = self.swallowed_failures(call).await;
        assert_eq!(swallowed.1, Vec::<String>::new(), "failures were swallowed");
        swallowed.0
    }

    /// Like `assert_every_failure_is_reported`, but returns the number of failed statements and the ones whose failure the call survived.
    pub(crate) async fn swallowed_failures<T>(
        &self,
        call: impl AsyncFn(&ServiceContext<'_>) -> Result<T>,
    ) -> (usize, Vec<String>) {
        let mut swallowed = Vec::new();
        let mut index = 0;
        loop {
            self.restart(index);
            let outcome = call(&self.ctx()).await;
            let Some(failed) = self.shared.lock().unwrap().failed.take() else {
                let error = outcome.err().map(|error| format!("{error:?}"));
                assert_eq!(error, None, "the call fails without an injected failure");
                assert!(index > 0, "the call runs no statement");
                self.shared.lock().unwrap().fail_at = None;
                return (index, swallowed);
            };
            match outcome {
                Ok(_) => swallowed.push(failed),
                Err(error) => assert!(format!("{error:?}").contains(INJECTED_FAILURE)),
            }
            index += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::prelude::{Error, ErrorType, ResultExt};
    use crate::models::page::{self, Entity as Page};
    use crate::services::context::test_state::{sample_page, sample_site};
    use crate::services::job::{Job, JobService};
    use crate::types::Permission;
    use sea_orm::sea_query::Enum;
    use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};

    async fn page_slugs(ctx: &ServiceContext<'_>) -> Result<Vec<String>> {
        let make_error = || Error::new("failed to read slugs", ErrorType::Page);
        let first = Page::find_by_id(10)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let second = Page::find()
            .filter(page::Column::Slug.eq("other"))
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(first
            .into_iter()
            .chain(second)
            .map(|page| page.slug)
            .collect())
    }

    #[tokio::test]
    async fn the_first_rule_with_uses_left_answers_whatever_the_order() {
        let runtime = TestDatabase::new()
            .rows_once("\"slug\" = 'other'", [sample_page()])
            .rows(["FROM \"page\"", "\"page_id\" = 10"], [sample_page()])
            .start()
            .await;
        let ctx = runtime.ctx();
        assert_eq!(page_slugs(&ctx).await.unwrap(), ["sample", "sample"]);
        assert_eq!(page_slugs(&ctx).await.unwrap(), ["sample"]);
        assert_eq!(runtime.count("FROM \"page\""), 4);
        assert_eq!(runtime.statements()[0], "BEGIN");
    }

    #[tokio::test]
    async fn every_database_failure_is_tried_in_turn() {
        let runtime = TestDatabase::new().start().await;
        assert_eq!(
            runtime.assert_every_failure_is_reported(page_slugs).await,
            2
        );

        let (failed, swallowed) = runtime
            .swallowed_failures(async |ctx| {
                let _ = Page::find_by_id(7).one(ctx.transaction()).await;
                page_slugs(ctx).await
            })
            .await;
        assert_eq!(failed, 3);
        assert_eq!(swallowed.len(), 1);
        page_slugs(&runtime.ctx()).await.unwrap();
        assert!(swallowed[0].contains("\"page_id\" = 7"));
    }

    #[tokio::test]
    async fn statements_report_rows_affected_rows_and_failures() {
        let runtime = TestDatabase::new()
            .affects("DELETE", 3)
            .rows("UPDATE", [row([("0", Value::from(1_i64))])])
            .fails("TRUNCATE")
            .start()
            .await;
        let txn = &runtime.transaction;
        let deleted = txn.execute_unprepared("DELETE FROM page").await.unwrap();
        assert_eq!(deleted.rows_affected(), 3);
        let updated = txn.execute_unprepared("UPDATE page").await.unwrap();
        assert_eq!(updated.rows_affected(), 1);
        txn.execute_unprepared("TRUNCATE page").await.unwrap_err();

        let query = |sql| Statement::from_string(DbBackend::Postgres, sql);
        let row = txn
            .query_one_raw(query("UPDATE page RETURNING page_id"))
            .await
            .unwrap();
        assert_eq!(row.unwrap().try_get_by_index::<i64>(0).unwrap(), 1);
        assert!(
            txn.query_all_raw(query("DELETE FROM page"))
                .await
                .unwrap()
                .is_empty()
        );
        txn.query_all_raw(query("TRUNCATE page")).await.unwrap_err();
    }

    #[tokio::test]
    async fn nested_transactions_and_pings_reach_the_double() {
        let runtime = TestDatabase::new().start().await;
        runtime
            .transaction
            .begin()
            .await
            .unwrap()
            .commit()
            .await
            .unwrap();
        runtime
            .transaction
            .begin()
            .await
            .unwrap()
            .rollback()
            .await
            .unwrap();
        runtime.state.database.ping().await.unwrap();
        assert_eq!(
            runtime.statements(),
            ["BEGIN", "BEGIN", "COMMIT", "BEGIN", "ROLLBACK"],
        );
        assert!(
            runtime
                .state
                .database
                .clone()
                .into_transaction_log()
                .is_empty()
        );
    }

    async fn may_edit(scenario: TestDatabase, action: Action) -> bool {
        let request = RequestContext {
            user_id: Some(1),
            site_id: Some(1),
            ..Default::default()
        };
        let runtime = scenario
            .rows("FROM \"site\"", [sample_site()])
            .request(request)
            .start()
            .await;
        runtime
            .ctx()
            .user_has_permission(Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action,
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn grants_allow_only_the_listed_actions() {
        let granted = || TestDatabase::new().grants([(Resource::Page, Action::Edit)]);
        assert!(may_edit(granted(), Action::Edit).await);
        assert!(!may_edit(granted(), Action::Delete).await);
        assert!(!may_edit(granted(), Action::View).await);
        assert!(may_edit(granted().redis(REDIS_ONE), Action::View).await);
    }

    #[tokio::test]
    async fn an_empty_redis_accepts_jobs_and_a_broken_one_refuses_them() {
        let queue = async |scenario: TestDatabase| {
            let mut rsmq = scenario.start().await.ctx().rsmq();
            JobService::queue_job_inner(&mut rsmq, &Job::PruneText, None).await
        };
        queue(TestDatabase::new()).await.unwrap();
        queue(TestDatabase::new().redis(REDIS_ERROR))
            .await
            .unwrap_err();
    }

    #[test]
    fn enum_columns_are_stored_as_text() {
        let typed = |label| Value::Enum(label);
        let label = Enum {
            type_name: "color".into(),
            value: "red".into(),
        };
        let stored = stored_row(row([
            ("none", typed(OptionEnum::None("color".into()))),
            ("some", typed(OptionEnum::Some(Box::new(label)))),
        ]));
        assert_eq!(stored.try_get::<String, _>("some").unwrap(), "red");
        assert_eq!(stored.try_get::<Option<String>, _>("none").unwrap(), None);
    }
}
