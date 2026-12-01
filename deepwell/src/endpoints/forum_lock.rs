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
use crate::services::ForumLockService;
use crate::services::forum_lock::{
    CreateForumCategoryLockInput, CreateForumGroupLockInput, LockForumCategoryRpcInput,
    LockForumGroupRpcInput, UnlockForumCategoryRpcInput, UnlockForumGroupRpcInput,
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
