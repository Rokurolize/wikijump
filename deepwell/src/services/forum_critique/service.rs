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
    use crate::models::{forum_thread_tag, relation, role, role_permission, site};
    use crate::runtime::ServerState;
    use crate::services::RequestContext;
    use crate::services::context::test_state::state_with_database;
    use crate::types::{AccessPolicy, License};
    use sea_orm::{
        DatabaseTransaction, DbBackend, DbErr, MockDatabase, MockExecResult,
        TransactionTrait,
    };
    use time::OffsetDateTime;

    const SITE_ID: i64 = 1;
    const THREAD_ID: i64 = 100;
    const CATEGORY_ID: i64 = 10;
    const AUTHOR_ID: i64 = 50;
    const USER_ID: i64 = 60;
    const OTHER_ID: i64 = 61;

    fn empty<M>() -> Vec<M> {
        Vec::new()
    }

    fn db_error() -> DbErr {
        DbErr::Custom("offline".to_owned())
    }

    async fn harness(db: MockDatabase) -> (ServerState, DatabaseTransaction) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    fn ctx_as<'a>(
        state: &'a ServerState,
        transaction: &'a DatabaseTransaction,
        user_id: Option<i64>,
    ) -> ServiceContext<'a> {
        ServiceContext::new(state, transaction).with_request(RequestContext {
            session: None,
            user_id,
            site_id: Some(SITE_ID),
            page_reference: None,
        })
    }

    fn thread_model(created_by: i64) -> ForumThreadModel {
        ForumThreadModel {
            forum_thread_id: THREAD_ID,
            forum_category_id: CATEGORY_ID,
            forum_group_id: 1,
            site_id: SITE_ID,
            page_id: None,
            created_by,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            title: "Critique thread".to_owned(),
            description: String::new(),
            from_wikidot: false,
            sticky: false,
            pinned_author_post_id: None,
        }
    }

    fn workflow_model(
        required_greenlights: i32,
        allow_self_greenlight: bool,
        auto_tag_on_greenlight: Option<&str>,
    ) -> ForumCritiqueWorkflowModel {
        ForumCritiqueWorkflowModel {
            workflow_id: 5,
            site_id: SITE_ID,
            forum_category_id: Some(CATEGORY_ID),
            name: "Critique".to_owned(),
            required_greenlights,
            allow_self_greenlight,
            auto_tag_on_greenlight: auto_tag_on_greenlight.map(str::to_owned),
            draft_forum_category_id: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn entry_model(stage: &str) -> ForumCritiqueEntryModel {
        ForumCritiqueEntryModel {
            critique_entry_id: 7,
            site_id: SITE_ID,
            forum_thread_id: THREAD_ID,
            workflow_id: Some(5),
            stage: stage.to_owned(),
            draft_url: None,
            promoted_thread_id: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn greenlight_model(reviewer_user_id: i64) -> forum_greenlight::Model {
        forum_greenlight::Model {
            greenlight_id: 1000 + reviewer_user_id,
            site_id: SITE_ID,
            forum_thread_id: THREAD_ID,
            reviewer_user_id,
            comment: "looks good".to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            revoked_at: None,
            revoked_by: None,
        }
    }

    fn tag_model(tag: &str) -> forum_thread_tag::Model {
        forum_thread_tag::Model {
            forum_thread_tag_id: 3,
            site_id: SITE_ID,
            forum_thread_id: THREAD_ID,
            tag: tag.to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            created_by: USER_ID,
        }
    }

    fn role_model() -> role::Model {
        role::Model {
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
        }
    }

    fn permission_model(resource_type: Resource) -> role_permission::Model {
        role_permission::Model {
            permission_id: 1,
            role_id: 7,
            site_id: SITE_ID,
            resource_type,
            resource_category_id: None,
            action: Action::Edit,
        }
    }

    fn site_model() -> site::Model {
        site::Model {
            site_id: SITE_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            access_policy: AccessPolicy::Open,
            slug: "test-site".to_owned(),
            name: "Test Site".to_owned(),
            tagline: String::new(),
            description: String::new(),
            locale: "en".to_owned(),
            default_page: "start".to_owned(),
            top_bar_page: "nav:top".to_owned(),
            side_bar_page: "nav:side".to_owned(),
            preferred_domain: None,
            layout: None,
            license: License::CcBySa40,
            forum_max_nest_level: 3,
            favicon_source: None,
            ios_icon_source: None,
            windows_tile_source: None,
            settings_revision: 1,
            welcome_page: "system:welcome".to_owned(),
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
            allow_ad_hoc_tags: false,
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
            master_admin_user_id: Some(1),
            educational: false,
            educational_organization: None,
            educational_purpose: None,
            watchers_imported_at: None,
        }
    }

    /// Queues the five permission-loading queries with no roles at all, so
    /// `check_user_can` resolves to false without touching the site row.
    fn queue_no_permissions(db: MockDatabase) -> MockDatabase {
        db.append_query_results([empty::<relation::Model>()])
            .append_query_results([empty::<role::Model>()])
            .append_query_results([empty::<role::Model>()])
            .append_query_results([empty::<relation::Model>()])
            .append_query_results([empty::<role_permission::Model>()])
    }

    /// Queues permission loading granting Edit on one resource, plus the
    /// site row the permission-set evaluation loads.
    fn queue_permission(db: MockDatabase, resource: Resource) -> MockDatabase {
        db.append_query_results([empty::<relation::Model>()])
            .append_query_results([[role_model()]])
            .append_query_results([empty::<role::Model>()])
            .append_query_results([empty::<relation::Model>()])
            .append_query_results([[permission_model(resource)]])
            .append_query_results([[site_model()]])
    }

    fn upsert_input() -> UpsertForumCritiqueWorkflow {
        UpsertForumCritiqueWorkflow {
            site_id: SITE_ID,
            forum_category_id: Some(CATEGORY_ID),
            name: "Critique".to_owned(),
            required_greenlights: 2,
            allow_self_greenlight: false,
            auto_tag_on_greenlight: None,
            draft_forum_category_id: None,
        }
    }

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
            compute_stage_after_greenlight_change(ForumCritiqueStage::Greenlighted, 3, 2),
            ForumCritiqueStage::Greenlighted
        );
        assert_eq!(
            compute_stage_after_greenlight_change(ForumCritiqueStage::Draft, 1, 2),
            ForumCritiqueStage::Draft
        );
        assert_eq!(
            compute_stage_after_greenlight_change(ForumCritiqueStage::Idea, 5, -1),
            ForumCritiqueStage::Idea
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
            validate_draft_promotion(ForumCritiqueStage::Greenlighted, 0, 2, None)
                .is_ok()
        );
        assert!(
            validate_draft_promotion(ForumCritiqueStage::Greenlighted, 2, 2, Some("   "))
                .is_err()
        );
        assert!(
            validate_draft_promotion(
                ForumCritiqueStage::Greenlighted,
                2,
                2,
                Some("https://sandbox.example/\u{2}")
            )
            .is_err()
        );
        let long_url = format!("https://sandbox.example/{}", "a".repeat(2048));
        assert!(
            validate_draft_promotion(
                ForumCritiqueStage::Greenlighted,
                2,
                2,
                Some(&long_url)
            )
            .is_err()
        );
        assert!(
            validate_draft_promotion(ForumCritiqueStage::Rejected, 2, 2, None).is_err()
        );
        assert!(
            validate_draft_promotion(ForumCritiqueStage::Archived, 2, 2, None).is_err()
        );
    }

    #[tokio::test]
    async fn upsert_workflow_requires_authentication() {
        let (state, transaction) = harness(MockDatabase::new(DbBackend::Postgres)).await;
        let ctx = ctx_as(&state, &transaction, None);
        let error = ForumCritiqueService::upsert_workflow(&ctx, upsert_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("requires an authenticated user"));
    }

    #[tokio::test]
    async fn upsert_workflow_rejects_non_staff() {
        let db = queue_no_permissions(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(USER_ID));
        let error = ForumCritiqueService::upsert_workflow(&ctx, upsert_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("only site or forum staff may configure critique workflows")
        );
    }

    #[tokio::test]
    async fn upsert_workflow_staff_via_site_edit_rejects_empty_name() {
        let db = queue_permission(MockDatabase::new(DbBackend::Postgres), Resource::Site);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(USER_ID));
        let mut input = upsert_input();
        input.name = "   ".to_owned();
        let error = ForumCritiqueService::upsert_workflow(&ctx, input)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("critique workflow name cannot be empty")
        );
    }

    #[tokio::test]
    async fn upsert_workflow_rejects_invalid_required_greenlights() {
        let (state, transaction) = harness(MockDatabase::new(DbBackend::Postgres)).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let mut input = upsert_input();
        input.required_greenlights = 0;
        let error = ForumCritiqueService::upsert_workflow(&ctx, input)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("required_greenlights must be between 1 and 10")
        );
    }

    #[tokio::test]
    async fn upsert_workflow_rejects_invalid_auto_tag() {
        let (state, transaction) = harness(MockDatabase::new(DbBackend::Postgres)).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let mut input = upsert_input();
        input.auto_tag_on_greenlight = Some("bad\u{1}tag".to_owned());
        let error = ForumCritiqueService::upsert_workflow(&ctx, input)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("forum tag cannot contain control characters")
        );
    }

    #[tokio::test]
    async fn upsert_workflow_creates_with_normalized_auto_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([[workflow_model(2, false, Some("green-lit"))]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let mut input = upsert_input();
        input.auto_tag_on_greenlight = Some("  Green Lit ".to_owned());
        let workflow = ForumCritiqueService::upsert_workflow(&ctx, input)
            .await
            .unwrap();
        assert_eq!(workflow.workflow_id, 5);
        assert_eq!(
            workflow.auto_tag_on_greenlight.as_deref(),
            Some("green-lit")
        );
    }

    #[tokio::test]
    async fn upsert_workflow_updates_existing_site_workflow() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[workflow_model(3, true, None)]])
            .append_query_results([[workflow_model(3, true, None)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let mut input = upsert_input();
        input.forum_category_id = None;
        input.required_greenlights = 3;
        input.allow_self_greenlight = true;
        input.auto_tag_on_greenlight = Some("   ".to_owned());
        let workflow = ForumCritiqueService::upsert_workflow(&ctx, input)
            .await
            .unwrap();
        assert_eq!(workflow.required_greenlights, 3);
        assert!(workflow.allow_self_greenlight);
    }

    #[tokio::test]
    async fn upsert_workflow_maps_query_insert_and_update_errors() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres).append_query_errors([db_error()]),
        )
        .await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::upsert_workflow(&ctx, upsert_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to query critique workflow")
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::upsert_workflow(&ctx, upsert_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to create critique workflow")
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::upsert_workflow(&ctx, upsert_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to update critique workflow")
        );
    }

    #[tokio::test]
    async fn upsert_workflow_propagates_permission_load_error() {
        let db = MockDatabase::new(DbBackend::Postgres).append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(USER_ID));
        assert!(
            ForumCritiqueService::upsert_workflow(&ctx, upsert_input())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn list_workflows_returns_rows_and_maps_error() {
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[
            workflow_model(2, false, None),
            workflow_model(3, true, Some("green-lit")),
        ]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, None);
        let workflows = ForumCritiqueService::list_workflows(&ctx, SITE_ID)
            .await
            .unwrap();
        assert_eq!(workflows.len(), 2);

        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres).append_query_errors([db_error()]),
        )
        .await;
        let ctx = ctx_as(&state, &transaction, None);
        let error = ForumCritiqueService::list_workflows(&ctx, SITE_ID)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to list critique workflows")
        );
    }

    #[tokio::test]
    async fn get_thread_critique_missing_thread_and_load_error() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<ForumThreadModel>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, None);
        let error = ForumCritiqueService::get_thread_critique(&ctx, THREAD_ID)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("does not exist"));

        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres).append_query_errors([db_error()]),
        )
        .await;
        let ctx = ctx_as(&state, &transaction, None);
        let error = ForumCritiqueService::get_thread_critique(&ctx, THREAD_ID)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to load forum thread"));
    }

    #[tokio::test]
    async fn get_thread_critique_category_workflow_with_entry() {
        let mut entry = entry_model("greenlighted");
        entry.draft_url = Some("https://sandbox.example/draft".to_owned());
        entry.promoted_thread_id = Some(200);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry]])
            .append_query_results([[
                greenlight_model(USER_ID),
                greenlight_model(OTHER_ID),
            ]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, None);
        let view = ForumCritiqueService::get_thread_critique(&ctx, THREAD_ID)
            .await
            .unwrap();
        assert_eq!(view.site_id, SITE_ID);
        assert_eq!(view.workflow_id, Some(5));
        assert_eq!(view.stage, ForumCritiqueStage::Greenlighted);
        assert_eq!(view.required_greenlights, 2);
        assert_eq!(view.active_greenlight_count, 2);
        assert!(view.is_greenlighted);
        assert_eq!(view.greenlights.len(), 2);
        assert_eq!(view.greenlights[0].reviewer_user_id, USER_ID);
        assert_eq!(
            view.draft_url.as_deref(),
            Some("https://sandbox.example/draft")
        );
        assert_eq!(view.promoted_thread_id, Some(200));
    }

    #[tokio::test]
    async fn get_thread_critique_site_workflow_without_entry() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([[workflow_model(3, false, None)]])
            .append_query_results([empty::<ForumCritiqueEntryModel>()])
            .append_query_results([empty::<forum_greenlight::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, None);
        let view = ForumCritiqueService::get_thread_critique(&ctx, THREAD_ID)
            .await
            .unwrap();
        assert_eq!(view.workflow_id, Some(5));
        assert_eq!(view.stage, ForumCritiqueStage::Idea);
        assert_eq!(view.required_greenlights, 3);
        assert!(!view.is_greenlighted);
        assert!(view.draft_url.is_none());
    }

    #[tokio::test]
    async fn get_thread_critique_defaults_and_invalid_stage() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([[entry_model("bogus")]])
            .append_query_results([[
                greenlight_model(USER_ID),
                greenlight_model(OTHER_ID),
            ]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, None);
        let view = ForumCritiqueService::get_thread_critique(&ctx, THREAD_ID)
            .await
            .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Idea);
        assert_eq!(view.required_greenlights, DEFAULT_REQUIRED_GREENLIGHTS);
        assert!(view.is_greenlighted);
    }

    #[tokio::test]
    async fn get_thread_critique_draft_stage_is_greenlighted() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("draft")]])
            .append_query_results([empty::<forum_greenlight::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, None);
        let view = ForumCritiqueService::get_thread_critique(&ctx, THREAD_ID)
            .await
            .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Draft);
        assert!(view.is_greenlighted);
    }

    #[tokio::test]
    async fn get_thread_critique_maps_stage_query_errors() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, None);
        let error = ForumCritiqueService::get_thread_critique(&ctx, THREAD_ID)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to load category critique workflow")
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, None);
        let error = ForumCritiqueService::get_thread_critique(&ctx, THREAD_ID)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to load site critique workflow")
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, None);
        let error = ForumCritiqueService::get_thread_critique(&ctx, THREAD_ID)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to load critique entry"));

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([empty::<ForumCritiqueEntryModel>()])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, None);
        let error = ForumCritiqueService::get_thread_critique(&ctx, THREAD_ID)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to load forum greenlights")
        );
    }

    fn grant_input() -> GrantForumGreenlight {
        GrantForumGreenlight {
            forum_thread_id: THREAD_ID,
            comment: "  looks good  ".to_owned(),
        }
    }

    #[tokio::test]
    async fn grant_greenlight_requires_authentication_and_thread() {
        let (state, transaction) = harness(MockDatabase::new(DbBackend::Postgres)).await;
        let ctx = ctx_as(&state, &transaction, None);
        assert!(
            ForumCritiqueService::grant_greenlight(&ctx, grant_input())
                .await
                .is_err()
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<ForumThreadModel>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("does not exist"));
    }

    #[tokio::test]
    async fn grant_greenlight_rejects_non_staff() {
        let db = queue_no_permissions(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[thread_model(AUTHOR_ID)]]),
        );
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(USER_ID));
        let error = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("only critique/forum staff may grant greenlights")
        );
    }

    #[tokio::test]
    async fn grant_greenlight_staff_via_forum_category_edit() {
        let db = queue_permission(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[thread_model(AUTHOR_ID)]]),
            Resource::ForumCategory,
        )
        .append_query_results([[site_model()]])
        .append_query_results([[workflow_model(1, false, None)]])
        .append_query_results([empty::<forum_greenlight::Model>()])
        .append_query_results([[entry_model("idea")]])
        .append_query_results([[greenlight_model(USER_ID)]])
        .append_query_results([[greenlight_model(USER_ID)]])
        .append_query_results([[entry_model("greenlighted")]])
        .append_query_results([[thread_model(AUTHOR_ID)]])
        .append_query_results([[workflow_model(1, false, None)]])
        .append_query_results([[entry_model("greenlighted")]])
        .append_query_results([[greenlight_model(USER_ID)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(USER_ID));
        let view = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Greenlighted);
        assert_eq!(view.active_greenlight_count, 1);
        assert!(view.is_greenlighted);
    }

    #[tokio::test]
    async fn grant_greenlight_rejects_self_and_duplicate() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(ADMIN_USER_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<forum_greenlight::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("authors cannot greenlight their own critique thread")
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("already granted an active greenlight")
        );
    }

    #[tokio::test]
    async fn grant_greenlight_reaching_threshold_applies_auto_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, Some("green-lit"))]])
            .append_query_results([empty::<forum_greenlight::Model>()])
            .append_query_results([empty::<ForumCritiqueEntryModel>()])
            .append_query_results([[entry_model("idea")]])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_results([[
                greenlight_model(USER_ID),
                greenlight_model(ADMIN_USER_ID),
            ]])
            .append_query_results([[entry_model("greenlighted")]])
            .append_query_results([empty::<forum_thread_tag::Model>()])
            .append_query_results([[tag_model("green-lit")]])
            .append_query_results([[tag_model("green-lit")]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, Some("green-lit"))]])
            .append_query_results([[entry_model("greenlighted")]])
            .append_query_results([[
                greenlight_model(USER_ID),
                greenlight_model(ADMIN_USER_ID),
            ]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let view = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Greenlighted);
        assert_eq!(view.active_greenlight_count, 2);
    }

    #[tokio::test]
    async fn grant_greenlight_below_threshold_keeps_stage() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<forum_greenlight::Model>()])
            .append_query_results([[entry_model("idea")]])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([[entry_model("idea")]])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let view = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Idea);
        assert!(!view.is_greenlighted);
    }

    #[tokio::test]
    async fn grant_greenlight_maps_stage_errors() {
        let prefix = || {
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[thread_model(AUTHOR_ID)]])
                .append_query_results([[workflow_model(1, false, None)]])
        };

        let db = prefix().append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to check existing greenlight")
        );

        let db = prefix()
            .append_query_results([empty::<forum_greenlight::Model>()])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to load critique entry"));

        let db = prefix()
            .append_query_results([empty::<forum_greenlight::Model>()])
            .append_query_results([empty::<ForumCritiqueEntryModel>()])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to initialize critique entry")
        );

        let db = prefix()
            .append_query_results([empty::<forum_greenlight::Model>()])
            .append_query_results([[entry_model("idea")]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to grant greenlight"));

        let db = prefix()
            .append_query_results([empty::<forum_greenlight::Model>()])
            .append_query_results([[entry_model("idea")]])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to count greenlights"));

        let db = prefix()
            .append_query_results([empty::<forum_greenlight::Model>()])
            .append_query_results([[entry_model("idea")]])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::grant_greenlight(&ctx, grant_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to update critique stage")
        );
    }

    fn revoke_input(reviewer_user_id: Option<i64>) -> RevokeForumGreenlight {
        RevokeForumGreenlight {
            forum_thread_id: THREAD_ID,
            reviewer_user_id,
        }
    }

    #[tokio::test]
    async fn revoke_greenlight_requires_authentication_and_thread() {
        let (state, transaction) = harness(MockDatabase::new(DbBackend::Postgres)).await;
        let ctx = ctx_as(&state, &transaction, None);
        assert!(
            ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(None))
                .await
                .is_err()
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<ForumThreadModel>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(None))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("does not exist"));
    }

    #[tokio::test]
    async fn revoke_greenlight_other_reviewer_requires_staff() {
        let db = queue_no_permissions(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[thread_model(AUTHOR_ID)]]),
        );
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(USER_ID));
        let error =
            ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(Some(OTHER_ID)))
                .await
                .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("may revoke another reviewer's greenlight")
        );
    }

    #[tokio::test]
    async fn revoke_greenlight_without_active_greenlight() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<forum_greenlight::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(None))
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("no active greenlight found for this reviewer")
        );
    }

    #[tokio::test]
    async fn revoke_own_greenlight_drops_stage_and_removes_auto_tag() {
        let db = queue_no_permissions(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[thread_model(AUTHOR_ID)]]),
        )
        .append_query_results([[greenlight_model(USER_ID)]])
        .append_query_results([[greenlight_model(USER_ID)]])
        .append_query_results([[workflow_model(2, false, Some("green-lit"))]])
        .append_query_results([[entry_model("greenlighted")]])
        .append_query_results([[greenlight_model(OTHER_ID)]])
        .append_query_results([[entry_model("idea")]])
        .append_exec_results([MockExecResult {
            last_insert_id: 0,
            rows_affected: 1,
        }])
        .append_query_results([empty::<forum_thread_tag::Model>()])
        .append_query_results([[thread_model(AUTHOR_ID)]])
        .append_query_results([[workflow_model(2, false, Some("green-lit"))]])
        .append_query_results([[entry_model("idea")]])
        .append_query_results([[greenlight_model(OTHER_ID)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(USER_ID));
        let view = ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(None))
            .await
            .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Idea);
        assert_eq!(view.active_greenlight_count, 1);
        assert!(!view.is_greenlighted);
    }

    #[tokio::test]
    async fn revoke_greenlight_drops_stage_without_auto_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[greenlight_model(OTHER_ID)]])
            .append_query_results([[greenlight_model(OTHER_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("greenlighted")]])
            .append_query_results([[greenlight_model(USER_ID)]])
            .append_query_results([[entry_model("idea")]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("idea")]])
            .append_query_results([[greenlight_model(USER_ID)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let view =
            ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(Some(OTHER_ID)))
                .await
                .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Idea);
    }

    #[tokio::test]
    async fn revoke_greenlight_without_entry() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[greenlight_model(OTHER_ID)]])
            .append_query_results([[greenlight_model(OTHER_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueEntryModel>()])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueEntryModel>()])
            .append_query_results([empty::<forum_greenlight::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let view =
            ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(Some(OTHER_ID)))
                .await
                .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Idea);
        assert_eq!(view.active_greenlight_count, 0);
    }

    #[tokio::test]
    async fn revoke_greenlight_keeps_draft_stage() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[greenlight_model(OTHER_ID)]])
            .append_query_results([[greenlight_model(OTHER_ID)]])
            .append_query_results([[workflow_model(1, false, None)]])
            .append_query_results([[entry_model("draft")]])
            .append_query_results([[greenlight_model(USER_ID)]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(1, false, None)]])
            .append_query_results([[entry_model("draft")]])
            .append_query_results([[greenlight_model(USER_ID)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let view =
            ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(Some(OTHER_ID)))
                .await
                .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Draft);
    }

    #[tokio::test]
    async fn revoke_greenlight_maps_stage_errors() {
        let prefix = || {
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[thread_model(AUTHOR_ID)]])
        };

        let db = prefix().append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(None))
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to load active greenlight")
        );

        let db = prefix()
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(None))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to revoke greenlight"));

        let db = prefix()
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(None))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to load critique entry"));

        let db = prefix()
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("greenlighted")]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(None))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to count greenlights"));

        let db = prefix()
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_results([[greenlight_model(ADMIN_USER_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("greenlighted")]])
            .append_query_results([[greenlight_model(USER_ID)]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::revoke_greenlight(&ctx, revoke_input(None))
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to update critique stage")
        );
    }

    fn advance_input() -> AdvanceCritiqueToDraft {
        AdvanceCritiqueToDraft {
            forum_thread_id: THREAD_ID,
            draft_url: Some("  https://sandbox.example/draft  ".to_owned()),
            promoted_thread_id: Some(200),
        }
    }

    #[tokio::test]
    async fn advance_to_draft_requires_authentication_and_thread() {
        let (state, transaction) = harness(MockDatabase::new(DbBackend::Postgres)).await;
        let ctx = ctx_as(&state, &transaction, None);
        assert!(
            ForumCritiqueService::advance_to_draft(&ctx, advance_input())
                .await
                .is_err()
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<ForumThreadModel>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::advance_to_draft(&ctx, advance_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("does not exist"));
    }

    #[tokio::test]
    async fn advance_to_draft_rejects_unrelated_user() {
        let db = queue_no_permissions(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[thread_model(AUTHOR_ID)]]),
        );
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(USER_ID));
        let error = ForumCritiqueService::advance_to_draft(&ctx, advance_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("only the thread author or critique staff")
        );
    }

    #[tokio::test]
    async fn advance_to_draft_by_author() {
        let mut draft_entry = entry_model("draft");
        draft_entry.draft_url = Some("https://sandbox.example/draft".to_owned());
        draft_entry.promoted_thread_id = Some(200);
        let db = queue_no_permissions(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[thread_model(AUTHOR_ID)]]),
        )
        .append_query_results([[thread_model(AUTHOR_ID)]])
        .append_query_results([[workflow_model(2, false, None)]])
        .append_query_results([[entry_model("greenlighted")]])
        .append_query_results([[greenlight_model(USER_ID), greenlight_model(OTHER_ID)]])
        .append_query_results([[workflow_model(2, false, None)]])
        .append_query_results([[entry_model("greenlighted")]])
        .append_query_results([[draft_entry.clone()]])
        .append_query_results([[thread_model(AUTHOR_ID)]])
        .append_query_results([[workflow_model(2, false, None)]])
        .append_query_results([[draft_entry]])
        .append_query_results([[greenlight_model(USER_ID), greenlight_model(OTHER_ID)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(AUTHOR_ID));
        let view = ForumCritiqueService::advance_to_draft(&ctx, advance_input())
            .await
            .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Draft);
        assert_eq!(
            view.draft_url.as_deref(),
            Some("https://sandbox.example/draft")
        );
        assert_eq!(view.promoted_thread_id, Some(200));
    }

    #[tokio::test]
    async fn advance_to_draft_initializes_missing_entry() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueEntryModel>()])
            .append_query_results([[
                greenlight_model(USER_ID),
                greenlight_model(OTHER_ID),
            ]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueEntryModel>()])
            .append_query_results([[entry_model("idea")]])
            .append_query_results([[entry_model("draft")]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([[entry_model("draft")]])
            .append_query_results([[
                greenlight_model(USER_ID),
                greenlight_model(OTHER_ID),
            ]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let view = ForumCritiqueService::advance_to_draft(&ctx, advance_input())
            .await
            .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Draft);
    }

    #[tokio::test]
    async fn advance_to_draft_validation_failures() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueEntryModel>()])
            .append_query_results([[greenlight_model(USER_ID)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::advance_to_draft(&ctx, advance_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("requires at least 2 greenlights")
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("archived")]])
            .append_query_results([[
                greenlight_model(USER_ID),
                greenlight_model(OTHER_ID),
            ]]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::advance_to_draft(&ctx, advance_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("cannot promote a critique thread in stage 'archived'")
        );
    }

    #[tokio::test]
    async fn advance_to_draft_maps_update_error() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("greenlighted")]])
            .append_query_results([[
                greenlight_model(USER_ID),
                greenlight_model(OTHER_ID),
            ]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("greenlighted")]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::advance_to_draft(&ctx, advance_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to advance critique entry to draft")
        );
    }

    fn set_stage_input() -> SetForumCritiqueStage {
        SetForumCritiqueStage {
            forum_thread_id: THREAD_ID,
            stage: ForumCritiqueStage::Archived,
        }
    }

    #[tokio::test]
    async fn set_stage_requires_authentication_and_thread() {
        let (state, transaction) = harness(MockDatabase::new(DbBackend::Postgres)).await;
        let ctx = ctx_as(&state, &transaction, None);
        assert!(
            ForumCritiqueService::set_stage(&ctx, set_stage_input())
                .await
                .is_err()
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<ForumThreadModel>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::set_stage(&ctx, set_stage_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("does not exist"));
    }

    #[tokio::test]
    async fn set_stage_rejects_non_staff() {
        let db = queue_no_permissions(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[thread_model(AUTHOR_ID)]]),
        );
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(USER_ID));
        let error = ForumCritiqueService::set_stage(&ctx, set_stage_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("only critique/forum staff may override critique stages")
        );
    }

    #[tokio::test]
    async fn set_stage_updates_existing_entry() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("idea")]])
            .append_query_results([[entry_model("archived")]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("archived")]])
            .append_query_results([empty::<forum_greenlight::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let view = ForumCritiqueService::set_stage(&ctx, set_stage_input())
            .await
            .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Archived);
    }

    #[tokio::test]
    async fn set_stage_initializes_missing_entry_and_maps_update_error() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueEntryModel>()])
            .append_query_results([[entry_model("idea")]])
            .append_query_results([[entry_model("archived")]])
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([empty::<ForumCritiqueWorkflowModel>()])
            .append_query_results([[entry_model("archived")]])
            .append_query_results([empty::<forum_greenlight::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let view = ForumCritiqueService::set_stage(&ctx, set_stage_input())
            .await
            .unwrap();
        assert_eq!(view.stage, ForumCritiqueStage::Archived);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[thread_model(AUTHOR_ID)]])
            .append_query_results([[workflow_model(2, false, None)]])
            .append_query_results([[entry_model("idea")]])
            .append_query_errors([db_error()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as(&state, &transaction, Some(ADMIN_USER_ID));
        let error = ForumCritiqueService::set_stage(&ctx, set_stage_input())
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to update critique stage")
        );
    }
}
