/*
 * endpoints/forum_tag.rs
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
use crate::services::forum_tag::{
    ForumPostTagMutation, ForumPostTagsView, ForumTagService, ForumThreadTagMutation,
    ForumThreadTagsView, ListForumThreadsByTag, SetForumPostTags, SetForumThreadTags,
};

#[derive(Deserialize, Debug, Copy, Clone)]
#[serde(deny_unknown_fields)]
struct ForumThreadIdInput {
    forum_thread_id: i64,
}

#[derive(Deserialize, Debug, Copy, Clone)]
#[serde(deny_unknown_fields)]
struct ForumPostIdInput {
    forum_post_id: i64,
}

pub async fn forum_thread_tags_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumThreadTagsView> {
    let input: ForumThreadIdInput = parse!(params, ForumThread);
    ForumTagService::list_thread_tags(ctx, input.forum_thread_id).await
}

pub async fn forum_thread_tags_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumThreadTagsView> {
    let input: SetForumThreadTags = parse!(params, ForumThread);
    ForumTagService::set_thread_tags(ctx, input).await
}

pub async fn forum_thread_tag_add(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumThreadTagsView> {
    let input: ForumThreadTagMutation = parse!(params, ForumThread);
    ForumTagService::add_thread_tag(ctx, input.forum_thread_id, &input.tag).await
}

pub async fn forum_thread_tag_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumThreadTagsView> {
    let input: ForumThreadTagMutation = parse!(params, ForumThread);
    ForumTagService::remove_thread_tag(ctx, input.forum_thread_id, &input.tag).await
}

pub async fn forum_threads_by_tag(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<i64>> {
    let input: ListForumThreadsByTag = parse!(params, ForumThread);
    ForumTagService::list_threads_by_tag(ctx, input.site_id, &input.tag).await
}

pub async fn forum_post_tags_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumPostTagsView> {
    let input: ForumPostIdInput = parse!(params, ForumPost);
    ForumTagService::list_post_tags(ctx, input.forum_post_id).await
}

pub async fn forum_post_tags_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumPostTagsView> {
    let input: SetForumPostTags = parse!(params, ForumPost);
    ForumTagService::set_post_tags(ctx, input).await
}

pub async fn forum_post_tag_add(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumPostTagsView> {
    let input: ForumPostTagMutation = parse!(params, ForumPost);
    ForumTagService::add_post_tag(ctx, input.forum_post_id, &input.tag).await
}

pub async fn forum_post_tag_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumPostTagsView> {
    let input: ForumPostTagMutation = parse!(params, ForumPost);
    ForumTagService::remove_post_tag(ctx, input.forum_post_id, &input.tag).await
}
