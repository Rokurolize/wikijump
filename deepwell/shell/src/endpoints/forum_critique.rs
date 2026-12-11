/*
 * endpoints/forum_critique.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::prelude::*;
use crate::models::forum_critique_workflow::Model as ForumCritiqueWorkflowModel;
use crate::services::forum_critique::{
    AdvanceCritiqueToDraft, ForumCritiqueService, ForumCritiqueView,
    GrantForumGreenlight, RevokeForumGreenlight, SetForumCritiqueStage,
    UpsertForumCritiqueWorkflow,
};

#[derive(Deserialize, Debug, Copy, Clone)]
#[serde(deny_unknown_fields)]
struct SiteIdInput {
    site_id: i64,
}

#[derive(Deserialize, Debug, Copy, Clone)]
#[serde(deny_unknown_fields)]
struct ForumThreadIdInput {
    forum_thread_id: i64,
}

pub async fn forum_critique_workflow_upsert(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumCritiqueWorkflowModel> {
    let input: UpsertForumCritiqueWorkflow = parse!(params, ForumThread);
    ForumCritiqueService::upsert_workflow(ctx, input).await
}

pub async fn forum_critique_workflow_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<ForumCritiqueWorkflowModel>> {
    let input: SiteIdInput = parse!(params, ForumThread);
    ForumCritiqueService::list_workflows(ctx, input.site_id).await
}

pub async fn forum_critique_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumCritiqueView> {
    let input: ForumThreadIdInput = parse!(params, ForumThread);
    ForumCritiqueService::get_thread_critique(ctx, input.forum_thread_id).await
}

pub async fn forum_critique_greenlight_grant(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumCritiqueView> {
    let input: GrantForumGreenlight = parse!(params, ForumThread);
    ForumCritiqueService::grant_greenlight(ctx, input).await
}

pub async fn forum_critique_greenlight_revoke(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumCritiqueView> {
    let input: RevokeForumGreenlight = parse!(params, ForumThread);
    ForumCritiqueService::revoke_greenlight(ctx, input).await
}

pub async fn forum_critique_advance_to_draft(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumCritiqueView> {
    let input: AdvanceCritiqueToDraft = parse!(params, ForumThread);
    ForumCritiqueService::advance_to_draft(ctx, input).await
}

pub async fn forum_critique_set_stage(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumCritiqueView> {
    let input: SetForumCritiqueStage = parse!(params, ForumThread);
    ForumCritiqueService::set_stage(ctx, input).await
}
