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
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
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
    async fn load_ordered_rows(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Vec<user_read_later::Model>> {
        let make_error = || {
            Error::new(
                format!("failed to load read-later list for user ID {user_id}"),
                ErrorType::User,
            )
        };

        UserReadLater::find()
            .filter(user_read_later::Column::UserId.eq(user_id))
            .order_by_asc(user_read_later::Column::Position)
            .order_by_asc(user_read_later::Column::CreatedAt)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)
    }

    async fn persist_positions(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        ordered_page_ids: &[i64],
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!("failed to update read-later order for user ID {user_id}"),
                ErrorType::User,
            )
        };
        let ts = now();
        let txn = ctx.transaction();

        for (idx, &page_id) in ordered_page_ids.iter().enumerate() {
            let pos = i32::try_from(idx).unwrap_or(i32::MAX);
            UserReadLater::update_many()
                .col_expr(user_read_later::Column::Position, Expr::value(pos))
                .col_expr(user_read_later::Column::UpdatedAt, Expr::value(ts))
                .filter(
                    Condition::all()
                        .add(user_read_later::Column::UserId.eq(user_id))
                        .add(user_read_later::Column::PageId.eq(page_id)),
                )
                .exec(txn)
                .await
                .or_raise(make_error)?;
        }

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
        let existing = rows.iter().find(|r| r.page_id == input.page_id).cloned();

        if existing.is_none() && rows.len() >= MAX_READ_LATER_ITEMS {
            bail!(Error::new(
                format!("read-later list cannot exceed {MAX_READ_LATER_ITEMS} items"),
                ErrorType::BadRequest,
            ));
        }

        let current_order: Vec<i64> = rows.iter().map(|r| r.page_id).collect();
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

        let remaining = Self::load_ordered_rows(ctx, input.user_id).await?;
        let remaining_ids: Vec<i64> = remaining.iter().map(|r| r.page_id).collect();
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
        let rows = Self::load_ordered_rows(ctx, input.user_id).await?;
        let current_order: Vec<i64> = rows.iter().map(|r| r.page_id).collect();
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
        let rows = Self::load_ordered_rows(ctx, input.user_id).await?;
        let current_order: Vec<i64> = rows.iter().map(|r| r.page_id).collect();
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
        let pages: HashMap<i64, page::Model> = Page::find()
            .filter(
                Condition::all()
                    .add(page::Column::PageId.is_in(page_ids))
                    .add(page::Column::DeletedAt.is_null()),
            )
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|p| (p.page_id, p))
            .collect();

        let all_entries: Vec<ReadLaterEntry> = rows
            .into_iter()
            .filter_map(|row| {
                let page = pages.get(&row.page_id)?;
                if let Some(site_id) = input.site_id
                    && page.site_id != site_id
                {
                    return None;
                }
                Some(ReadLaterEntry {
                    read_later_id: row.read_later_id,
                    user_id: row.user_id,
                    page_id: row.page_id,
                    site_id: page.site_id,
                    page_slug: page.slug.clone(),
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
}
