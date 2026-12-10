/*
 * endpoints/forum_post.rs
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
use crate::constants::ANONYMOUS_USER_ID;
use crate::models::forum_post::Model as ForumPostModel;
use crate::models::page::{self, Entity as Page};
use crate::services::ForumAccessService;
use crate::services::MutationAuthorization;
use crate::services::filter::{FilterClass, FilterService, FilterType};
use crate::services::forum_post::{
    CollapsibleRecommendation, CreateForumPost, CreateForumPostOutput,
    ForumPostPageSummary, ForumPostService, ForumPostSource,
    ForumReplyNotificationListView, GetForumPost, ListForumReplyNotifications,
    MarkAllForumReplyNotificationsReadOutput, MarkForumReplyNotificationRead,
    SetPinnedAuthorPost, SetPinnedAuthorPostOutput, StaffPostReplyStatus,
    WikidotForumPost, evaluate_forum_self_reply_allowed,
};
use crate::services::forum_thread::{ForumThreadService, GetForumThread};
use crate::services::moderation_review::ModerationReviewService;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::types::{Action, Permission, Reference, Resource};
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumPostCreateInput {
    site_id: i64,
    forum_thread_id: i64,
    parent_post_id: Option<i64>,
    title: String,
    wikitext: String,
    guest_name: Option<String>,
    guest_email_md5: Option<String>,
    ip_address: std::net::IpAddr,
    #[serde(default)]
    bypass_filter: bool,
    #[serde(default)]
    is_staff_post: bool,
    #[serde(default)]
    staff_reply_status: StaffPostReplyStatus,
}

pub async fn forum_post_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CreateForumPostOutput> {
    let input: ForumPostCreateInput = parse!(params, ForumPost);
    if ctx
        .request()
        .site_id
        .is_some_and(|request_site_id| request_site_id != input.site_id)
    {
        bail!(Error::new(
            "forum post site does not match request site",
            ErrorType::BadRequest,
        ));
    }
    ForumAccessService::require_enabled(ctx, input.site_id).await?;

    let thread = ForumThreadService::get(
        ctx,
        GetForumThread {
            forum_thread_id: input.forum_thread_id,
            include_deleted: false,
        },
    )
    .await?;
    if thread.site_id != input.site_id {
        bail!(Error::new(
            "forum thread does not belong to requested site",
            ErrorType::BadRequest,
        ));
    }

    let request_user_id = ctx.request().user_id;
    let can_create = PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id: request_user_id,
            site_id: input.site_id,
            page_reference: None,
        },
        Permission {
            resource_type: Resource::ForumCategory,
            resource_category: Some(Reference::Id(thread.forum_category_id)),
            action: Action::Create,
        },
    )
    .await?;
    if !can_create {
        bail!(Error::new(
            "user does not have permission to create a forum post",
            ErrorType::PermissionDenied,
        ));
    }

    if let Some(page_id) = thread.page_id {
        let page = Page::find_by_id(page_id)
            .filter(
                Condition::all()
                    .add(page::Column::SiteId.eq(input.site_id))
                    .add(page::Column::DeletedAt.is_null()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load forum thread page", ErrorType::ForumPost)
            })?;
        let can_view = match page {
            Some(page) => {
                PermissionService::check_user_can_view_page(ctx, request_user_id, &page)
                    .await?
            }
            None => false,
        };
        if !can_view {
            bail!(Error::new(
                "user does not have permission to view the forum thread page",
                ErrorType::PermissionDenied,
            ));
        }
    }

    let guest_identity = if request_user_id.is_none() {
        match (input.guest_name, input.guest_email_md5) {
            (Some(name), Some(md5))
                if !name.trim().is_empty()
                    && md5.len() == 32
                    && md5.bytes().all(|byte| {
                        byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
                    }) =>
            {
                Some((name, md5))
            }
            _ => {
                bail!(Error::new(
                    "anonymous forum posts require a valid guest identity",
                    ErrorType::BadRequest,
                ));
            }
        }
    } else {
        None
    };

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
            "wikitext",
            &input.wikitext,
            crate::services::audit::ObjectScope::Other,
            Some(input.site_id),
            input.ip_address,
            input.bypass_filter,
        ),
    );
    let filter_flags = [result1?, result2?].concat();

    let actor_user_id = request_user_id.unwrap_or(ANONYMOUS_USER_ID);
    if let Some(parent_post_id) = input.parent_post_id {
        let parent_post = ForumPostService::get(
            ctx,
            GetForumPost {
                forum_post_id: parent_post_id,
                include_deleted: false,
            },
        )
        .await?;
        if !evaluate_forum_self_reply_allowed(actor_user_id, parent_post.user_id) {
            bail!(Error::new(
                "cannot reply to your own forum post; edit your existing post instead",
                ErrorType::ForumSelfReplyNotAllowed,
            ));
        }
    }

    let mut created = ForumPostService::create_with_staff_options(
        ctx,
        CreateForumPost {
            forum_thread_id: input.forum_thread_id,
            parent_post_id: input.parent_post_id,
            user_id: actor_user_id,
            title: input.title,
            wikitext: input.wikitext,
            comments: String::new(),
            from_wikidot: false,
        },
        input.is_staff_post,
        input.staff_reply_status,
    )
    .await?;
    created.content_flags = ModerationReviewService::commit_filter_flags(
        ctx,
        filter_flags,
        Some(input.site_id),
        "forum_post",
        &created.forum_post_id.to_string(),
        input.ip_address,
    )
    .await?;
    if let Some((name, md5)) = guest_identity {
        ForumPostService::set_guest_identity(ctx, created.forum_post_id, name, md5)
            .await?;
    }
    Ok(created)
}

pub async fn forum_post_select(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<i64>> {
    crate::services::forum_post::forum_post_select(ctx, parse!(params, ForumPost)).await
}

pub async fn forum_post_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<WikidotForumPost>> {
    crate::services::forum_post::forum_post_get(ctx, parse!(params, ForumPost)).await
}

pub async fn forum_post_source_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<ForumPostSource>> {
    crate::services::forum_post::forum_post_source_get(ctx, parse!(params, ForumPost))
        .await
}

pub async fn forum_post_page_summary(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumPostPageSummary> {
    crate::services::forum_post::forum_post_page_summary(ctx, parse!(params, ForumPost))
        .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumPostDeleteInput {
    site_id: i64,
    forum_post_id: i64,
}

pub async fn forum_post_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumPostModel> {
    let input: ForumPostDeleteInput = parse!(params, ForumPost);
    if ctx
        .request()
        .site_id
        .is_some_and(|request_site_id| request_site_id != input.site_id)
    {
        bail!(Error::new(
            "forum post site does not match request site",
            ErrorType::BadRequest,
        ));
    }
    ForumAccessService::require_enabled(ctx, input.site_id).await?;
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "delete a forum post")?;
    ForumPostService::delete_for_actor(
        ctx,
        input.site_id,
        input.forum_post_id,
        actor_user_id,
    )
    .await
}

pub async fn forum_reply_notification_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumReplyNotificationListView> {
    let input: ListForumReplyNotifications = parse!(params, ForumPost);
    let user_id = ctx
        .request()
        .user_id
        .ok_or_else(|| Error::new("not authenticated", ErrorType::NotAuthenticated))?;
    crate::services::forum_post::list_reply_notifications(ctx, user_id, input).await
}

pub async fn forum_reply_notification_mark_read(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<crate::models::forum_reply_notification::Model>> {
    let input: MarkForumReplyNotificationRead = parse!(params, ForumPost);
    let user_id = ctx
        .request()
        .user_id
        .ok_or_else(|| Error::new("not authenticated", ErrorType::NotAuthenticated))?;
    crate::services::forum_post::mark_reply_notification_read(
        ctx,
        user_id,
        input.forum_reply_notification_id,
    )
    .await
}

pub async fn forum_reply_notification_mark_all_read(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<MarkAllForumReplyNotificationsReadOutput> {
    let user_id = ctx
        .request()
        .user_id
        .ok_or_else(|| Error::new("not authenticated", ErrorType::NotAuthenticated))?;
    crate::services::forum_post::mark_all_reply_notifications_read(ctx, user_id).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumPostSetPinnedAuthorInput {
    site_id: i64,
    forum_thread_id: i64,
    forum_post_id: Option<i64>,
    ip_address: std::net::IpAddr,
}

pub async fn forum_post_set_pinned_author(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SetPinnedAuthorPostOutput> {
    let input: ForumPostSetPinnedAuthorInput = parse!(params, ForumPost);
    if ctx
        .request()
        .site_id
        .is_some_and(|request_site_id| request_site_id != input.site_id)
    {
        bail!(Error::new(
            "forum post site does not match request site",
            ErrorType::BadRequest,
        ));
    }
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "pin an author post in a forum thread",
    )?;
    ForumPostService::set_pinned_author_post(
        ctx,
        SetPinnedAuthorPost {
            site_id: input.site_id,
            forum_thread_id: input.forum_thread_id,
            forum_post_id: input.forum_post_id,
            user_id: actor_user_id,
            ip_address: input.ip_address,
        },
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumPostCheckCollapsibleInput {
    site_id: i64,
    wikitext: String,
}

pub async fn forum_post_check_collapsible(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollapsibleRecommendation> {
    let input: ForumPostCheckCollapsibleInput = parse!(params, ForumPost);
    if ctx
        .request()
        .site_id
        .is_some_and(|request_site_id| request_site_id != input.site_id)
    {
        bail!(Error::new(
            "forum post site does not match request site",
            ErrorType::BadRequest,
        ));
    }
    ForumAccessService::require_enabled(ctx, input.site_id).await?;
    ForumPostService::check_collapsible_recommendation(
        ctx,
        input.site_id,
        &input.wikitext,
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForumPostSetStaffStatusInput {
    site_id: i64,
    forum_post_id: i64,
    is_staff_post: bool,
    #[serde(default)]
    staff_reply_status: StaffPostReplyStatus,
}

pub async fn forum_post_set_staff_status(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumPostModel> {
    let input: ForumPostSetStaffStatusInput = parse!(params, ForumPost);
    if ctx
        .request()
        .site_id
        .is_some_and(|request_site_id| request_site_id != input.site_id)
    {
        bail!(Error::new(
            "forum post site does not match request site",
            ErrorType::BadRequest,
        ));
    }
    ForumAccessService::require_enabled(ctx, input.site_id).await?;
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "update staff status on a forum post",
    )?;
    ForumPostService::set_staff_status(
        ctx,
        input.site_id,
        input.forum_post_id,
        actor_user_id,
        input.is_staff_post,
        input.staff_reply_status,
    )
    .await
}
