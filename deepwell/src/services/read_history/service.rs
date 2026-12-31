use super::structs::{
    CheckReadHistoryInput, CheckReadHistoryOutput, ClearReadHistoryInput,
    ClearReadHistoryOutput, ListReadHistoryInput, ListReadHistoryOutput, MarkReadInput,
    ReadHistoryEntry, ReadHistoryStatus, UnmarkReadInput, UnmarkReadOutput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::user_read_history::{self, Entity as UserReadHistory};
use crate::services::ServiceContext;
use crate::utils::now;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, FromQueryResult,
    PaginatorTrait, QueryFilter, Statement, Value,
};
use std::collections::HashMap;

pub const DEFAULT_READ_HISTORY_LIMIT: u64 = 50;
pub const MAX_READ_HISTORY_LIMIT: u64 = 200;
pub const MAX_READ_HISTORY_CHECK_BATCH: usize = 200;

pub fn normalize_read_history_limit(limit: Option<u64>) -> u64 {
    limit
        .unwrap_or(DEFAULT_READ_HISTORY_LIMIT)
        .clamp(1, MAX_READ_HISTORY_LIMIT)
}

#[derive(Debug, FromQueryResult)]
struct ListedReadHistoryRow {
    #[sea_orm(nested)]
    entry: ReadHistoryEntry,
    total_count: i64,
}

#[derive(Debug)]
pub struct ReadHistoryService;

impl ReadHistoryService {
    pub async fn mark_read(
        ctx: &ServiceContext<'_>,
        input: MarkReadInput,
    ) -> Result<ReadHistoryEntry> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to record read history for user ID {} and page ID {}",
                    input.user_id, input.page_id
                ),
                ErrorType::User,
            )
        };

        let txn = ctx.transaction();
        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            "INSERT INTO user_read_history AS history (
                 user_id, site_id, page_id, last_read_revision_id,
                 read_count, first_read_at, last_read_at
             )
             SELECT $1, page.site_id, page.page_id, $4, 1, $5, $5
               FROM page
              WHERE page.page_id = $3
                AND page.site_id = $2
             ON CONFLICT (user_id, page_id) DO UPDATE
                SET last_read_revision_id =
                        COALESCE(EXCLUDED.last_read_revision_id, history.last_read_revision_id),
                    read_count = LEAST(history.read_count::BIGINT + 1, 2147483647)::INTEGER,
                    last_read_at = EXCLUDED.last_read_at
             RETURNING history.*,
                       (SELECT page.slug FROM page WHERE page.page_id = history.page_id) AS page_slug",
            [
                Value::from(input.user_id),
                Value::from(input.site_id),
                Value::from(input.page_id),
                Value::from(input.revision_id),
                Value::from(now()),
            ],
        );

        ReadHistoryEntry::find_by_statement(statement)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "page ID {} not found in site ID {}",
                        input.page_id, input.site_id
                    ),
                    ErrorType::PageNotFound,
                )
                .into()
            })
    }

    pub async fn unmark_read(
        ctx: &ServiceContext<'_>,
        input: UnmarkReadInput,
    ) -> Result<UnmarkReadOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to remove read history for user ID {} and page ID {}",
                    input.user_id, input.page_id
                ),
                ErrorType::User,
            )
        };
        let res = UserReadHistory::delete_many()
            .filter(
                Condition::all()
                    .add(user_read_history::Column::UserId.eq(input.user_id))
                    .add(user_read_history::Column::PageId.eq(input.page_id)),
            )
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Ok(UnmarkReadOutput {
            removed: res.rows_affected > 0,
        })
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        input: ListReadHistoryInput,
    ) -> Result<ListReadHistoryOutput> {
        let make_error = || {
            Error::new(
                format!("failed to list read history for user ID {}", input.user_id),
                ErrorType::User,
            )
        };
        let limit = normalize_read_history_limit(input.limit) as i64;
        let offset = i64::try_from(input.offset.unwrap_or(0)).unwrap_or(i64::MAX);

        let mut values = vec![
            Value::from(input.user_id),
            Value::from(limit),
            Value::from(offset),
        ];
        let site_condition = match input.site_id {
            Some(site_id) => {
                values.push(Value::from(site_id));
                "AND site_id = $4"
            }
            None => "",
        };
        let txn = ctx.transaction();
        let rows =
            ListedReadHistoryRow::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                format!(
                    "SELECT history.*, page.slug AS page_slug
                   FROM (
                       SELECT *, COUNT(*) OVER () AS total_count
                         FROM user_read_history
                        WHERE user_id = $1 {site_condition}
                        ORDER BY last_read_at DESC, read_history_id DESC
                        LIMIT $2 OFFSET $3
                   ) history
                   JOIN page ON page.page_id = history.page_id
                  ORDER BY history.last_read_at DESC, history.read_history_id DESC"
                ),
                values,
            ))
            .all(txn)
            .await
            .or_raise(make_error)?;

        let total_count = match rows.first() {
            Some(row) => row.total_count as usize,
            None if offset == 0 => 0,
            None => UserReadHistory::find()
                .filter(Self::owned_rows(input.user_id, input.site_id))
                .count(txn)
                .await
                .or_raise(make_error)? as usize,
        };
        let items: Vec<ReadHistoryEntry> =
            rows.into_iter().map(|row| row.entry).collect();
        let has_more = (offset as usize).saturating_add(items.len()) < total_count;

        Ok(ListReadHistoryOutput {
            items,
            total_count,
            has_more,
        })
    }

    fn owned_rows(user_id: i64, site_id: Option<i64>) -> Condition {
        Condition::all()
            .add(user_read_history::Column::UserId.eq(user_id))
            .add_option(site_id.map(|id| user_read_history::Column::SiteId.eq(id)))
    }

    pub async fn check(
        ctx: &ServiceContext<'_>,
        input: CheckReadHistoryInput,
    ) -> Result<CheckReadHistoryOutput> {
        if input.page_ids.len() > MAX_READ_HISTORY_CHECK_BATCH {
            bail!(Error::new(
                format!(
                    "cannot check more than {MAX_READ_HISTORY_CHECK_BATCH} pages at once"
                ),
                ErrorType::BadRequest,
            ));
        }
        if input.page_ids.is_empty() {
            return Ok(CheckReadHistoryOutput {
                statuses: Vec::new(),
            });
        }
        let make_error = || {
            Error::new(
                format!("failed to check read history for user ID {}", input.user_id),
                ErrorType::User,
            )
        };

        let txn = ctx.transaction();
        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            "SELECT history.page_id,
                    TRUE AS has_read,
                    history.read_count,
                    history.last_read_revision_id,
                    history.last_read_at,
                    EXISTS (
                        SELECT 1
                          FROM page_revision
                         WHERE page_revision.page_id = history.page_id
                           AND page_revision.revision_id > history.last_read_revision_id
                    ) AS has_unread_updates
               FROM user_read_history history
              WHERE history.user_id = $1
                AND history.page_id = ANY($2::BIGINT[])",
            [
                Value::from(input.user_id),
                Value::from(input.page_ids.clone()),
            ],
        );
        let rows: HashMap<i64, ReadHistoryStatus> =
            ReadHistoryStatus::find_by_statement(statement)
                .all(txn)
                .await
                .or_raise(make_error)?
                .into_iter()
                .map(|row| (row.page_id, row))
                .collect();

        let statuses = input
            .page_ids
            .into_iter()
            .map(|page_id| {
                rows.get(&page_id).cloned().unwrap_or(ReadHistoryStatus {
                    page_id,
                    has_read: false,
                    read_count: 0,
                    last_read_revision_id: None,
                    last_read_at: None,
                    has_unread_updates: false,
                })
            })
            .collect();

        Ok(CheckReadHistoryOutput { statuses })
    }

    pub async fn clear_for_user(
        ctx: &ServiceContext<'_>,
        input: ClearReadHistoryInput,
    ) -> Result<ClearReadHistoryOutput> {
        let make_error = || {
            Error::new(
                format!("failed to clear read history for user ID {}", input.user_id),
                ErrorType::User,
            )
        };
        let res = UserReadHistory::delete_many()
            .filter(Self::owned_rows(input.user_id, input.site_id))
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(ClearReadHistoryOutput {
            cleared_count: res.rows_affected,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::ServerState;
    use crate::services::context::test_state::state_with_database;
    use sea_orm::{
        DatabaseTransaction, DbBackend, IntoMockRow, MockDatabase, MockExecResult,
        MockRow, TransactionTrait,
    };
    use std::collections::BTreeMap;
    use time::OffsetDateTime;

    fn row<const N: usize>(cells: [(&'static str, Value); N]) -> MockRow {
        BTreeMap::from(cells).into_mock_row()
    }

    async fn harness(db: MockDatabase) -> (ServerState, DatabaseTransaction) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    async fn statements(
        state: ServerState,
        transaction: DatabaseTransaction,
    ) -> Vec<String> {
        transaction.commit().await.unwrap();
        state
            .database
            .clone()
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql != "BEGIN" && sql != "COMMIT")
            .collect()
    }

    #[test]
    fn limit_normalization_clamps_bounds() {
        assert_eq!(
            normalize_read_history_limit(None),
            DEFAULT_READ_HISTORY_LIMIT
        );
        assert_eq!(normalize_read_history_limit(Some(0)), 1);
        assert_eq!(
            normalize_read_history_limit(Some(999)),
            MAX_READ_HISTORY_LIMIT
        );
        assert_eq!(normalize_read_history_limit(Some(25)), 25);
    }

    const USER_ID: i64 = 42;
    const SITE_ID: i64 = 1;

    fn entry_cells() -> BTreeMap<&'static str, Value> {
        BTreeMap::from([
            ("read_history_id", Value::from(7i64)),
            ("user_id", Value::from(USER_ID)),
            ("site_id", Value::from(SITE_ID)),
            ("page_id", Value::from(10i64)),
            ("page_slug", Value::from("scp-173")),
            ("last_read_revision_id", Value::from(Some(20i64))),
            ("read_count", Value::from(3i32)),
            ("first_read_at", Value::from(OffsetDateTime::UNIX_EPOCH)),
            ("last_read_at", Value::from(OffsetDateTime::UNIX_EPOCH)),
        ])
    }

    fn listed_row(total_count: i64) -> MockRow {
        let mut cells = entry_cells();
        cells.insert("total_count", Value::from(total_count));
        cells.into_mock_row()
    }

    fn list_input(site_id: Option<i64>, offset: Option<u64>) -> ListReadHistoryInput {
        ListReadHistoryInput {
            user_id: USER_ID,
            site_id,
            limit: Some(1),
            offset,
        }
    }

    fn mark_input() -> MarkReadInput {
        MarkReadInput {
            user_id: USER_ID,
            site_id: SITE_ID,
            page_id: 10,
            revision_id: Some(20),
        }
    }

    #[tokio::test]
    async fn marking_a_page_read_is_one_statement() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[entry_cells().into_mock_row()]]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let entry = ReadHistoryService::mark_read(&ctx, mark_input())
            .await
            .unwrap();
        assert_eq!(entry.page_slug, "scp-173");
        assert_eq!(entry.read_count, 3);

        drop(ctx);
        let statements = statements(state, transaction).await;
        assert_eq!(statements.len(), 1);
        assert!(statements[0].contains("ON CONFLICT (user_id, page_id) DO UPDATE"));
    }

    #[tokio::test]
    async fn marking_a_page_outside_the_site_reports_it_missing() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([Vec::<MockRow>::new()]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = ReadHistoryService::mark_read(&ctx, mark_input())
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::PageNotFound);
    }

    #[tokio::test]
    async fn listing_reads_one_page_and_its_total_together() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[listed_row(5)]]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = ReadHistoryService::list(&ctx, list_input(Some(SITE_ID), Some(1)))
            .await
            .unwrap();
        assert_eq!(output.items[0].page_slug, "scp-173");
        assert_eq!(output.total_count, 5);
        assert!(output.has_more);

        drop(ctx);
        let statements = statements(state, transaction).await;
        assert_eq!(statements.len(), 1);
        assert!(statements[0].contains("AND site_id = "));
    }

    #[tokio::test]
    async fn listing_past_the_end_still_reports_the_total() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([Vec::<MockRow>::new()])
                .append_query_results([Vec::<MockRow>::new()])
                .append_query_results([[row([("num_items", Value::from(5i64))])]]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let empty = ReadHistoryService::list(&ctx, list_input(None, None))
            .await
            .unwrap();
        assert_eq!(empty.total_count, 0);

        let past_end = ReadHistoryService::list(&ctx, list_input(None, Some(9)))
            .await
            .unwrap();
        assert!(past_end.items.is_empty());
        assert_eq!(past_end.total_count, 5);
        assert!(!past_end.has_more);
    }

    #[tokio::test]
    async fn checking_pages_is_one_statement_in_request_order() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres).append_query_results([[row([
                ("page_id", Value::from(10i64)),
                ("has_read", Value::from(true)),
                ("read_count", Value::from(3i32)),
                ("last_read_revision_id", Value::from(Some(20i64))),
                (
                    "last_read_at",
                    Value::from(Some(OffsetDateTime::UNIX_EPOCH)),
                ),
                ("has_unread_updates", Value::from(true)),
            ])]]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = ReadHistoryService::check(
            &ctx,
            CheckReadHistoryInput {
                user_id: USER_ID,
                page_ids: vec![11, 10],
            },
        )
        .await
        .unwrap();
        assert_eq!(output.statuses[0].page_id, 11);
        assert!(!output.statuses[0].has_read);
        assert_eq!(output.statuses[1].page_id, 10);
        assert!(output.statuses[1].has_unread_updates);

        drop(ctx);
        assert_eq!(statements(state, transaction).await.len(), 1);
    }

    #[tokio::test]
    async fn clearing_one_site_filters_by_site() {
        let (state, transaction) =
            harness(MockDatabase::new(DbBackend::Postgres).append_exec_results([
                MockExecResult {
                    last_insert_id: 0,
                    rows_affected: 4,
                },
            ]))
            .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = ReadHistoryService::clear_for_user(
            &ctx,
            ClearReadHistoryInput {
                user_id: USER_ID,
                site_id: Some(SITE_ID),
            },
        )
        .await
        .unwrap();
        assert_eq!(output.cleared_count, 4);

        drop(ctx);
        assert!(statements(state, transaction).await[0].contains(r#""site_id" = 1"#));
    }
}
