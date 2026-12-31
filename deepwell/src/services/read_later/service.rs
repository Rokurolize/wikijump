use super::structs::{
    AddReadLaterInput, ListReadLaterInput, ListReadLaterOutput, MoveReadLaterInput,
    ReadLaterEntry, RemoveReadLaterInput, RemoveReadLaterOutput, ReorderReadLaterInput,
    ReorderReadLaterOutput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::user_read_later::{self, Entity as UserReadLater};
use crate::services::ServiceContext;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter,
    QueryOrder, QuerySelect, Select, Set, Statement, Value,
};
use std::collections::{HashMap, HashSet};

pub const MAX_READ_LATER_NOTE_LENGTH: usize = 500;
pub const MAX_READ_LATER_ITEMS: usize = 1000;
pub const DEFAULT_READ_LATER_LIMIT: u64 = 50;
pub const MAX_READ_LATER_LIMIT: u64 = 200;

pub fn normalize_read_later_note(note: Option<String>) -> Result<Option<String>> {
    let Some(raw) = note else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_READ_LATER_NOTE_LENGTH {
        bail!(Error::new(
            format!(
                "read-later note must be at most {MAX_READ_LATER_NOTE_LENGTH} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

pub fn compute_reordered_page_ids(
    current_order: &[i64],
    requested_order: &[i64],
) -> Result<Vec<i64>> {
    let current_set: HashSet<i64> = current_order.iter().copied().collect();
    let mut seen = HashSet::with_capacity(requested_order.len());
    let mut result = Vec::with_capacity(current_order.len());

    for &page_id in requested_order {
        if !seen.insert(page_id) {
            bail!(Error::new(
                format!("duplicate page ID {page_id} in read-later reorder request"),
                ErrorType::BadRequest,
            ));
        }
        if !current_set.contains(&page_id) {
            bail!(Error::new(
                format!("page ID {page_id} is not in the user's read-later list"),
                ErrorType::BadRequest,
            ));
        }
        result.push(page_id);
    }

    for &page_id in current_order {
        if !seen.contains(&page_id) {
            result.push(page_id);
        }
    }

    Ok(result)
}

pub fn compute_moved_page_ids(
    current_order: &[i64],
    page_id: i64,
    target_position: usize,
) -> Result<Vec<i64>> {
    let Some(current_idx) = current_order.iter().position(|&id| id == page_id) else {
        bail!(Error::new(
            format!("page ID {page_id} is not in the user's read-later list"),
            ErrorType::PageNotFound,
        ));
    };

    let mut result = current_order.to_vec();
    result.remove(current_idx);
    let clamped_pos = target_position.min(result.len());
    result.insert(clamped_pos, page_id);
    Ok(result)
}

pub fn compute_inserted_page_ids(
    current_order: &[i64],
    page_id: i64,
    position: Option<usize>,
) -> Vec<i64> {
    let mut result: Vec<i64> = current_order
        .iter()
        .copied()
        .filter(|&id| id != page_id)
        .collect();
    let insert_at = position.map_or(result.len(), |pos| pos.min(result.len()));
    result.insert(insert_at, page_id);
    result
}

#[derive(Debug)]
pub struct ReadLaterService;

impl ReadLaterService {
    fn ordered_items(user_id: i64) -> Select<UserReadLater> {
        UserReadLater::find()
            .filter(user_read_later::Column::UserId.eq(user_id))
            .order_by_asc(user_read_later::Column::Position)
            .order_by_asc(user_read_later::Column::CreatedAt)
    }

    async fn load_ordered_rows(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Vec<user_read_later::Model>> {
        Self::ordered_items(user_id)
            .all(ctx.transaction())
            .await
            .or_raise(|| Self::load_error(user_id))
    }

    async fn load_ordered_page_ids(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Vec<i64>> {
        Self::ordered_items(user_id)
            .select_only()
            .column(user_read_later::Column::PageId)
            .into_tuple()
            .all(ctx.transaction())
            .await
            .or_raise(|| Self::load_error(user_id))
    }

    fn load_error(user_id: i64) -> Error {
        Error::new(
            format!("failed to load read-later list for user ID {user_id}"),
            ErrorType::User,
        )
    }

    async fn persist_positions(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        ordered_page_ids: &[i64],
    ) -> Result<()> {
        if ordered_page_ids.is_empty() {
            return Ok(());
        }

        let txn = ctx.transaction();
        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            "UPDATE user_read_later AS item
                SET position = (ordered.ordinality - 1)::INTEGER,
                    updated_at = $3
               FROM unnest($2::BIGINT[]) WITH ORDINALITY AS ordered (page_id, ordinality)
              WHERE item.user_id = $1
                AND item.page_id = ordered.page_id",
            [
                Value::from(user_id),
                Value::from(ordered_page_ids.to_vec()),
                Value::from(now()),
            ],
        );
        txn.execute_raw(statement).await.or_raise(|| {
            Error::new(
                format!("failed to update read-later order for user ID {user_id}"),
                ErrorType::User,
            )
        })?;

        Ok(())
    }

    pub async fn add(
        ctx: &ServiceContext<'_>,
        input: AddReadLaterInput,
    ) -> Result<ReadLaterEntry> {
        let note = normalize_read_later_note(input.note)?;
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to add page ID {} to read-later list for user ID {}",
                    input.page_id, input.user_id,
                ),
                ErrorType::User,
            )
        };

        let page = Page::find_by_id(input.page_id)
            .filter(page::Column::DeletedAt.is_null())
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!("page ID {} not found", input.page_id),
                    ErrorType::PageNotFound,
                )
            })?;

        let rows = Self::load_ordered_rows(ctx, input.user_id).await?;
        let current_order: Vec<i64> = rows.iter().map(|r| r.page_id).collect();
        let existing = rows.into_iter().find(|r| r.page_id == input.page_id);

        if existing.is_none() && current_order.len() >= MAX_READ_LATER_ITEMS {
            bail!(Error::new(
                format!("read-later list cannot exceed {MAX_READ_LATER_ITEMS} items"),
                ErrorType::BadRequest,
            ));
        }

        let target_order = if existing.is_some() && input.position.is_none() {
            current_order
        } else {
            compute_inserted_page_ids(&current_order, input.page_id, input.position)
        };

        let ts = now();
        let saved = if let Some(existing_row) = existing {
            let mut active: user_read_later::ActiveModel = existing_row.into();
            if note.is_some() {
                active.note = Set(note);
            }
            active.updated_at = Set(ts);
            active.update(txn).await.or_raise(make_error)?
        } else {
            let initial_pos = i32::try_from(target_order.len()).unwrap_or(i32::MAX);
            user_read_later::ActiveModel {
                user_id: Set(input.user_id),
                page_id: Set(input.page_id),
                position: Set(initial_pos),
                note: Set(note),
                created_at: Set(ts),
                updated_at: Set(ts),
                ..Default::default()
            }
            .insert(txn)
            .await
            .or_raise(make_error)?
        };

        Self::persist_positions(ctx, input.user_id, &target_order).await?;
        let final_position = target_order
            .iter()
            .position(|&id| id == input.page_id)
            .and_then(|idx| i32::try_from(idx).ok())
            .unwrap_or(saved.position);

        Ok(ReadLaterEntry {
            read_later_id: saved.read_later_id,
            user_id: saved.user_id,
            page_id: saved.page_id,
            site_id: page.site_id,
            page_slug: page.slug,
            position: final_position,
            note: saved.note,
            created_at: saved.created_at,
            updated_at: ts,
        })
    }

    pub async fn remove(
        ctx: &ServiceContext<'_>,
        input: RemoveReadLaterInput,
    ) -> Result<RemoveReadLaterOutput> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to remove page ID {} from read-later list for user ID {}",
                    input.page_id, input.user_id,
                ),
                ErrorType::User,
            )
        };

        let deleted = UserReadLater::delete_many()
            .filter(
                Condition::all()
                    .add(user_read_later::Column::UserId.eq(input.user_id))
                    .add(user_read_later::Column::PageId.eq(input.page_id)),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?;

        let remaining_ids = Self::load_ordered_page_ids(ctx, input.user_id).await?;
        if deleted.rows_affected > 0 {
            Self::persist_positions(ctx, input.user_id, &remaining_ids).await?;
        }

        Ok(RemoveReadLaterOutput {
            removed: deleted.rows_affected > 0,
            remaining_count: remaining_ids.len(),
        })
    }

    pub async fn reorder(
        ctx: &ServiceContext<'_>,
        input: ReorderReadLaterInput,
    ) -> Result<ReorderReadLaterOutput> {
        let current_order = Self::load_ordered_page_ids(ctx, input.user_id).await?;
        let new_order = compute_reordered_page_ids(&current_order, &input.page_ids)?;
        Self::persist_positions(ctx, input.user_id, &new_order).await?;
        Ok(ReorderReadLaterOutput {
            page_ids: new_order,
        })
    }

    pub async fn move_item(
        ctx: &ServiceContext<'_>,
        input: MoveReadLaterInput,
    ) -> Result<ReorderReadLaterOutput> {
        let current_order = Self::load_ordered_page_ids(ctx, input.user_id).await?;
        let new_order =
            compute_moved_page_ids(&current_order, input.page_id, input.position)?;
        Self::persist_positions(ctx, input.user_id, &new_order).await?;
        Ok(ReorderReadLaterOutput {
            page_ids: new_order,
        })
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        input: ListReadLaterInput,
    ) -> Result<ListReadLaterOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to list read-later items for user ID {}",
                    input.user_id
                ),
                ErrorType::User,
            )
        };
        let rows = Self::load_ordered_rows(ctx, input.user_id).await?;
        if rows.is_empty() {
            return Ok(ListReadLaterOutput {
                items: Vec::new(),
                total_count: 0,
                has_more: false,
            });
        }

        let page_ids: Vec<i64> = rows.iter().map(|r| r.page_id).collect();
        let mut pages: HashMap<i64, (i64, String)> = Page::find()
            .select_only()
            .columns([
                page::Column::PageId,
                page::Column::SiteId,
                page::Column::Slug,
            ])
            .filter(
                Condition::all()
                    .add(page::Column::PageId.is_in(page_ids))
                    .add(page::Column::DeletedAt.is_null()),
            )
            .into_tuple::<(i64, i64, String)>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|(page_id, site_id, slug)| (page_id, (site_id, slug)))
            .collect();

        let all_entries: Vec<ReadLaterEntry> = rows
            .into_iter()
            .filter_map(|row| {
                let (site_id, page_slug) = pages.remove(&row.page_id)?;
                if input.site_id.is_some_and(|expected| expected != site_id) {
                    return None;
                }
                Some(ReadLaterEntry {
                    read_later_id: row.read_later_id,
                    user_id: row.user_id,
                    page_id: row.page_id,
                    site_id,
                    page_slug,
                    position: row.position,
                    note: row.note,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                })
            })
            .collect();

        let total_count = all_entries.len();
        let offset = usize::try_from(input.offset.unwrap_or(0)).unwrap_or(usize::MAX);
        let limit = usize::try_from(
            input
                .limit
                .unwrap_or(DEFAULT_READ_LATER_LIMIT)
                .clamp(1, MAX_READ_LATER_LIMIT),
        )
        .unwrap_or(DEFAULT_READ_LATER_LIMIT as usize);

        let items: Vec<ReadLaterEntry> =
            all_entries.into_iter().skip(offset).take(limit).collect();
        let has_more = offset.saturating_add(items.len()) < total_count;

        Ok(ListReadLaterOutput {
            items,
            total_count,
            has_more,
        })
    }

    pub async fn clear_for_user(ctx: &ServiceContext<'_>, user_id: i64) -> Result<u64> {
        let make_error = || {
            Error::new(
                format!("failed to clear read-later list for user ID {user_id}"),
                ErrorType::User,
            )
        };
        let res = UserReadLater::delete_many()
            .filter(user_read_later::Column::UserId.eq(user_id))
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(res.rows_affected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::ServerState;
    use crate::services::context::test_state::{sample_page, state_with_database};
    use sea_orm::{
        DatabaseTransaction, DbBackend, DbErr, IntoMockRow, MockDatabase, MockExecResult,
        MockRow, TransactionTrait,
    };
    use std::collections::BTreeMap;
    use time::OffsetDateTime;

    fn db_error() -> DbErr {
        DbErr::Custom("offline".to_owned())
    }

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
    fn normalize_read_later_note_handles_blank_and_limits() {
        assert_eq!(normalize_read_later_note(None).unwrap(), None);
        assert_eq!(
            normalize_read_later_note(Some("   ".to_owned())).unwrap(),
            None
        );
        assert_eq!(
            normalize_read_later_note(Some("  Read after Series IV ".to_owned()))
                .unwrap(),
            Some("Read after Series IV".to_owned()),
        );
        assert_eq!(
            normalize_read_later_note(Some("x".repeat(MAX_READ_LATER_NOTE_LENGTH + 1)))
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest,
        );
    }

    #[test]
    fn compute_reordered_page_ids_reorders_and_appends_unlisted_items() {
        let current = vec![10, 20, 30, 40];
        assert_eq!(
            compute_reordered_page_ids(&current, &[30, 10]).unwrap(),
            vec![30, 10, 20, 40],
        );
        assert_eq!(
            compute_reordered_page_ids(&current, &[40, 30, 20, 10]).unwrap(),
            vec![40, 30, 20, 10],
        );
    }

    #[test]
    fn compute_reordered_page_ids_rejects_duplicates_and_unknown_pages() {
        let current = vec![10, 20, 30];
        assert_eq!(
            compute_reordered_page_ids(&current, &[10, 10])
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest,
        );
        assert_eq!(
            compute_reordered_page_ids(&current, &[99])
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest,
        );
    }

    #[test]
    fn compute_moved_page_ids_clamps_bounds_and_rejects_missing() {
        let current = vec![1, 2, 3, 4];
        assert_eq!(
            compute_moved_page_ids(&current, 4, 0).unwrap(),
            vec![4, 1, 2, 3],
        );
        assert_eq!(
            compute_moved_page_ids(&current, 1, 99).unwrap(),
            vec![2, 3, 4, 1],
        );
        assert_eq!(
            compute_moved_page_ids(&current, 999, 0)
                .unwrap_err()
                .error_type,
            ErrorType::PageNotFound,
        );
    }

    #[test]
    fn compute_inserted_page_ids_appends_or_inserts_without_duplicates() {
        assert_eq!(
            compute_inserted_page_ids(&[1, 2, 3], 4, None),
            vec![1, 2, 3, 4],
        );
        assert_eq!(
            compute_inserted_page_ids(&[1, 2, 3], 4, Some(1)),
            vec![1, 4, 2, 3],
        );
        assert_eq!(
            compute_inserted_page_ids(&[1, 2, 3], 3, Some(0)),
            vec![3, 1, 2],
        );
    }

    const USER_ID: i64 = 42;

    fn item(page_id: i64, position: i32) -> user_read_later::Model {
        user_read_later::Model {
            read_later_id: page_id * 100,
            user_id: USER_ID,
            page_id,
            position,
            note: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn page_id_row(page_id: i64) -> MockRow {
        row([("page_id", Value::from(page_id))])
    }

    fn page_row(page_id: i64, site_id: i64, slug: &str) -> MockRow {
        row([
            ("0", Value::from(page_id)),
            ("1", Value::from(site_id)),
            ("2", Value::from(slug)),
        ])
    }

    fn updated(rows_affected: u64) -> MockExecResult {
        MockExecResult {
            last_insert_id: 0,
            rows_affected,
        }
    }

    #[tokio::test]
    async fn reordering_writes_every_position_in_one_statement() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[10, 20, 30].map(page_id_row)])
                .append_exec_results([updated(3)]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = ReadLaterService::reorder(
            &ctx,
            ReorderReadLaterInput {
                user_id: USER_ID,
                page_ids: vec![30],
            },
        )
        .await
        .unwrap();
        assert_eq!(output.page_ids, [30, 10, 20]);

        drop(ctx);
        let statements = statements(state, transaction).await;
        assert_eq!(statements.len(), 2);
        assert!(statements[1].starts_with("UPDATE user_read_later"));
        assert!(statements[1].contains("30,10,20"), "{}", statements[1]);
    }

    #[tokio::test]
    async fn moving_an_item_writes_every_position_in_one_statement() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[10, 20, 30].map(page_id_row)])
                .append_exec_results([updated(3)]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = ReadLaterService::move_item(
            &ctx,
            MoveReadLaterInput {
                user_id: USER_ID,
                page_id: 10,
                position: 2,
            },
        )
        .await
        .unwrap();
        assert_eq!(output.page_ids, [20, 30, 10]);

        drop(ctx);
        assert_eq!(statements(state, transaction).await.len(), 2);
    }

    #[tokio::test]
    async fn removing_the_last_item_skips_the_position_update() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_exec_results([updated(1)])
                .append_query_results([Vec::<MockRow>::new()]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = ReadLaterService::remove(
            &ctx,
            RemoveReadLaterInput {
                user_id: USER_ID,
                page_id: 10,
            },
        )
        .await
        .unwrap();
        assert!(output.removed);
        assert_eq!(output.remaining_count, 0);

        drop(ctx);
        assert_eq!(statements(state, transaction).await.len(), 2);
    }

    #[tokio::test]
    async fn adding_a_listed_page_moves_it_and_keeps_its_note() {
        let mut listed = item(10, 1);
        listed.note = Some("later".to_owned());
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[sample_page()]])
                .append_query_results([[item(20, 0), listed.clone()]])
                .append_query_results([[listed]])
                .append_exec_results([updated(2)]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let entry = ReadLaterService::add(
            &ctx,
            AddReadLaterInput {
                user_id: USER_ID,
                page_id: 10,
                position: Some(0),
                note: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(entry.position, 0);
        assert_eq!(entry.note.as_deref(), Some("later"));

        drop(ctx);
        let statements = statements(state, transaction).await;
        assert_eq!(statements.len(), 4);
        assert!(statements[3].contains("10,20"), "{}", statements[3]);
    }

    #[tokio::test]
    async fn listing_skips_deleted_pages_and_other_sites() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[item(10, 0), item(20, 1), item(30, 2)]])
                .append_query_results([[
                    page_row(10, 1, "first"),
                    page_row(30, 2, "elsewhere"),
                ]]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = ReadLaterService::list(
            &ctx,
            ListReadLaterInput {
                user_id: USER_ID,
                site_id: Some(1),
                limit: None,
                offset: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(output.total_count, 1);
        assert!(!output.has_more);
        assert_eq!(output.items[0].page_slug, "first");
        assert_eq!(output.items[0].site_id, 1);
    }

    #[tokio::test]
    async fn database_errors_name_the_failed_step() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_errors([db_error(), db_error()])
                .append_exec_errors([db_error()]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);

        let messages = [
            ReadLaterService::load_ordered_rows(&ctx, USER_ID)
                .await
                .unwrap_err()
                .to_string(),
            ReadLaterService::load_ordered_page_ids(&ctx, USER_ID)
                .await
                .unwrap_err()
                .to_string(),
            ReadLaterService::persist_positions(&ctx, USER_ID, &[10])
                .await
                .unwrap_err()
                .to_string(),
        ];
        assert!(messages[0].contains("failed to load read-later list"));
        assert!(messages[1].contains("failed to load read-later list"));
        assert!(messages[2].contains("failed to update read-later order"));
    }
}
