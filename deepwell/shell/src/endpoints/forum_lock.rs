/*
 * endpoints/forum_lock.rs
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
use crate::models::forum_category_lock::Model as ForumCategoryLockModel;
use crate::models::forum_group_lock::Model as ForumGroupLockModel;
use crate::models::forum_post_lock::Model as ForumPostLockModel;
use crate::services::ForumLockService;
use crate::services::forum_lock::{
    CreateForumCategoryLockInput, CreateForumGroupLockInput, CreateForumPostLockInput,
    GetForumPostLockRpcInput, LockForumCategoryRpcInput, LockForumGroupRpcInput,
    LockForumPostRpcInput, UnlockForumCategoryRpcInput, UnlockForumGroupRpcInput,
    UnlockForumPostRpcInput,
};

pub async fn forum_category_lock_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumCategoryLockModel> {
    let input: LockForumCategoryRpcInput = parse!(params, ForumCategory);
    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::ForumCategory))?;
    let user_id = request
        .user_id()
        .or_raise(|| Error::new("no user ID found", ErrorType::ForumCategory))?;

    info!(
        "Locking forum category {} in site {} by user {}",
        input.forum_category_id, site_id, user_id,
    );

    ForumLockService::lock_category(
        ctx,
        site_id,
        user_id,
        input.forum_category_id,
        CreateForumCategoryLockInput {
            reason: input.reason.unwrap_or_default(),
            expires_at: input.expires_at,
            from_wikidot: input.from_wikidot,
            lock_type: input.lock_type,
        },
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to lock forum category", ErrorType::ForumCategory))
}

pub async fn forum_category_lock_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<ForumCategoryLockModel>> {
    let input: UnlockForumCategoryRpcInput = parse!(params, ForumCategory);
    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::ForumCategory))?;
    let user_id = request
        .user_id()
        .or_raise(|| Error::new("no user ID found", ErrorType::ForumCategory))?;

    info!(
        "Unlocking forum category {} in site {} by user {}",
        input.forum_category_id, site_id, user_id,
    );

    ForumLockService::unlock_category(
        ctx,
        site_id,
        user_id,
        input.forum_category_id,
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to unlock forum category", ErrorType::ForumCategory))
}

pub async fn forum_group_lock_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumGroupLockModel> {
    let input: LockForumGroupRpcInput = parse!(params, ForumGroup);
    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::ForumGroup))?;
    let user_id = request
        .user_id()
        .or_raise(|| Error::new("no user ID found", ErrorType::ForumGroup))?;

    info!(
        "Locking forum group {} in site {} by user {}",
        input.forum_group_id, site_id, user_id,
    );

    ForumLockService::lock_group(
        ctx,
        site_id,
        user_id,
        input.forum_group_id,
        CreateForumGroupLockInput {
            reason: input.reason.unwrap_or_default(),
            expires_at: input.expires_at,
            from_wikidot: input.from_wikidot,
            lock_type: input.lock_type,
        },
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to lock forum group", ErrorType::ForumGroup))
}

pub async fn forum_group_lock_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<ForumGroupLockModel>> {
    let input: UnlockForumGroupRpcInput = parse!(params, ForumGroup);
    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::ForumGroup))?;
    let user_id = request
        .user_id()
        .or_raise(|| Error::new("no user ID found", ErrorType::ForumGroup))?;

    info!(
        "Unlocking forum group {} in site {} by user {}",
        input.forum_group_id, site_id, user_id,
    );

    ForumLockService::unlock_group(
        ctx,
        site_id,
        user_id,
        input.forum_group_id,
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to unlock forum group", ErrorType::ForumGroup))
}

pub async fn forum_post_lock_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ForumPostLockModel> {
    let input: LockForumPostRpcInput = parse!(params, ForumPost);
    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::ForumPost))?;
    let user_id = request
        .user_id()
        .or_raise(|| Error::new("no user ID found", ErrorType::ForumPost))?;

    info!(
        "Locking forum post {} in site {} by user {} ({})",
        input.forum_post_id, site_id, user_id, input.lock_type,
    );

    ForumLockService::lock_post(
        ctx,
        site_id,
        user_id,
        input.forum_post_id,
        CreateForumPostLockInput {
            reason: input.reason.unwrap_or_default(),
            expires_at: input.expires_at,
            lock_type: input.lock_type,
            cascading: input.cascading,
        },
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to lock forum post", ErrorType::ForumPost))
}

pub async fn forum_post_lock_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<ForumPostLockModel>> {
    let input: UnlockForumPostRpcInput = parse!(params, ForumPost);
    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::ForumPost))?;
    let user_id = request
        .user_id()
        .or_raise(|| Error::new("no user ID found", ErrorType::ForumPost))?;

    info!(
        "Unlocking forum post {} in site {} by user {}",
        input.forum_post_id, site_id, user_id,
    );

    ForumLockService::unlock_post(
        ctx,
        site_id,
        user_id,
        input.forum_post_id,
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to unlock forum post", ErrorType::ForumPost))
}

pub async fn forum_post_lock_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<ForumPostLockModel>> {
    let input: GetForumPostLockRpcInput = parse!(params, ForumPost);
    ForumLockService::active_post_lock(ctx, input.forum_post_id)
        .await
        .or_raise(|| Error::new("failed to fetch forum post lock", ErrorType::ForumPost))
}
