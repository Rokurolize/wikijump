use super::structs::{
    CheckReadHistoryInput, CheckReadHistoryOutput, ClearReadHistoryInput,
    ClearReadHistoryOutput, ListReadHistoryInput, ListReadHistoryOutput, MarkReadInput,
    ReadHistoryEntry, ReadHistoryStatus, UnmarkReadInput, UnmarkReadOutput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::user_read_history::{self, Entity as UserReadHistory};
use crate::services::ServiceContext;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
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

pub fn has_unread_updates(
    last_read_revision_id: Option<i64>,
    latest_revision_id: Option<i64>,
) -> bool {
    match (last_read_revision_id, latest_revision_id) {
        (Some(read_rev), Some(latest_rev)) => latest_rev > read_rev,
        _ => false,
    }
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

        let page = Page::find_by_id(input.page_id)
            .filter(page::Column::SiteId.eq(input.site_id))
            .one(ctx.transaction())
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
            })?;

        let timestamp = now();
        let existing = UserReadHistory::find()
            .filter(
                Condition::all()
                    .add(user_read_history::Column::UserId.eq(input.user_id))
                    .add(user_read_history::Column::PageId.eq(input.page_id)),
            )
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let saved = match existing {
            Some(row) => {
                let next_count = row.read_count.saturating_add(1);
                let next_rev = input.revision_id.or(row.last_read_revision_id);
                let mut active: user_read_history::ActiveModel = row.into();
                active.last_read_revision_id = Set(next_rev);
                active.read_count = Set(next_count);
                active.last_read_at = Set(timestamp);
                active
                    .update(ctx.transaction())
                    .await
                    .or_raise(make_error)?
            }
            None => {
                let active = user_read_history::ActiveModel {
                    user_id: Set(input.user_id),
                    site_id: Set(input.site_id),
                    page_id: Set(input.page_id),
                    last_read_revision_id: Set(input.revision_id),
                    read_count: Set(1),
                    first_read_at: Set(timestamp),
                    last_read_at: Set(timestamp),
                    ..Default::default()
                };
                active
                    .insert(ctx.transaction())
                    .await
                    .or_raise(make_error)?
            }
        };

        Ok(ReadHistoryEntry {
            read_history_id: saved.read_history_id,
            user_id: saved.user_id,
            site_id: saved.site_id,
            page_id: saved.page_id,
            page_slug: page.slug,
            last_read_revision_id: saved.last_read_revision_id,
            read_count: saved.read_count,
            first_read_at: saved.first_read_at,
            last_read_at: saved.last_read_at,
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
        let limit = normalize_read_history_limit(input.limit) as usize;
        let offset = input.offset.unwrap_or(0) as usize;

        let mut condition =
            Condition::all().add(user_read_history::Column::UserId.eq(input.user_id));
        if let Some(site_id) = input.site_id {
            condition = condition.add(user_read_history::Column::SiteId.eq(site_id));
        }

        let rows = UserReadHistory::find()
            .filter(condition)
            .order_by_desc(user_read_history::Column::LastReadAt)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let total_count = rows.len();
        let page_rows: Vec<user_read_history::Model> =
            rows.into_iter().skip(offset).take(limit).collect();
        let has_more = offset.saturating_add(page_rows.len()) < total_count;

        let page_ids: Vec<i64> = page_rows.iter().map(|r| r.page_id).collect();
        let slug_map: HashMap<i64, String> = if page_ids.is_empty() {
            HashMap::new()
        } else {
            Page::find()
                .filter(page::Column::PageId.is_in(page_ids))
                .all(ctx.transaction())
                .await
                .or_raise(make_error)?
                .into_iter()
                .map(|p| (p.page_id, p.slug))
                .collect()
        };

        let items = page_rows
            .into_iter()
            .map(|row| {
                let page_slug = slug_map.get(&row.page_id).cloned().unwrap_or_default();
                ReadHistoryEntry {
                    read_history_id: row.read_history_id,
                    user_id: row.user_id,
                    site_id: row.site_id,
                    page_id: row.page_id,
                    page_slug,
                    last_read_revision_id: row.last_read_revision_id,
                    read_count: row.read_count,
                    first_read_at: row.first_read_at,
                    last_read_at: row.last_read_at,
                }
            })
            .collect();

        Ok(ListReadHistoryOutput {
            items,
            total_count,
            has_more,
        })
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

        let rows: HashMap<i64, user_read_history::Model> = UserReadHistory::find()
            .filter(
                Condition::all()
                    .add(user_read_history::Column::UserId.eq(input.user_id))
                    .add(
                        user_read_history::Column::PageId
                            .is_in(input.page_ids.iter().copied()),
                    ),
            )
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|row| (row.page_id, row))
            .collect();

        let latest_revisions: HashMap<i64, i64> = PageRevision::find()
            .filter(page_revision::Column::PageId.is_in(input.page_ids.iter().copied()))
            .order_by_desc(page_revision::Column::RevisionId)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?
            .into_iter()
            .fold(HashMap::new(), |mut acc, rev| {
                acc.entry(rev.page_id).or_insert(rev.revision_id);
                acc
            });

        let statuses = input
            .page_ids
            .into_iter()
            .map(|page_id| match rows.get(&page_id) {
                Some(row) => {
                    let latest = latest_revisions.get(&page_id).copied();
                    ReadHistoryStatus {
                        page_id,
                        has_read: true,
                        read_count: row.read_count,
                        last_read_revision_id: row.last_read_revision_id,
                        last_read_at: Some(row.last_read_at),
                        has_unread_updates: has_unread_updates(
                            row.last_read_revision_id,
                            latest,
                        ),
                    }
                }
                None => ReadHistoryStatus {
                    page_id,
                    has_read: false,
                    read_count: 0,
                    last_read_revision_id: None,
                    last_read_at: None,
                    has_unread_updates: false,
                },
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
        let mut condition =
            Condition::all().add(user_read_history::Column::UserId.eq(input.user_id));
        if let Some(site_id) = input.site_id {
            condition = condition.add(user_read_history::Column::SiteId.eq(site_id));
        }
        let res = UserReadHistory::delete_many()
            .filter(condition)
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

    #[test]
    fn unread_update_detection_compares_revision_ids() {
        assert!(has_unread_updates(Some(10), Some(12)));
        assert!(!has_unread_updates(Some(12), Some(12)));
        assert!(!has_unread_updates(Some(12), Some(10)));
        assert!(!has_unread_updates(None, Some(12)));
        assert!(!has_unread_updates(Some(10), None));
    }
}
