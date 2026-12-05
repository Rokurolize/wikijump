/*
 * services/forum_post/source.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::{
    forum_category, forum_group, forum_post, forum_post::Entity as ForumPost,
    forum_post::Model as ForumPostModel, forum_post_revision,
    forum_post_revision::Entity as ForumPostRevision, forum_thread,
    forum_thread::Entity as ForumThread, page,
};
use crate::services::ServiceContext;
use crate::services::permission::PermissionService;
use crate::services::{ForumAccessService, TextService};
use crate::types::{Action, Permission, Resource};
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter};

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct ForumPostSourceInput {
    site_id: i64,
    forum_post_id: i64,
}

#[derive(Serialize, Debug, Clone)]
pub struct ForumPostSource {
    forum_post_id: i64,
    revision_id: i64,
    title: String,
    content: Option<String>,
}

pub async fn forum_post_source_get(
    ctx: &ServiceContext<'_>,
    ForumPostSourceInput {
        site_id,
        forum_post_id,
    }: ForumPostSourceInput,
) -> Result<Option<ForumPostSource>> {
    ForumAccessService::require_enabled(ctx, site_id).await?;
    if forum_post_id <= 0 {
        return Ok(None);
    }

    let Some(post) = ForumPost::find_by_id(forum_post_id)
        .filter(
            Condition::all()
                .add(forum_post::Column::SiteId.eq(site_id))
                .add(forum_post::Column::DeletedAt.is_null()),
        )
        .one(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to load forum post source", ErrorType::ForumPost)
        })?
    else {
        return Ok(None);
    };
    if !can_view_thread_post(ctx, &post).await? {
        return Ok(None);
    }

    let Some(revision_id) = post.latest_revision_id else {
        return Err(Error::new(
            format!(
                "forum post {} is missing its latest revision",
                post.forum_post_id
            ),
            ErrorType::ForumPost,
        )
        .into());
    };
    let Some(revision) = ForumPostRevision::find_by_id(revision_id)
        .filter(
            Condition::all()
                .add(forum_post_revision::Column::SiteId.eq(site_id))
                .add(forum_post_revision::Column::ForumPostId.eq(forum_post_id)),
        )
        .one(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to load forum post source revision",
                ErrorType::ForumPost,
            )
        })?
    else {
        return Err(Error::new(
            format!("forum post revision {revision_id} does not exist"),
            ErrorType::ForumPostRevisionNotFound,
        )
        .into());
    };
    let content = TextService::get_optional(ctx, &revision.wikitext_hash)
        .await
        .or_raise(|| {
            Error::new(
                "failed to load forum post source text",
                ErrorType::ForumPost,
            )
        })?;

    Ok(Some(ForumPostSource {
        forum_post_id,
        revision_id,
        title: revision.title,
        content,
    }))
}

async fn can_view_thread_post(
    ctx: &ServiceContext<'_>,
    post: &ForumPostModel,
) -> Result<bool> {
    let make_error =
        || Error::new("failed to check forum post thread", ErrorType::ForumPost);
    let Some(thread) = ForumThread::find_by_id(post.forum_thread_id)
        .filter(
            Condition::all()
                .add(forum_thread::Column::SiteId.eq(post.site_id))
                .add(forum_thread::Column::DeletedAt.is_null()),
        )
        .one(ctx.transaction())
        .await
        .or_raise(make_error)?
    else {
        return Ok(false);
    };
    let category_exists = forum_category::Entity::find_by_id(thread.forum_category_id)
        .filter(
            Condition::all()
                .add(forum_category::Column::SiteId.eq(post.site_id))
                .add(forum_category::Column::ForumGroupId.eq(thread.forum_group_id))
                .add(forum_category::Column::DeletedAt.is_null()),
        )
        .one(ctx.transaction())
        .await
        .or_raise(make_error)?
        .is_some();
    if !category_exists {
        return Ok(false);
    }
    let group_exists = forum_group::Entity::find_by_id(thread.forum_group_id)
        .filter(
            Condition::all()
                .add(forum_group::Column::SiteId.eq(post.site_id))
                .add(forum_group::Column::DeletedAt.is_null()),
        )
        .one(ctx.transaction())
        .await
        .or_raise(make_error)?
        .is_some();
    if !group_exists {
        return Ok(false);
    }

    match thread.page_id {
        None => {
            PermissionService::check_user_can(
                ctx,
                &crate::services::permission::CheckPermissionContext {
                    user_id: ctx.request().user_id,
                    site_id: post.site_id,
                    page_reference: None,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: None,
                    action: Action::View,
                },
            )
            .await
        }
        Some(page_id) => {
            let Some(page) = page::Entity::find_by_id(page_id)
                .filter(
                    Condition::all()
                        .add(page::Column::SiteId.eq(post.site_id))
                        .add(page::Column::DeletedAt.is_null()),
                )
                .one(ctx.transaction())
                .await
                .or_raise(make_error)?
            else {
                return Ok(false);
            };
            PermissionService::check_user_can_view_page(ctx, ctx.request().user_id, &page)
                .await
        }
    }
}
