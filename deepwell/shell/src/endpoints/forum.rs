/*
 * endpoints/forum.rs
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

use super::prelude::*;
use crate::models::forum_category::Model as ForumCategoryModel;
use crate::models::forum_category_lock::Model as ForumCategoryLockModel;
use crate::models::forum_group::Model as ForumGroupModel;
use crate::models::forum_group_lock::Model as ForumGroupLockModel;
use crate::models::forum_thread::Model as ForumThreadModel;
use crate::services::ForumAccessService;
use crate::services::MutationAuthorization;
use crate::services::filter::{FilterClass, FilterService, FilterType};
use crate::services::forum::{
    CreateForumCategory, CreateForumGroup, ForumService, GetForumStructure,
};
use crate::services::forum_lock::ForumLockService;
use crate::services::forum_post::{ForumPostService, NecropostCheckOutput};
use crate::services::forum_thread::{
    CreateForumThread, ForumThreadOrder, ForumThreadService, GetForumThread,
    ListSiteForumThreads, ListSiteForumThreadsOutput,
};
use crate::services::moderation_review::{ContentFlagWarning, ModerationReviewService};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::types::{Action, Permission, Reference, Resource};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumGroupCreateInput {
    site_id: i64,
    name: String,
    description: String,
    #[serde(default = "default_true")]
    visible: bool,
    #[serde(default)]
    sort_index: Option<i32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumCategoryCreateInput {
    site_id: i64,
    forum_group_id: i64,
    name: String,
    description: String,
    #[serde(default)]
    sort_index: Option<i32>,
    #[serde(default)]
    max_nest_level: Option<i16>,
    #[serde(default)]
    per_page_discussion: Option<bool>,
    #[serde(default)]
    layout: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumThreadCreateInput {
    site_id: i64,
    forum_category_id: i64,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    sticky: bool,
    ip_address: std::net::IpAddr,
    #[serde(default)]
    bypass_filter: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct ForumThreadCreateOutput {
    #[serde(flatten)]
    pub thread: ForumThreadModel,
    pub content_flags: Vec<ContentFlagWarning>,
}

impl std::ops::Deref for ForumThreadCreateOutput {
    type Target = ForumThreadModel;

    fn deref(&self) -> &Self::Target {
        &self.thread
    }
}

#[inline]
fn default_true() -> bool {
    true
}

fn require_matching_site(ctx: &ServiceContext<'_>, site_id: i64) -> Result<()> {
    if ctx
        .request()
        .site_id
        .is_some_and(|request_site_id| request_site_id != site_id)
    {
        bail!(Error::new(
            "forum site does not match request site",
            ErrorType::BadRequest,
        ));
    }

    Ok(())
}

fn require_authenticated_user(ctx: &ServiceContext<'_>) -> Result<i64> {
    ctx.request().user_id.ok_or_raise(|| {
        Error::new(
            "creating forum content requires an authenticated user",
            ErrorType::NotAuthenticated,
        )
    })
}

async fn require_forum_category_create_permission(
    ctx: &ServiceContext<'_>,
    user_id: i64,
    site_id: i64,
    forum_category_id: Option<i64>,
) -> Result<()> {
    let can_create = PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id: Some(user_id),
            site_id,
            page_reference: None,
        },
        Permission {
            resource_type: Resource::ForumCategory,
            resource_category: forum_category_id.map(Reference::Id),
            action: Action::Create,
        },
    )
    .await?;

    if !can_create {
        bail!(Error::new(
            "user does not have permission to create forum content",
            ErrorType::PermissionDenied,
        ));
    }

    Ok(())
}

pub async fn forum_group_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumGroupModel> {
    let input: ForumGroupCreateInput = parse!(params, ForumGroup);
    require_matching_site(ctx, input.site_id)?;
    ForumAccessService::require_enabled(ctx, input.site_id).await?;
    let user_id = require_authenticated_user(ctx)?;
    require_forum_category_create_permission(ctx, user_id, input.site_id, None).await?;

    ForumService::create_group(
        ctx,
        CreateForumGroup {
            site_id: input.site_id,
            user_id,
            name: input.name,
            description: input.description,
            visible: input.visible,
            sort_index: input.sort_index,
            from_wikidot: false,
        },
    )
    .await
}

pub async fn forum_category_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumCategoryModel> {
    let input: ForumCategoryCreateInput = parse!(params, ForumCategory);
    require_matching_site(ctx, input.site_id)?;
    ForumAccessService::require_enabled(ctx, input.site_id).await?;
    let user_id = require_authenticated_user(ctx)?;
    require_forum_category_create_permission(ctx, user_id, input.site_id, None).await?;

    let group = ForumService::get_group_direct(ctx, input.forum_group_id, false).await?;
    if group.site_id != input.site_id {
        bail!(Error::new(
            "forum group does not belong to requested site",
            ErrorType::BadRequest,
        ));
    }

    ForumService::create_category(
        ctx,
        CreateForumCategory {
            forum_group_id: input.forum_group_id,
            user_id,
            name: input.name,
            description: input.description,
            sort_index: input.sort_index,
            max_nest_level: input.max_nest_level,
            per_page_discussion: input.per_page_discussion,
            layout: input.layout,
            from_wikidot: false,
        },
    )
    .await
}

pub async fn forum_thread_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumThreadCreateOutput> {
    let input: ForumThreadCreateInput = parse!(params, ForumThread);
    require_matching_site(ctx, input.site_id)?;
    ForumAccessService::require_enabled(ctx, input.site_id).await?;
    let user_id = require_authenticated_user(ctx)?;
    require_forum_category_create_permission(
        ctx,
        user_id,
        input.site_id,
        Some(input.forum_category_id),
    )
    .await?;

    let category =
        ForumService::get_category_direct(ctx, input.forum_category_id, false).await?;
    if category.site_id != input.site_id {
        bail!(Error::new(
            "forum category does not belong to requested site",
            ErrorType::BadRequest,
        ));
    }

    let matcher = FilterService::get_matcher(
        ctx,
        FilterClass::PlatformAndSite(input.site_id),
        FilterType::Forum,
    )
    .await?;
    let (result1, result2) = futures::join!(
        matcher.verify_or_override(
            ctx,
            "title",
            &input.title,
            crate::services::audit::ObjectScope::Other,
            Some(input.site_id),
            input.ip_address,
            input.bypass_filter,
        ),
        matcher.verify_or_override(
            ctx,
            "description",
            &input.description,
            crate::services::audit::ObjectScope::Other,
            Some(input.site_id),
            input.ip_address,
            input.bypass_filter,
        ),
    );
    let title_flags = result1?;
    let description_flags = result2?;
    let filter_flags = [title_flags, description_flags].concat();

    let thread = ForumThreadService::create(
        ctx,
        CreateForumThread {
            forum_category_id: input.forum_category_id,
            user_id,
            associated_page_id: None,
            title: input.title,
            description: input.description,
            sticky: input.sticky,
            from_wikidot: false,
        },
    )
    .await?;
    let content_flags = ModerationReviewService::commit_filter_flags(
        ctx,
        filter_flags,
        Some(input.site_id),
        "forum_thread",
        &thread.forum_thread_id.to_string(),
        input.ip_address,
    )
    .await?;
    Ok(ForumThreadCreateOutput {
        thread,
        content_flags,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumStructureInput {
    site_id: i64,
}

#[derive(Serialize, Debug, Clone)]
pub struct ForumCategoryWithLock {
    #[serde(flatten)]
    pub category: ForumCategoryModel,
    pub active_lock: Option<ForumCategoryLockModel>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ForumGroupWithLocks {
    #[serde(flatten)]
    pub group: ForumGroupModel,
    pub active_lock: Option<ForumGroupLockModel>,
    pub categories: Vec<ForumCategoryWithLock>,
}

pub async fn forum_structure_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<ForumGroupWithLocks>> {
    let input: ForumStructureInput = parse!(params, Forum);
    require_matching_site(ctx, input.site_id)?;
    let user_id = require_authenticated_user(ctx)?;
    if !PermissionService::check_user_can_access_admin(ctx, Some(user_id), input.site_id)
        .await?
    {
        bail!(Error::new(
            "user does not have permission to view forum structure",
            ErrorType::PermissionDenied,
        ));
    }

    let structure = ForumService::get_structure(
        ctx,
        GetForumStructure {
            site_id: input.site_id,
            include_deleted: false,
            visible_groups_only: false,
        },
    )
    .await?;

    let mut output = Vec::with_capacity(structure.len());
    for item in structure {
        let group_lock =
            ForumLockService::active_group_lock(ctx, item.group.forum_group_id).await?;
        let mut categories = Vec::with_capacity(item.categories.len());
        for category in item.categories {
            let category_lock =
                ForumLockService::active_category_lock(ctx, category.forum_category_id)
                    .await?;
            categories.push(ForumCategoryWithLock {
                category,
                active_lock: category_lock,
            });
        }
        output.push(ForumGroupWithLocks {
            group: item.group,
            active_lock: group_lock,
            categories,
        });
    }

    Ok(output)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumThreadNecropostCheckInput {
    site_id: i64,
    forum_thread_id: i64,
}

pub async fn forum_thread_necropost_check(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<NecropostCheckOutput> {
    let input: ForumThreadNecropostCheckInput = parse!(params, ForumThread);
    require_matching_site(ctx, input.site_id)?;
    ForumAccessService::require_enabled(ctx, input.site_id).await?;
    ForumPostService::check_necropost(
        ctx,
        input.site_id,
        input.forum_thread_id,
        ctx.request().user_id,
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumThreadBacklinksInput {
    site_id: i64,
    forum_thread_id: i64,
}

pub async fn forum_thread_backlinks(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<deepwell_core::services::link::GetForumThreadBacklinksOutput> {
    let input: ForumThreadBacklinksInput = parse!(params, ForumThread);
    require_matching_site(ctx, input.site_id)?;
    ForumAccessService::require_enabled(ctx, input.site_id).await?;
    deepwell_core::services::link::LinkService::get_forum_thread_backlinks(
        ctx,
        input.site_id,
        input.forum_thread_id,
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumThreadListInput {
    site_id: i64,
    #[serde(default)]
    category_ids: Option<Vec<i64>>,
    #[serde(default)]
    exclude_category_ids: Option<Vec<i64>>,
    #[serde(default)]
    created_by: Option<i64>,
    #[serde(default)]
    sticky: Option<bool>,
    #[serde(default)]
    has_page: Option<bool>,
    #[serde(default)]
    order: ForumThreadOrder,
    #[serde(default)]
    limit: Option<u64>,
    #[serde(default)]
    offset: Option<u64>,
    #[serde(default)]
    include_hidden_groups: bool,
}

pub async fn forum_thread_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ListSiteForumThreadsOutput> {
    let input: ForumThreadListInput = parse!(params, ForumThread);
    require_matching_site(ctx, input.site_id)?;
    ForumAccessService::require_enabled(ctx, input.site_id).await?;

    let viewer_user_id = ctx.request().user_id;
    let can_view = PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id: viewer_user_id,
            site_id: input.site_id,
            page_reference: None,
        },
        Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::View,
        },
    )
    .await?;
    if !can_view {
        bail!(Error::new(
            "user does not have permission to view forum threads on this site",
            ErrorType::PermissionDenied,
        ));
    }

    let include_hidden_groups = if input.include_hidden_groups {
        PermissionService::check_user_can_access_admin(ctx, viewer_user_id, input.site_id)
            .await?
    } else {
        false
    };

    ForumThreadService::list_site_threads(
        ctx,
        ListSiteForumThreads {
            site_id: input.site_id,
            category_ids: input.category_ids,
            exclude_category_ids: input.exclude_category_ids,
            created_by: input.created_by,
            sticky: input.sticky,
            has_page: input.has_page,
            order: input.order,
            limit: input.limit,
            offset: input.offset,
            include_hidden_groups,
        },
    )
    .await
}

pub async fn forum_thread_soft_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let mut input: crate::services::forum_thread::ForumThreadSoftDeleteInput =
        parse!(params, BadRequest);
    let actor =
        MutationAuthorization::require_authenticated(ctx, "soft-delete forum thread")?;
    let thread = ForumThreadService::get(
        ctx,
        GetForumThread {
            forum_thread_id: input.forum_thread_id,
            include_deleted: true,
        },
    )
    .await?;
    if actor != crate::constants::ADMIN_USER_ID {
        let allowed = PermissionService::check_user_can_access_admin(
            ctx,
            Some(actor),
            thread.site_id,
        )
        .await?;
        if !allowed {
            bail!(Error::new(
                "soft-deleting a forum thread requires site moderator/admin privileges",
                ErrorType::PermissionDenied,
            ));
        }
    }
    input.actor_user_id = actor;
    ForumThreadService::soft_delete(ctx, input).await
}

pub async fn forum_thread_hard_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::forum_thread::ForumThreadHardDeleteOutput> {
    let mut input: crate::services::forum_thread::ForumThreadHardDeleteInput =
        parse!(params, BadRequest);
    let actor =
        MutationAuthorization::require_authenticated(ctx, "hard-delete forum thread")?;
    let thread = ForumThreadService::get(
        ctx,
        GetForumThread {
            forum_thread_id: input.forum_thread_id,
            include_deleted: true,
        },
    )
    .await?;
    if actor != crate::constants::ADMIN_USER_ID {
        let allowed = PermissionService::check_user_can_access_admin(
            ctx,
            Some(actor),
            thread.site_id,
        )
        .await?;
        if !allowed {
            bail!(Error::new(
                "hard-deleting a forum thread requires site administrator privileges",
                ErrorType::PermissionDenied,
            ));
        }
    }
    input.actor_user_id = actor;
    ForumThreadService::hard_delete(ctx, input).await
}
