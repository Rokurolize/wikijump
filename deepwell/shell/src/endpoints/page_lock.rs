/*
 * endpoints/page_lock.rs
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
use crate::models::page_lock::Model as PageLockModel;
use crate::models::page_lock_release::Model as PageLockReleaseModel;
use crate::services::page_lock::{
    CreatePageLockInput, GetPageLockHistoryInput, GetPageLockReleasesInput,
    GetPageLockWhitelistInput, GrantPageLockReleaseInput, RemovePageLockInput,
    RevokePageLockReleaseInput, SetPageLockAllowedRolesInput, SetPageLockWhitelistInput,
};
use crate::services::permission::PermissionService;
use crate::services::{MutationAuthorization, PageLockService};
use crate::types::{Action, Permission, Reference, Resource};

async fn resolve_page_id(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_ref: Reference<'_>,
) -> Result<i64> {
    PageService::get(ctx, site_id, page_ref)
        .await
        .or_raise(|| {
            Error::new("failed to resolve page for page lock", ErrorType::PageLock)
        })
        .map(|page| page.page_id)
}

async fn require_page_lock_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_ref: Reference<'_>,
    action: &str,
) -> Result<()> {
    MutationAuthorization::require_permission(
        ctx,
        site_id,
        Some(page_ref),
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::BypassLock,
        },
        action,
    )
    .await?;
    Ok(())
}

async fn require_page_view_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
) -> Result<()> {
    let page = PageService::get(ctx, site_id, Reference::Id(page_id))
        .await
        .or_raise(|| {
            Error::new(
                "failed to load page for lock history permission check",
                ErrorType::Permission,
            )
        })?;
    let can_view =
        PermissionService::check_user_can_view_page(ctx, ctx.request().user_id, &page)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check page view permission",
                    ErrorType::Permission,
                )
            })?;

    if can_view {
        Ok(())
    } else {
        Err(Error::new(
            "user does not have permission to view this page lock history",
            ErrorType::PermissionDenied,
        )
        .into())
    }
}
#[derive(serde::Deserialize, Debug, Clone)]
struct CreatePageLockRequest {
    #[serde(flatten)]
    input: CreatePageLockInput,
    #[serde(default)]
    allowed_role_ids: Vec<i64>,
}

pub async fn page_lock_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let CreatePageLockRequest {
        input,
        allowed_role_ids,
    } = parse!(params, PageLock);

    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PageLock))?;
    let user_id = request
        .user_id()
        .or_raise(|| Error::new("no user ID found", ErrorType::PageLock))?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_lock_permission(
        ctx,
        site_id,
        Reference::Id(page_id),
        "create a page lock",
    )
    .await?;
    info!(
        "Creating page lock of type {:?} for page {:?} in site {}",
        input.lock_type, page_id, site_id,
    );

    PageLockService::create_with_roles(
        ctx,
        site_id,
        user_id,
        Reference::Id(page_id),
        input,
        allowed_role_ids,
    )
    .await
    .or_raise(|| Error::new("failed to create page lock", ErrorType::PageLock))?;

    Ok(())
}

pub async fn page_lock_set_allowed_roles(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageLockModel> {
    let input: SetPageLockAllowedRolesInput = parse!(params, PageLock);
    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PageLock))?;
    MutationAuthorization::require_authenticated(ctx, "update page lock allowed roles")?;
    let page_id = resolve_page_id(ctx, site_id, input.page.borrow()).await?;
    require_page_lock_permission(
        ctx,
        site_id,
        Reference::Id(page_id),
        "update page lock allowed roles",
    )
    .await?;
    PageLockService::set_allowed_roles(
        ctx,
        site_id,
        Reference::Id(page_id),
        input.allowed_role_ids,
    )
    .await
    .or_raise(|| Error::new("failed to set page lock allowed roles", ErrorType::PageLock))
}

pub async fn page_lock_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: RemovePageLockInput = parse!(params, PageLock);

    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PageLock))?;
    let user_id = request
        .user_id()
        .or_raise(|| Error::new("no user ID found", ErrorType::PageLock))?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_lock_permission(
        ctx,
        site_id,
        Reference::Id(page_id),
        "remove a page lock",
    )
    .await?;
    info!(
        "Removing active page lock for page {:?} in site {}",
        page_id, site_id,
    );

    PageLockService::remove(
        ctx,
        site_id,
        user_id,
        Reference::Id(page_id),
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to remove page lock", ErrorType::PageLock))?;

    Ok(())
}

pub async fn page_lock_get_history(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<PageLockModel>> {
    let input: GetPageLockHistoryInput = parse!(params, PageLock);

    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PageLock))?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_view_permission(ctx, site_id, page_id).await?;

    PageLockService::get_locks_for_page(ctx, site_id, Reference::Id(page_id))
        .await
        .or_raise(|| Error::new("failed to fetch page lock history", ErrorType::PageLock))
}

pub async fn page_lock_whitelist_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<i64>> {
    let input: GetPageLockWhitelistInput = parse!(params, PageLock);

    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PageLock))?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_lock_permission(
        ctx,
        site_id,
        Reference::Id(page_id),
        "view a page lock whitelist",
    )
    .await?;

    PageLockService::get_whitelist(ctx, site_id, Reference::Id(page_id))
        .await
        .or_raise(|| {
            Error::new("failed to fetch page lock whitelist", ErrorType::PageLock)
        })
}

pub async fn page_lock_whitelist_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<i64>> {
    let input: SetPageLockWhitelistInput = parse!(params, PageLock);

    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PageLock))?;
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "edit a page lock whitelist")?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_lock_permission(
        ctx,
        site_id,
        Reference::Id(page_id),
        "edit a page lock whitelist",
    )
    .await?;

    PageLockService::set_whitelist(
        ctx,
        site_id,
        user_id,
        Reference::Id(page_id),
        input.user_ids,
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to set page lock whitelist", ErrorType::PageLock))
}

pub async fn page_lock_release_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<PageLockReleaseModel>> {
    let input: GetPageLockReleasesInput = parse!(params, PageLock);
    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PageLock))?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_lock_permission(
        ctx,
        site_id,
        Reference::Id(page_id),
        "view page lock releases",
    )
    .await?;

    PageLockService::get_releases(ctx, site_id, Reference::Id(page_id))
        .await
        .or_raise(|| {
            Error::new("failed to fetch page lock releases", ErrorType::PageLock)
        })
}

pub async fn page_lock_release_grant(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageLockReleaseModel> {
    let input: GrantPageLockReleaseInput = parse!(params, PageLock);
    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PageLock))?;
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "grant a page lock release")?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_lock_permission(
        ctx,
        site_id,
        Reference::Id(page_id),
        "grant a page lock release",
    )
    .await?;

    PageLockService::grant_release(
        ctx,
        site_id,
        actor_user_id,
        Reference::Id(page_id),
        input.user_id,
        input.expires_at,
        input.reason,
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to grant page lock release", ErrorType::PageLock))
}

pub async fn page_lock_release_revoke(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageLockReleaseModel> {
    let input: RevokePageLockReleaseInput = parse!(params, PageLock);
    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PageLock))?;
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "revoke a page lock release")?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_lock_permission(
        ctx,
        site_id,
        Reference::Id(page_id),
        "revoke a page lock release",
    )
    .await?;

    PageLockService::revoke_release(
        ctx,
        site_id,
        actor_user_id,
        Reference::Id(page_id),
        input.release_id,
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to revoke page lock release", ErrorType::PageLock))
}
