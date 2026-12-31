/*
 * services/forum/test_database.rs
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

use crate::error::prelude::{Result, StdResult};
use crate::models::{role, role_permission};
use crate::services::context::test_state::{sample_site, state_with_redis_reply};
use crate::services::{RequestContext, ServiceContext};
use crate::types::{Action, Permission, Resource};
use sea_orm::{
    DatabaseConnection, DatabaseConnectionType, DbBackend, DbErr, ExecResult,
    IntoMockRow, MockDatabase, MockDatabaseConnection, MockDatabaseTrait, MockExecResult,
    MockRow, QueryResult, Statement, Transaction, TransactionTrait, Value,
};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use time::OffsetDateTime;

pub(crate) const SITE_ID: i64 = 1;
pub(crate) const USER_ID: i64 = 60;

#[derive(Clone, Debug)]
enum Reply {
    Rows(Vec<MockRow>),
    Affected(u64),
    Error,
}

#[derive(Clone, Debug)]
struct Answer {
    fragment: String,
    reply: Reply,
    once: bool,
}

#[derive(Debug)]
struct Connection {
    answers: Vec<Answer>,
    fault: Option<usize>,
    log: Vec<Transaction>,
}

/// A database that answers each statement by the first registered SQL fragment it contains.
///
/// A statement nobody registered reads no rows, or changes one row when it returns none.
#[derive(Clone, Debug)]
pub(crate) struct TestDatabase {
    answers: Vec<Answer>,
    grants: HashSet<Permission<'static>>,
    user_id: Option<i64>,
    redis: &'static [u8],
}

pub(crate) fn row<const N: usize>(cells: [(&'static str, Value); N]) -> MockRow {
    BTreeMap::from(cells).into_mock_row()
}

impl TestDatabase {
    /// Requests come from [`USER_ID`] unless changed, on site [`SITE_ID`].
    pub(crate) fn new() -> Self {
        Self {
            answers: Vec::new(),
            grants: HashSet::new(),
            user_id: Some(USER_ID),
            redis: b":1\r\n",
        }
    }

    pub(crate) fn user(mut self, user_id: Option<i64>) -> Self {
        self.user_id = user_id;
        self
    }

    /// Redis sends this one reply to every command. Cached `View` permissions of a signed-in user read it too: `:1` allows and `:0` denies.
    pub(crate) fn redis(mut self, reply: &'static [u8]) -> Self {
        self.redis = reply;
        self
    }

    /// Gives every user of the site this permission, for all categories.
    pub(crate) fn grant(mut self, resource_type: Resource, action: Action) -> Self {
        self.grants.insert(Permission {
            resource_type,
            resource_category: None,
            action,
        });
        self
    }

    fn answer(mut self, fragment: impl Into<String>, reply: Reply, once: bool) -> Self {
        self.answers.push(Answer {
            fragment: fragment.into(),
            reply,
            once,
        });
        self
    }

    /// Answers every statement containing `fragment` with these rows.
    pub(crate) fn on<M: IntoMockRow>(
        self,
        fragment: impl Into<String>,
        rows: impl IntoIterator<Item = M>,
    ) -> Self {
        let rows = rows.into_iter().map(IntoMockRow::into_mock_row).collect();
        self.answer(fragment, Reply::Rows(rows), false)
    }

    /// Answers only the next statement containing `fragment` with these rows.
    pub(crate) fn once<M: IntoMockRow>(
        self,
        fragment: impl Into<String>,
        rows: impl IntoIterator<Item = M>,
    ) -> Self {
        let rows = rows.into_iter().map(IntoMockRow::into_mock_row).collect();
        self.answer(fragment, Reply::Rows(rows), true)
    }

    pub(crate) fn affects(self, fragment: impl Into<String>, rows: u64) -> Self {
        self.answer(fragment, Reply::Affected(rows), false)
    }

    pub(crate) fn fails(self, fragment: impl Into<String>) -> Self {
        self.answer(fragment, Reply::Error, false)
    }

    fn with_defaults(&self) -> Vec<Answer> {
        let mut database = self.clone();
        if !self.grants.is_empty() {
            let permissions =
                self.grants.iter().zip(1..).map(|(grant, permission_id)| {
                    role_permission::Model {
                        permission_id,
                        role_id: 7,
                        site_id: SITE_ID,
                        resource_type: grant.resource_type,
                        resource_category_id: None,
                        action: grant.action,
                    }
                });
            database = database
                .on(
                    r#"FROM "role" INNER JOIN "user_role""#,
                    [role::Model {
                        role_id: 7,
                        site_id: SITE_ID,
                        name: "staff".to_owned(),
                        description: String::new(),
                        from_wikidot: false,
                        is_virtual: false,
                        require_mfa: false,
                        parent_role_id: None,
                        revision: 0,
                        created_at: OffsetDateTime::UNIX_EPOCH,
                        updated_at: None,
                        deleted_at: None,
                    }],
                )
                .on(r#""role_permission"."role_id" IN"#, permissions);
        }
        database.on(r#"FROM "site" WHERE"#, [sample_site()]).answers
    }

    async fn execute<T>(
        &self,
        fault: Option<usize>,
        operation: impl AsyncFnOnce(&ServiceContext<'_>) -> T,
    ) -> (T, Vec<String>) {
        log::set_max_level(log::LevelFilter::Trace);
        let connection = MockDatabaseConnection::new(Connection {
            answers: self.with_defaults(),
            fault,
            log: Vec::new(),
        });
        let database = DatabaseConnection::from(
            DatabaseConnectionType::MockDatabaseConnection(Arc::new(connection)),
        );
        let state = state_with_redis_reply(database.clone(), self.redis).await;
        let transaction = database.begin().await.unwrap();
        let ctx =
            ServiceContext::new(&state, &transaction).with_request(RequestContext {
                user_id: self.user_id,
                site_id: Some(SITE_ID),
                ..Default::default()
            });
        ctx.cache_user_permissions_without_page_roles(
            self.user_id,
            SITE_ID,
            &self.grants,
        );
        let value = operation(&ctx).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = database
            .into_transaction_log()
            .iter()
            .flat_map(Transaction::statements)
            .map(ToString::to_string)
            .collect();
        (value, statements)
    }

    /// Runs `operation` and returns its value with the SQL it sent, parameters inlined.
    pub(crate) async fn run<T>(
        &self,
        operation: impl AsyncFnOnce(&ServiceContext<'_>) -> T,
    ) -> (T, Vec<String>) {
        self.execute(None, operation).await
    }

    /// Runs `operation` once for each statement it sends, with that statement failing.
    ///
    /// Returns the error messages in statement order, `"ok"` where the failure was tolerated, with adjacent repeats merged.
    pub(crate) async fn failures<T>(
        &self,
        operation: impl AsyncFn(&ServiceContext<'_>) -> Result<T>,
    ) -> Vec<String> {
        let mut messages = Vec::new();
        for fault in 0.. {
            let (value, statements) = self.execute(Some(fault), &operation).await;
            if statements.len() <= fault {
                break;
            }
            messages.push(match value {
                Ok(_) => "ok".to_owned(),
                Err(error) => error.message.clone(),
            });
        }
        messages.dedup();
        messages
    }
}

impl Connection {
    fn reply(&mut self, statement: &Statement) -> StdResult<Option<Reply>, DbErr> {
        let sql = statement.to_string();
        let index = self
            .answers
            .iter()
            .position(|it| sql.contains(&it.fragment));
        self.log.push(Transaction::one(statement.clone()));
        if self.fault == Some(self.log.len() - 1) {
            return Err(DbErr::Custom("offline".to_owned()));
        }
        let reply = index.map(|index| {
            if self.answers[index].once {
                self.answers.remove(index).reply
            } else {
                self.answers[index].reply.clone()
            }
        });
        match reply {
            Some(Reply::Error) => Err(DbErr::Custom("offline".to_owned())),
            reply => Ok(reply),
        }
    }
}

impl MockDatabaseTrait for Connection {
    fn execute(
        &mut self,
        _: usize,
        statement: Statement,
    ) -> StdResult<ExecResult, DbErr> {
        let rows_affected = match self.reply(&statement)? {
            Some(Reply::Affected(rows)) => rows,
            _ => 1,
        };
        MockDatabase::new(DbBackend::Postgres)
            .append_exec_results([MockExecResult {
                last_insert_id: 0,
                rows_affected,
            }])
            .execute(0, statement)
    }

    fn query(
        &mut self,
        _: usize,
        statement: Statement,
    ) -> StdResult<Vec<QueryResult>, DbErr> {
        let rows = match self.reply(&statement)? {
            Some(Reply::Rows(rows)) => rows,
            _ => Vec::new(),
        };
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([rows])
            .query(0, statement)
    }

    fn begin(&mut self) {}

    fn commit(&mut self) {}

    fn rollback(&mut self) {}

    fn drain_transaction_log(&mut self) -> Vec<Transaction> {
        std::mem::take(&mut self.log)
    }

    fn get_database_backend(&self) -> DbBackend {
        DbBackend::Postgres
    }

    fn ping(&self) -> StdResult<(), DbErr> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::PermissionService;
    use crate::services::context::test_state::sample_page;
    use crate::services::permission::CheckPermissionContext;
    use sea_orm::ConnectionTrait;

    #[tokio::test]
    async fn statements_are_answered_by_fragment_and_logged_with_their_parameters() {
        let database = TestDatabase::new()
            .once("tag_a", [row([("n", 1_i64.into())])])
            .on("tag_a", [row([("n", 2_i64.into())])])
            .affects("UPDATE tag", 3)
            .fails("DELETE");
        let read = async |ctx: &ServiceContext<'_>| {
            let row = ctx
                .transaction()
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "SELECT n FROM tag_a WHERE id = $1",
                    [5_i64.into()],
                ))
                .await
                .unwrap()
                .unwrap();
            row.try_get::<i64>("", "n").unwrap()
        };
        let change = async |ctx: &ServiceContext<'_>, sql: &str| {
            ctx.transaction()
                .execute_unprepared(sql)
                .await
                .map(|result| result.rows_affected())
        };

        let (values, statements) = database
            .run(async |ctx| {
                (
                    [read(ctx).await, read(ctx).await, read(ctx).await],
                    change(ctx, "UPDATE tag SET n = 1").await,
                    change(ctx, "UPDATE other SET n = 1").await,
                    change(ctx, "DELETE FROM tag").await,
                    ctx.state().database.ping().await,
                    ctx.transaction().begin().await.unwrap().rollback().await,
                )
            })
            .await;

        assert_eq!(values.0, [1, 2, 2]);
        assert_eq!(values.1, Ok(3));
        assert_eq!(values.2, Ok(1));
        assert_eq!(values.3, Err(DbErr::Custom("offline".to_owned())));
        assert_eq!((values.4, values.5), (Ok(()), Ok(())));
        assert_eq!(statements.len(), 6);
        assert_eq!(statements[0], "SELECT n FROM tag_a WHERE id = 5");
    }

    async fn may(
        ctx: &ServiceContext<'_>,
        resource_type: Resource,
        action: Action,
    ) -> Result<bool> {
        PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id: ctx.request().user_id,
                site_id: SITE_ID,
                page_reference: None,
            },
            Permission {
                resource_type,
                resource_category: None,
                action,
            },
        )
        .await
    }

    #[tokio::test]
    async fn grants_reach_site_wide_page_and_cached_permission_checks() {
        let nobody = TestDatabase::new();
        let editor = nobody.clone().grant(Resource::Site, Action::Edit);
        let edits = async |ctx: &ServiceContext<'_>| {
            may(ctx, Resource::Site, Action::Edit).await.unwrap()
        };
        assert!(!nobody.run(edits).await.0);
        assert!(editor.run(edits).await.0);

        let reader = nobody.clone().grant(Resource::Page, Action::View);
        let opens_page = async |ctx: &ServiceContext<'_>| {
            let user_id = ctx.request().user_id;
            PermissionService::check_user_can_view_page(ctx, user_id, &sample_page())
                .await
                .unwrap()
        };
        assert!(!nobody.run(opens_page).await.0);
        assert!(reader.run(opens_page).await.0);

        let views = async |ctx: &ServiceContext<'_>| {
            may(ctx, Resource::Page, Action::View).await.unwrap()
        };
        assert!(reader.run(views).await.0);
        assert!(!reader.clone().redis(b":0\r\n").run(views).await.0);
        assert!(!nobody.user(None).run(views).await.0);
    }

    #[tokio::test]
    async fn failures_name_the_error_of_each_statement() {
        let editor = TestDatabase::new().grant(Resource::Site, Action::Edit);
        let check =
            async |ctx: &ServiceContext<'_>| may(ctx, Resource::Site, Action::Edit).await;
        assert_eq!(
            editor.failures(check).await,
            ["failed to check permissions"]
        );
        let tolerant = async |ctx: &ServiceContext<'_>| {
            let _ = check(ctx).await;
            Ok(())
        };
        assert_eq!(editor.failures(tolerant).await, ["ok"]);
    }
}
