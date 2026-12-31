/*
 * services/forum_lock/service.rs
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
    CreateForumCategoryLockInput, CreateForumGroupLockInput, CreateForumPostLockInput,
    ForumPostLockType, ForumTierLockStatus,
};
use crate::constants::SYSTEM_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_category::Entity as ForumCategory;
use crate::models::forum_category_lock::{
    self, Entity as ForumCategoryLock, Model as ForumCategoryLockModel,
};
use crate::models::forum_group::Entity as ForumGroup;
use crate::models::forum_group_lock::{
    self, Entity as ForumGroupLock, Model as ForumGroupLockModel,
};
use crate::models::forum_post::{self, Entity as ForumPost};
use crate::models::forum_post_lock::{
    self, Entity as ForumPostLock, Model as ForumPostLockModel,
};
use crate::services::ForumPostService;
use crate::services::PermissionService;
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::role::{
    GetUserRolesInput, RoleService, normalize_role_name_for_reservation,
};
use crate::utils::now;
use sea_orm::{ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, Set};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::IpAddr;
use std::str::FromStr;

const MAX_POST_LOCK_ANCESTOR_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PostLockChainNode {
    parent_post_id: Option<i64>,
    active_lock: Option<(ForumPostLockType, bool)>,
}

async fn walk_post_reply_lock_chain<FLoad, FLoadFut, FCanSatisfy, FCanSatisfyFut>(
    parent_post_id: i64,
    mut load_node: FLoad,
    mut can_satisfy: FCanSatisfy,
) -> Result<ForumTierLockStatus>
where
    FLoad: FnMut(i64) -> FLoadFut,
    FLoadFut: Future<Output = Result<Option<PostLockChainNode>>>,
    FCanSatisfy: FnMut(ForumPostLockType) -> FCanSatisfyFut,
    FCanSatisfyFut: Future<Output = Result<bool>>,
{
    let mut current_post_id = Some(parent_post_id);
    let mut visited = HashSet::new();
    let mut depth = 0usize;
    let mut checking_direct_parent = true;

    while let Some(post_id) = current_post_id {
        if !visited.insert(post_id) || depth >= MAX_POST_LOCK_ANCESTOR_DEPTH {
            return Ok(ForumTierLockStatus {
                locked: true,
                can_post: false,
            });
        }
        depth += 1;

        let Some(node) = load_node(post_id).await? else {
            break;
        };
        if let Some((lock_type, cascading)) = node.active_lock
            && (checking_direct_parent || cascading)
            && !can_satisfy(lock_type).await?
        {
            return Ok(ForumTierLockStatus {
                locked: true,
                can_post: false,
            });
        }

        current_post_id = node.parent_post_id;
        checking_direct_parent = false;
    }

    Ok(ForumTierLockStatus::unlocked())
}

pub(crate) fn post_lock_permits_actor(
    lock_type: ForumPostLockType,
    is_system_user: bool,
    is_moderator: bool,
    is_staff: bool,
) -> bool {
    if is_system_user || is_moderator {
        return true;
    }
    match lock_type {
        ForumPostLockType::StaffOnly => is_staff,
        ForumPostLockType::ModeratorOnly => false,
    }
}

#[derive(Debug, Clone)]
pub struct ForumLockService;

impl ForumLockService {
    async fn can_bypass_forum_lock(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<bool> {
        if user_id == SYSTEM_USER_ID {
            return Ok(true);
        }
        // Bypass if user can access admin for the site (site admin/moderator).
        // This follows the "forum existing permission model" for management roles.
        PermissionService::check_user_can_access_admin(ctx, Some(user_id), site_id)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check forum lock bypass permission",
                    ErrorType::Permission,
                )
            })
    }

    pub async fn active_category_lock(
        ctx: &ServiceContext<'_>,
        forum_category_id: i64,
    ) -> Result<Option<ForumCategoryLockModel>> {
        let txn = ctx.transaction();
        let lock = ForumCategoryLock::find()
            .filter(
                Condition::all()
                    .add(
                        forum_category_lock::Column::ForumCategoryId
                            .eq(forum_category_id),
                    )
                    .add(forum_category_lock::Column::DeletedAt.is_null())
                    .add(
                        Condition::any()
                            .add(forum_category_lock::Column::ExpiresAt.gt(now()))
                            .add(forum_category_lock::Column::ExpiresAt.is_null()),
                    ),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to fetch active forum category lock for category ID {}",
                        forum_category_id
                    ),
                    ErrorType::ForumCategory,
                )
            })?;
        Ok(lock)
    }

    pub async fn active_group_lock(
        ctx: &ServiceContext<'_>,
        forum_group_id: i64,
    ) -> Result<Option<ForumGroupLockModel>> {
        let txn = ctx.transaction();
        let lock = ForumGroupLock::find()
            .filter(
                Condition::all()
                    .add(forum_group_lock::Column::ForumGroupId.eq(forum_group_id))
                    .add(forum_group_lock::Column::DeletedAt.is_null())
                    .add(
                        Condition::any()
                            .add(forum_group_lock::Column::ExpiresAt.gt(now()))
                            .add(forum_group_lock::Column::ExpiresAt.is_null()),
                    ),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to fetch active forum group lock for group ID {}",
                        forum_group_id
                    ),
                    ErrorType::ForumCategory,
                )
            })?;
        Ok(lock)
    }

    /// Check if posting (creating threads in category, or creating posts in threads under category/group) is allowed.
    pub async fn check_category_posting_allowed(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_category_id: i64,
        forum_group_id: i64,
        user_id: i64,
    ) -> Result<ForumTierLockStatus> {
        if Self::can_bypass_forum_lock(ctx, site_id, user_id).await? {
            return Ok(ForumTierLockStatus {
                locked: false,
                can_post: true,
            });
        }

        // Check category lock
        if let Some(_lock) = Self::active_category_lock(ctx, forum_category_id).await? {
            return Ok(ForumTierLockStatus {
                locked: true,
                can_post: false,
            });
        }
        // Check group lock
        if let Some(_lock) = Self::active_group_lock(ctx, forum_group_id).await? {
            return Ok(ForumTierLockStatus {
                locked: true,
                can_post: false,
            });
        }
        Ok(ForumTierLockStatus::unlocked())
    }

    /// For a thread, check posting allowed given its category/group.
    pub async fn check_thread_posting_allowed(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_category_id: i64,
        forum_group_id: i64,
        user_id: i64,
    ) -> Result<ForumTierLockStatus> {
        Self::check_category_posting_allowed(
            ctx,
            site_id,
            forum_category_id,
            forum_group_id,
            user_id,
        )
        .await
    }

    pub async fn lock_category(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        forum_category_id: i64,
        input: CreateForumCategoryLockInput,
        ip_address: IpAddr,
    ) -> Result<ForumCategoryLockModel> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to lock forum category ID {}", forum_category_id),
                ErrorType::ForumCategory,
            )
        };
        let category = ForumCategory::find_by_id(forum_category_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new("forum category not found", ErrorType::ForumCategory)
            })?;
        if category.site_id != site_id {
            bail!(Error::new(
                "forum category does not belong to site",
                ErrorType::ForumCategory
            ));
        }
        if !Self::can_bypass_forum_lock(ctx, site_id, user_id).await? {
            bail!(Error::new("permission denied", ErrorType::PermissionDenied));
        }
        if let Some(existing) = Self::active_category_lock(ctx, forum_category_id).await?
        {
            let mut am: forum_category_lock::ActiveModel = existing.clone().into();
            am.deleted_at = Set(Some(now()));
            am.updated_at = Set(Some(now()));
            am.update(txn).await.or_raise(make_error)?;
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::ForumCategoryLockRemove {
                    user_id,
                    site_id,
                    forum_category_id,
                    forum_category_lock_id: existing.forum_category_lock_id,
                    lock_type: existing.lock_type,
                },
            )
            .await
            .or_raise(make_error)?;
        }
        let lock_type = input.lock_type.to_string();
        let model = forum_category_lock::ActiveModel {
            forum_category_id: Set(forum_category_id),
            user_id: Set(user_id),
            reason: Set(input.reason),
            lock_type: Set(lock_type.clone()),
            expires_at: Set(input.expires_at),
            from_wikidot: Set(input.from_wikidot),
            allow_new_posts: Set(false),
            allow_post_edits: Set(false),
            allow_post_deletions: Set(false),
            created_at: Set(now()),
            ..Default::default()
        };
        let lock = model.insert(txn).await.or_raise(make_error)?;
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::ForumCategoryLockCreate {
                user_id,
                site_id,
                forum_category_id,
                forum_category_lock_id: lock.forum_category_lock_id,
                lock_type,
            },
        )
        .await
        .or_raise(make_error)?;
        Ok(lock)
    }

    pub async fn unlock_category(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        forum_category_id: i64,
        ip_address: IpAddr,
    ) -> Result<Option<ForumCategoryLockModel>> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to unlock forum category ID {}", forum_category_id),
                ErrorType::ForumCategory,
            )
        };
        let category = ForumCategory::find_by_id(forum_category_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new("forum category not found", ErrorType::ForumCategory)
            })?;
        if category.site_id != site_id {
            bail!(Error::new(
                "forum category does not belong to site",
                ErrorType::ForumCategory
            ));
        }
        if !Self::can_bypass_forum_lock(ctx, site_id, user_id).await? {
            bail!(Error::new("permission denied", ErrorType::PermissionDenied));
        }
        if let Some(existing) = Self::active_category_lock(ctx, forum_category_id).await?
        {
            let mut am: forum_category_lock::ActiveModel = existing.clone().into();
            am.deleted_at = Set(Some(now()));
            am.updated_at = Set(Some(now()));
            let updated = am.update(txn).await.or_raise(make_error)?;
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::ForumCategoryLockRemove {
                    user_id,
                    site_id,
                    forum_category_id,
                    forum_category_lock_id: existing.forum_category_lock_id,
                    lock_type: existing.lock_type,
                },
            )
            .await
            .or_raise(make_error)?;
            Ok(Some(updated))
        } else {
            Ok(None)
        }
    }

    pub async fn lock_group(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        forum_group_id: i64,
        input: CreateForumGroupLockInput,
        ip_address: IpAddr,
    ) -> Result<ForumGroupLockModel> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to lock forum group ID {}", forum_group_id),
                ErrorType::ForumGroup,
            )
        };
        let group = ForumGroup::find_by_id(forum_group_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| Error::new("forum group not found", ErrorType::ForumGroup))?;
        if group.site_id != site_id {
            bail!(Error::new(
                "forum group does not belong to site",
                ErrorType::ForumGroup
            ));
        }
        if !Self::can_bypass_forum_lock(ctx, site_id, user_id).await? {
            bail!(Error::new("permission denied", ErrorType::PermissionDenied));
        }
        if let Some(existing) = Self::active_group_lock(ctx, forum_group_id).await? {
            let mut am: forum_group_lock::ActiveModel = existing.clone().into();
            am.deleted_at = Set(Some(now()));
            am.updated_at = Set(Some(now()));
            am.update(txn).await.or_raise(make_error)?;
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::ForumGroupLockRemove {
                    user_id,
                    site_id,
                    forum_group_id,
                    forum_group_lock_id: existing.forum_group_lock_id,
                    lock_type: existing.lock_type,
                },
            )
            .await
            .or_raise(make_error)?;
        }
        let lock_type = input.lock_type.to_string();
        let model = forum_group_lock::ActiveModel {
            forum_group_id: Set(forum_group_id),
            user_id: Set(user_id),
            reason: Set(input.reason),
            lock_type: Set(lock_type.clone()),
            expires_at: Set(input.expires_at),
            from_wikidot: Set(input.from_wikidot),
            allow_new_posts: Set(false),
            allow_post_edits: Set(false),
            allow_post_deletions: Set(false),
            created_at: Set(now()),
            ..Default::default()
        };
        let lock = model.insert(txn).await.or_raise(make_error)?;
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::ForumGroupLockCreate {
                user_id,
                site_id,
                forum_group_id,
                forum_group_lock_id: lock.forum_group_lock_id,
                lock_type,
            },
        )
        .await
        .or_raise(make_error)?;
        Ok(lock)
    }

    pub async fn unlock_group(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        forum_group_id: i64,
        ip_address: IpAddr,
    ) -> Result<Option<ForumGroupLockModel>> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to unlock forum group ID {}", forum_group_id),
                ErrorType::ForumGroup,
            )
        };
        let group = ForumGroup::find_by_id(forum_group_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| Error::new("forum group not found", ErrorType::ForumGroup))?;
        if group.site_id != site_id {
            bail!(Error::new(
                "forum group does not belong to site",
                ErrorType::ForumGroup
            ));
        }
        if !Self::can_bypass_forum_lock(ctx, site_id, user_id).await? {
            bail!(Error::new("permission denied", ErrorType::PermissionDenied));
        }
        if let Some(existing) = Self::active_group_lock(ctx, forum_group_id).await? {
            let mut am: forum_group_lock::ActiveModel = existing.clone().into();
            am.deleted_at = Set(Some(now()));
            am.updated_at = Set(Some(now()));
            let updated = am.update(txn).await.or_raise(make_error)?;
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::ForumGroupLockRemove {
                    user_id,
                    site_id,
                    forum_group_id,
                    forum_group_lock_id: existing.forum_group_lock_id,
                    lock_type: existing.lock_type,
                },
            )
            .await
            .or_raise(make_error)?;
            Ok(Some(updated))
        } else {
            Ok(None)
        }
    }

    async fn user_has_staff_role(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<bool> {
        let roles = RoleService::get_all_roles_for_user_and_site(
            ctx,
            GetUserRolesInput {
                site_id,
                user_id: Some(user_id),
                page_reference: None,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to check staff role for forum post lock",
                ErrorType::Permission,
            )
        })?;
        Ok(roles.iter().any(|role| {
            !role.is_virtual && normalize_role_name_for_reservation(&role.name) == "staff"
        }))
    }

    async fn can_satisfy_post_lock(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        lock_type: ForumPostLockType,
    ) -> Result<bool> {
        if user_id == SYSTEM_USER_ID {
            return Ok(true);
        }
        let is_moderator = Self::can_bypass_forum_lock(ctx, site_id, user_id).await?;
        if is_moderator {
            return Ok(true);
        }
        let is_staff = match lock_type {
            ForumPostLockType::StaffOnly => {
                Self::user_has_staff_role(ctx, site_id, user_id).await?
            }
            ForumPostLockType::ModeratorOnly => false,
        };
        Ok(post_lock_permits_actor(
            lock_type,
            false,
            is_moderator,
            is_staff,
        ))
    }

    pub async fn active_post_lock(
        ctx: &ServiceContext<'_>,
        forum_post_id: i64,
    ) -> Result<Option<ForumPostLockModel>> {
        let txn = ctx.transaction();
        let lock = ForumPostLock::find()
            .filter(
                Condition::all()
                    .add(forum_post_lock::Column::ForumPostId.eq(forum_post_id))
                    .add(Self::active_post_lock_condition()),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to fetch active forum post lock for post ID {}",
                        forum_post_id
                    ),
                    ErrorType::ForumPost,
                )
            })?;
        Ok(lock)
    }

    /// The active lock of each listed post that has one.
    async fn active_post_locks(
        ctx: &ServiceContext<'_>,
        forum_post_ids: Vec<i64>,
    ) -> Result<HashMap<i64, ForumPostLockModel>> {
        let locks = ForumPostLock::find()
            .filter(
                Condition::all()
                    .add(forum_post_lock::Column::ForumPostId.is_in(forum_post_ids))
                    .add(Self::active_post_lock_condition()),
            )
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to fetch active forum post locks",
                    ErrorType::ForumPost,
                )
            })?;
        Ok(locks
            .into_iter()
            .map(|lock| (lock.forum_post_id, lock))
            .collect())
    }

    fn active_post_lock_condition() -> Condition {
        Condition::all()
            .add(forum_post_lock::Column::DeletedAt.is_null())
            .add(
                Condition::any()
                    .add(forum_post_lock::Column::ExpiresAt.gt(now()))
                    .add(forum_post_lock::Column::ExpiresAt.is_null()),
            )
    }

    /// Check whether replying to `parent_post_id` is permitted considering active
    /// locks on the post itself and any cascading locks on its ancestor chain.
    pub async fn check_post_reply_allowed(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        parent_post_id: i64,
        user_id: i64,
    ) -> Result<ForumTierLockStatus> {
        let chain = ForumPostService::load_reply_chain(
            ctx,
            parent_post_id,
            MAX_POST_LOCK_ANCESTOR_DEPTH,
        )
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to load forum post ID {parent_post_id} while checking locks"
                ),
                ErrorType::ForumPost,
            )
        })?;
        let active_locks = Self::active_post_locks(
            ctx,
            chain.iter().map(|post| post.forum_post_id).collect(),
        )
        .await?;
        let nodes = chain
            .iter()
            .map(|post| {
                let node = PostLockChainNode {
                    parent_post_id: post.parent_post_id,
                    active_lock: active_locks.get(&post.forum_post_id).map(|lock| {
                        let lock_type = ForumPostLockType::from_str(&lock.lock_type)
                            .unwrap_or(ForumPostLockType::ModeratorOnly);
                        (lock_type, lock.cascading)
                    }),
                };
                (post.forum_post_id, node)
            })
            .collect::<HashMap<_, _>>();

        walk_post_reply_lock_chain(
            parent_post_id,
            |post_id| std::future::ready(Ok(nodes.get(&post_id).copied())),
            |lock_type| Self::can_satisfy_post_lock(ctx, site_id, user_id, lock_type),
        )
        .await
    }

    pub async fn lock_post(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        forum_post_id: i64,
        input: CreateForumPostLockInput,
        ip_address: IpAddr,
    ) -> Result<ForumPostLockModel> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to lock forum post ID {forum_post_id}"),
                ErrorType::ForumPost,
            )
        };
        let post = ForumPost::find_by_id(forum_post_id)
            .filter(forum_post::Column::DeletedAt.is_null())
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| Error::new("forum post not found", ErrorType::ForumPost))?;
        if post.site_id != site_id {
            bail!(Error::new(
                "forum post does not belong to site",
                ErrorType::ForumPost
            ));
        }
        if !Self::can_satisfy_post_lock(ctx, site_id, user_id, input.lock_type).await? {
            bail!(Error::new("permission denied", ErrorType::PermissionDenied));
        }
        if let Some(existing) = Self::active_post_lock(ctx, forum_post_id).await? {
            let existing_type = ForumPostLockType::from_str(&existing.lock_type)
                .unwrap_or(ForumPostLockType::ModeratorOnly);
            if !Self::can_satisfy_post_lock(ctx, site_id, user_id, existing_type).await? {
                bail!(Error::new("permission denied", ErrorType::PermissionDenied));
            }
            let mut am: forum_post_lock::ActiveModel = existing.clone().into();
            am.deleted_at = Set(Some(now()));
            am.updated_at = Set(Some(now()));
            am.update(txn).await.or_raise(make_error)?;
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::ForumPostLockRemove {
                    user_id,
                    site_id,
                    forum_post_id,
                    forum_post_lock_id: existing.forum_post_lock_id,
                    lock_type: existing.lock_type,
                },
            )
            .await
            .or_raise(make_error)?;
        }
        let lock_type = input.lock_type.to_string();
        let model = forum_post_lock::ActiveModel {
            forum_post_id: Set(forum_post_id),
            user_id: Set(user_id),
            reason: Set(input.reason),
            lock_type: Set(lock_type.clone()),
            expires_at: Set(input.expires_at),
            cascading: Set(input.cascading),
            created_at: Set(now()),
            ..Default::default()
        };
        let lock = model.insert(txn).await.or_raise(make_error)?;
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::ForumPostLockCreate {
                user_id,
                site_id,
                forum_post_id,
                forum_post_lock_id: lock.forum_post_lock_id,
                lock_type,
            },
        )
        .await
        .or_raise(make_error)?;
        Ok(lock)
    }

    pub async fn unlock_post(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        forum_post_id: i64,
        ip_address: IpAddr,
    ) -> Result<Option<ForumPostLockModel>> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to unlock forum post ID {forum_post_id}"),
                ErrorType::ForumPost,
            )
        };
        let post = ForumPost::find_by_id(forum_post_id)
            .filter(forum_post::Column::DeletedAt.is_null())
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| Error::new("forum post not found", ErrorType::ForumPost))?;
        if post.site_id != site_id {
            bail!(Error::new(
                "forum post does not belong to site",
                ErrorType::ForumPost
            ));
        }
        if let Some(existing) = Self::active_post_lock(ctx, forum_post_id).await? {
            let existing_type = ForumPostLockType::from_str(&existing.lock_type)
                .unwrap_or(ForumPostLockType::ModeratorOnly);
            if !Self::can_satisfy_post_lock(ctx, site_id, user_id, existing_type).await? {
                bail!(Error::new("permission denied", ErrorType::PermissionDenied));
            }
            let mut am: forum_post_lock::ActiveModel = existing.clone().into();
            am.deleted_at = Set(Some(now()));
            am.updated_at = Set(Some(now()));
            let updated = am.update(txn).await.or_raise(make_error)?;
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::ForumPostLockRemove {
                    user_id,
                    site_id,
                    forum_post_id,
                    forum_post_lock_id: existing.forum_post_lock_id,
                    lock_type: existing.lock_type,
                },
            )
            .await
            .or_raise(make_error)?;
            Ok(Some(updated))
        } else {
            if !Self::can_satisfy_post_lock(
                ctx,
                site_id,
                user_id,
                ForumPostLockType::StaffOnly,
            )
            .await?
            {
                bail!(Error::new("permission denied", ErrorType::PermissionDenied));
            }
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ForumPostLockType, MAX_POST_LOCK_ANCESTOR_DEPTH, PostLockChainNode,
        post_lock_permits_actor, walk_post_reply_lock_chain,
    };
    use std::collections::HashMap;
    use std::str::FromStr;

    #[test]
    fn forum_post_lock_type_distinguishes_staff_only_and_moderator_only() {
        assert_eq!(
            ForumPostLockType::from_str("staff_only"),
            Ok(ForumPostLockType::StaffOnly)
        );
        assert_eq!(
            ForumPostLockType::from_str("moderator_only"),
            Ok(ForumPostLockType::ModeratorOnly)
        );
        assert!(ForumPostLockType::from_str("everyone").is_err());

        // Regular member is blocked by both lock types.
        assert!(!post_lock_permits_actor(
            ForumPostLockType::StaffOnly,
            false,
            false,
            false
        ));
        assert!(!post_lock_permits_actor(
            ForumPostLockType::ModeratorOnly,
            false,
            false,
            false
        ));

        // Staff-only member can bypass StaffOnly, but NOT ModeratorOnly.
        assert!(post_lock_permits_actor(
            ForumPostLockType::StaffOnly,
            false,
            false,
            true
        ));
        assert!(!post_lock_permits_actor(
            ForumPostLockType::ModeratorOnly,
            false,
            false,
            true
        ));

        // Moderator/admin and system user can bypass both.
        assert!(post_lock_permits_actor(
            ForumPostLockType::StaffOnly,
            false,
            true,
            false
        ));
        assert!(post_lock_permits_actor(
            ForumPostLockType::ModeratorOnly,
            false,
            true,
            false
        ));
        assert!(post_lock_permits_actor(
            ForumPostLockType::ModeratorOnly,
            true,
            false,
            false
        ));
    }

    #[tokio::test]
    async fn cascading_lock_enforced_through_deleted_intermediate_post_and_depth_limit() {
        // Post 1 (cascading ModeratorOnly lock) <- Post 2 (soft-deleted, no lock) <- Post 3 (active)
        let mut chain = HashMap::new();
        chain.insert(
            1,
            PostLockChainNode {
                parent_post_id: None,
                active_lock: Some((ForumPostLockType::ModeratorOnly, true)),
            },
        );
        chain.insert(
            2,
            PostLockChainNode {
                parent_post_id: Some(1),
                active_lock: None,
            },
        );
        chain.insert(
            3,
            PostLockChainNode {
                parent_post_id: Some(2),
                active_lock: None,
            },
        );

        let member_status = walk_post_reply_lock_chain(
            3,
            |id| {
                let node = chain.get(&id).copied();
                async move { Ok(node) }
            },
            |_| async { Ok(false) },
        )
        .await
        .unwrap();
        assert!(member_status.locked);
        assert!(!member_status.can_post);

        let mod_status = walk_post_reply_lock_chain(
            3,
            |id| {
                let node = chain.get(&id).copied();
                async move { Ok(node) }
            },
            |_| async { Ok(true) },
        )
        .await
        .unwrap();
        assert!(!mod_status.locked);
        assert!(mod_status.can_post);

        // Non-cascading ancestor lock should NOT block replies to descendants.
        chain.get_mut(&1).unwrap().active_lock =
            Some((ForumPostLockType::ModeratorOnly, false));
        let non_cascading = walk_post_reply_lock_chain(
            3,
            |id| {
                let node = chain.get(&id).copied();
                async move { Ok(node) }
            },
            |_| async { Ok(false) },
        )
        .await
        .unwrap();
        assert!(!non_cascading.locked);
        assert!(non_cascading.can_post);

        // Cycle or exceeding MAX_POST_LOCK_ANCESTOR_DEPTH must fail closed.
        let cycle_status = walk_post_reply_lock_chain(
            10,
            |id| async move {
                Ok(Some(PostLockChainNode {
                    parent_post_id: Some(if id == 10 { 11 } else { 10 }),
                    active_lock: None,
                }))
            },
            |_| async { Ok(false) },
        )
        .await
        .unwrap();
        assert!(cycle_status.locked);
        assert!(!cycle_status.can_post);

        let deep_status = walk_post_reply_lock_chain(
            1,
            |id| async move {
                Ok(Some(PostLockChainNode {
                    parent_post_id: (id <= MAX_POST_LOCK_ANCESTOR_DEPTH as i64 + 5)
                        .then_some(id + 1),
                    active_lock: None,
                }))
            },
            |_| async { Ok(false) },
        )
        .await
        .unwrap();
        assert!(deep_status.locked);
        assert!(!deep_status.can_post);
    }

    use super::{ForumLockService, ForumPostLockModel};
    use crate::constants::SYSTEM_USER_ID;
    use crate::error::prelude::{ErrorType, Result};
    use crate::models::forum_post::Model as ForumPostModel;
    use crate::models::{relation, role, role_permission};
    use crate::services::ServiceContext;
    use crate::services::context::test_state::state_with_database;
    use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait};
    use time::OffsetDateTime;

    fn reply_chain(length: i64, root_parent: Option<i64>) -> Vec<ForumPostModel> {
        (1..=length)
            .rev()
            .map(|forum_post_id| ForumPostModel {
                forum_post_id,
                parent_post_id: if forum_post_id == 1 {
                    root_parent
                } else {
                    Some(forum_post_id - 1)
                },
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
                latest_revision_id: None,
                guest_name: None,
                guest_email_md5: None,
                is_staff_post: false,
                staff_reply_status: "open".to_owned(),
            })
            .collect()
    }

    fn post_lock(
        forum_post_id: i64,
        lock_type: &str,
        cascading: bool,
    ) -> ForumPostLockModel {
        ForumPostLockModel {
            forum_post_lock_id: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            expires_at: None,
            forum_post_id,
            user_id: 1,
            reason: String::new(),
            lock_type: lock_type.to_owned(),
            cascading,
        }
    }

    async fn check_reply(
        db: MockDatabase,
        parent_post_id: i64,
        user_id: i64,
    ) -> (Result<bool>, usize) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let status =
            ForumLockService::check_post_reply_allowed(&ctx, 1, parent_post_id, user_id)
                .await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .filter(|statement| statement.sql.contains("SELECT"))
            .count();
        (status.map(|status| status.can_post), queries)
    }

    fn chain_with_locks(
        chain: Vec<ForumPostModel>,
        locks: Vec<ForumPostLockModel>,
    ) -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([chain])
            .append_query_results([locks])
    }

    fn without_roles(db: MockDatabase) -> MockDatabase {
        db.append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([Vec::<role::Model>::new(), Vec::new()])
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([Vec::<role_permission::Model>::new()])
    }

    #[tokio::test]
    async fn reply_lock_check_reads_the_chain_and_its_locks_once() {
        let db = chain_with_locks(
            reply_chain(40, None),
            vec![post_lock(7, "moderator_only", false)],
        );
        let (can_post, queries) = check_reply(db, 40, 42).await;
        assert!(can_post.unwrap());
        assert_eq!(queries, 2);
    }

    #[tokio::test]
    async fn cascading_and_unknown_ancestor_locks_still_block_replies() {
        for lock_type in ["moderator_only", "unknown"] {
            let locks = vec![post_lock(1, lock_type, true)];
            let db = without_roles(chain_with_locks(reply_chain(40, None), locks));
            let (can_post, queries) = check_reply(db, 40, 42).await;
            assert!(!can_post.unwrap());
            assert_eq!(queries, 7);
        }

        let locks = vec![post_lock(1, "moderator_only", true)];
        let db = chain_with_locks(reply_chain(40, None), locks);
        let (can_post, _) = check_reply(db, 40, SYSTEM_USER_ID).await;
        assert!(can_post.unwrap());
    }

    #[tokio::test]
    async fn chains_past_the_limit_fail_closed() {
        let chain = reply_chain(MAX_POST_LOCK_ANCESTOR_DEPTH as i64, Some(900));
        let db = chain_with_locks(chain, Vec::new());
        let (can_post, _) =
            check_reply(db, MAX_POST_LOCK_ANCESTOR_DEPTH as i64, 42).await;
        assert!(!can_post.unwrap());
    }

    #[tokio::test]
    async fn reply_lock_check_reports_query_failures() {
        let offline = || [DbErr::Custom("offline".to_owned())];
        let chain_fails =
            MockDatabase::new(DbBackend::Postgres).append_query_errors(offline());
        let locks_fail = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([reply_chain(2, None)])
            .append_query_errors(offline());
        for db in [chain_fails, locks_fail] {
            let (failed, _) = check_reply(db, 2, 42).await;
            assert_eq!(failed.unwrap_err().error_type, ErrorType::ForumPost);
        }
    }

    #[tokio::test]
    async fn the_active_lock_of_one_post_is_loaded_directly() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[post_lock(7, "staff_only", false)]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let lock = ForumLockService::active_post_lock(&ctx, 7).await.unwrap();
        assert_eq!(lock.unwrap().lock_type, "staff_only");
    }
}
