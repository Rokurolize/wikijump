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
    CreateForumCategoryLockInput, CreateForumGroupLockInput, ForumTierLockStatus,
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
use crate::services::PermissionService;
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::utils::now;
use sea_orm::{ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, Set};
use std::net::IpAddr;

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
}
