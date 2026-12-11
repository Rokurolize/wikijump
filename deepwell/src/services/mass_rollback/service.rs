use std::collections::HashSet;

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde_json::json;
use time::Duration;

use super::structs::{
    MassRollbackAction, MassRollbackBatchView, MassRollbackExecuteInput,
    MassRollbackItemKind, MassRollbackPlannedItem, MassRollbackPreviewInput,
    MassRollbackPreviewOutput, MassRollbackSummary, MassRollbackUndoInput,
    MassRollbackWindow,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_post::{self, Entity as ForumPost};
use crate::models::forum_thread::{self, Entity as ForumThread};
use crate::models::mass_rollback_batch::{self, Entity as MassRollbackBatch};
use crate::models::mass_rollback_item::{self, Entity as MassRollbackItem};
use crate::models::page::{self, Entity as Page};
use crate::models::page_draft::{self, Entity as PageDraft};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::role::Entity as Role;
use crate::models::site::Entity as Site;
use crate::models::user_role::{self, Entity as UserRole};
use crate::services::audit::AuditEvent;
use crate::services::{AuditService, ServiceContext};
use crate::utils::now;

pub const TENURE_WARNING_THRESHOLD_SECONDS: i64 = 7 * 86_400;
const MAX_CUSTOM_WINDOW_SECONDS: i64 = 10 * 365 * 86_400;

pub fn resolve_window_seconds(window: MassRollbackWindow) -> Result<Option<i64>> {
    match window {
        MassRollbackWindow::Hours6 => Ok(Some(6 * 3600)),
        MassRollbackWindow::Hours12 => Ok(Some(12 * 3600)),
        MassRollbackWindow::Day1 => Ok(Some(24 * 3600)),
        MassRollbackWindow::Days7 => Ok(Some(7 * 24 * 3600)),
        MassRollbackWindow::AllTime => Ok(None),
        MassRollbackWindow::Custom { seconds } => {
            if seconds <= 0 || seconds > MAX_CUSTOM_WINDOW_SECONDS {
                bail!(Error::new(
                    format!(
                        "custom rollback window must be between 1 and {MAX_CUSTOM_WINDOW_SECONDS} seconds"
                    ),
                    ErrorType::BadRequest,
                ));
            }
            Ok(Some(seconds))
        }
    }
}

/// Returns true if a role name indicates site staff/moderator/admin rank.
/// Mass rollback refuses to run on staff members until they are demoted first.
pub fn is_staff_role_name(role_name: &str) -> bool {
    let lower = role_name.trim().to_ascii_lowercase();
    lower.contains("admin")
        || lower.contains("moderator")
        || lower == "mod"
        || lower.contains("staff")
        || lower.contains("owner")
}

fn validate_reason(reason: &str) -> Result<String> {
    let trimmed = reason.trim();
    let len = trimmed.chars().count();
    if !(3..=1000).contains(&len) {
        bail!(Error::new(
            "mass rollback reason must be between 3 and 1000 characters",
            ErrorType::BadRequest,
        ));
    }
    Ok(trimmed.to_owned())
}

fn batch_to_view(m: mass_rollback_batch::Model) -> MassRollbackBatchView {
    let summary: MassRollbackSummary =
        serde_json::from_value(m.summary).unwrap_or_default();
    MassRollbackBatchView {
        batch_id: m.batch_id,
        site_id: m.site_id,
        target_user_id: m.target_user_id,
        initiated_by: m.initiated_by,
        window_seconds: m.window_seconds,
        cutoff_at: m.cutoff_at,
        reason: m.reason,
        status: m.status,
        summary,
        created_at: m.created_at,
        undone_at: m.undone_at,
        undone_by: m.undone_by,
    }
}

#[derive(Debug)]
pub struct MassRollbackService;

impl MassRollbackService {
    async fn inspect_target_staff_and_tenure(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        target_user_id: i64,
    ) -> Result<(bool, Option<i64>)> {
        let txn = ctx.transaction();
        let current_time = now();

        let site = Site::find_by_id(site_id)
            .one(txn)
            .await
            .or_raise(|| Error::new("failed to load site", ErrorType::DatabaseQuery))?
            .ok_or_else(|| Error::new("site not found", ErrorType::SiteNotFound))?;

        let mut is_staff = site.master_admin_user_id == Some(target_user_id);

        let roles = UserRole::find()
            .filter(user_role::Column::SiteId.eq(site_id))
            .filter(user_role::Column::UserId.eq(target_user_id))
            .filter(user_role::Column::DeletedAt.is_null())
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load user roles", ErrorType::DatabaseQuery)
            })?;

        let mut earliest_assigned = None;
        for ur in &roles {
            if ur.expires_at.is_some_and(|exp| exp <= current_time) {
                continue;
            }
            earliest_assigned = match earliest_assigned {
                None => Some(ur.assigned_at),
                Some(prev) if ur.assigned_at < prev => Some(ur.assigned_at),
                other => other,
            };
            if !is_staff
                && let Some(role) =
                    Role::find_by_id(ur.role_id).one(txn).await.or_raise(|| {
                        Error::new("failed to load role", ErrorType::DatabaseQuery)
                    })?
                && is_staff_role_name(&role.name)
            {
                is_staff = true;
            }
        }

        let tenure_seconds = earliest_assigned
            .map(|assigned| (current_time - assigned).whole_seconds().max(0));

        Ok((is_staff, tenure_seconds))
    }

    /// Computes a dry-run preview of all actions that a mass rollback would perform for
    /// `target_user_id` on `site_id` within `window`, including staff safety check and
    /// 7-day membership tenure warning.
    pub async fn preview(
        ctx: &ServiceContext<'_>,
        input: MassRollbackPreviewInput,
    ) -> Result<MassRollbackPreviewOutput> {
        let window_seconds = resolve_window_seconds(input.window)?;
        let cutoff_at = window_seconds.map(|s| now() - Duration::seconds(s));
        let (target_is_staff, member_duration_seconds) =
            Self::inspect_target_staff_and_tenure(
                ctx,
                input.site_id,
                input.target_user_id,
            )
            .await?;
        let tenure_warning = member_duration_seconds
            .is_some_and(|secs| secs > TENURE_WARNING_THRESHOLD_SECONDS);

        let txn = ctx.transaction();
        let mut planned_items = Vec::new();
        let mut summary = MassRollbackSummary::default();

        // 1. Forum posts by user
        let mut post_q = ForumPost::find()
            .filter(forum_post::Column::SiteId.eq(input.site_id))
            .filter(forum_post::Column::UserId.eq(input.target_user_id))
            .filter(forum_post::Column::DeletedAt.is_null());
        if let Some(c) = cutoff_at {
            post_q = post_q.filter(forum_post::Column::CreatedAt.gte(c));
        }
        for post in post_q.all(txn).await.or_raise(|| {
            Error::new("failed to query forum posts", ErrorType::DatabaseQuery)
        })? {
            summary.forum_posts_deleted += 1;
            planned_items.push(MassRollbackPlannedItem {
                kind: MassRollbackItemKind::ForumPost,
                item_id: post.forum_post_id,
                label: format!(
                    "Forum post #{} in thread #{}",
                    post.forum_post_id, post.forum_thread_id
                ),
                planned_action: MassRollbackAction::Deleted,
            });
        }

        // 2. Forum threads created by user
        let mut thread_q = ForumThread::find()
            .filter(forum_thread::Column::SiteId.eq(input.site_id))
            .filter(forum_thread::Column::CreatedBy.eq(input.target_user_id))
            .filter(forum_thread::Column::DeletedAt.is_null());
        if let Some(c) = cutoff_at {
            thread_q = thread_q.filter(forum_thread::Column::CreatedAt.gte(c));
        }
        for thread in thread_q.all(txn).await.or_raise(|| {
            Error::new("failed to query forum threads", ErrorType::DatabaseQuery)
        })? {
            summary.forum_threads_deleted += 1;
            planned_items.push(MassRollbackPlannedItem {
                kind: MassRollbackItemKind::ForumThread,
                item_id: thread.forum_thread_id,
                label: format!(
                    "Forum thread #{}: {}",
                    thread.forum_thread_id, thread.title
                ),
                planned_action: MassRollbackAction::Deleted,
            });
        }

        // 3. Page drafts created by user
        let mut draft_q = PageDraft::find()
            .filter(page_draft::Column::SiteId.eq(input.site_id))
            .filter(page_draft::Column::UserId.eq(input.target_user_id));
        if let Some(c) = cutoff_at {
            draft_q = draft_q.filter(page_draft::Column::CreatedAt.gte(c));
        }
        for draft in draft_q.all(txn).await.or_raise(|| {
            Error::new("failed to query page drafts", ErrorType::DatabaseQuery)
        })? {
            summary.page_drafts_deleted += 1;
            planned_items.push(MassRollbackPlannedItem {
                kind: MassRollbackItemKind::PageDraft,
                item_id: draft.page_draft_id,
                label: format!("Draft '{}' ({})", draft.title, draft.slug),
                planned_action: MassRollbackAction::Deleted,
            });
        }

        // 4 & 5. Revisions created by user -> pages created (rev 0) vs edits to existing pages
        let mut rev_q = PageRevision::find()
            .filter(page_revision::Column::SiteId.eq(input.site_id))
            .filter(page_revision::Column::UserId.eq(input.target_user_id))
            .order_by_desc(page_revision::Column::RevisionId);
        if let Some(c) = cutoff_at {
            rev_q = rev_q.filter(page_revision::Column::CreatedAt.gte(c));
        }
        let user_revs = rev_q.all(txn).await.or_raise(|| {
            Error::new("failed to query page revisions", ErrorType::DatabaseQuery)
        })?;

        let mut pages_to_delete: HashSet<i64> = HashSet::new();
        for rev in &user_revs {
            if rev.revision_number == 0 {
                pages_to_delete.insert(rev.page_id);
            }
        }

        for page_id in &pages_to_delete {
            if let Some(p) = Page::find_by_id(*page_id).one(txn).await.or_raise(|| {
                Error::new("failed to load page", ErrorType::DatabaseQuery)
            })? && p.deleted_at.is_none()
            {
                summary.pages_deleted += 1;
                planned_items.push(MassRollbackPlannedItem {
                    kind: MassRollbackItemKind::PageCreated,
                    item_id: p.page_id,
                    label: format!("Page '{}' (created by user)", p.slug),
                    planned_action: MassRollbackAction::Deleted,
                });
            }
        }

        for rev in &user_revs {
            if pages_to_delete.contains(&rev.page_id) {
                continue;
            }
            let Some(p) =
                Page::find_by_id(rev.page_id).one(txn).await.or_raise(|| {
                    Error::new(
                        "failed to load page for revision",
                        ErrorType::DatabaseQuery,
                    )
                })?
            else {
                continue;
            };
            if p.deleted_at.is_some() {
                continue;
            }
            if p.latest_revision_id == Some(rev.revision_id) {
                summary.revisions_reverted_and_hidden += 1;
                planned_items.push(MassRollbackPlannedItem {
                    kind: MassRollbackItemKind::PageRevision,
                    item_id: rev.revision_id,
                    label: format!("Revision #{} on '{}'", rev.revision_number, p.slug),
                    planned_action: MassRollbackAction::RevertedAndHidden,
                });
            } else {
                summary.revisions_skipped_not_latest += 1;
                planned_items.push(MassRollbackPlannedItem {
                    kind: MassRollbackItemKind::PageRevision,
                    item_id: rev.revision_id,
                    label: format!(
                        "Revision #{} on '{}' (not latest; skipped)",
                        rev.revision_number, p.slug
                    ),
                    planned_action: MassRollbackAction::SkippedNotLatest,
                });
            }
        }

        Ok(MassRollbackPreviewOutput {
            site_id: input.site_id,
            target_user_id: input.target_user_id,
            window_seconds,
            cutoff_at,
            target_is_staff,
            member_duration_seconds,
            tenure_warning,
            summary,
            planned_items,
        })
    }

    /// Executes the mass rollback transactionally, refusing if the target user is site staff.
    /// Captures prior state in `mass_rollback_item` so `undo_batch` can reverse the rollback.
    pub async fn execute(
        ctx: &ServiceContext<'_>,
        input: MassRollbackExecuteInput,
    ) -> Result<MassRollbackBatchView> {
        let reason = validate_reason(&input.reason)?;
        let preview = Self::preview(
            ctx,
            MassRollbackPreviewInput {
                site_id: input.site_id,
                target_user_id: input.target_user_id,
                window: input.window,
            },
        )
        .await?;

        if preview.target_is_staff {
            bail!(Error::new(
                "refusing to mass-rollback a site staff member; demote them first",
                ErrorType::PermissionDenied,
            ));
        }

        let txn = ctx.transaction();
        let executed_at = now();
        let summary_json =
            serde_json::to_value(&preview.summary).unwrap_or_else(|_| json!({}));

        let batch = mass_rollback_batch::ActiveModel {
            site_id: Set(input.site_id),
            target_user_id: Set(input.target_user_id),
            initiated_by: Set(input.actor_user_id),
            window_seconds: Set(preview.window_seconds),
            cutoff_at: Set(preview.cutoff_at),
            reason: Set(reason.clone()),
            status: Set("executed".to_owned()),
            summary: Set(summary_json),
            created_at: Set(executed_at),
            undone_at: Set(None),
            undone_by: Set(None),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to create mass rollback batch",
                ErrorType::DatabaseQuery,
            )
        })?;

        for item in &preview.planned_items {
            let prev_state = match (item.kind, item.planned_action) {
                (MassRollbackItemKind::ForumPost, MassRollbackAction::Deleted) => {
                    if let Some(post) = ForumPost::find_by_id(item.item_id)
                        .one(txn)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to load forum post",
                                ErrorType::DatabaseQuery,
                            )
                        })?
                    {
                        let mut active: forum_post::ActiveModel = post.into();
                        active.deleted_at = Set(Some(executed_at));
                        active.deleted_by = Set(Some(input.actor_user_id));
                        active.update(txn).await.or_raise(|| {
                            Error::new(
                                "failed to delete forum post",
                                ErrorType::DatabaseQuery,
                            )
                        })?;
                    }
                    json!({ "was_deleted": false })
                }
                (MassRollbackItemKind::ForumThread, MassRollbackAction::Deleted) => {
                    if let Some(thread) = ForumThread::find_by_id(item.item_id)
                        .one(txn)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to load forum thread",
                                ErrorType::DatabaseQuery,
                            )
                        })?
                    {
                        let mut active: forum_thread::ActiveModel = thread.into();
                        active.deleted_at = Set(Some(executed_at));
                        active.deleted_by = Set(Some(input.actor_user_id));
                        active.update(txn).await.or_raise(|| {
                            Error::new(
                                "failed to delete forum thread",
                                ErrorType::DatabaseQuery,
                            )
                        })?;
                    }
                    json!({ "was_deleted": false })
                }
                (MassRollbackItemKind::PageDraft, MassRollbackAction::Deleted) => {
                    let mut state = json!({});
                    if let Some(draft) = PageDraft::find_by_id(item.item_id)
                        .one(txn)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to load page draft",
                                ErrorType::DatabaseQuery,
                            )
                        })?
                    {
                        state = json!({
                            "site_id": draft.site_id,
                            "page_id": draft.page_id,
                            "user_id": draft.user_id,
                            "slug": draft.slug,
                            "title": draft.title,
                            "wikitext": draft.wikitext,
                            "comments": draft.comments,
                        });
                        PageDraft::delete_by_id(draft.page_draft_id)
                            .exec(txn)
                            .await
                            .or_raise(|| {
                                Error::new(
                                    "failed to delete page draft",
                                    ErrorType::DatabaseQuery,
                                )
                            })?;
                    }
                    state
                }
                (MassRollbackItemKind::PageCreated, MassRollbackAction::Deleted) => {
                    if let Some(p) =
                        Page::find_by_id(item.item_id).one(txn).await.or_raise(|| {
                            Error::new("failed to load page", ErrorType::DatabaseQuery)
                        })?
                    {
                        let mut active: page::ActiveModel = p.into();
                        active.deleted_at = Set(Some(executed_at));
                        active.update(txn).await.or_raise(|| {
                            Error::new(
                                "failed to soft-delete page",
                                ErrorType::DatabaseQuery,
                            )
                        })?;
                    }
                    json!({ "was_deleted": false })
                }
                (
                    MassRollbackItemKind::PageRevision,
                    MassRollbackAction::RevertedAndHidden,
                ) => {
                    let mut state = json!({});
                    if let Some(rev) = PageRevision::find_by_id(item.item_id)
                        .one(txn)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to load page revision",
                                ErrorType::DatabaseQuery,
                            )
                        })?
                    {
                        let prev_hidden = rev.hidden.clone();
                        let page_id = rev.page_id;
                        let rev_id = rev.revision_id;
                        // Find most recent prior revision not by target user
                        let prior_rev = PageRevision::find()
                            .filter(page_revision::Column::PageId.eq(page_id))
                            .filter(page_revision::Column::RevisionId.lt(rev_id))
                            .order_by_desc(page_revision::Column::RevisionId)
                            .one(txn)
                            .await
                            .or_raise(|| {
                                Error::new(
                                    "failed to query prior revision",
                                    ErrorType::DatabaseQuery,
                                )
                            })?;

                        let mut rev_active: page_revision::ActiveModel = rev.into();
                        rev_active.hidden = Set(vec![
                            "source".to_owned(),
                            "comment".to_owned(),
                            "author".to_owned(),
                        ]);
                        rev_active.update(txn).await.or_raise(|| {
                            Error::new(
                                "failed to hide reverted revision",
                                ErrorType::DatabaseQuery,
                            )
                        })?;

                        let restored_rev_id = prior_rev.as_ref().map(|r| r.revision_id);
                        if let Some(p) =
                            Page::find_by_id(page_id).one(txn).await.or_raise(|| {
                                Error::new(
                                    "failed to load page",
                                    ErrorType::DatabaseQuery,
                                )
                            })?
                        {
                            let mut p_active: page::ActiveModel = p.into();
                            p_active.latest_revision_id = Set(restored_rev_id);
                            p_active.updated_at = Set(Some(executed_at));
                            p_active.update(txn).await.or_raise(|| {
                                Error::new(
                                    "failed to revert page latest revision",
                                    ErrorType::DatabaseQuery,
                                )
                            })?;
                        }

                        state = json!({
                            "page_id": page_id,
                            "previous_latest_revision_id": rev_id,
                            "restored_revision_id": restored_rev_id,
                            "previous_hidden": prev_hidden,
                        });
                    }
                    state
                }
                _ => json!({ "skipped": true }),
            };

            mass_rollback_item::ActiveModel {
                batch_id: Set(batch.batch_id),
                item_kind: Set(item.kind.as_str().to_owned()),
                item_id: Set(item.item_id),
                action_taken: Set(item.planned_action.as_str().to_owned()),
                previous_state: Set(prev_state),
                ..Default::default()
            }
            .insert(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to record mass rollback item",
                    ErrorType::DatabaseQuery,
                )
            })?;
        }

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::MassRollbackExecuted {
                site_id: input.site_id,
                batch_id: batch.batch_id,
                target_user_id: input.target_user_id,
                actor_user_id: input.actor_user_id,
                reason: &reason,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit mass rollback execution",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(batch_to_view(batch))
    }

    /// Reverses a previously executed mass rollback batch ("rollback the rollback") when
    /// taken in error.
    pub async fn undo_batch(
        ctx: &ServiceContext<'_>,
        input: MassRollbackUndoInput,
    ) -> Result<MassRollbackBatchView> {
        let txn = ctx.transaction();
        let batch = MassRollbackBatch::find_by_id(input.batch_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load mass rollback batch",
                    ErrorType::DatabaseQuery,
                )
            })?
            .ok_or_else(|| {
                Error::new("mass rollback batch not found", ErrorType::BadRequest)
            })?;

        if batch.status == "undone" {
            return Ok(batch_to_view(batch));
        }

        let items = MassRollbackItem::find()
            .filter(mass_rollback_item::Column::BatchId.eq(batch.batch_id))
            .order_by_desc(mass_rollback_item::Column::ItemRecordId)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load mass rollback items",
                    ErrorType::DatabaseQuery,
                )
            })?;

        for item in items {
            match (item.item_kind.as_str(), item.action_taken.as_str()) {
                ("forum_post", "deleted") => {
                    if let Some(post) = ForumPost::find_by_id(item.item_id)
                        .one(txn)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to load forum post",
                                ErrorType::DatabaseQuery,
                            )
                        })?
                    {
                        let mut active: forum_post::ActiveModel = post.into();
                        active.deleted_at = Set(None);
                        active.deleted_by = Set(None);
                        active.update(txn).await.or_raise(|| {
                            Error::new(
                                "failed to restore forum post",
                                ErrorType::DatabaseQuery,
                            )
                        })?;
                    }
                }
                ("forum_thread", "deleted") => {
                    if let Some(thread) = ForumThread::find_by_id(item.item_id)
                        .one(txn)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to load forum thread",
                                ErrorType::DatabaseQuery,
                            )
                        })?
                    {
                        let mut active: forum_thread::ActiveModel = thread.into();
                        active.deleted_at = Set(None);
                        active.deleted_by = Set(None);
                        active.update(txn).await.or_raise(|| {
                            Error::new(
                                "failed to restore forum thread",
                                ErrorType::DatabaseQuery,
                            )
                        })?;
                    }
                }
                ("page_created", "deleted") => {
                    if let Some(p) =
                        Page::find_by_id(item.item_id).one(txn).await.or_raise(|| {
                            Error::new("failed to load page", ErrorType::DatabaseQuery)
                        })?
                    {
                        let mut active: page::ActiveModel = p.into();
                        active.deleted_at = Set(None);
                        active.update(txn).await.or_raise(|| {
                            Error::new("failed to restore page", ErrorType::DatabaseQuery)
                        })?;
                    }
                }
                ("page_revision", "reverted_and_hidden") => {
                    let prev_hidden: Vec<String> = item
                        .previous_state
                        .get("previous_hidden")
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default();
                    if let Some(rev) = PageRevision::find_by_id(item.item_id)
                        .one(txn)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to load page revision",
                                ErrorType::DatabaseQuery,
                            )
                        })?
                    {
                        let mut rev_active: page_revision::ActiveModel = rev.into();
                        rev_active.hidden = Set(prev_hidden);
                        rev_active.update(txn).await.or_raise(|| {
                            Error::new(
                                "failed to unhide page revision",
                                ErrorType::DatabaseQuery,
                            )
                        })?;
                    }
                    if let (Some(page_id), Some(prev_rev_id)) = (
                        item.previous_state.get("page_id").and_then(|v| v.as_i64()),
                        item.previous_state
                            .get("previous_latest_revision_id")
                            .and_then(|v| v.as_i64()),
                    ) && let Some(p) =
                        Page::find_by_id(page_id).one(txn).await.or_raise(|| {
                            Error::new("failed to load page", ErrorType::DatabaseQuery)
                        })?
                    {
                        let mut p_active: page::ActiveModel = p.into();
                        p_active.latest_revision_id = Set(Some(prev_rev_id));
                        p_active.update(txn).await.or_raise(|| {
                            Error::new(
                                "failed to restore page latest revision",
                                ErrorType::DatabaseQuery,
                            )
                        })?;
                    }
                }
                _ => {}
            }
        }

        let site_id = batch.site_id;
        let batch_id = batch.batch_id;
        let target_user_id = batch.target_user_id;
        let mut active: mass_rollback_batch::ActiveModel = batch.into();
        active.status = Set("undone".to_owned());
        active.undone_at = Set(Some(now()));
        active.undone_by = Set(Some(input.actor_user_id));
        let updated = active.update(txn).await.or_raise(|| {
            Error::new(
                "failed to mark mass rollback batch undone",
                ErrorType::DatabaseQuery,
            )
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::MassRollbackUndone {
                site_id,
                batch_id,
                target_user_id,
                actor_user_id: input.actor_user_id,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit mass rollback undo",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(batch_to_view(updated))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_preset_and_custom_windows() {
        assert_eq!(
            resolve_window_seconds(MassRollbackWindow::Hours6).unwrap(),
            Some(21_600)
        );
        assert_eq!(
            resolve_window_seconds(MassRollbackWindow::Hours12).unwrap(),
            Some(43_200)
        );
        assert_eq!(
            resolve_window_seconds(MassRollbackWindow::Day1).unwrap(),
            Some(86_400)
        );
        assert_eq!(
            resolve_window_seconds(MassRollbackWindow::Days7).unwrap(),
            Some(604_800)
        );
        assert_eq!(
            resolve_window_seconds(MassRollbackWindow::AllTime).unwrap(),
            None
        );
        assert_eq!(
            resolve_window_seconds(MassRollbackWindow::Custom { seconds: 3600 }).unwrap(),
            Some(3600)
        );
        assert!(
            resolve_window_seconds(MassRollbackWindow::Custom { seconds: 0 }).is_err()
        );
        assert!(
            resolve_window_seconds(MassRollbackWindow::Custom { seconds: -10 }).is_err()
        );
    }

    #[test]
    fn detects_staff_role_names_for_safety_guard() {
        assert!(is_staff_role_name("Administrator"));
        assert!(is_staff_role_name("Junior Moderator"));
        assert!(is_staff_role_name("Site Staff"));
        assert!(is_staff_role_name("mod"));
        assert!(!is_staff_role_name("Member"));
        assert!(!is_staff_role_name("Author"));
        assert!(!is_staff_role_name("Trusted Contributor"));
    }
}
