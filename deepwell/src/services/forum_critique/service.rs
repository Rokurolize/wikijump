/*
 * services/forum_critique/service.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::structs::{
    AdvanceCritiqueToDraft, ForumCritiqueView, ForumGreenlightView, GrantForumGreenlight,
    RevokeForumGreenlight, SetForumCritiqueStage, UpsertForumCritiqueWorkflow,
};
use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::forum_critique_entry::{
    self, Entity as ForumCritiqueEntry, Model as ForumCritiqueEntryModel,
};
use crate::models::forum_critique_workflow::{
    self, Entity as ForumCritiqueWorkflow, Model as ForumCritiqueWorkflowModel,
};
use crate::models::forum_greenlight::{self, Entity as ForumGreenlight};
use crate::models::forum_thread::{
    self, Entity as ForumThread, Model as ForumThreadModel,
};
use crate::services::forum_tag::{ForumTagService, normalize_forum_tag};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::{MutationAuthorization, ServiceContext};
use crate::types::{Action, ForumCritiqueStage, Permission, Resource};
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use std::str::FromStr;

pub const DEFAULT_REQUIRED_GREENLIGHTS: i32 = 2;
pub const MIN_REQUIRED_GREENLIGHTS: i32 = 1;
pub const MAX_REQUIRED_GREENLIGHTS: i32 = 10;

pub fn validate_required_greenlights(count: i32) -> Result<i32> {
    if !(MIN_REQUIRED_GREENLIGHTS..=MAX_REQUIRED_GREENLIGHTS).contains(&count) {
        bail!(Error::new(
            format!(
                "required_greenlights must be between {MIN_REQUIRED_GREENLIGHTS} and {MAX_REQUIRED_GREENLIGHTS}, got {count}"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(count)
}

pub fn validate_greenlight_grant(
    thread_author_id: i64,
    reviewer_user_id: i64,
    allow_self_greenlight: bool,
    already_greenlighted: bool,
) -> Result<()> {
    if !allow_self_greenlight && thread_author_id == reviewer_user_id {
        bail!(Error::new(
            "authors cannot greenlight their own critique thread",
            ErrorType::PermissionDenied,
        ));
    }
    if already_greenlighted {
        bail!(Error::new(
            "this reviewer has already granted an active greenlight on this thread",
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

pub fn compute_stage_after_greenlight_change(
    current: ForumCritiqueStage,
    active_greenlights: usize,
    required_greenlights: i32,
) -> ForumCritiqueStage {
    let required = usize::try_from(required_greenlights).unwrap_or(usize::MAX);
    match current {
        ForumCritiqueStage::Idea if active_greenlights >= required => {
            ForumCritiqueStage::Greenlighted
        }
        ForumCritiqueStage::Greenlighted if active_greenlights < required => {
            ForumCritiqueStage::Idea
        }
        other => other,
    }
}

pub fn validate_draft_promotion(
    current: ForumCritiqueStage,
    active_greenlights: usize,
    required_greenlights: i32,
    draft_url: Option<&str>,
) -> Result<()> {
    let required = usize::try_from(required_greenlights).unwrap_or(usize::MAX);
    if current == ForumCritiqueStage::Archived || current == ForumCritiqueStage::Rejected
    {
        bail!(Error::new(
            format!("cannot promote a critique thread in stage '{current}' to draft"),
            ErrorType::BadRequest,
        ));
    }
    if active_greenlights < required && current != ForumCritiqueStage::Greenlighted {
        bail!(Error::new(
            format!(
                "thread requires at least {required_greenlights} greenlights before advancing to draft (currently {active_greenlights})"
            ),
            ErrorType::BadRequest,
        ));
    }
    if let Some(url) = draft_url {
        let trimmed = url.trim();
        if trimmed.is_empty()
            || trimmed.len() > 2048
            || trimmed.chars().any(char::is_control)
        {
            bail!(Error::new(
                "draft_url must be a valid non-empty URL under 2048 characters",
                ErrorType::BadRequest,
            ));
        }
    }
    Ok(())
}

#[derive(Debug)]
pub struct ForumCritiqueService;

impl ForumCritiqueService {
    async fn is_critique_staff(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        actor_user_id: i64,
    ) -> Result<bool> {
        if actor_user_id == ADMIN_USER_ID {
            return Ok(true);
        }
        let perm_ctx = CheckPermissionContext {
            user_id: Some(actor_user_id),
            site_id,
            page_reference: None,
        };
        if PermissionService::check_user_can(
            ctx,
            &perm_ctx,
            Permission {
                resource_type: Resource::Site,
                resource_category: None,
                action: Action::Edit,
            },
        )
        .await?
        {
            return Ok(true);
        }
        PermissionService::check_user_can(
            ctx,
            &perm_ctx,
            Permission {
                resource_type: Resource::ForumCategory,
                resource_category: None,
                action: Action::Edit,
            },
        )
        .await
    }

    async fn load_thread(
        ctx: &ServiceContext<'_>,
        forum_thread_id: i64,
    ) -> Result<ForumThreadModel> {
        ForumThread::find_by_id(forum_thread_id)
            .filter(forum_thread::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load forum thread", ErrorType::ForumThread)
            })?
            .ok_or_raise(|| {
                Error::new(
                    format!("forum thread ID {forum_thread_id} does not exist"),
                    ErrorType::ForumThreadNotFound,
                )
            })
    }

    async fn resolve_workflow_for_thread(
        ctx: &ServiceContext<'_>,
        thread: &ForumThreadModel,
    ) -> Result<Option<ForumCritiqueWorkflowModel>> {
        let category_workflow = ForumCritiqueWorkflow::find()
            .filter(
                Condition::all()
                    .add(forum_critique_workflow::Column::SiteId.eq(thread.site_id))
                    .add(
                        forum_critique_workflow::Column::ForumCategoryId
                            .eq(thread.forum_category_id),
                    ),
            )
            .order_by_desc(forum_critique_workflow::Column::WorkflowId)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load category critique workflow",
                    ErrorType::ForumThread,
                )
            })?;
        if category_workflow.is_some() {
            return Ok(category_workflow);
        }
        ForumCritiqueWorkflow::find()
            .filter(
                Condition::all()
                    .add(forum_critique_workflow::Column::SiteId.eq(thread.site_id))
                    .add(forum_critique_workflow::Column::ForumCategoryId.is_null()),
            )
            .order_by_desc(forum_critique_workflow::Column::WorkflowId)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site critique workflow",
                    ErrorType::ForumThread,
                )
            })
    }

    pub async fn upsert_workflow(
        ctx: &ServiceContext<'_>,
        input: UpsertForumCritiqueWorkflow,
    ) -> Result<ForumCritiqueWorkflowModel> {
        let actor_user_id = MutationAuthorization::require_authenticated(
            ctx,
            "configure a forum critique workflow",
        )?;
        if !Self::is_critique_staff(ctx, input.site_id, actor_user_id).await? {
            bail!(Error::new(
                "only site or forum staff may configure critique workflows",
                ErrorType::PermissionDenied,
            ));
        }
        let name = input.name.trim();
        if name.is_empty() {
            bail!(Error::new(
                "critique workflow name cannot be empty",
                ErrorType::BadRequest,
            ));
        }
        let required_greenlights =
            validate_required_greenlights(input.required_greenlights)?;
        let auto_tag = match input.auto_tag_on_greenlight.as_deref() {
            Some(raw) if !raw.trim().is_empty() => Some(normalize_forum_tag(raw)?),
            _ => None,
        };

        let mut condition = Condition::all()
            .add(forum_critique_workflow::Column::SiteId.eq(input.site_id));
        condition = match input.forum_category_id {
            Some(category_id) => condition
                .add(forum_critique_workflow::Column::ForumCategoryId.eq(category_id)),
            None => {
                condition.add(forum_critique_workflow::Column::ForumCategoryId.is_null())
            }
        };
        let existing = ForumCritiqueWorkflow::find()
            .filter(condition)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to query critique workflow", ErrorType::ForumThread)
            })?;

        let timestamp = now();
        match existing {
            Some(model) => forum_critique_workflow::ActiveModel {
                workflow_id: Set(model.workflow_id),
                name: Set(name.to_owned()),
                required_greenlights: Set(required_greenlights),
                allow_self_greenlight: Set(input.allow_self_greenlight),
                auto_tag_on_greenlight: Set(auto_tag),
                draft_forum_category_id: Set(input.draft_forum_category_id),
                updated_at: Set(timestamp),
                ..Default::default()
            }
            .update(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to update critique workflow", ErrorType::ForumThread)
            }),
            None => forum_critique_workflow::ActiveModel {
                site_id: Set(input.site_id),
                forum_category_id: Set(input.forum_category_id),
                name: Set(name.to_owned()),
                required_greenlights: Set(required_greenlights),
                allow_self_greenlight: Set(input.allow_self_greenlight),
                auto_tag_on_greenlight: Set(auto_tag),
                draft_forum_category_id: Set(input.draft_forum_category_id),
                created_at: Set(timestamp),
                updated_at: Set(timestamp),
                ..Default::default()
            }
            .insert(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to create critique workflow", ErrorType::ForumThread)
            }),
        }
    }

    pub async fn list_workflows(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<ForumCritiqueWorkflowModel>> {
        ForumCritiqueWorkflow::find()
            .filter(forum_critique_workflow::Column::SiteId.eq(site_id))
            .order_by_asc(forum_critique_workflow::Column::WorkflowId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to list critique workflows", ErrorType::ForumThread)
            })
    }

    async fn ensure_entry(
        ctx: &ServiceContext<'_>,
        thread: &ForumThreadModel,
        workflow: Option<&ForumCritiqueWorkflowModel>,
    ) -> Result<ForumCritiqueEntryModel> {
        if let Some(existing) = ForumCritiqueEntry::find()
            .filter(
                forum_critique_entry::Column::ForumThreadId.eq(thread.forum_thread_id),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load critique entry", ErrorType::ForumThread)
            })?
        {
            return Ok(existing);
        }
        let timestamp = now();
        forum_critique_entry::ActiveModel {
            site_id: Set(thread.site_id),
            forum_thread_id: Set(thread.forum_thread_id),
            workflow_id: Set(workflow.map(|w| w.workflow_id)),
            stage: Set(ForumCritiqueStage::Idea.as_str().to_owned()),
            draft_url: Set(None),
            promoted_thread_id: Set(None),
            created_at: Set(timestamp),
            updated_at: Set(timestamp),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to initialize critique entry",
                ErrorType::ForumThread,
            )
        })
    }

    pub async fn get_thread_critique(
        ctx: &ServiceContext<'_>,
        forum_thread_id: i64,
    ) -> Result<ForumCritiqueView> {
        let thread = Self::load_thread(ctx, forum_thread_id).await?;
        let workflow = Self::resolve_workflow_for_thread(ctx, &thread).await?;
        let entry = ForumCritiqueEntry::find()
            .filter(forum_critique_entry::Column::ForumThreadId.eq(forum_thread_id))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load critique entry", ErrorType::ForumThread)
            })?;
        let greenlights = ForumGreenlight::find()
            .filter(
                Condition::all()
                    .add(forum_greenlight::Column::ForumThreadId.eq(forum_thread_id))
                    .add(forum_greenlight::Column::RevokedAt.is_null()),
            )
            .order_by_asc(forum_greenlight::Column::CreatedAt)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load forum greenlights", ErrorType::ForumThread)
            })?;

        let required_greenlights = workflow
            .as_ref()
            .map(|w| w.required_greenlights)
            .unwrap_or(DEFAULT_REQUIRED_GREENLIGHTS);
        let stage = entry
            .as_ref()
            .and_then(|e| ForumCritiqueStage::from_str(&e.stage).ok())
            .unwrap_or(ForumCritiqueStage::Idea);
        let active_greenlight_count = greenlights.len();
        let is_greenlighted = active_greenlight_count
            >= usize::try_from(required_greenlights).unwrap_or(usize::MAX)
            || matches!(
                stage,
                ForumCritiqueStage::Greenlighted | ForumCritiqueStage::Draft
            );

        Ok(ForumCritiqueView {
            forum_thread_id,
            site_id: thread.site_id,
            workflow_id: entry
                .as_ref()
                .and_then(|e| e.workflow_id)
                .or_else(|| workflow.as_ref().map(|w| w.workflow_id)),
            stage,
            required_greenlights,
            active_greenlight_count,
            is_greenlighted,
            greenlights: greenlights
                .into_iter()
                .map(|g| ForumGreenlightView {
                    greenlight_id: g.greenlight_id,
                    reviewer_user_id: g.reviewer_user_id,
                    comment: g.comment,
                    created_at: g.created_at,
                })
                .collect(),
            draft_url: entry.as_ref().and_then(|e| e.draft_url.clone()),
            promoted_thread_id: entry.and_then(|e| e.promoted_thread_id),
        })
    }

    pub async fn grant_greenlight(
        ctx: &ServiceContext<'_>,
        input: GrantForumGreenlight,
    ) -> Result<ForumCritiqueView> {
        let reviewer_user_id = MutationAuthorization::require_authenticated(
            ctx,
            "grant a forum greenlight",
        )?;
        let thread = Self::load_thread(ctx, input.forum_thread_id).await?;
        if !Self::is_critique_staff(ctx, thread.site_id, reviewer_user_id).await? {
            bail!(Error::new(
                "only critique/forum staff may grant greenlights",
                ErrorType::PermissionDenied,
            ));
        }
        let workflow = Self::resolve_workflow_for_thread(ctx, &thread).await?;
        let allow_self = workflow.as_ref().is_some_and(|w| w.allow_self_greenlight);
        let required_greenlights = workflow
            .as_ref()
            .map(|w| w.required_greenlights)
            .unwrap_or(DEFAULT_REQUIRED_GREENLIGHTS);

        let existing_active = ForumGreenlight::find()
            .filter(
                Condition::all()
                    .add(
                        forum_greenlight::Column::ForumThreadId
                            .eq(thread.forum_thread_id),
                    )
                    .add(forum_greenlight::Column::ReviewerUserId.eq(reviewer_user_id))
                    .add(forum_greenlight::Column::RevokedAt.is_null()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check existing greenlight",
                    ErrorType::ForumThread,
                )
            })?
            .is_some();

        validate_greenlight_grant(
            thread.created_by,
            reviewer_user_id,
            allow_self,
            existing_active,
        )?;

        let entry = Self::ensure_entry(ctx, &thread, workflow.as_ref()).await?;
        forum_greenlight::ActiveModel {
            site_id: Set(thread.site_id),
            forum_thread_id: Set(thread.forum_thread_id),
            reviewer_user_id: Set(reviewer_user_id),
            comment: Set(input.comment.trim().to_owned()),
            created_at: Set(now()),
            revoked_at: Set(None),
            revoked_by: Set(None),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to grant greenlight", ErrorType::ForumThread))?;

        let active_count = ForumGreenlight::find()
            .filter(
                Condition::all()
                    .add(
                        forum_greenlight::Column::ForumThreadId
                            .eq(thread.forum_thread_id),
                    )
                    .add(forum_greenlight::Column::RevokedAt.is_null()),
            )
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to count greenlights", ErrorType::ForumThread)
            })?
            .len();

        let current_stage = ForumCritiqueStage::from_str(&entry.stage)
            .unwrap_or(ForumCritiqueStage::Idea);
        let next_stage = compute_stage_after_greenlight_change(
            current_stage,
            active_count,
            required_greenlights,
        );
        if next_stage != current_stage {
            forum_critique_entry::ActiveModel {
                critique_entry_id: Set(entry.critique_entry_id),
                stage: Set(next_stage.as_str().to_owned()),
                updated_at: Set(now()),
                ..Default::default()
            }
            .update(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to update critique stage", ErrorType::ForumThread)
            })?;
        }

        if next_stage == ForumCritiqueStage::Greenlighted
            && let Some(auto_tag) = workflow
                .as_ref()
                .and_then(|w| w.auto_tag_on_greenlight.as_deref())
        {
            ForumTagService::add_thread_tag_unchecked(
                ctx,
                thread.site_id,
                thread.forum_thread_id,
                reviewer_user_id,
                auto_tag,
            )
            .await?;
        }

        Self::get_thread_critique(ctx, thread.forum_thread_id).await
    }

    pub async fn revoke_greenlight(
        ctx: &ServiceContext<'_>,
        input: RevokeForumGreenlight,
    ) -> Result<ForumCritiqueView> {
        let actor_user_id = MutationAuthorization::require_authenticated(
            ctx,
            "revoke a forum greenlight",
        )?;
        let thread = Self::load_thread(ctx, input.forum_thread_id).await?;
        let target_reviewer = input.reviewer_user_id.unwrap_or(actor_user_id);
        let is_staff =
            Self::is_critique_staff(ctx, thread.site_id, actor_user_id).await?;
        if target_reviewer != actor_user_id && !is_staff {
            bail!(Error::new(
                "only critique/forum staff may revoke another reviewer's greenlight",
                ErrorType::PermissionDenied,
            ));
        }

        let existing = ForumGreenlight::find()
            .filter(
                Condition::all()
                    .add(
                        forum_greenlight::Column::ForumThreadId
                            .eq(thread.forum_thread_id),
                    )
                    .add(forum_greenlight::Column::ReviewerUserId.eq(target_reviewer))
                    .add(forum_greenlight::Column::RevokedAt.is_null()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load active greenlight", ErrorType::ForumThread)
            })?
            .ok_or_raise(|| {
                Error::new(
                    "no active greenlight found for this reviewer on this thread",
                    ErrorType::BadRequest,
                )
            })?;

        forum_greenlight::ActiveModel {
            greenlight_id: Set(existing.greenlight_id),
            revoked_at: Set(Some(now())),
            revoked_by: Set(Some(actor_user_id)),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to revoke greenlight", ErrorType::ForumThread))?;

        let workflow = Self::resolve_workflow_for_thread(ctx, &thread).await?;
        let required_greenlights = workflow
            .as_ref()
            .map(|w| w.required_greenlights)
            .unwrap_or(DEFAULT_REQUIRED_GREENLIGHTS);

        if let Some(entry) = ForumCritiqueEntry::find()
            .filter(
                forum_critique_entry::Column::ForumThreadId.eq(thread.forum_thread_id),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load critique entry", ErrorType::ForumThread)
            })?
        {
            let active_count = ForumGreenlight::find()
                .filter(
                    Condition::all()
                        .add(
                            forum_greenlight::Column::ForumThreadId
                                .eq(thread.forum_thread_id),
                        )
                        .add(forum_greenlight::Column::RevokedAt.is_null()),
                )
                .all(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new("failed to count greenlights", ErrorType::ForumThread)
                })?
                .len();
            let current_stage = ForumCritiqueStage::from_str(&entry.stage)
                .unwrap_or(ForumCritiqueStage::Idea);
            let next_stage = compute_stage_after_greenlight_change(
                current_stage,
                active_count,
                required_greenlights,
            );
            if next_stage != current_stage {
                forum_critique_entry::ActiveModel {
                    critique_entry_id: Set(entry.critique_entry_id),
                    stage: Set(next_stage.as_str().to_owned()),
                    updated_at: Set(now()),
                    ..Default::default()
                }
                .update(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new("failed to update critique stage", ErrorType::ForumThread)
                })?;

                if next_stage == ForumCritiqueStage::Idea
                    && let Some(auto_tag) = workflow
                        .as_ref()
                        .and_then(|w| w.auto_tag_on_greenlight.as_deref())
                {
                    ForumTagService::remove_thread_tag_unchecked(
                        ctx,
                        thread.site_id,
                        thread.forum_thread_id,
                        actor_user_id,
                        auto_tag,
                    )
                    .await?;
                }
            }
        }

        Self::get_thread_critique(ctx, thread.forum_thread_id).await
    }

    pub async fn advance_to_draft(
        ctx: &ServiceContext<'_>,
        input: AdvanceCritiqueToDraft,
    ) -> Result<ForumCritiqueView> {
        let actor_user_id = MutationAuthorization::require_authenticated(
            ctx,
            "advance a critique thread to draft",
        )?;
        let thread = Self::load_thread(ctx, input.forum_thread_id).await?;
        let is_staff =
            Self::is_critique_staff(ctx, thread.site_id, actor_user_id).await?;
        if actor_user_id != thread.created_by && !is_staff {
            bail!(Error::new(
                "only the thread author or critique staff may advance a thread to draft",
                ErrorType::PermissionDenied,
            ));
        }

        let view = Self::get_thread_critique(ctx, thread.forum_thread_id).await?;
        validate_draft_promotion(
            view.stage,
            view.active_greenlight_count,
            view.required_greenlights,
            input.draft_url.as_deref(),
        )?;

        let workflow = Self::resolve_workflow_for_thread(ctx, &thread).await?;
        let entry = Self::ensure_entry(ctx, &thread, workflow.as_ref()).await?;
        forum_critique_entry::ActiveModel {
            critique_entry_id: Set(entry.critique_entry_id),
            stage: Set(ForumCritiqueStage::Draft.as_str().to_owned()),
            draft_url: Set(input.draft_url.map(|u| u.trim().to_owned())),
            promoted_thread_id: Set(input.promoted_thread_id),
            updated_at: Set(now()),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to advance critique entry to draft",
                ErrorType::ForumThread,
            )
        })?;

        Self::get_thread_critique(ctx, thread.forum_thread_id).await
    }

    pub async fn set_stage(
        ctx: &ServiceContext<'_>,
        input: SetForumCritiqueStage,
    ) -> Result<ForumCritiqueView> {
        let actor_user_id = MutationAuthorization::require_authenticated(
            ctx,
            "set a forum critique stage",
        )?;
        let thread = Self::load_thread(ctx, input.forum_thread_id).await?;
        if !Self::is_critique_staff(ctx, thread.site_id, actor_user_id).await? {
            bail!(Error::new(
                "only critique/forum staff may override critique stages",
                ErrorType::PermissionDenied,
            ));
        }
        let workflow = Self::resolve_workflow_for_thread(ctx, &thread).await?;
        let entry = Self::ensure_entry(ctx, &thread, workflow.as_ref()).await?;
        forum_critique_entry::ActiveModel {
            critique_entry_id: Set(entry.critique_entry_id),
            stage: Set(input.stage.as_str().to_owned()),
            updated_at: Set(now()),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to update critique stage", ErrorType::ForumThread)
        })?;

        Self::get_thread_critique(ctx, thread.forum_thread_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_greenlights_validation_bounds() {
        assert_eq!(validate_required_greenlights(1).unwrap(), 1);
        assert_eq!(validate_required_greenlights(2).unwrap(), 2);
        assert_eq!(validate_required_greenlights(10).unwrap(), 10);
        assert!(validate_required_greenlights(0).is_err());
        assert!(validate_required_greenlights(-1).is_err());
        assert!(validate_required_greenlights(11).is_err());
    }

    #[test]
    fn greenlight_grant_enforces_self_and_duplicate_rules() {
        assert!(validate_greenlight_grant(10, 20, false, false).is_ok());
        assert!(validate_greenlight_grant(10, 10, false, false).is_err());
        assert!(validate_greenlight_grant(10, 10, true, false).is_ok());
        assert!(validate_greenlight_grant(10, 20, false, true).is_err());
    }

    #[test]
    fn stage_transitions_follow_greenlight_threshold() {
        assert_eq!(
            compute_stage_after_greenlight_change(ForumCritiqueStage::Idea, 1, 2),
            ForumCritiqueStage::Idea
        );
        assert_eq!(
            compute_stage_after_greenlight_change(ForumCritiqueStage::Idea, 2, 2),
            ForumCritiqueStage::Greenlighted
        );
        assert_eq!(
            compute_stage_after_greenlight_change(ForumCritiqueStage::Greenlighted, 1, 2),
            ForumCritiqueStage::Idea
        );
        assert_eq!(
            compute_stage_after_greenlight_change(ForumCritiqueStage::Draft, 1, 2),
            ForumCritiqueStage::Draft
        );
    }

    #[test]
    fn draft_promotion_requires_greenlights_and_valid_url() {
        assert!(validate_draft_promotion(ForumCritiqueStage::Idea, 1, 2, None).is_err());
        assert!(
            validate_draft_promotion(
                ForumCritiqueStage::Greenlighted,
                2,
                2,
                Some("https://sandbox.example/my-draft")
            )
            .is_ok()
        );
        assert!(
            validate_draft_promotion(ForumCritiqueStage::Greenlighted, 2, 2, Some("   "))
                .is_err()
        );
        assert!(
            validate_draft_promotion(ForumCritiqueStage::Rejected, 2, 2, None).is_err()
        );
    }
}
