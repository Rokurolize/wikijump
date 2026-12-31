use super::structs::{PageMoveHistoryEntry, PageMoveHistoryList, RecordPageMove};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self as page, Entity as Page};
use crate::models::page_move_history::{
    self as page_move_history, Entity as PageMoveHistory,
};
use crate::models::page_revision::{self as page_revision, Entity as PageRevision};
use crate::services::ServiceContext;
use crate::services::permission::PermissionService;
use crate::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use crate::types::Action;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};
use std::collections::{BTreeMap, HashMap};

pub const MAX_PAGE_MOVE_HISTORY_ROWS: u64 = 500;

#[derive(Debug)]
pub struct PageMoveHistoryService;

impl PageMoveHistoryService {
    pub(crate) async fn record_move(
        ctx: &ServiceContext<'_>,
        input: RecordPageMove<'_>,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to record move of page ID {} from '{}' to '{}' in site ID {}",
                    input.page_id, input.from_slug, input.to_slug, input.site_id,
                ),
                ErrorType::Page,
            )
        };
        page_move_history::ActiveModel {
            site_id: Set(input.site_id),
            page_id: Set(input.page_id),
            revision_id: Set(input.revision_id),
            moved_by_user_id: Set(input.moved_by_user_id),
            moved_at: Set(now()),
            from_category_id: Set(input.from_category_id),
            from_slug: Set(input.from_slug.to_owned()),
            to_category_id: Set(input.to_category_id),
            to_slug: Set(input.to_slug.to_owned()),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(make_error)?;
        Ok(())
    }

    pub async fn list_at_location(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_id: i64,
        slug: &str,
        viewer_user_id: Option<i64>,
    ) -> Result<PageMoveHistoryList> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to list page move history at '{}' in site ID {}",
                    slug, site_id,
                ),
                ErrorType::Page,
            )
        };
        let txn = ctx.transaction();
        let rows = PageMoveHistory::find()
            .filter(
                Condition::all()
                    .add(page_move_history::Column::SiteId.eq(site_id))
                    .add(page_move_history::Column::FromCategoryId.eq(category_id))
                    .add(page_move_history::Column::FromSlug.eq(slug)),
            )
            .order_by_desc(page_move_history::Column::MovedAt)
            .order_by_desc(page_move_history::Column::PageMoveHistoryId)
            .limit(MAX_PAGE_MOVE_HISTORY_ROWS + 1)
            .all(txn)
            .await
            .or_raise(make_error)?;
        let scan_exceeded = rows.len() as u64 > MAX_PAGE_MOVE_HISTORY_ROWS;
        let rows = rows
            .into_iter()
            .take(MAX_PAGE_MOVE_HISTORY_ROWS as usize)
            .collect::<Vec<_>>();
        let page_ids = rows.iter().map(|row| row.page_id).collect::<Vec<_>>();
        let pages = Page::find()
            .filter(page::Column::PageId.is_in(page_ids))
            .all(txn)
            .await
            .or_raise(make_error)?;
        let pages_by_id = pages
            .into_iter()
            .map(|page| (page.page_id, page))
            .collect::<HashMap<_, _>>();
        let revision_ids = pages_by_id
            .values()
            .filter_map(|page| page.latest_revision_id)
            .collect::<Vec<_>>();
        let revisions = PageRevision::find()
            .filter(page_revision::Column::RevisionId.is_in(revision_ids))
            .all(txn)
            .await
            .or_raise(make_error)?;
        let revision_titles = revisions
            .into_iter()
            .map(|revision| (revision.revision_id, revision.title))
            .collect::<HashMap<_, _>>();

        let mut candidates = Vec::new();
        let mut live_refs = Vec::new();
        for row in rows {
            let Some(page) = pages_by_id.get(&row.page_id) else {
                return Err(make_error().into());
            };
            if page.deleted_at.is_none()
                && page.page_category_id == category_id
                && page.slug == slug
            {
                continue;
            }
            let index = candidates.len();
            if page.deleted_at.is_none() {
                live_refs.push((
                    index,
                    ViewablePageRef {
                        page_id: page.page_id,
                        site_id: page.site_id,
                        page_category_id: Some(page.page_category_id),
                        slug: Some(page.slug.clone()),
                    },
                ));
            }
            let latest_revision_id = page.latest_revision_id.ok_or_else(make_error)?;
            let current_title = revision_titles
                .get(&latest_revision_id)
                .cloned()
                .ok_or_else(make_error)?;
            candidates.push((row, page.clone(), current_title));
        }

        let mut live_viewable = HashMap::new();
        if !live_refs.is_empty() {
            let refs = live_refs
                .iter()
                .map(|(_, reference)| reference.clone())
                .collect::<Vec<_>>();
            let mut permission_cache = BTreeMap::new();
            let decisions = view_decisions_for_scanned_pages(
                ctx,
                viewer_user_id,
                &refs,
                &mut permission_cache,
            )
            .await
            .or_raise(make_error)?;
            for ((index, _), viewable) in live_refs.into_iter().zip(decisions) {
                live_viewable.insert(index, viewable);
            }
        }

        let mut entries = Vec::new();
        for (index, (row, page, current_title)) in candidates.into_iter().enumerate() {
            let visible = if page.deleted_at.is_some() {
                viewer_user_id.is_some()
                    && PermissionService::check_user_can_act_on_page(
                        ctx,
                        viewer_user_id,
                        &page,
                        Action::Delete,
                    )
                    .await
                    .or_raise(make_error)?
            } else {
                live_viewable.get(&index).copied().unwrap_or(false)
            };
            if !visible {
                continue;
            }
            entries.push(PageMoveHistoryEntry {
                page_id: row.page_id,
                current_slug: page.slug.clone(),
                current_title,
                current_category_id: page.page_category_id,
                destination_slug: row.to_slug,
                moved_by_user_id: row.moved_by_user_id,
                moved_at: row.moved_at,
                deleted: page.deleted_at.is_some(),
            });
        }

        Ok(PageMoveHistoryList {
            entries,
            scan_exceeded,
        })
    }
}

#[cfg(test)]
mod history_tests;
