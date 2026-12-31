/*
 * services/forum_post/service.rs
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

use super::structs::{
    CollapsibleRecommendation, CreateForumPost, CreateForumPostOutput, DeleteForumPost,
    GetForumPost, NecropostCheckOutput, NecropostStatus, SetPinnedAuthorPost,
    SetPinnedAuthorPostOutput, StaffPostReplyStatus, UpdateForumPost,
    UpdateForumPostBody, UpdateForumPostOutput,
};
use crate::constants::ANONYMOUS_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_post::{self, Entity as ForumPost, Model as ForumPostModel};
use crate::models::forum_post_revision::{self, Entity as ForumPostRevision};
use crate::models::forum_thread;
use crate::models::page::{self, Entity as Page};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::services::ForumAccessService;
use crate::services::ForumLockService;
use crate::services::NotificationService;
use crate::services::PermissionService;
use crate::services::RoleService;
use crate::services::ServiceContext;
use crate::services::SettingsService;
use crate::services::SiteService;
use crate::services::TextService;
use crate::services::UserService;
use crate::services::audit::{AuditEvent, AuditService, ObjectScope};
use crate::services::filter::{FilterClass, FilterService, FilterType};
use crate::services::forum_post_revision::{
    CreateFirstForumPostRevision, CreateFirstForumPostRevisionOutput,
    CreateForumPostRevision, CreateForumPostRevisionBody, ForumPostRevisionService,
};
use crate::services::forum_thread::{
    ForumThreadService, GetForumThread, TouchForumThread,
};
use crate::services::moderation_review::ModerationReviewService;
use crate::services::notification::NotifyForumReply;
use crate::services::permission::CheckPermissionContext;
use crate::services::relation::{GetPageAttributions, RelationService};
use crate::types::{Action, Maybe, Permission, Reference, Resource};
use crate::utils::now;
use pastey::paste;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter,
    QueryOrder, Set, Statement, Value,
};
use sea_query::Expr;
use std::collections::HashSet;
use time::OffsetDateTime;

const MAX_REPLY_DEPTH: usize = 128;
const MAX_STAFF_REPLY_ANCESTORS: usize = 64;

pub fn evaluate_forum_post_delete_permission(
    actor_user_id: i64,
    post_author_id: i64,
    has_manage_permission: bool,
    allow_self_delete: bool,
) -> bool {
    if has_manage_permission {
        return true;
    }
    allow_self_delete
        && actor_user_id != ANONYMOUS_USER_ID
        && actor_user_id == post_author_id
}

pub fn evaluate_pin_author_post_permission(
    is_page_thread: bool,
    actor_user_id: i64,
    is_page_author: bool,
    has_manage_permission: bool,
) -> bool {
    if !is_page_thread || actor_user_id == ANONYMOUS_USER_ID {
        return false;
    }
    is_page_author || has_manage_permission
}

pub fn count_forum_post_words(wikitext: &str) -> usize {
    wikitext.split_whitespace().count()
}

pub fn wikitext_has_collapsible(wikitext: &str) -> bool {
    wikitext.to_ascii_lowercase().contains("[[collapsible")
}

pub fn evaluate_collapsible_recommendation(
    wikitext: &str,
    soft_word_limit: Option<i32>,
) -> CollapsibleRecommendation {
    let word_count = count_forum_post_words(wikitext);
    let has_collapsible = wikitext_has_collapsible(wikitext);
    let effective_limit = soft_word_limit.filter(|&limit| limit > 0);
    let recommend_collapsible = effective_limit
        .is_some_and(|limit| word_count > limit as usize && !has_collapsible);
    CollapsibleRecommendation {
        word_count,
        word_limit: effective_limit,
        has_collapsible,
        recommend_collapsible,
    }
}

pub fn evaluate_forum_self_reply_allowed(
    actor_user_id: i64,
    parent_author_id: i64,
) -> bool {
    if actor_user_id == ANONYMOUS_USER_ID {
        return true;
    }
    actor_user_id != parent_author_id
}

pub fn evaluate_staff_post_reply_permission(
    parent_is_staff_post: bool,
    parent_reply_status: StaffPostReplyStatus,
    actor_is_staff: bool,
    actor_mentioned_in_chain: bool,
) -> bool {
    if !parent_is_staff_post {
        return true;
    }
    match parent_reply_status {
        StaffPostReplyStatus::Open => true,
        StaffPostReplyStatus::Protected => actor_is_staff || actor_mentioned_in_chain,
        StaffPostReplyStatus::Closed => actor_is_staff,
    }
}

pub fn extract_mentioned_usernames(wikitext: &str) -> HashSet<String> {
    let mut mentioned = HashSet::new();

    // Match [[*user username]] and [[user username]] Wikidot user tags.
    let lower = wikitext.to_ascii_lowercase();
    for prefix in ["[[*user ", "[[user "] {
        let mut search_from = 0;
        while let Some(rel) = lower[search_from..].find(prefix) {
            let start = search_from + rel + prefix.len();
            if let Some(end_rel) = lower[start..].find("]]") {
                let candidate = wikitext[start..start + end_rel].trim();
                if !candidate.is_empty() {
                    mentioned.insert(candidate.to_ascii_lowercase());
                    mentioned.insert(candidate.to_ascii_lowercase().replace(' ', "-"));
                }
                search_from = start + end_rel + 2;
            } else {
                break;
            }
        }
    }

    // Match @username tokens (bounded by start or whitespace/punctuation).
    let bytes = wikitext.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@'
            && (i == 0
                || bytes[i - 1].is_ascii_whitespace()
                || matches!(bytes[i - 1], b'(' | b'[' | b',' | b':' | b';'))
        {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric()
                    || matches!(bytes[end], b'-' | b'_'))
            {
                end += 1;
            }
            if end > start {
                mentioned.insert(wikitext[start..end].to_ascii_lowercase());
            }
            i = end;
        } else {
            i += 1;
        }
    }

    mentioned
}

pub fn evaluate_necropost_status(
    threshold_days: Option<i32>,
    block_enabled: bool,
    last_post_at: Option<OffsetDateTime>,
    current_time: OffsetDateTime,
    has_manage_permission: bool,
) -> NecropostCheckOutput {
    let days_since_last_post =
        last_post_at.map(|ts| (current_time - ts).whole_days().max(0));
    let Some(threshold) = threshold_days.filter(|&days| days > 0) else {
        return NecropostCheckOutput {
            status: NecropostStatus::None,
            threshold_days,
            days_since_last_post,
            last_post_at,
        };
    };
    let Some(days_elapsed) = days_since_last_post else {
        return NecropostCheckOutput {
            status: NecropostStatus::None,
            threshold_days: Some(threshold),
            days_since_last_post: None,
            last_post_at: None,
        };
    };
    let status = if days_elapsed < i64::from(threshold) {
        NecropostStatus::None
    } else if !block_enabled {
        NecropostStatus::Warn
    } else if has_manage_permission {
        NecropostStatus::WarnOverride
    } else {
        NecropostStatus::Blocked
    };
    NecropostCheckOutput {
        status,
        threshold_days: Some(threshold),
        days_since_last_post: Some(days_elapsed),
        last_post_at,
    }
}

#[derive(Debug)]
pub struct ForumPostService;

impl ForumPostService {
    pub async fn check_collapsible_recommendation(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        wikitext: &str,
    ) -> Result<CollapsibleRecommendation> {
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to load site ID {site_id} for collapsible word limit"
                    ),
                    ErrorType::ForumPost,
                )
            })?;
        Ok(evaluate_collapsible_recommendation(
            wikitext,
            site.forum_collapsible_word_limit,
        ))
    }

    pub async fn set_pinned_author_post(
        ctx: &ServiceContext<'_>,
        SetPinnedAuthorPost {
            site_id,
            forum_thread_id,
            forum_post_id,
            user_id,
            ip_address,
        }: SetPinnedAuthorPost,
    ) -> Result<SetPinnedAuthorPostOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to set pinned author post for thread ID {forum_thread_id}"
                ),
                ErrorType::ForumPost,
            )
        };
        ForumAccessService::require_enabled(ctx, site_id).await?;

        let thread = ForumThreadService::get(
            ctx,
            GetForumThread {
                forum_thread_id,
                include_deleted: false,
            },
        )
        .await
        .or_raise(make_error)?;
        if thread.site_id != site_id {
            bail!(Error::new(
                "forum thread does not belong to requested site",
                ErrorType::BadRequest,
            ));
        }
        let Some(page_id) = thread.page_id else {
            bail!(Error::new(
                "only page discussion threads support a pinned author post",
                ErrorType::BadRequest,
            ));
        };

        let page = Page::find_by_id(page_id)
            .filter(
                Condition::all()
                    .add(page::Column::SiteId.eq(site_id))
                    .add(page::Column::DeletedAt.is_null()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new("discussion thread page was not found", ErrorType::ForumPost)
            })?;

        let is_page_creator = PageRevision::find()
            .filter(
                Condition::all()
                    .add(page_revision::Column::PageId.eq(page.page_id))
                    .add(page_revision::Column::RevisionNumber.eq(0)),
            )
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .is_some_and(|rev| rev.user_id == user_id);
        let is_attributed_author = if is_page_creator {
            true
        } else {
            RelationService::get_page_attributions(
                ctx,
                GetPageAttributions {
                    site_id,
                    page: Reference::Id(page_id),
                },
            )
            .await
            .or_raise(make_error)?
            .iter()
            .any(|attr| attr.user_id == user_id)
        };

        let has_manage_permission = PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id: Some(user_id),
                site_id,
                page_reference: None,
            },
            Permission {
                resource_type: Resource::ForumCategory,
                resource_category: Some(Reference::Id(thread.forum_category_id)),
                action: Action::Edit,
            },
        )
        .await
        .or_raise(make_error)?;

        if !evaluate_pin_author_post_permission(
            true,
            user_id,
            is_attributed_author,
            has_manage_permission,
        ) {
            bail!(Error::new(
                "user does not have permission to pin an author post in this thread",
                ErrorType::PermissionDenied,
            ));
        }

        if let Some(post_id) = forum_post_id {
            let post = Self::get(
                ctx,
                GetForumPost {
                    forum_post_id: post_id,
                    include_deleted: false,
                },
            )
            .await
            .or_raise(make_error)?;
            if post.forum_thread_id != forum_thread_id || post.site_id != site_id {
                bail!(Error::new(
                    "forum post does not belong to the specified thread",
                    ErrorType::BadRequest,
                ));
            }
        }

        forum_thread::ActiveModel {
            forum_thread_id: Set(forum_thread_id),
            pinned_author_post_id: Set(forum_post_id),
            updated_by: Set(Some(user_id)),
            updated_at: Set(Some(now())),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::ForumPostSetPinnedAuthor {
                site_id,
                forum_thread_id,
                forum_post_id,
                user_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(SetPinnedAuthorPostOutput {
            forum_thread_id,
            pinned_author_post_id: forum_post_id,
        })
    }

    pub async fn check_necropost(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_thread_id: i64,
        actor_user_id: Option<i64>,
    ) -> Result<NecropostCheckOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to check necropost status for thread ID {forum_thread_id}"
                ),
                ErrorType::ForumThread,
            )
        };
        let thread = ForumThreadService::get(
            ctx,
            GetForumThread {
                forum_thread_id,
                include_deleted: false,
            },
        )
        .await
        .or_raise(make_error)?;
        if thread.site_id != site_id {
            bail!(Error::new(
                "forum thread does not belong to requested site",
                ErrorType::BadRequest,
            ));
        }

        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let latest_post = ForumPost::find()
            .filter(
                Condition::all()
                    .add(forum_post::Column::ForumThreadId.eq(forum_thread_id))
                    .add(forum_post::Column::DeletedAt.is_null()),
            )
            .order_by_desc(forum_post::Column::CreatedAt)
            .order_by_desc(forum_post::Column::ForumPostId)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let last_post_at = latest_post.map(|post| post.created_at);

        let has_manage_permission = match actor_user_id {
            Some(uid) if uid != ANONYMOUS_USER_ID => PermissionService::check_user_can(
                ctx,
                &CheckPermissionContext {
                    user_id: Some(uid),
                    site_id,
                    page_reference: None,
                },
                Permission {
                    resource_type: Resource::ForumCategory,
                    resource_category: Some(Reference::Id(thread.forum_category_id)),
                    action: Action::Delete,
                },
            )
            .await
            .or_raise(make_error)?,
            _ => false,
        };

        Ok(evaluate_necropost_status(
            site.forum_necropost_threshold_days,
            site.forum_necropost_block,
            last_post_at,
            now(),
            has_manage_permission,
        ))
    }

    pub async fn delete_for_actor(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_post_id: i64,
        actor_user_id: i64,
    ) -> Result<ForumPostModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to authorize deletion of forum post ID {forum_post_id} by user ID {actor_user_id}"
                ),
                ErrorType::ForumPost,
            )
        };
        let post = Self::get(
            ctx,
            GetForumPost {
                forum_post_id,
                include_deleted: false,
            },
        )
        .await
        .or_raise(make_error)?;
        if post.site_id != site_id {
            bail!(Error::new(
                "forum post does not belong to requested site",
                ErrorType::BadRequest,
            ));
        }
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let has_manage_permission = PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id: Some(actor_user_id),
                site_id,
                page_reference: None,
            },
            Permission {
                resource_type: Resource::ForumCategory,
                resource_category: Some(Reference::Id(post.forum_category_id)),
                action: Action::Delete,
            },
        )
        .await
        .or_raise(make_error)?;

        if !evaluate_forum_post_delete_permission(
            actor_user_id,
            post.user_id,
            has_manage_permission,
            site.forum_allow_self_delete,
        ) {
            bail!(Error::new(
                "user does not have permission to delete this forum post",
                ErrorType::PermissionDenied,
            ));
        }

        Self::delete(
            ctx,
            DeleteForumPost {
                forum_post_id,
                user_id: actor_user_id,
            },
        )
        .await
    }

    pub async fn set_guest_identity(
        ctx: &ServiceContext<'_>,
        forum_post_id: i64,
        guest_name: String,
        guest_email_md5: String,
    ) -> Result<ForumPostModel> {
        let make_error = || {
            Error::new(
                format!("failed to set guest identity for forum post ID {forum_post_id}"),
                ErrorType::ForumPost,
            )
        };
        let post = Self::get(
            ctx,
            GetForumPost {
                forum_post_id,
                include_deleted: false,
            },
        )
        .await
        .or_raise(make_error)?;
        if post.user_id != crate::constants::ANONYMOUS_USER_ID
            || guest_name.trim().is_empty()
            || guest_email_md5.len() != 32
            || !guest_email_md5
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            bail!(Error::new(
                "invalid anonymous forum guest identity",
                ErrorType::BadRequest,
            ));
        }

        forum_post::ActiveModel {
            forum_post_id: Set(forum_post_id),
            guest_name: Set(Some(guest_name)),
            guest_email_md5: Set(Some(guest_email_md5)),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateForumPost,
    ) -> Result<CreateForumPostOutput> {
        Self::create_with_staff_options(ctx, input, false, StaffPostReplyStatus::Open)
            .await
    }

    pub async fn create_with_staff_options(
        ctx: &ServiceContext<'_>,
        CreateForumPost {
            forum_thread_id,
            mut parent_post_id,
            user_id,
            title,
            wikitext,
            comments,
            from_wikidot,
        }: CreateForumPost,
        is_staff_post: bool,
        staff_reply_status: StaffPostReplyStatus,
    ) -> Result<CreateForumPostOutput> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to create forum post in thread ID {} by user ID {}",
                    forum_thread_id, user_id,
                ),
                ErrorType::ForumPost,
            )
        };

        let thread = ForumThreadService::get(
            ctx,
            GetForumThread {
                forum_thread_id,
                include_deleted: false,
            },
        )
        .await
        .or_raise(make_error)?;

        let lock_status = ForumLockService::check_thread_posting_allowed(
            ctx,
            thread.site_id,
            thread.forum_category_id,
            thread.forum_group_id,
            user_id,
        )
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to check forum tier locks for thread ID {}",
                    forum_thread_id
                ),
                ErrorType::ForumThread,
            )
        })?;
        if !lock_status.can_post {
            bail!(Error::new(
                "forum category or group is locked",
                ErrorType::PermissionDenied,
            ));
        }

        if !from_wikidot {
            if is_staff_post {
                let actor_is_staff = user_id != ANONYMOUS_USER_ID
                    && RoleService::is_user_staff(ctx, thread.site_id, user_id).await?;
                if !actor_is_staff {
                    bail!(Error::new(
                        "only site staff can create staff forum posts",
                        ErrorType::PermissionDenied,
                    ));
                }
            }

            let site = SiteService::get(ctx, Reference::Id(thread.site_id))
                .await
                .or_raise(make_error)?;
            let image_limits = crate::services::file::ImageSizeLimits {
                max_file_size_bytes: site.max_image_file_size_bytes,
                max_width: site.max_image_width,
                max_height: site.max_image_height,
            };
            if image_limits.is_configured() {
                let actor_is_moderator = user_id == crate::constants::ADMIN_USER_ID
                    || user_id == crate::constants::SYSTEM_USER_ID
                    || PermissionService::check_user_can_access_admin(
                        ctx,
                        Some(user_id),
                        thread.site_id,
                    )
                    .await
                    .or_raise(make_error)?;
                crate::services::file::enforce_embedded_image_limits(
                    &wikitext,
                    image_limits,
                    &std::collections::HashMap::new(),
                    false,
                    actor_is_moderator,
                )?;
            }
            let actor = (user_id != ANONYMOUS_USER_ID).then_some(user_id);
            let necropost =
                Self::check_necropost(ctx, thread.site_id, thread.forum_thread_id, actor)
                    .await?;
            if necropost.status == NecropostStatus::Blocked {
                bail!(Error::new(
                    "replying to this thread is blocked because it exceeds the site necropost threshold",
                    ErrorType::ForumNecropostBlocked {
                        threshold_days: necropost.threshold_days.unwrap_or(0),
                        days_since_last_post: necropost.days_since_last_post.unwrap_or(0),
                    },
                ));
            }
        }

        let mut reply_notify_user_id: Option<i64> = None;

        let mut reply_notification_target: Option<(i64, i64)> = None;

        if let Some(original_parent_post_id) = parent_post_id {
            let parent_post = Self::get(
                ctx,
                GetForumPost {
                    forum_post_id: original_parent_post_id,
                    include_deleted: false,
                },
            )
            .await
            .or_raise(make_error)?;
            reply_notify_user_id = Some(parent_post.user_id);

            if parent_post.forum_thread_id != thread.forum_thread_id {
                bail!(Error::new(
                    format!(
                        "cannot create reply in thread ID {}, parent post ID {} belongs to thread ID {}",
                        thread.forum_thread_id,
                        original_parent_post_id,
                        parent_post.forum_thread_id,
                    ),
                    ErrorType::BadRequest,
                ));
            }

            let post_lock_status = ForumLockService::check_post_reply_allowed(
                ctx,
                thread.site_id,
                original_parent_post_id,
                user_id,
            )
            .await
            .or_raise(make_error)?;
            if !post_lock_status.can_post {
                bail!(Error::new(
                    "forum post is locked",
                    ErrorType::PermissionDenied,
                ));
            }

            reply_notification_target =
                Some((parent_post.forum_post_id, parent_post.user_id));

            if !from_wikidot {
                Self::check_staff_reply_chain(ctx, &parent_post, user_id).await?;
            }

            let parent_depth = Self::get_depth(ctx, &parent_post)
                .await
                .or_raise(make_error)?;

            let max_nest_level = SettingsService::get_forum_max_nest_level(
                ctx,
                thread.site_id,
                Some(thread.forum_category_id),
            )
            .await
            .or_raise(make_error)?;

            // Wikidot's logic is to cap the depth at the max nest level,
            // so if the parent is already at the max, the reply is placed
            // at the same depth rather than failing.
            if parent_depth >= max_nest_level {
                parent_post_id = parent_post.parent_post_id;
            }
        }

        let post = forum_post::ActiveModel {
            parent_post_id: Set(parent_post_id),
            forum_thread_id: Set(thread.forum_thread_id),
            forum_category_id: Set(thread.forum_category_id),
            forum_group_id: Set(thread.forum_group_id),
            site_id: Set(thread.site_id),
            user_id: Set(user_id),
            from_wikidot: Set(from_wikidot),
            is_staff_post: Set(is_staff_post),
            staff_reply_status: Set(if is_staff_post {
                staff_reply_status.as_str().to_owned()
            } else {
                StaffPostReplyStatus::Open.as_str().to_owned()
            }),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        let CreateFirstForumPostRevisionOutput {
            forum_post_revision_id,
            revision_number,
            parser_errors,
        } = ForumPostRevisionService::create_first(
            ctx,
            &post,
            CreateFirstForumPostRevision {
                user_id,
                comments,
                title: title.clone(),
                wikitext: wikitext.clone(),
            },
        )
        .await
        .or_raise(make_error)?;

        forum_post::ActiveModel {
            forum_post_id: Set(post.forum_post_id),
            latest_revision_id: Set(Some(forum_post_revision_id)),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(make_error)?;

        ForumThreadService::touch_activity(
            ctx,
            TouchForumThread {
                forum_thread_id: thread.forum_thread_id,
                user_id: Some(user_id),
            },
        )
        .await
        .or_raise(make_error)?;

        if !from_wikidot {
            let recipient_user_id = reply_notify_user_id.or(Some(thread.created_by));
            if let Some(recipient_id) = recipient_user_id {
                NotificationService::notify_forum_reply(
                    ctx,
                    NotifyForumReply {
                        recipient_user_id: recipient_id,
                        actor_user_id: user_id,
                        site_id: thread.site_id,
                        forum_thread_id: thread.forum_thread_id,
                        forum_post_id: post.forum_post_id,
                        thread_title: &thread.title,
                        post_title: &title,
                    },
                )
                .await
                .or_raise(make_error)?;
            }

            if let Some(watched_page) = crate::models::page::Entity::find()
                .filter(
                    crate::models::page::Column::DiscussionThreadId
                        .eq(thread.forum_thread_id),
                )
                .filter(crate::models::page::Column::DeletedAt.is_null())
                .one(txn)
                .await
                .or_raise(make_error)?
            {
                NotificationService::notify_page_watchers(
                    ctx,
                    crate::services::notification::NotifyPageWatchers {
                        site_id: watched_page.site_id,
                        page_id: watched_page.page_id,
                        page_slug: &watched_page.slug,
                        page_title: &thread.title,
                        actor_user_id: user_id,
                        event: crate::services::notification::PageWatchEventKind::DiscussionPost {
                            forum_thread_id: thread.forum_thread_id,
                            forum_post_id: post.forum_post_id,
                        },
                    },
                )
                .await
                .or_raise(make_error)?;
            }
        }

        // WJ-1340 (unresolved): no watcher notifications are sent for a new post,
        // including a reply to a watched post. Resolving it needs a delivery pipeline
        // fed by forum watch relations and live Wikidot evidence of its delivery rules.

        if let Some((parent_id, parent_author_id)) = reply_notification_target {
            super::notifications::record_reply_notification(
                ctx,
                super::notifications::RecordReplyNotification {
                    site_id: thread.site_id,
                    forum_thread_id: thread.forum_thread_id,
                    parent_post_id: parent_id,
                    parent_author_id,
                    reply_post_id: post.forum_post_id,
                    replier_user_id: user_id,
                    reply_title: &title,
                },
            )
            .await
            .or_raise(make_error)?;
        }

        let collapsible_recommendation =
            Self::check_collapsible_recommendation(ctx, thread.site_id, &wikitext)
                .await
                .or_raise(make_error)?;

        Ok(CreateForumPostOutput {
            forum_post_id: post.forum_post_id,
            forum_post_revision_id,
            revision_number,
            parser_errors,
            content_flags: Vec::new(),
            collapsible_recommendation,
        })
    }

    pub async fn update(
        ctx: &ServiceContext<'_>,
        UpdateForumPost {
            forum_post_id,
            user_id,
            comments,
            ip_address,
            bypass_filter,
            body: UpdateForumPostBody { title, wikitext },
        }: UpdateForumPost,
    ) -> Result<Option<UpdateForumPostOutput>> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to update forum post ID {} by user ID {}",
                    forum_post_id, user_id,
                ),
                ErrorType::ForumPost,
            )
        };

        let post = Self::get(
            ctx,
            GetForumPost {
                forum_post_id,
                include_deleted: false,
            },
        )
        .await
        .or_raise(make_error)?;

        let previous_revision =
            ForumPostRevisionService::get_latest(ctx, post.forum_post_id)
                .await
                .or_raise(make_error)?;

        let mut filter_flags = Vec::new();
        let matcher = FilterService::get_matcher(
            ctx,
            FilterClass::PlatformAndSite(post.site_id),
            FilterType::Forum,
        )
        .await
        .or_raise(make_error)?;
        if let Maybe::Set(title) = &title {
            filter_flags.extend(
                matcher
                    .verify_or_override(
                        ctx,
                        "title",
                        title,
                        ObjectScope::Other,
                        Some(post.site_id),
                        ip_address,
                        bypass_filter,
                    )
                    .await
                    .or_raise(make_error)?,
            );
        }
        if let Maybe::Set(wikitext) = &wikitext {
            filter_flags.extend(
                matcher
                    .verify_or_override(
                        ctx,
                        "wikitext",
                        wikitext,
                        ObjectScope::Other,
                        Some(post.site_id),
                        ip_address,
                        bypass_filter,
                    )
                    .await
                    .or_raise(make_error)?,
            );
        }

        let collapsible_recommendation = match &wikitext {
            Maybe::Set(new_wikitext) => Some(
                Self::check_collapsible_recommendation(ctx, post.site_id, new_wikitext)
                    .await
                    .or_raise(make_error)?,
            ),
            Maybe::Unset => None,
        };

        let revision = ForumPostRevisionService::create(
            ctx,
            &post,
            CreateForumPostRevision {
                user_id,
                comments,
                body: CreateForumPostRevisionBody { title, wikitext },
            },
            previous_revision,
        )
        .await
        .or_raise(make_error)?;

        let revision = match revision {
            Some(revision) => revision,
            None => return Ok(None),
        };

        forum_post::ActiveModel {
            forum_post_id: Set(post.forum_post_id),
            latest_revision_id: Set(Some(revision.forum_post_revision_id)),
            updated_at: Set(Some(now())),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(make_error)?;

        ForumThreadService::touch_activity(
            ctx,
            TouchForumThread {
                forum_thread_id: post.forum_thread_id,
                user_id: Some(user_id),
            },
        )
        .await
        .or_raise(make_error)?;

        // WJ-1340 (unresolved): editing a post notifies neither thread watchers nor
        // the parent post's watchers. Resolving it needs the same watcher-delivery
        // pipeline as post creation, including edit semantics verified on live Wikidot.

        let content_flags = ModerationReviewService::commit_filter_flags(
            ctx,
            filter_flags,
            Some(post.site_id),
            "forum_post",
            &post.forum_post_id.to_string(),
            ip_address,
        )
        .await
        .or_raise(make_error)?;

        Ok(Some(UpdateForumPostOutput {
            forum_post_revision_id: revision.forum_post_revision_id,
            revision_number: revision.revision_number,
            parser_errors: revision.parser_errors,
            content_flags,
            collapsible_recommendation,
        }))
    }

    /// Soft-deletes a forum post without removing child posts.
    ///
    /// The post is marked as deleted via `deleted_at` / `deleted_by`,
    /// but its children remain visible so that the thread structure
    /// is preserved.
    pub async fn delete(
        ctx: &ServiceContext<'_>,
        DeleteForumPost {
            forum_post_id,
            user_id,
        }: DeleteForumPost,
    ) -> Result<ForumPostModel> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to delete forum post ID {} by user ID {}",
                    forum_post_id, user_id,
                ),
                ErrorType::ForumPost,
            )
        };

        let post = Self::get(
            ctx,
            GetForumPost {
                forum_post_id,
                include_deleted: false,
            },
        )
        .await
        .or_raise(make_error)?;

        let model = forum_post::ActiveModel {
            forum_post_id: Set(post.forum_post_id),
            deleted_by: Set(Some(user_id)),
            deleted_at: Set(Some(now())),
            updated_at: Set(Some(now())),
            ..Default::default()
        };

        let post = model.update(txn).await.or_raise(make_error)?;

        let thread = ForumThreadService::get(
            ctx,
            GetForumThread {
                forum_thread_id: post.forum_thread_id,
                include_deleted: true,
            },
        )
        .await
        .or_raise(make_error)?;
        if thread.pinned_author_post_id == Some(post.forum_post_id) {
            forum_thread::ActiveModel {
                forum_thread_id: Set(thread.forum_thread_id),
                pinned_author_post_id: Set(None),
                ..Default::default()
            }
            .update(txn)
            .await
            .or_raise(make_error)?;
        }

        ForumThreadService::touch_activity(
            ctx,
            TouchForumThread {
                forum_thread_id: post.forum_thread_id,
                user_id: Some(user_id),
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(post)
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        GetForumPost {
            forum_post_id,
            include_deleted,
        }: GetForumPost,
    ) -> Result<Option<ForumPostModel>> {
        let txn = ctx.transaction();
        let post = ForumPost::find()
            .filter(
                Condition::all()
                    .add(forum_post::Column::ForumPostId.eq(forum_post_id))
                    .add_option(Self::deleted_condition(
                        include_deleted,
                        forum_post::Column::DeletedAt,
                    )),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to get forum post ID {}", forum_post_id),
                    ErrorType::ForumPost,
                )
            })?;

        Ok(post)
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        key: GetForumPost,
    ) -> Result<ForumPostModel> {
        find_or_error!(Self::get_optional(ctx, key), "forum post", ForumPost)
    }

    async fn get_depth(ctx: &ServiceContext<'_>, post: &ForumPostModel) -> Result<i16> {
        let ancestors = Self::load_ancestors(ctx, post, MAX_REPLY_DEPTH).await?;
        if ancestors
            .iter()
            .any(|ancestor| ancestor.deleted_at.is_some())
        {
            bail!(Error::new(
                "forum post does not exist",
                ErrorType::ForumPostNotFound,
            ));
        }
        if ancestors.len() == MAX_REPLY_DEPTH
            && ancestors[MAX_REPLY_DEPTH - 1].parent_post_id.is_some()
        {
            bail!(Error::new(
                format!(
                    "forum post depth exceeded safety threshold while traversing from post ID {}",
                    post.forum_post_id,
                ),
                ErrorType::BadRequest,
            ));
        }
        Ok(i16::try_from(ancestors.len()).expect("MAX_REPLY_DEPTH fits in an i16"))
    }

    /// The post and the posts it replies to, nearest first, at most `limit` of them.
    ///
    /// Soft-deleted posts are included, because they remain part of the reply tree.
    pub(in crate::services) async fn load_reply_chain(
        ctx: &ServiceContext<'_>,
        forum_post_id: i64,
        limit: usize,
    ) -> Result<Vec<ForumPostModel>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to load the reply chain of forum post ID {forum_post_id}"
                ),
                ErrorType::ForumPost,
            )
        };
        let limit = i64::try_from(limit).or_raise(make_error)?;
        let txn = ctx.transaction();
        ForumPost::find()
            .from_raw_sql(Statement::from_sql_and_values(
                txn.get_database_backend(),
                r#"
WITH RECURSIVE reply_chain AS (
    SELECT forum_post.*, 1::BIGINT AS distance
    FROM forum_post
    WHERE forum_post.forum_post_id = $1
    UNION ALL
    SELECT parent.*, reply_chain.distance + 1
    FROM reply_chain
    JOIN forum_post parent ON parent.forum_post_id = reply_chain.parent_post_id
    WHERE reply_chain.distance < $2
)
SELECT * FROM reply_chain ORDER BY distance ASC
            "#,
                [Value::from(forum_post_id), Value::from(limit)],
            ))
            .all(txn)
            .await
            .or_raise(make_error)
    }

    /// The posts `post` replies to, nearest first, at most `limit` of them.
    async fn load_ancestors(
        ctx: &ServiceContext<'_>,
        post: &ForumPostModel,
        limit: usize,
    ) -> Result<Vec<ForumPostModel>> {
        match post.parent_post_id {
            Some(parent_post_id) => {
                Self::load_reply_chain(ctx, parent_post_id, limit).await
            }
            None => Ok(Vec::new()),
        }
    }

    fn deleted_condition(
        include_deleted: bool,
        column: impl ColumnTrait,
    ) -> Option<Expr> {
        if include_deleted {
            None
        } else {
            Some(column.is_null())
        }
    }

    async fn check_staff_reply_chain(
        ctx: &ServiceContext<'_>,
        parent_post: &ForumPostModel,
        actor_user_id: i64,
    ) -> Result<()> {
        let mut chain = vec![parent_post.clone()];
        chain.extend(
            Self::load_ancestors(ctx, parent_post, MAX_STAFF_REPLY_ANCESTORS).await?,
        );

        let mut restricting_status: Option<StaffPostReplyStatus> = None;
        for ancestor in &chain {
            if !ancestor.is_staff_post {
                continue;
            }
            let status = StaffPostReplyStatus::parse(&ancestor.staff_reply_status)
                .unwrap_or(StaffPostReplyStatus::Open);
            match status {
                StaffPostReplyStatus::Closed => {
                    restricting_status = Some(StaffPostReplyStatus::Closed);
                    break;
                }
                StaffPostReplyStatus::Protected => {
                    restricting_status = Some(StaffPostReplyStatus::Protected);
                }
                StaffPostReplyStatus::Open => {}
            }
        }

        let Some(status) = restricting_status else {
            return Ok(());
        };

        let actor_is_staff = actor_user_id != ANONYMOUS_USER_ID
            && RoleService::is_user_staff(ctx, parent_post.site_id, actor_user_id)
                .await?;
        if actor_is_staff {
            return Ok(());
        }

        let mut actor_mentioned = false;
        if status == StaffPostReplyStatus::Protected && actor_user_id != ANONYMOUS_USER_ID
        {
            let actor_identity =
                UserService::get_optional(ctx, Reference::Id(actor_user_id))
                    .await?
                    .and_then(|user| user.into_public_identity());
            let mut actor_tokens = HashSet::new();
            if let Some(identity) = actor_identity {
                actor_tokens.insert(identity.user_name.to_ascii_lowercase());
                actor_tokens.insert(identity.user_slug.to_ascii_lowercase());
            }
            if !actor_tokens.is_empty() {
                let rev_ids: Vec<i64> = chain
                    .iter()
                    .filter_map(|post| post.latest_revision_id)
                    .collect();
                if !rev_ids.is_empty() {
                    let revisions = ForumPostRevision::find()
                        .filter(
                            forum_post_revision::Column::ForumPostRevisionId
                                .is_in(rev_ids),
                        )
                        .all(ctx.transaction())
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to inspect forum post revisions for staff reply mentions",
                                ErrorType::ForumPost,
                            )
                        })?;
                    let mentions_actor = |wikitext: &str| {
                        let mentioned = extract_mentioned_usernames(wikitext);
                        actor_tokens.iter().any(|token| mentioned.contains(token))
                    };
                    actor_mentioned = revisions
                        .iter()
                        .any(|revision| mentions_actor(&revision.title));
                    if !actor_mentioned {
                        actor_mentioned = TextService::get_stored(
                            ctx,
                            revisions
                                .iter()
                                .map(|revision| revision.wikitext_hash.as_slice()),
                        )
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to load forum post wikitext for staff reply mentions",
                                ErrorType::ForumPost,
                            )
                        })?
                        .values()
                        .any(|wikitext| mentions_actor(wikitext));
                    }
                }
            }
        }

        if !evaluate_staff_post_reply_permission(
            true,
            status,
            actor_is_staff,
            actor_mentioned,
        ) {
            bail!(Error::new(
                format!(
                    "replying to this staff post is restricted (status: {})",
                    status.as_str()
                ),
                ErrorType::ForumStaffPostRestricted {
                    staff_reply_status: status.as_str().to_owned(),
                },
            ));
        }

        Ok(())
    }

    pub async fn set_staff_status(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_post_id: i64,
        actor_user_id: i64,
        is_staff_post: bool,
        staff_reply_status: StaffPostReplyStatus,
    ) -> Result<ForumPostModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to update staff status for forum post ID {forum_post_id}"
                ),
                ErrorType::ForumPost,
            )
        };
        let post = Self::get(
            ctx,
            GetForumPost {
                forum_post_id,
                include_deleted: false,
            },
        )
        .await
        .or_raise(make_error)?;
        if post.site_id != site_id {
            bail!(Error::new(
                "forum post does not belong to requested site",
                ErrorType::BadRequest,
            ));
        }
        let actor_is_staff = actor_user_id != ANONYMOUS_USER_ID
            && RoleService::is_user_staff(ctx, site_id, actor_user_id).await?;
        if !actor_is_staff {
            bail!(Error::new(
                "only site staff can update staff post designation or reply status",
                ErrorType::PermissionDenied,
            ));
        }
        let effective_status = if is_staff_post {
            staff_reply_status
        } else {
            StaffPostReplyStatus::Open
        };
        forum_post::ActiveModel {
            forum_post_id: Set(post.forum_post_id),
            is_staff_post: Set(is_staff_post),
            staff_reply_status: Set(effective_status.as_str().to_owned()),
            updated_at: Set(Some(now())),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Duration;

    #[test]
    fn delete_permission_allows_managers_and_self_delete_when_enabled() {
        assert!(evaluate_forum_post_delete_permission(10, 20, true, false));
        assert!(evaluate_forum_post_delete_permission(10, 20, true, true));
        assert!(evaluate_forum_post_delete_permission(10, 10, false, true));
        assert!(!evaluate_forum_post_delete_permission(10, 10, false, false));
        assert!(!evaluate_forum_post_delete_permission(10, 20, false, true));
        assert!(!evaluate_forum_post_delete_permission(
            ANONYMOUS_USER_ID,
            ANONYMOUS_USER_ID,
            false,
            true,
        ));
    }

    #[test]
    fn necropost_status_handles_disabled_warn_override_and_block() {
        let now_ts = OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
        let old_ts = now_ts - Duration::days(45);
        let fresh_ts = now_ts - Duration::days(5);

        assert_eq!(
            evaluate_necropost_status(None, false, Some(old_ts), now_ts, false).status,
            NecropostStatus::None
        );
        assert_eq!(
            evaluate_necropost_status(Some(0), true, Some(old_ts), now_ts, false).status,
            NecropostStatus::None
        );
        assert_eq!(
            evaluate_necropost_status(Some(30), true, None, now_ts, false).status,
            NecropostStatus::None
        );
        assert_eq!(
            evaluate_necropost_status(Some(30), true, Some(fresh_ts), now_ts, false)
                .status,
            NecropostStatus::None
        );

        let warn =
            evaluate_necropost_status(Some(30), false, Some(old_ts), now_ts, false);
        assert_eq!(warn.status, NecropostStatus::Warn);
        assert_eq!(warn.threshold_days, Some(30));
        assert_eq!(warn.days_since_last_post, Some(45));

        let blocked =
            evaluate_necropost_status(Some(30), true, Some(old_ts), now_ts, false);
        assert_eq!(blocked.status, NecropostStatus::Blocked);

        let override_warn =
            evaluate_necropost_status(Some(30), true, Some(old_ts), now_ts, true);
        assert_eq!(override_warn.status, NecropostStatus::WarnOverride);
    }

    #[test]
    fn pin_author_post_permission_requires_page_thread_and_author_or_manager() {
        assert!(evaluate_pin_author_post_permission(true, 10, true, false));
        assert!(evaluate_pin_author_post_permission(true, 10, false, true));
        assert!(evaluate_pin_author_post_permission(true, 10, true, true));
        assert!(!evaluate_pin_author_post_permission(true, 10, false, false));
        assert!(!evaluate_pin_author_post_permission(false, 10, true, true));
        assert!(!evaluate_pin_author_post_permission(
            true,
            ANONYMOUS_USER_ID,
            true,
            true
        ));
    }

    #[test]
    fn collapsible_recommendation_evaluates_word_limit_and_existing_collapsible() {
        let short_post = "Hello world from the forum";
        assert_eq!(count_forum_post_words(short_post), 5);
        assert!(!wikitext_has_collapsible(short_post));

        let disabled = evaluate_collapsible_recommendation(short_post, None);
        assert!(!disabled.recommend_collapsible);
        assert_eq!(disabled.word_limit, None);

        let under_limit = evaluate_collapsible_recommendation(short_post, Some(5));
        assert!(!under_limit.recommend_collapsible);
        assert_eq!(under_limit.word_count, 5);
        assert_eq!(under_limit.word_limit, Some(5));

        let over_limit = evaluate_collapsible_recommendation(short_post, Some(4));
        assert!(over_limit.recommend_collapsible);
        assert!(!over_limit.has_collapsible);

        let with_collapsible = "Here is a long post [[collapsible show=\"+ Read\"]] with lots of words [[/collapsible]]";
        assert!(wikitext_has_collapsible(with_collapsible));
        let already_collapsed =
            evaluate_collapsible_recommendation(with_collapsible, Some(3));
        assert!(already_collapsed.has_collapsible);
        assert!(!already_collapsed.recommend_collapsible);

        let upper_collapsible =
            "One two three four [[COLLAPSIBLE]] five [[/collapsible]]";
        assert!(wikitext_has_collapsible(upper_collapsible));
        assert!(
            !evaluate_collapsible_recommendation(upper_collapsible, Some(2))
                .recommend_collapsible
        );
    }

    #[test]
    fn staff_post_reply_permission_enforces_open_protected_and_closed() {
        assert!(evaluate_staff_post_reply_permission(
            false,
            StaffPostReplyStatus::Closed,
            false,
            false
        ));
        assert!(evaluate_staff_post_reply_permission(
            true,
            StaffPostReplyStatus::Open,
            false,
            false
        ));
        assert!(!evaluate_staff_post_reply_permission(
            true,
            StaffPostReplyStatus::Protected,
            false,
            false
        ));
        assert!(evaluate_staff_post_reply_permission(
            true,
            StaffPostReplyStatus::Protected,
            false,
            true
        ));
        assert!(evaluate_staff_post_reply_permission(
            true,
            StaffPostReplyStatus::Protected,
            true,
            false
        ));
        assert!(!evaluate_staff_post_reply_permission(
            true,
            StaffPostReplyStatus::Closed,
            false,
            true
        ));
        assert!(evaluate_staff_post_reply_permission(
            true,
            StaffPostReplyStatus::Closed,
            true,
            false
        ));
    }

    #[test]
    fn extract_mentioned_usernames_supports_wikidot_user_tags_and_at_mentions() {
        let mentioned = extract_mentioned_usernames(
            "Hello @alice_dev, [[*user Bob Smith]], and [[user charlie-01]]! (not email@example.com)",
        );
        assert!(mentioned.contains("alice_dev"));
        assert!(mentioned.contains("bob smith"));
        assert!(mentioned.contains("bob-smith"));
        assert!(mentioned.contains("charlie-01"));
        assert!(!mentioned.contains("example"));
    }

    #[test]
    fn self_reply_check_blocks_authenticated_author_and_allows_others() {
        assert!(!evaluate_forum_self_reply_allowed(42, 42));
        assert!(evaluate_forum_self_reply_allowed(42, 99));
        assert!(evaluate_forum_self_reply_allowed(
            ANONYMOUS_USER_ID,
            ANONYMOUS_USER_ID
        ));
    }

    use crate::hash::k12_hash;
    use crate::models::{relation, role, text};
    use crate::services::context::test_state::{sample_user, state_with_database};
    use sea_orm::{
        DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow, TransactionTrait,
    };

    fn post(forum_post_id: i64, parent_post_id: Option<i64>) -> ForumPostModel {
        ForumPostModel {
            forum_post_id,
            parent_post_id,
            forum_thread_id: 1,
            forum_category_id: 1,
            forum_group_id: 1,
            site_id: 1,
            user_id: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            from_wikidot: false,
            latest_revision_id: Some(1_000 + forum_post_id),
            guest_name: None,
            guest_email_md5: None,
            is_staff_post: false,
            staff_reply_status: "open".to_owned(),
        }
    }

    fn staff_post(
        forum_post_id: i64,
        parent: Option<i64>,
        status: &str,
    ) -> ForumPostModel {
        ForumPostModel {
            is_staff_post: true,
            staff_reply_status: status.to_owned(),
            ..post(forum_post_id, parent)
        }
    }

    /// Posts `from` down to `to`, each replying to the next.
    fn chain(from: i64, to: i64, root_parent: Option<i64>) -> Vec<ForumPostModel> {
        (to..=from)
            .rev()
            .map(|id| post(id, if id == to { root_parent } else { Some(id - 1) }))
            .collect()
    }

    fn mock_rows<M: IntoMockRow>(models: impl IntoIterator<Item = M>) -> Vec<MockRow> {
        models.into_iter().map(IntoMockRow::into_mock_row).collect()
    }

    async fn run<T>(
        results: impl IntoIterator<Item = Vec<MockRow>>,
        call: impl AsyncFnOnce(&ServiceContext<'_>) -> Result<T>,
    ) -> (Result<T>, usize) {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results(results)
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let result = call(&ctx).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .filter(|statement| statement.sql.contains("SELECT"))
            .count();
        (result, queries)
    }

    async fn depth(
        parent_post_id: Option<i64>,
        ancestors: Vec<ForumPostModel>,
    ) -> (Result<i16>, usize) {
        run([mock_rows(ancestors)], async |ctx| {
            ForumPostService::get_depth(ctx, &post(500, parent_post_id)).await
        })
        .await
    }

    #[tokio::test]
    async fn depth_counts_every_ancestor_with_one_query() {
        let (root, queries) = depth(None, Vec::new()).await;
        assert_eq!((root.unwrap(), queries), (0, 0));

        let (nested, queries) = depth(Some(60), chain(60, 1, None)).await;
        assert_eq!((nested.unwrap(), queries), (60, 1));

        let (deepest, _) = depth(Some(128), chain(128, 1, None)).await;
        assert_eq!(deepest.unwrap(), 128);
    }

    #[tokio::test]
    async fn depth_rejects_overlong_chains_and_deleted_ancestors() {
        let (overlong, _) = depth(Some(129), chain(129, 2, Some(1))).await;
        assert_eq!(overlong.unwrap_err().error_type, ErrorType::BadRequest);

        let mut ancestors = chain(3, 1, None);
        ancestors[1].deleted_at = Some(OffsetDateTime::UNIX_EPOCH);
        let (deleted, _) = depth(Some(3), ancestors).await;
        assert_eq!(
            deleted.unwrap_err().error_type,
            ErrorType::ForumPostNotFound
        );
    }

    const ACTOR: i64 = 42;

    fn no_roles() -> [Vec<MockRow>; 4] {
        [
            mock_rows(Vec::<relation::Model>::new()),
            mock_rows(Vec::<role::Model>::new()),
            mock_rows(Vec::<role::Model>::new()),
            mock_rows(Vec::<relation::Model>::new()),
        ]
    }

    fn revision(id: i64, title: &str, wikitext: &str) -> forum_post_revision::Model {
        forum_post_revision::Model {
            forum_post_revision_id: id,
            forum_post_id: id - 1_000,
            forum_thread_id: 1,
            forum_category_id: 1,
            forum_group_id: 1,
            site_id: 1,
            user_id: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            revision_number: 0,
            from_wikidot: false,
            title: title.to_owned(),
            wikitext_hash: k12_hash(wikitext.as_bytes()).to_vec(),
            compiled_html_hash: k12_hash(b"html").to_vec(),
            compiled_at: OffsetDateTime::UNIX_EPOCH,
            compiled_generator: String::new(),
            comments: String::new(),
        }
    }

    fn text_row(contents: &str) -> text::Model {
        text::Model {
            hash: k12_hash(contents.as_bytes()).to_vec(),
            contents: contents.to_owned(),
        }
    }

    async fn reply_under_protected_post(
        revisions: Vec<forum_post_revision::Model>,
        texts: Vec<text::Model>,
    ) -> (Result<()>, usize) {
        let mut ancestors = chain(9, 1, None);
        ancestors[8] = staff_post(1, None, "protected");
        let results = std::iter::once(mock_rows(ancestors))
            .chain(no_roles())
            .chain([
                mock_rows([sample_user(ACTOR)]),
                mock_rows(revisions),
                mock_rows(texts),
            ]);
        run(results, async |ctx| {
            ForumPostService::check_staff_reply_chain(ctx, &post(10, Some(9)), ACTOR)
                .await
        })
        .await
    }

    #[tokio::test]
    async fn staff_reply_check_loads_the_chain_and_its_texts_once() {
        let revisions = || {
            (1_001..=1_010)
                .map(|id| revision(id, "Title", &format!("body {id}")))
                .collect::<Vec<_>>()
        };
        let texts = || {
            (1_001..=1_010)
                .map(|id| text_row(&format!("body {id}")))
                .collect::<Vec<_>>()
        };

        let (refused, queries) = reply_under_protected_post(revisions(), texts()).await;
        assert!(matches!(
            refused.unwrap_err().error_type,
            ErrorType::ForumStaffPostRestricted { .. }
        ));
        assert_eq!(queries, 8);

        let mention = "[[*user Example User]] please reply";
        let mut mentioning = revisions();
        mentioning[4] = revision(1_005, "Title", mention);
        let mut stored = texts();
        stored[4] = text_row(mention);
        let (allowed, _) = reply_under_protected_post(mentioning, stored).await;
        allowed.unwrap();

        let mut titled = revisions();
        titled[4] = revision(1_005, "For @example-user", "body");
        let (allowed, queries) = reply_under_protected_post(titled, Vec::new()).await;
        allowed.unwrap();
        assert_eq!(queries, 7);
    }

    #[tokio::test]
    async fn staff_reply_check_reports_text_failures() {
        let mut broken = revision(1_001, "Title", "body");
        broken.wikitext_hash = vec![1];
        let (failed, _) = reply_under_protected_post(vec![broken], Vec::new()).await;
        assert_eq!(failed.unwrap_err().error_type, ErrorType::ForumPost);
    }

    #[tokio::test]
    async fn the_chain_is_bounded_and_failures_are_reported() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([Vec::<ForumPostModel>::new()])
            .append_query_errors([DbErr::Custom("offline".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        assert!(
            ForumPostService::load_reply_chain(&ctx, 7, 64)
                .await
                .unwrap()
                .is_empty()
        );
        let error = ForumPostService::load_reply_chain(&ctx, 7, 64)
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::ForumPost);
        drop(ctx);
        transaction.commit().await.unwrap();

        let log = database.into_transaction_log();
        let sql = log[0].statements()[1].to_string();
        assert!(sql.contains("forum_post.forum_post_id = 7"), "{sql}");
        assert!(sql.contains("reply_chain.distance < 64"), "{sql}");
    }
}
