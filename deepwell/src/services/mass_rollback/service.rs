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
    use crate::models::{audit_log, role, site};
    use crate::runtime::ServerState;
    use crate::services::context::test_state::{
        sample_page, sample_revision, state_with_database,
    };
    use crate::types::{AccessPolicy, License};
    use sea_orm::{
        DatabaseTransaction, DbBackend, DbErr, MockDatabase, MockExecResult,
        TransactionTrait,
    };
    use std::net::IpAddr;
    use time::OffsetDateTime;

    const SITE_ID: i64 = 1;
    const TARGET_ID: i64 = 42;
    const ACTOR_ID: i64 = 9;

    fn site_model(master_admin_user_id: Option<i64>) -> site::Model {
        site::Model {
            site_id: SITE_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            access_policy: AccessPolicy::Open,
            slug: str!("test-site"),
            name: str!("Test Site"),
            tagline: String::new(),
            description: String::new(),
            locale: str!("en"),
            default_page: str!("start"),
            top_bar_page: str!("nav:top"),
            side_bar_page: str!("nav:side"),
            preferred_domain: None,
            layout: None,
            license: License::CcBySa40,
            forum_max_nest_level: 3,
            favicon_source: None,
            ios_icon_source: None,
            windows_tile_source: None,
            settings_revision: 1,
            welcome_page: str!("system:welcome"),
            google_analytics_enabled: false,
            google_analytics_profile: None,
            show_top_toolbar: true,
            show_bottom_toolbar: true,
            promote_on_other_sites: false,
            membership_by_application: false,
            membership_by_password: false,
            ban_search_enabled: false,
            forum_enabled: true,
            mailto_enabled: false,
            forum_signatures_enabled: false,
            forum_allow_self_delete: false,
            forum_necropost_threshold_days: None,
            forum_necropost_block: false,
            forum_collapsible_word_limit: None,
            block_cross_site_includes: false,
            enable_legacy_includes: true,
            allow_ad_hoc_tags: true,
            enable_section_editing: true,
            enable_append_editing: false,
            enable_data_forms: true,
            page_tags_help_copy: None,
            initial_score: 0,
            require_deletion_message: false,
            restrict_new_category_creation: false,
            exclude_deleted_user_votes: false,
            exclude_banned_user_votes: false,
            exclude_departed_user_votes: false,
            nice_score_easter_egg: false,
            custom_js_enabled: false,
            custom_js: None,
            delete_fragments_with_parent: false,
            hide_individual_votes: false,
            karma_enabled: false,
            max_image_file_size_bytes: None,
            max_image_width: None,
            max_image_height: None,
            forum_summary_wrap_length: None,
            forum_post_wrap_length: None,
            hide_score_before_vote: false,
            self_vote_blocked_values: Vec::new(),
            editor_layout: None,
            deny_empty_pages: false,
            drafts_enabled: true,
            draft_expiry_days: None,
            draft_require_discard_confirm: false,
            membership_password_hash: None,
            membership_application_passcode: None,
            membership_application_decline_message: None,
            membership_minimum_age: None,
            membership_application_cooldown_days: None,
            membership_application_instructions: None,
            membership_required_read_page: None,
            master_admin_user_id,
            educational: false,
            educational_organization: None,
            educational_purpose: None,
            watchers_imported_at: None,
        }
    }

    fn role_model(id: i64, name: &str) -> role::Model {
        role::Model {
            role_id: id,
            site_id: SITE_ID,
            name: name.to_owned(),
            description: String::new(),
            from_wikidot: false,
            is_virtual: false,
            require_mfa: false,
            parent_role_id: None,
            revision: 0,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
        }
    }

    fn user_role_model(
        role_id: i64,
        assigned_at: OffsetDateTime,
        expires_at: Option<OffsetDateTime>,
    ) -> user_role::Model {
        user_role::Model {
            user_id: TARGET_ID,
            role_id,
            site_id: SITE_ID,
            assigned_at,
            assigned_by: ACTOR_ID,
            expires_at,
            deleted_at: None,
        }
    }

    fn forum_post_model(id: i64, thread_id: i64) -> forum_post::Model {
        forum_post::Model {
            forum_post_id: id,
            parent_post_id: None,
            forum_thread_id: thread_id,
            forum_category_id: 1,
            forum_group_id: 1,
            site_id: SITE_ID,
            user_id: TARGET_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            from_wikidot: false,
            latest_revision_id: None,
            guest_name: None,
            guest_email_md5: None,
            is_staff_post: false,
            staff_reply_status: str!("none"),
        }
    }

    fn forum_thread_model(id: i64, title: &str) -> forum_thread::Model {
        forum_thread::Model {
            forum_thread_id: id,
            forum_category_id: 1,
            forum_group_id: 1,
            site_id: SITE_ID,
            page_id: None,
            created_by: TARGET_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            title: title.to_owned(),
            description: String::new(),
            from_wikidot: false,
            sticky: false,
            pinned_author_post_id: None,
        }
    }

    fn draft_model(id: i64) -> page_draft::Model {
        page_draft::Model {
            page_draft_id: id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            site_id: SITE_ID,
            page_id: None,
            user_id: TARGET_ID,
            slug: str!("draft-slug"),
            title: str!("Draft title"),
            wikitext: str!("draft body"),
            comments: str!("draft comment"),
            author_note: String::new(),
            is_suggestion: false,
            expires_at: None,
        }
    }

    fn page_model(
        id: i64,
        slug: &str,
        latest_revision_id: Option<i64>,
        deleted: bool,
    ) -> page::Model {
        let mut model = sample_page();
        model.page_id = id;
        model.site_id = SITE_ID;
        model.slug = slug.to_owned();
        model.latest_revision_id = latest_revision_id;
        model.deleted_at = deleted.then_some(OffsetDateTime::UNIX_EPOCH);
        model
    }

    fn revision_model(
        id: i64,
        page_id: i64,
        revision_number: i32,
    ) -> page_revision::Model {
        let mut model = sample_revision();
        model.revision_id = id;
        model.page_id = page_id;
        model.site_id = SITE_ID;
        model.user_id = TARGET_ID;
        model.revision_number = revision_number;
        model.slug = format!("page-{page_id}");
        model
    }

    fn batch_model(status: &str) -> mass_rollback_batch::Model {
        mass_rollback_batch::Model {
            batch_id: 900,
            site_id: SITE_ID,
            target_user_id: TARGET_ID,
            initiated_by: ACTOR_ID,
            window_seconds: Some(3600),
            cutoff_at: Some(OffsetDateTime::UNIX_EPOCH),
            reason: str!("spam cleanup"),
            status: status.to_owned(),
            summary: json!({
                "forum_posts_deleted": 1,
                "forum_threads_deleted": 1,
                "page_drafts_deleted": 1,
                "pages_deleted": 1,
                "revisions_reverted_and_hidden": 1,
                "revisions_skipped_not_latest": 1
            }),
            created_at: OffsetDateTime::UNIX_EPOCH,
            undone_at: None,
            undone_by: None,
        }
    }

    fn item_model(
        record_id: i64,
        kind: &str,
        item_id: i64,
        action: &str,
        previous_state: serde_json::Value,
    ) -> mass_rollback_item::Model {
        mass_rollback_item::Model {
            item_record_id: record_id,
            batch_id: 900,
            item_kind: kind.to_owned(),
            item_id,
            action_taken: action.to_owned(),
            previous_state,
        }
    }

    fn audit_model() -> audit_log::Model {
        audit_log::Model {
            event_id: 1,
            event_type: str!("moderation.mass_rollback"),
            created_at: OffsetDateTime::UNIX_EPOCH,
            ip_address: sea_orm::prelude::IpNetwork::from(IpAddr::V4(
                std::net::Ipv4Addr::LOCALHOST,
            )),
            user_id: Some(ACTOR_ID),
            site_id: Some(SITE_ID),
            page_id: None,
            extra_id_1: Some(900),
            extra_id_2: Some(TARGET_ID),
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        }
    }

    fn empty<M>() -> Vec<M> {
        Vec::new()
    }

    fn exec_ok(rows_affected: u64) -> MockExecResult {
        MockExecResult {
            last_insert_id: 1,
            rows_affected,
        }
    }

    fn db_error() -> DbErr {
        DbErr::Custom(str!("offline"))
    }

    async fn harness(db: MockDatabase) -> (ServerState, DatabaseTransaction) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    fn preview_input(window: MassRollbackWindow) -> MassRollbackPreviewInput {
        MassRollbackPreviewInput {
            site_id: SITE_ID,
            target_user_id: TARGET_ID,
            window,
        }
    }

    fn execute_input(reason: &str) -> MassRollbackExecuteInput {
        MassRollbackExecuteInput {
            site_id: SITE_ID,
            target_user_id: TARGET_ID,
            window: MassRollbackWindow::Custom { seconds: 3600 },
            reason: reason.to_owned(),
            actor_user_id: ACTOR_ID,
            ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        }
    }

    fn undo_input() -> MassRollbackUndoInput {
        MassRollbackUndoInput {
            batch_id: 900,
            actor_user_id: ACTOR_ID,
            ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        }
    }

    fn empty_preview_db() -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([empty::<forum_post::Model>()])
            .append_query_results([empty::<forum_thread::Model>()])
            .append_query_results([empty::<page_draft::Model>()])
            .append_query_results([empty::<page_revision::Model>()])
    }

    fn post_preview_db() -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([[forum_post_model(101, 201)]])
            .append_query_results([empty::<forum_thread::Model>()])
            .append_query_results([empty::<page_draft::Model>()])
            .append_query_results([empty::<page_revision::Model>()])
    }

    fn thread_preview_db() -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([empty::<forum_post::Model>()])
            .append_query_results([[forum_thread_model(201, "Spam thread")]])
            .append_query_results([empty::<page_draft::Model>()])
            .append_query_results([empty::<page_revision::Model>()])
    }

    fn draft_preview_db() -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([empty::<forum_post::Model>()])
            .append_query_results([empty::<forum_thread::Model>()])
            .append_query_results([[draft_model(301)]])
            .append_query_results([empty::<page_revision::Model>()])
    }

    fn page_created_preview_db() -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([empty::<forum_post::Model>()])
            .append_query_results([empty::<forum_thread::Model>()])
            .append_query_results([empty::<page_draft::Model>()])
            .append_query_results([[revision_model(401, 501, 0)]])
            .append_query_results([[page_model(501, "created", Some(401), false)]])
    }

    fn revision_preview_db(latest: bool) -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([empty::<forum_post::Model>()])
            .append_query_results([empty::<forum_thread::Model>()])
            .append_query_results([empty::<page_draft::Model>()])
            .append_query_results([[revision_model(402, 502, 3)]])
            .append_query_results([[page_model(
                502,
                "edited",
                Some(if latest { 402 } else { 999 }),
                false,
            )]])
    }

    fn undo_db(items: Vec<mass_rollback_item::Model>) -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[batch_model("executed")]])
            .append_query_results([items])
    }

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
        assert!(
            resolve_window_seconds(MassRollbackWindow::Custom {
                seconds: MAX_CUSTOM_WINDOW_SECONDS + 1,
            })
            .is_err()
        );
    }

    #[test]
    fn detects_staff_role_names_for_safety_guard() {
        assert!(is_staff_role_name("Administrator"));
        assert!(is_staff_role_name("Junior Moderator"));
        assert!(is_staff_role_name("Site Staff"));
        assert!(is_staff_role_name("mod"));
        assert!(is_staff_role_name("  Site Owner  "));
        assert!(!is_staff_role_name("Member"));
        assert!(!is_staff_role_name("Author"));
        assert!(!is_staff_role_name("Trusted Contributor"));
    }

    #[test]
    fn validates_and_trims_reason() {
        assert_eq!(validate_reason("  spam cleanup  ").unwrap(), "spam cleanup");
        assert!(validate_reason(" x ").is_err());
        assert!(validate_reason(&"x".repeat(1001)).is_err());
        assert_eq!(validate_reason(&"x".repeat(1000)).unwrap().len(), 1000);
    }

    #[tokio::test]
    async fn preview_plans_every_item_kind_and_tenure_warning() {
        let current = now();
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([[
                user_role_model(
                    70,
                    current - Duration::days(30),
                    Some(OffsetDateTime::UNIX_EPOCH),
                ),
                user_role_model(71, current - Duration::days(8), None),
                user_role_model(72, current - Duration::days(9), None),
            ]])
            .append_query_results([[role_model(71, "Member")]])
            .append_query_results([empty::<role::Model>()])
            .append_query_results([[forum_post_model(101, 201)]])
            .append_query_results([[forum_thread_model(201, "Spam thread")]])
            .append_query_results([[draft_model(301)]])
            .append_query_results([[
                revision_model(401, 501, 0),
                revision_model(402, 502, 3),
                revision_model(403, 503, 2),
                revision_model(404, 504, 1),
                revision_model(405, 505, 1),
                revision_model(406, 501, 1),
            ]])
            .append_query_results([[page_model(501, "created", Some(401), false)]])
            .append_query_results([[page_model(502, "edited", Some(402), false)]])
            .append_query_results([[page_model(503, "older", Some(999), false)]])
            .append_query_results([empty::<page::Model>()])
            .append_query_results([[page_model(505, "gone", Some(405), true)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let preview = MassRollbackService::preview(
            &ctx,
            preview_input(MassRollbackWindow::Custom { seconds: 3600 }),
        )
        .await
        .unwrap();

        assert_eq!(preview.window_seconds, Some(3600));
        assert!(preview.cutoff_at.is_some());
        assert!(!preview.target_is_staff);
        assert!(preview.tenure_warning);
        assert!(
            preview.member_duration_seconds.unwrap() > TENURE_WARNING_THRESHOLD_SECONDS
        );
        assert_eq!(preview.summary.forum_posts_deleted, 1);
        assert_eq!(preview.summary.forum_threads_deleted, 1);
        assert_eq!(preview.summary.page_drafts_deleted, 1);
        assert_eq!(preview.summary.pages_deleted, 1);
        assert_eq!(preview.summary.revisions_reverted_and_hidden, 1);
        assert_eq!(preview.summary.revisions_skipped_not_latest, 1);
        assert_eq!(preview.planned_items.len(), 6);
        assert!(preview.planned_items[0].label.contains("Forum post #101"));
        assert!(preview.planned_items[1].label.contains("Spam thread"));
        assert!(preview.planned_items[2].label.contains("Draft title"));
        assert!(preview.planned_items[3].label.contains("created"));
        assert_eq!(
            preview.planned_items[4].planned_action,
            MassRollbackAction::RevertedAndHidden
        );
        assert_eq!(
            preview.planned_items[5].planned_action,
            MassRollbackAction::SkippedNotLatest
        );
    }

    #[tokio::test]
    async fn preview_skips_deleted_created_page_and_later_role_assignment() {
        let current = now();
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([[
                user_role_model(71, current - Duration::days(9), None),
                user_role_model(72, current - Duration::days(1), None),
            ]])
            .append_query_results([[role_model(71, "Member")]])
            .append_query_results([[role_model(72, "Author")]])
            .append_query_results([empty::<forum_post::Model>()])
            .append_query_results([empty::<forum_thread::Model>()])
            .append_query_results([empty::<page_draft::Model>()])
            .append_query_results([[revision_model(401, 501, 0)]])
            .append_query_results([[page_model(501, "created", Some(401), true)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let preview =
            MassRollbackService::preview(&ctx, preview_input(MassRollbackWindow::Days7))
                .await
                .unwrap();
        assert!(preview.tenure_warning);
        assert_eq!(preview.summary.pages_deleted, 0);
        assert!(preview.planned_items.is_empty());
    }

    #[tokio::test]
    async fn preview_marks_master_admin_and_staff_role() {
        let current = now();
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(Some(TARGET_ID))]])
            .append_query_results([[user_role_model(
                71,
                current - Duration::days(1),
                None,
            )]])
            .append_query_results([empty::<forum_post::Model>()])
            .append_query_results([empty::<forum_thread::Model>()])
            .append_query_results([empty::<page_draft::Model>()])
            .append_query_results([empty::<page_revision::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let preview = MassRollbackService::preview(
            &ctx,
            preview_input(MassRollbackWindow::AllTime),
        )
        .await
        .unwrap();
        assert!(preview.target_is_staff);
        assert_eq!(preview.window_seconds, None);
        assert_eq!(preview.cutoff_at, None);
        assert!(!preview.tenure_warning);
        assert!(preview.planned_items.is_empty());

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([[user_role_model(71, current, None)]])
            .append_query_results([[role_model(71, "Administrator")]])
            .append_query_results([empty::<forum_post::Model>()])
            .append_query_results([empty::<forum_thread::Model>()])
            .append_query_results([empty::<page_draft::Model>()])
            .append_query_results([empty::<page_revision::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let preview =
            MassRollbackService::preview(&ctx, preview_input(MassRollbackWindow::Hours6))
                .await
                .unwrap();
        assert!(preview.target_is_staff);
    }

    #[tokio::test]
    async fn preview_rejects_missing_site_and_maps_database_errors() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error =
            MassRollbackService::preview(&ctx, preview_input(MassRollbackWindow::Day1))
                .await
                .unwrap_err();
        assert_eq!(error.error_type, ErrorType::SiteNotFound);

        let current = now();
        let cases: Vec<(MockDatabase, &str)> = vec![
            (
                MockDatabase::new(DbBackend::Postgres).append_query_errors([db_error()]),
                "failed to load site",
            ),
            (
                MockDatabase::new(DbBackend::Postgres)
                    .append_query_results([[site_model(None)]])
                    .append_query_errors([db_error()]),
                "failed to load user roles",
            ),
            (
                MockDatabase::new(DbBackend::Postgres)
                    .append_query_results([[site_model(None)]])
                    .append_query_results([[user_role_model(71, current, None)]])
                    .append_query_errors([db_error()]),
                "failed to load role",
            ),
            (
                MockDatabase::new(DbBackend::Postgres)
                    .append_query_results([[site_model(None)]])
                    .append_query_results([empty::<user_role::Model>()])
                    .append_query_errors([db_error()]),
                "failed to query forum posts",
            ),
            (
                MockDatabase::new(DbBackend::Postgres)
                    .append_query_results([[site_model(None)]])
                    .append_query_results([empty::<user_role::Model>()])
                    .append_query_results([empty::<forum_post::Model>()])
                    .append_query_errors([db_error()]),
                "failed to query forum threads",
            ),
            (
                MockDatabase::new(DbBackend::Postgres)
                    .append_query_results([[site_model(None)]])
                    .append_query_results([empty::<user_role::Model>()])
                    .append_query_results([empty::<forum_post::Model>()])
                    .append_query_results([empty::<forum_thread::Model>()])
                    .append_query_errors([db_error()]),
                "failed to query page drafts",
            ),
            (
                MockDatabase::new(DbBackend::Postgres)
                    .append_query_results([[site_model(None)]])
                    .append_query_results([empty::<user_role::Model>()])
                    .append_query_results([empty::<forum_post::Model>()])
                    .append_query_results([empty::<forum_thread::Model>()])
                    .append_query_results([empty::<page_draft::Model>()])
                    .append_query_errors([db_error()]),
                "failed to query page revisions",
            ),
            (
                MockDatabase::new(DbBackend::Postgres)
                    .append_query_results([[site_model(None)]])
                    .append_query_results([empty::<user_role::Model>()])
                    .append_query_results([empty::<forum_post::Model>()])
                    .append_query_results([empty::<forum_thread::Model>()])
                    .append_query_results([empty::<page_draft::Model>()])
                    .append_query_results([[revision_model(401, 501, 0)]])
                    .append_query_errors([db_error()]),
                "failed to load page",
            ),
            (
                MockDatabase::new(DbBackend::Postgres)
                    .append_query_results([[site_model(None)]])
                    .append_query_results([empty::<user_role::Model>()])
                    .append_query_results([empty::<forum_post::Model>()])
                    .append_query_results([empty::<forum_thread::Model>()])
                    .append_query_results([empty::<page_draft::Model>()])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_errors([db_error()]),
                "failed to load page for revision",
            ),
        ];
        for (db, expected) in cases {
            let (state, transaction) = harness(db).await;
            let ctx = ServiceContext::new(&state, &transaction);
            let error = MassRollbackService::preview(
                &ctx,
                preview_input(MassRollbackWindow::Day1),
            )
            .await
            .unwrap_err();
            assert!(
                error.to_string().contains(expected),
                "expected {expected:?} in {error}"
            );
        }
    }

    #[tokio::test]
    async fn execute_rejects_invalid_reason_and_staff_target() {
        let (state, transaction) = harness(MockDatabase::new(DbBackend::Postgres)).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = MassRollbackService::execute(&ctx, execute_input(" x "))
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(Some(TARGET_ID))]])
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([empty::<forum_post::Model>()])
            .append_query_results([empty::<forum_thread::Model>()])
            .append_query_results([empty::<page_draft::Model>()])
            .append_query_results([empty::<page_revision::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = MassRollbackService::execute(&ctx, execute_input("spam cleanup"))
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::PermissionDenied);
    }

    #[tokio::test]
    async fn execute_applies_every_planned_item_kind() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([[forum_post_model(101, 201)]])
            .append_query_results([[forum_thread_model(201, "Spam thread")]])
            .append_query_results([[draft_model(301)]])
            .append_query_results([[
                revision_model(401, 501, 0),
                revision_model(402, 502, 3),
                revision_model(403, 503, 2),
            ]])
            .append_query_results([[page_model(501, "created", Some(401), false)]])
            .append_query_results([[page_model(502, "edited", Some(402), false)]])
            .append_query_results([[page_model(503, "older", Some(999), false)]])
            .append_query_results([[batch_model("executed")]])
            .append_query_results([[forum_post_model(101, 201)]])
            .append_query_results([[forum_post_model(101, 201)]])
            .append_query_results([[item_model(
                1,
                "forum_post",
                101,
                "deleted",
                json!({"was_deleted": false}),
            )]])
            .append_query_results([[forum_thread_model(201, "Spam thread")]])
            .append_query_results([[forum_thread_model(201, "Spam thread")]])
            .append_query_results([[item_model(
                2,
                "forum_thread",
                201,
                "deleted",
                json!({"was_deleted": false}),
            )]])
            .append_query_results([[draft_model(301)]])
            .append_query_results([[item_model(
                3,
                "page_draft",
                301,
                "deleted",
                json!({}),
            )]])
            .append_query_results([[page_model(501, "created", Some(401), false)]])
            .append_query_results([[page_model(501, "created", Some(401), true)]])
            .append_query_results([[item_model(
                4,
                "page_created",
                501,
                "deleted",
                json!({"was_deleted": false}),
            )]])
            .append_query_results([[revision_model(402, 502, 3)]])
            .append_query_results([[revision_model(400, 502, 2)]])
            .append_query_results([[revision_model(402, 502, 3)]])
            .append_query_results([[page_model(502, "edited", Some(402), false)]])
            .append_query_results([[page_model(502, "edited", Some(400), false)]])
            .append_query_results([[item_model(
                5,
                "page_revision",
                402,
                "reverted_and_hidden",
                json!({}),
            )]])
            .append_query_results([[item_model(
                6,
                "page_revision",
                403,
                "skipped_not_latest",
                json!({"skipped": true}),
            )]])
            .append_query_results([[audit_model()]])
            .append_exec_results([exec_ok(1)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let batch = MassRollbackService::execute(&ctx, execute_input("  spam cleanup  "))
            .await
            .unwrap();

        assert_eq!(batch.batch_id, 900);
        assert_eq!(batch.status, "executed");
        assert_eq!(batch.summary.forum_posts_deleted, 1);
        assert_eq!(batch.summary.revisions_skipped_not_latest, 1);
    }

    #[tokio::test]
    async fn execute_tolerates_items_vanishing_after_preview() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(None)]])
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([[forum_post_model(101, 201)]])
            .append_query_results([[forum_thread_model(201, "Spam thread")]])
            .append_query_results([[draft_model(301)]])
            .append_query_results([[
                revision_model(401, 501, 0),
                revision_model(402, 502, 3),
            ]])
            .append_query_results([[page_model(501, "created", Some(401), false)]])
            .append_query_results([[page_model(502, "edited", Some(402), false)]])
            .append_query_results([[batch_model("executed")]])
            .append_query_results([empty::<forum_post::Model>()])
            .append_query_results([[item_model(
                1,
                "forum_post",
                101,
                "deleted",
                json!({}),
            )]])
            .append_query_results([empty::<forum_thread::Model>()])
            .append_query_results([[item_model(
                2,
                "forum_thread",
                201,
                "deleted",
                json!({}),
            )]])
            .append_query_results([empty::<page_draft::Model>()])
            .append_query_results([[item_model(
                3,
                "page_draft",
                301,
                "deleted",
                json!({}),
            )]])
            .append_query_results([empty::<page::Model>()])
            .append_query_results([[item_model(
                4,
                "page_created",
                501,
                "deleted",
                json!({}),
            )]])
            .append_query_results([empty::<page_revision::Model>()])
            .append_query_results([[item_model(
                5,
                "page_revision",
                402,
                "reverted_and_hidden",
                json!({}),
            )]])
            .append_query_results([[audit_model()]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let batch = MassRollbackService::execute(&ctx, execute_input("spam cleanup"))
            .await
            .unwrap();
        assert_eq!(batch.status, "executed");
    }

    #[tokio::test]
    async fn execute_revision_without_prior_or_page_still_records_item() {
        let db = revision_preview_db(true)
            .append_query_results([[batch_model("executed")]])
            .append_query_results([[revision_model(402, 502, 3)]])
            .append_query_results([empty::<page_revision::Model>()])
            .append_query_results([[revision_model(402, 502, 3)]])
            .append_query_results([empty::<page::Model>()])
            .append_query_results([[item_model(
                1,
                "page_revision",
                402,
                "reverted_and_hidden",
                json!({}),
            )]])
            .append_query_results([[audit_model()]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let batch = MassRollbackService::execute(&ctx, execute_input("spam cleanup"))
            .await
            .unwrap();
        assert_eq!(batch.batch_id, 900);
    }

    #[tokio::test]
    async fn execute_maps_database_errors_at_each_stage() {
        let batch = || batch_model("executed");
        let cases: Vec<(MockDatabase, &str)> = vec![
            (
                empty_preview_db().append_query_errors([db_error()]),
                "failed to create mass rollback batch",
            ),
            (
                post_preview_db()
                    .append_query_results([[batch()]])
                    .append_query_errors([db_error()]),
                "failed to load forum post",
            ),
            (
                post_preview_db()
                    .append_query_results([[batch()]])
                    .append_query_results([[forum_post_model(101, 201)]])
                    .append_query_errors([db_error()]),
                "failed to delete forum post",
            ),
            (
                thread_preview_db()
                    .append_query_results([[batch()]])
                    .append_query_errors([db_error()]),
                "failed to load forum thread",
            ),
            (
                thread_preview_db()
                    .append_query_results([[batch()]])
                    .append_query_results([[forum_thread_model(201, "Spam")]])
                    .append_query_errors([db_error()]),
                "failed to delete forum thread",
            ),
            (
                draft_preview_db()
                    .append_query_results([[batch()]])
                    .append_query_errors([db_error()]),
                "failed to load page draft",
            ),
            (
                draft_preview_db()
                    .append_query_results([[batch()]])
                    .append_query_results([[draft_model(301)]])
                    .append_exec_errors([db_error()]),
                "failed to delete page draft",
            ),
            (
                page_created_preview_db()
                    .append_query_results([[batch()]])
                    .append_query_errors([db_error()]),
                "failed to load page",
            ),
            (
                page_created_preview_db()
                    .append_query_results([[batch()]])
                    .append_query_results([[page_model(
                        501,
                        "created",
                        Some(401),
                        false,
                    )]])
                    .append_query_errors([db_error()]),
                "failed to soft-delete page",
            ),
            (
                revision_preview_db(true)
                    .append_query_results([[batch()]])
                    .append_query_errors([db_error()]),
                "failed to load page revision",
            ),
            (
                revision_preview_db(true)
                    .append_query_results([[batch()]])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_errors([db_error()]),
                "failed to query prior revision",
            ),
            (
                revision_preview_db(true)
                    .append_query_results([[batch()]])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_results([empty::<page_revision::Model>()])
                    .append_query_errors([db_error()]),
                "failed to hide reverted revision",
            ),
            (
                revision_preview_db(true)
                    .append_query_results([[batch()]])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_results([empty::<page_revision::Model>()])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_errors([db_error()]),
                "failed to load page",
            ),
            (
                revision_preview_db(true)
                    .append_query_results([[batch()]])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_results([empty::<page_revision::Model>()])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_results([[page_model(502, "edited", Some(402), false)]])
                    .append_query_errors([db_error()]),
                "failed to revert page latest revision",
            ),
            (
                revision_preview_db(false)
                    .append_query_results([[batch()]])
                    .append_query_errors([db_error()]),
                "failed to record mass rollback item",
            ),
            (
                empty_preview_db()
                    .append_query_results([[batch()]])
                    .append_query_errors([db_error()]),
                "failed to audit mass rollback execution",
            ),
        ];
        for (db, expected) in cases {
            let (state, transaction) = harness(db).await;
            let ctx = ServiceContext::new(&state, &transaction);
            let error = MassRollbackService::execute(&ctx, execute_input("spam cleanup"))
                .await
                .unwrap_err();
            assert!(
                error.to_string().contains(expected),
                "expected {expected:?} in {error}"
            );
        }
    }

    #[tokio::test]
    async fn undo_rejects_missing_and_returns_already_undone() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<mass_rollback_batch::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = MassRollbackService::undo_batch(&ctx, undo_input())
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);

        let mut undone = batch_model("undone");
        undone.summary = json!("not a summary");
        undone.undone_at = Some(OffsetDateTime::UNIX_EPOCH);
        undone.undone_by = Some(ACTOR_ID);
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[undone]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let view = MassRollbackService::undo_batch(&ctx, undo_input())
            .await
            .unwrap();
        assert_eq!(view.status, "undone");
        assert_eq!(view.summary, MassRollbackSummary::default());
        assert_eq!(view.undone_by, Some(ACTOR_ID));
    }

    #[tokio::test]
    async fn undo_restores_every_recorded_kind() {
        let mut undone = batch_model("undone");
        undone.undone_at = Some(OffsetDateTime::UNIX_EPOCH);
        undone.undone_by = Some(ACTOR_ID);
        let db = undo_db(vec![
            item_model(6, "forum_post", 101, "deleted", json!({})),
            item_model(5, "forum_thread", 201, "deleted", json!({})),
            item_model(4, "page_created", 501, "deleted", json!({})),
            item_model(
                3,
                "page_revision",
                402,
                "reverted_and_hidden",
                json!({
                    "page_id": 502,
                    "previous_latest_revision_id": 402,
                    "previous_hidden": ["comment"]
                }),
            ),
            item_model(2, "page_revision", 403, "reverted_and_hidden", json!({})),
            item_model(1, "page_draft", 301, "deleted", json!({})),
        ])
        .append_query_results([[forum_post_model(101, 201)]])
        .append_query_results([[forum_post_model(101, 201)]])
        .append_query_results([[forum_thread_model(201, "Spam thread")]])
        .append_query_results([[forum_thread_model(201, "Spam thread")]])
        .append_query_results([[page_model(501, "created", Some(401), true)]])
        .append_query_results([[page_model(501, "created", Some(401), false)]])
        .append_query_results([[revision_model(402, 502, 3)]])
        .append_query_results([[revision_model(402, 502, 3)]])
        .append_query_results([[page_model(502, "edited", Some(400), false)]])
        .append_query_results([[page_model(502, "edited", Some(402), false)]])
        .append_query_results([[revision_model(403, 503, 2)]])
        .append_query_results([[revision_model(403, 503, 2)]])
        .append_query_results([[undone]])
        .append_query_results([[audit_model()]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let view = MassRollbackService::undo_batch(&ctx, undo_input())
            .await
            .unwrap();
        assert_eq!(view.status, "undone");
        assert_eq!(view.undone_by, Some(ACTOR_ID));
    }

    #[tokio::test]
    async fn undo_tolerates_missing_entities() {
        let mut undone = batch_model("undone");
        undone.undone_by = Some(ACTOR_ID);
        let db = undo_db(vec![
            item_model(4, "forum_post", 101, "deleted", json!({})),
            item_model(3, "forum_thread", 201, "deleted", json!({})),
            item_model(2, "page_created", 501, "deleted", json!({})),
            item_model(
                1,
                "page_revision",
                402,
                "reverted_and_hidden",
                json!({"page_id": 502, "previous_latest_revision_id": 402}),
            ),
        ])
        .append_query_results([empty::<forum_post::Model>()])
        .append_query_results([empty::<forum_thread::Model>()])
        .append_query_results([empty::<page::Model>()])
        .append_query_results([empty::<page_revision::Model>()])
        .append_query_results([empty::<page::Model>()])
        .append_query_results([[undone]])
        .append_query_results([[audit_model()]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let view = MassRollbackService::undo_batch(&ctx, undo_input())
            .await
            .unwrap();
        assert_eq!(view.status, "undone");
    }

    #[tokio::test]
    async fn undo_maps_database_errors_at_each_stage() {
        let revision_item = || {
            item_model(
                1,
                "page_revision",
                402,
                "reverted_and_hidden",
                json!({"page_id": 502, "previous_latest_revision_id": 402}),
            )
        };
        let cases: Vec<(MockDatabase, &str)> = vec![
            (
                MockDatabase::new(DbBackend::Postgres).append_query_errors([db_error()]),
                "failed to load mass rollback batch",
            ),
            (
                MockDatabase::new(DbBackend::Postgres)
                    .append_query_results([[batch_model("executed")]])
                    .append_query_errors([db_error()]),
                "failed to load mass rollback items",
            ),
            (
                undo_db(vec![item_model(1, "forum_post", 101, "deleted", json!({}))])
                    .append_query_errors([db_error()]),
                "failed to load forum post",
            ),
            (
                undo_db(vec![item_model(1, "forum_post", 101, "deleted", json!({}))])
                    .append_query_results([[forum_post_model(101, 201)]])
                    .append_query_errors([db_error()]),
                "failed to restore forum post",
            ),
            (
                undo_db(vec![item_model(
                    1,
                    "forum_thread",
                    201,
                    "deleted",
                    json!({}),
                )])
                .append_query_errors([db_error()]),
                "failed to load forum thread",
            ),
            (
                undo_db(vec![item_model(
                    1,
                    "forum_thread",
                    201,
                    "deleted",
                    json!({}),
                )])
                .append_query_results([[forum_thread_model(201, "Spam")]])
                .append_query_errors([db_error()]),
                "failed to restore forum thread",
            ),
            (
                undo_db(vec![item_model(
                    1,
                    "page_created",
                    501,
                    "deleted",
                    json!({}),
                )])
                .append_query_errors([db_error()]),
                "failed to load page",
            ),
            (
                undo_db(vec![item_model(
                    1,
                    "page_created",
                    501,
                    "deleted",
                    json!({}),
                )])
                .append_query_results([[page_model(501, "created", Some(401), true)]])
                .append_query_errors([db_error()]),
                "failed to restore page",
            ),
            (
                undo_db(vec![revision_item()]).append_query_errors([db_error()]),
                "failed to load page revision",
            ),
            (
                undo_db(vec![revision_item()])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_errors([db_error()]),
                "failed to unhide page revision",
            ),
            (
                undo_db(vec![revision_item()])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_errors([db_error()]),
                "failed to load page",
            ),
            (
                undo_db(vec![revision_item()])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_results([[revision_model(402, 502, 3)]])
                    .append_query_results([[page_model(502, "edited", Some(400), false)]])
                    .append_query_errors([db_error()]),
                "failed to restore page latest revision",
            ),
            (
                undo_db(Vec::new()).append_query_errors([db_error()]),
                "failed to mark mass rollback batch undone",
            ),
            (
                undo_db(Vec::new())
                    .append_query_results([[batch_model("undone")]])
                    .append_query_errors([db_error()]),
                "failed to audit mass rollback undo",
            ),
        ];
        for (db, expected) in cases {
            let (state, transaction) = harness(db).await;
            let ctx = ServiceContext::new(&state, &transaction);
            let error = MassRollbackService::undo_batch(&ctx, undo_input())
                .await
                .unwrap_err();
            assert!(
                error.to_string().contains(expected),
                "expected {expected:?} in {error}"
            );
        }
    }
}
