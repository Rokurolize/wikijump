/*
 * services/page_lock/service.rs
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

use std::net::IpAddr;

use super::structs::{CheckLockBypassOutput, CreatePageLockInput, PageLockStatus};
use crate::constants::SYSTEM_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::known_user;
use crate::models::page::Model as PageModel;
use crate::models::page_lock::{self, Entity as PageLock, Model as PageLockModel};
use crate::models::page_lock_release::{
    self, Entity as PageLockRelease, Model as PageLockReleaseModel,
};
use crate::models::page_lock_whitelist::{self, Entity as PageLockWhitelist};
use crate::models::user_role::{self, Entity as UserRole};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::permission::{
    CheckPermissionContext, PermissionService, PermissionTarget,
};
use crate::services::relation::GetPageAttributions;
use crate::services::{PageHoldService, PageService, RelationService};
use crate::types::{
    Action, PageId, PageLockType, Permission, Reference, RerenderDepth, Resource,
};
use crate::utils::now;
use sea_orm::sea_query::extension::postgres::PgFunc;
use sea_orm::sea_query::{Expr, ExprTrait};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseBackend,
    EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set, Statement, Value,
};
use std::collections::{BTreeSet, HashSet};

const SEEDED_SYSTEM_PAGE_SLUGS: &[&str] = &[
    "nav:side",
    "nav:top",
    "search:site",
    "admin:manage",
    "_admin",
    "system:join",
    "system:members",
    "system:recent-changes",
    "system:page-tags",
    "system:list-all-pages",
    "forum:start",
];

#[derive(Debug, Clone)]
pub struct PageLockService;

impl PageLockService {
    pub fn is_seeded_system_page_slug(slug: &str) -> bool {
        SEEDED_SYSTEM_PAGE_SLUGS.contains(&slug)
    }

    pub async fn create_seeded_lock(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        ip_address: IpAddr,
    ) -> Result<PageLockModel> {
        Self::create(
            ctx,
            site_id,
            SYSTEM_USER_ID,
            Reference::Id(page_id),
            CreatePageLockInput {
                page: Reference::Id(page_id),
                expires_at: None,
                from_wikidot: false,
                lock_type: PageLockType::PermissionOnly,
                reason: Some(String::from("System-generated page lock")),
                override_existing: false,
                ip_address,
            },
        )
        .await
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        page_ref: Reference<'_>,
        input: CreatePageLockInput,
    ) -> Result<PageLockModel> {
        Self::create_with_roles(ctx, site_id, user_id, page_ref, input, Vec::new()).await
    }

    pub async fn create_with_roles(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        page_ref: Reference<'_>,
        input: CreatePageLockInput,
        allowed_role_ids: Vec<i64>,
    ) -> Result<PageLockModel> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to create page lock for page {:?}", page_ref),
                ErrorType::PageLock,
            )
        };

        let page = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?;
        let page_id = page.page_id;

        txn.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended('wikijump-page-lock:' || $1::TEXT, 0))",
            [Value::from(page_id)],
        ))
        .await
        .or_raise(make_error)?;

        let existing_lock = Self::get_active_lock_for_page(ctx, page_id)
            .await
            .or_raise(make_error)?;

        if let Some(old_lock) = existing_lock {
            if !input.override_existing {
                bail!(Error::new(
                    format!(
                        "an active lock already exists for page {:?}, please remove it first.",
                        page_ref
                    ),
                    ErrorType::PageLockExists
                ));
            } else {
                PageHoldService::require_not_held(ctx, page_id)
                    .await
                    .or_raise(make_error)?;
                page_lock::ActiveModel {
                    page_lock_id: Set(old_lock.page_lock_id),
                    deleted_at: Set(Some(now())),
                    updated_at: Set(Some(now())),
                    ..Default::default()
                }
                .update(txn)
                .await
                .or_raise(make_error)?;

                Self::delete_whitelist_for_lock(txn, old_lock.page_lock_id)
                    .await
                    .or_raise(make_error)?;
                Self::delete_releases_for_lock(txn, old_lock.page_lock_id)
                    .await
                    .or_raise(make_error)?;

                AuditService::log(
                    ctx,
                    input.ip_address,
                    AuditEvent::PageLockRemove {
                        user_id,
                        site_id,
                        page_id: old_lock.page_id,
                        page_lock_id: old_lock.page_lock_id,
                        lock_type: old_lock.lock_type,
                    },
                )
                .await
                .or_raise(make_error)?;
            }
        }

        let new_lock = page_lock::ActiveModel {
            page_id: Set(page_id),
            user_id: Set(user_id),
            lock_type: Set(input.lock_type),
            reason: Set(input.reason.unwrap_or_default()),
            expires_at: Set(input.expires_at),
            from_wikidot: Set(input.from_wikidot),
            allowed_role_ids: Set(normalize_role_ids(allowed_role_ids)),
            created_at: Set(now()),
            deleted_at: Set(None),
            updated_at: Set(None),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::PageLockCreate {
                user_id,
                site_id,
                page_id,
                page_lock_id: new_lock.page_lock_id,
                lock_type: input.lock_type,
            },
        )
        .await
        .or_raise(make_error)?;

        ctx.defer_rerender_page(PageId::from_page_model(&page), RerenderDepth::default())
            .or_raise(make_error)?;

        Ok(new_lock)
    }

    pub async fn set_allowed_roles(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
        allowed_role_ids: Vec<i64>,
    ) -> Result<PageLockModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to update allowed roles for page lock on {:?}",
                    page_ref
                ),
                ErrorType::PageLock,
            )
        };
        let page_id = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?
            .page_id;
        let Some(active_lock) = Self::get_active_lock_for_page(ctx, page_id)
            .await
            .or_raise(make_error)?
        else {
            bail!(Error::new(
                "no active lock exists for this page",
                ErrorType::PageLock,
            ));
        };
        page_lock::ActiveModel {
            page_lock_id: Set(active_lock.page_lock_id),
            allowed_role_ids: Set(normalize_role_ids(allowed_role_ids)),
            updated_at: Set(Some(now())),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)
    }

    pub async fn remove(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        page_ref: Reference<'_>,
        ip_address: IpAddr,
    ) -> Result<Option<PageLockModel>> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to remove page lock for page {:?}", page_ref),
                ErrorType::PageLock,
            )
        };

        let page = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?;
        let page_id = page.page_id;

        PageHoldService::require_not_held(ctx, page_id)
            .await
            .or_raise(make_error)?;

        let maybe_lock = Self::get_active_lock_for_page(ctx, page_id)
            .await
            .or_raise(make_error)?;

        let page_lock = match maybe_lock {
            Some(lock) => lock,
            None => return Ok(None),
        };

        let removed_lock = page_lock::ActiveModel {
            page_lock_id: Set(page_lock.page_lock_id),
            deleted_at: Set(Some(now())),
            updated_at: Set(Some(now())),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(make_error)?;

        Self::delete_whitelist_for_lock(txn, page_lock.page_lock_id)
            .await
            .or_raise(make_error)?;
        Self::delete_releases_for_lock(txn, page_lock.page_lock_id)
            .await
            .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageLockRemove {
                user_id,
                site_id,
                page_id: page_lock.page_id,
                page_lock_id: page_lock.page_lock_id,
                lock_type: page_lock.lock_type,
            },
        )
        .await
        .or_raise(make_error)?;

        ctx.defer_rerender_page(PageId::from_page_model(&page), RerenderDepth::default())
            .or_raise(make_error)?;

        Ok(Some(removed_lock))
    }

    async fn delete_whitelist_for_lock<C>(txn: &C, lock_id: i64) -> Result<()>
    where
        C: ConnectionTrait,
    {
        PageLockWhitelist::delete_many()
            .filter(page_lock_whitelist::Column::PageLockId.eq(lock_id))
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to retire whitelist for page lock ID {lock_id}"),
                    ErrorType::PageLock,
                )
            })?;
        Ok(())
    }

    async fn delete_releases_for_lock<C>(txn: &C, lock_id: i64) -> Result<()>
    where
        C: ConnectionTrait,
    {
        PageLockRelease::delete_many()
            .filter(page_lock_release::Column::PageLockId.eq(lock_id))
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to retire releases for page lock ID {lock_id}"),
                    ErrorType::PageLock,
                )
            })?;
        Ok(())
    }

    async fn whitelist_for_lock<C>(txn: &C, lock_id: i64) -> Result<BTreeSet<i64>>
    where
        C: ConnectionTrait,
    {
        let rows = PageLockWhitelist::find()
            .filter(page_lock_whitelist::Column::PageLockId.eq(lock_id))
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load whitelist for page lock ID {lock_id}"),
                    ErrorType::PageLock,
                )
            })?;
        Ok(rows.into_iter().map(|row| row.user_id).collect())
    }

    async fn first_unknown_user<C>(
        txn: &C,
        user_ids: &BTreeSet<i64>,
    ) -> Result<Option<i64>>
    where
        C: ConnectionTrait,
    {
        if user_ids.is_empty() {
            return Ok(None);
        }
        let requested = user_ids.iter().copied().collect::<Vec<_>>();
        let known = known_user::Entity::find()
            .select_only()
            .column(known_user::Column::UserId)
            .filter(
                Expr::col(known_user::Column::UserId)
                    .eq(PgFunc::any(Expr::val(requested))),
            )
            .into_tuple::<i64>()
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to look up whitelisted users", ErrorType::PageLock)
            })?
            .into_iter()
            .collect::<BTreeSet<_>>();
        Ok(user_ids.difference(&known).next().copied())
    }

    pub async fn get_whitelist(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
    ) -> Result<Vec<i64>> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to get whitelist for page {page_ref:?}"),
                ErrorType::PageLock,
            )
        };
        let page_id = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?
            .page_id;
        let Some(lock) = Self::get_active_lock_for_page(ctx, page_id)
            .await
            .or_raise(make_error)?
        else {
            return Ok(Vec::new());
        };
        Ok(Self::whitelist_for_lock(txn, lock.page_lock_id)
            .await?
            .into_iter()
            .collect())
    }

    pub async fn set_whitelist(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        page_ref: Reference<'_>,
        user_ids: Vec<i64>,
        ip_address: IpAddr,
    ) -> Result<Vec<i64>> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to set whitelist for page {page_ref:?}"),
                ErrorType::PageLock,
            )
        };
        let page = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?;
        let page_id = page.page_id;

        txn.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended('wikijump-page-lock:' || $1::TEXT, 0))",
            [Value::from(page_id)],
        ))
        .await
        .or_raise(make_error)?;

        let lock = Self::get_active_lock_for_page(ctx, page_id)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!("no active lock exists for page ID {page_id}"),
                    ErrorType::PageLock,
                )
            })?;

        let requested: BTreeSet<i64> = user_ids.into_iter().collect();
        if let Some(missing) = Self::first_unknown_user(txn, &requested)
            .await
            .or_raise(make_error)?
        {
            return Err(Error::new(
                format!("user ID {missing} does not exist"),
                ErrorType::UserNotFound,
            )
            .into());
        }

        let existing = Self::whitelist_for_lock(txn, lock.page_lock_id).await?;
        let added: Vec<i64> = requested.difference(&existing).copied().collect();
        let removed: Vec<i64> = existing.difference(&requested).copied().collect();

        if !removed.is_empty() {
            PageLockWhitelist::delete_many()
                .filter(page_lock_whitelist::Column::PageLockId.eq(lock.page_lock_id))
                .filter(
                    page_lock_whitelist::Column::UserId.is_in(removed.iter().copied()),
                )
                .exec(txn)
                .await
                .or_raise(make_error)?;
        }

        if !added.is_empty() {
            txn.execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "INSERT INTO page_lock_whitelist (page_lock_id, user_id, created_at) \
                 SELECT $1, input.user_id, $3 \
                 FROM unnest($2::BIGINT[]) AS input(user_id)",
                [
                    Value::from(lock.page_lock_id),
                    Value::from(added.clone()),
                    Value::from(now()),
                ],
            ))
            .await
            .or_raise(make_error)?;
        }

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageLockWhitelistUpdate {
                user_id,
                site_id,
                page_id,
                page_lock_id: lock.page_lock_id,
                added,
                removed,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(requested.into_iter().collect())
    }

    async fn active_release_for_user<C>(
        txn: &C,
        lock_id: i64,
        user_id: i64,
    ) -> Result<Option<PageLockReleaseModel>>
    where
        C: ConnectionTrait,
    {
        PageLockRelease::find()
            .filter(
                Condition::all()
                    .add(page_lock_release::Column::PageLockId.eq(lock_id))
                    .add(page_lock_release::Column::UserId.eq(user_id))
                    .add(page_lock_release::Column::RevokedAt.is_null())
                    .add(page_lock_release::Column::ConsumedAt.is_null())
                    .add(page_lock_release::Column::ExpiresAt.gt(now())),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to load active release for page lock ID {lock_id} and user ID {user_id}"
                    ),
                    ErrorType::PageLock,
                )
            })
    }

    pub async fn get_releases(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
    ) -> Result<Vec<PageLockReleaseModel>> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to get releases for page {page_ref:?}"),
                ErrorType::PageLock,
            )
        };
        let page_id = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?
            .page_id;
        let Some(lock) = Self::get_active_lock_for_page(ctx, page_id)
            .await
            .or_raise(make_error)?
        else {
            return Ok(Vec::new());
        };
        PageLockRelease::find()
            .filter(page_lock_release::Column::PageLockId.eq(lock.page_lock_id))
            .order_by_desc(page_lock_release::Column::CreatedAt)
            .all(txn)
            .await
            .or_raise(make_error)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn grant_release(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        actor_user_id: i64,
        page_ref: Reference<'_>,
        target_user_id: i64,
        expires_at: time::OffsetDateTime,
        reason: Option<String>,
        ip_address: IpAddr,
    ) -> Result<PageLockReleaseModel> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to grant release for page {page_ref:?}"),
                ErrorType::PageLock,
            )
        };
        let page_id = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?
            .page_id;

        txn.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended('wikijump-page-lock:' || $1::TEXT, 0))",
            [Value::from(page_id)],
        ))
        .await
        .or_raise(make_error)?;

        let lock = Self::get_active_lock_for_page(ctx, page_id)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!("no active lock exists for page ID {page_id}"),
                    ErrorType::PageLock,
                )
            })?;

        if expires_at <= now() {
            return Err(Error::new(
                "release expiry must be in the future",
                ErrorType::BadRequest,
            )
            .into());
        }

        let target_exists = known_user::Entity::find_by_id(target_user_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .is_some();
        if !target_exists {
            return Err(Error::new(
                format!("user ID {target_user_id} does not exist"),
                ErrorType::UserNotFound,
            )
            .into());
        }

        let existing_active: Vec<PageLockReleaseModel> = PageLockRelease::find()
            .filter(
                Condition::all()
                    .add(page_lock_release::Column::PageLockId.eq(lock.page_lock_id))
                    .add(page_lock_release::Column::UserId.eq(target_user_id))
                    .add(page_lock_release::Column::RevokedAt.is_null())
                    .add(page_lock_release::Column::ConsumedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        for existing in existing_active {
            let expired = existing.expires_at <= now();
            page_lock_release::ActiveModel {
                page_lock_release_id: Set(existing.page_lock_release_id),
                revoked_at: Set(Some(now())),
                revoked_by: Set(Some(actor_user_id)),
                ..Default::default()
            }
            .update(txn)
            .await
            .or_raise(make_error)?;

            let event = if expired {
                AuditEvent::PageLockReleaseExpire {
                    user_id: actor_user_id,
                    site_id,
                    page_id,
                    page_lock_id: lock.page_lock_id,
                    page_lock_release_id: existing.page_lock_release_id,
                    target_user_id,
                }
            } else {
                AuditEvent::PageLockReleaseRevoke {
                    user_id: actor_user_id,
                    site_id,
                    page_id,
                    page_lock_id: lock.page_lock_id,
                    page_lock_release_id: existing.page_lock_release_id,
                    target_user_id,
                }
            };
            AuditService::log(ctx, ip_address, event)
                .await
                .or_raise(make_error)?;
        }

        let release = page_lock_release::ActiveModel {
            page_lock_id: Set(lock.page_lock_id),
            user_id: Set(target_user_id),
            created_by: Set(actor_user_id),
            created_at: Set(now()),
            expires_at: Set(expires_at),
            revoked_at: Set(None),
            revoked_by: Set(None),
            consumed_at: Set(None),
            consumed_by_revision_id: Set(None),
            reason: Set(reason.unwrap_or_default()),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageLockReleaseGrant {
                user_id: actor_user_id,
                site_id,
                page_id,
                page_lock_id: lock.page_lock_id,
                page_lock_release_id: release.page_lock_release_id,
                target_user_id,
                expires_at,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(release)
    }

    pub async fn revoke_release(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        actor_user_id: i64,
        page_ref: Reference<'_>,
        release_id: i64,
        ip_address: IpAddr,
    ) -> Result<PageLockReleaseModel> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to revoke release for page {page_ref:?}"),
                ErrorType::PageLock,
            )
        };
        let page_id = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?
            .page_id;

        txn.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended('wikijump-page-lock:' || $1::TEXT, 0))",
            [Value::from(page_id)],
        ))
        .await
        .or_raise(make_error)?;

        let lock = Self::get_active_lock_for_page(ctx, page_id)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!("no active lock exists for page ID {page_id}"),
                    ErrorType::PageLock,
                )
            })?;

        let release = PageLockRelease::find_by_id(release_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!("page lock release ID {release_id} not found"),
                    ErrorType::BadRequest,
                )
            })?;

        if release.page_lock_id != lock.page_lock_id {
            return Err(Error::new(
                format!(
                    "page lock release ID {release_id} does not belong to active lock"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        if release.revoked_at.is_some() || release.consumed_at.is_some() {
            return Err(Error::new(
                format!("page lock release ID {release_id} is not active"),
                ErrorType::BadRequest,
            )
            .into());
        }

        let revoked = page_lock_release::ActiveModel {
            page_lock_release_id: Set(release.page_lock_release_id),
            revoked_at: Set(Some(now())),
            revoked_by: Set(Some(actor_user_id)),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageLockReleaseRevoke {
                user_id: actor_user_id,
                site_id,
                page_id,
                page_lock_id: lock.page_lock_id,
                page_lock_release_id: release.page_lock_release_id,
                target_user_id: release.user_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(revoked)
    }

    pub async fn consume_release_for_edit(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        user_id: i64,
        revision_id: i64,
        ip_address: IpAddr,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to consume release for page ID {page_id}"),
                ErrorType::PageLock,
            )
        };

        let Some(lock) = Self::get_active_lock_for_page(ctx, page_id)
            .await
            .or_raise(make_error)?
        else {
            return Ok(());
        };

        let Some(release) =
            Self::active_release_for_user(txn, lock.page_lock_id, user_id)
                .await
                .or_raise(make_error)?
        else {
            return Ok(());
        };

        page_lock_release::ActiveModel {
            page_lock_release_id: Set(release.page_lock_release_id),
            consumed_at: Set(Some(now())),
            consumed_by_revision_id: Set(Some(revision_id)),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageLockReleaseConsume {
                user_id,
                site_id,
                page_id,
                page_lock_id: lock.page_lock_id,
                page_lock_release_id: release.page_lock_release_id,
                revision_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(())
    }
    pub async fn get_locks_for_page(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
    ) -> Result<Vec<PageLockModel>> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to fetch active lock for page {:?}", page_ref),
                ErrorType::PageLock,
            )
        };

        let page_id = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?
            .page_id;

        let locks = PageLock::find()
            .filter(page_lock::Column::PageId.eq(page_id))
            .order_by_desc(page_lock::Column::CreatedAt)
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(locks)
    }

    pub async fn get_active_lock_for_page(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Option<PageLockModel>> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to fetch active lock for page ID {}", page_id),
                ErrorType::PageLock,
            )
        };

        let active_lock = PageLock::find()
            .filter(page_lock::Column::PageId.eq(page_id))
            .filter(active_lock_condition())
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(active_lock)
    }

    pub(crate) async fn pages_with_active_lock(
        ctx: &ServiceContext<'_>,
        page_ids: &[i64],
    ) -> Result<HashSet<i64>> {
        let locked = PageLock::find()
            .select_only()
            .column(page_lock::Column::PageId)
            .filter(page_lock::Column::PageId.is_in(page_ids.iter().copied()))
            .filter(active_lock_condition())
            .into_tuple::<i64>()
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to fetch active locks for page IDs {page_ids:?}"),
                    ErrorType::PageLock,
                )
            })?;
        Ok(locked.into_iter().collect())
    }

    pub async fn active_lock_exists(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<bool> {
        Ok(Self::get_active_lock_for_page(ctx, page_id)
            .await?
            .is_some())
    }

    pub async fn require_write_allowed(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        user_id: i64,
    ) -> Result<()> {
        let page = PageService::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load page ID {page_id} for lock enforcement"),
                    ErrorType::PageLock,
                )
            })?;
        Self::require_write_allowed_for_page(ctx, &page, user_id).await
    }

    pub async fn require_write_allowed_for_page(
        ctx: &ServiceContext<'_>,
        page: &PageModel,
        user_id: i64,
    ) -> Result<()> {
        if user_id == SYSTEM_USER_ID {
            return Ok(());
        }

        let lock = Self::can_user_bypass_lock(
            ctx,
            page.site_id,
            page.page_id,
            Some(page.page_category_id),
            user_id,
        )
        .await?;

        if lock.can_edit {
            Ok(())
        } else {
            Err(Error::new(
                format!("page ID {} is locked", page.page_id),
                ErrorType::PermissionDenied,
            )
            .into())
        }
    }

    async fn can_user_bypass_active_lock(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        page_category_id: Option<i64>,
        user_id: i64,
        lock: &PageLockModel,
    ) -> Result<bool> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to check lock bypass for page ID {} and user ID {}",
                    page_id, user_id
                ),
                ErrorType::PageLock,
            )
        };

        let can_bypass_permission = PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id: Some(user_id),
                site_id,
                page_reference: Some(Reference::Id(page_id)),
            },
            Permission {
                resource_type: Resource::Page,
                resource_category: page_category_id.map(Reference::Id),
                action: Action::BypassLock,
            },
        )
        .await
        .or_raise(make_error)?
            || PermissionService::can_user_as(
                ctx,
                Some(user_id),
                Some(site_id),
                Action::BypassLock,
                PermissionTarget::Lock,
            )
            .await
            .or_raise(make_error)?;

        let whitelisted = Self::whitelist_for_lock(ctx.transaction(), lock.page_lock_id)
            .await
            .or_raise(make_error)?
            .contains(&user_id);
        if whitelisted {
            return Ok(true);
        }

        let released =
            Self::active_release_for_user(ctx.transaction(), lock.page_lock_id, user_id)
                .await
                .or_raise(make_error)?
                .is_some();
        if released {
            return Ok(true);
        }

        match lock.lock_type {
            PageLockType::PermissionOnly | PageLockType::Wikidot => Ok(
                evaluate_lock_bypass(lock.lock_type, false, false, can_bypass_permission),
            ),
            PageLockType::AuthorOrPermissionOnly => {
                let is_author =
                    Self::user_is_member_author(ctx, site_id, page_id, user_id)
                        .await
                        .or_raise(make_error)?;
                Ok(evaluate_lock_bypass(
                    lock.lock_type,
                    is_author,
                    false,
                    can_bypass_permission,
                ))
            }
            PageLockType::RoleOrPermissionOnly => {
                let has_allowed_role = Self::user_has_any_allowed_role(
                    ctx,
                    site_id,
                    user_id,
                    &lock.allowed_role_ids,
                )
                .await
                .or_raise(make_error)?;
                Ok(evaluate_lock_bypass(
                    lock.lock_type,
                    false,
                    has_allowed_role,
                    can_bypass_permission,
                ))
            }
            PageLockType::AuthorOrRoleOrPermissionOnly => {
                let is_author =
                    Self::user_is_member_author(ctx, site_id, page_id, user_id)
                        .await
                        .or_raise(make_error)?;
                let has_allowed_role = if is_author {
                    false
                } else {
                    Self::user_has_any_allowed_role(
                        ctx,
                        site_id,
                        user_id,
                        &lock.allowed_role_ids,
                    )
                    .await
                    .or_raise(make_error)?
                };
                Ok(evaluate_lock_bypass(
                    lock.lock_type,
                    is_author,
                    has_allowed_role,
                    can_bypass_permission,
                ))
            }
        }
    }

    async fn user_is_member_author(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        user_id: i64,
    ) -> Result<bool> {
        let is_member = RelationService::site_member_exists(
            ctx,
            crate::services::relation::GetSiteMember { site_id, user_id },
        )
        .await?;
        if !is_member {
            return Ok(false);
        }
        let attributions = RelationService::get_page_attributions(
            ctx,
            GetPageAttributions {
                site_id,
                page: page_id.into(),
            },
        )
        .await?;
        Ok(attributions.iter().any(|attr| attr.user_id == user_id))
    }

    async fn user_has_any_allowed_role(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        allowed_role_ids: &[i64],
    ) -> Result<bool> {
        if allowed_role_ids.is_empty() {
            return Ok(false);
        }
        let current_time = now();
        let matching = UserRole::find()
            .filter(user_role::Column::SiteId.eq(site_id))
            .filter(user_role::Column::UserId.eq(user_id))
            .filter(user_role::Column::RoleId.is_in(allowed_role_ids.iter().copied()))
            .filter(user_role::Column::DeletedAt.is_null())
            .filter(
                Condition::any()
                    .add(user_role::Column::ExpiresAt.is_null())
                    .add(user_role::Column::ExpiresAt.gt(current_time)),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to query user roles", ErrorType::PageLock))?;
        Ok(matching.is_some())
    }

    pub async fn can_user_bypass_lock(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        page_category_id: Option<i64>,
        user_id: i64,
    ) -> Result<CheckLockBypassOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to check lock bypass for page ID {} and user ID {}",
                    page_id, user_id
                ),
                ErrorType::PageLock,
            )
        };

        let active_lock = Self::get_active_lock_for_page(ctx, page_id)
            .await
            .or_raise(make_error)?;

        if let Some(lock) = active_lock {
            let can_bypass = Self::can_user_bypass_active_lock(
                ctx,
                site_id,
                page_id,
                page_category_id,
                user_id,
                &lock,
            )
            .await?;
            Ok(CheckLockBypassOutput {
                lock_present: true,
                can_edit: can_bypass,
            })
        } else {
            Ok(CheckLockBypassOutput {
                lock_present: false,
                can_edit: true,
            })
        }
    }

    pub async fn can_user_edit_page(
        ctx: &ServiceContext<'_>,
        page: &PageModel,
        user_id: i64,
    ) -> Result<bool> {
        if user_id == SYSTEM_USER_ID {
            return Ok(true);
        }

        let lock = Self::can_user_bypass_lock(
            ctx,
            page.site_id,
            page.page_id,
            Some(page.page_category_id),
            user_id,
        )
        .await?;

        Ok(lock.can_edit)
    }

    pub async fn get_status(
        ctx: &ServiceContext<'_>,
        page: &PageModel,
        user_id: i64,
    ) -> Result<PageLockStatus> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to read lock status for page ID {} and user ID {}",
                    page.page_id, user_id
                ),
                ErrorType::PageLock,
            )
        };
        let active_lock = Self::get_active_lock_for_page(ctx, page.page_id)
            .await
            .or_raise(make_error)?;

        let Some(lock) = active_lock else {
            return Ok(PageLockStatus::unlocked());
        };
        let can_bypass = Self::can_user_bypass_active_lock(
            ctx,
            page.site_id,
            page.page_id,
            Some(page.page_category_id),
            user_id,
            &lock,
        )
        .await?;

        Ok(PageLockStatus {
            bypass: CheckLockBypassOutput {
                lock_present: true,
                can_edit: can_bypass || user_id == SYSTEM_USER_ID,
            },
            lock_type: Some(lock.lock_type),
            reason: lock.reason,
            expires_at: lock.expires_at,
        })
    }
}

fn active_lock_condition() -> Condition {
    Condition::all()
        .add(page_lock::Column::DeletedAt.is_null())
        .add(
            Condition::any()
                .add(page_lock::Column::ExpiresAt.gt(now()))
                .add(page_lock::Column::ExpiresAt.is_null()),
        )
}

fn normalize_role_ids(role_ids: Vec<i64>) -> Vec<i64> {
    let unique: BTreeSet<i64> = role_ids.into_iter().filter(|id| *id > 0).collect();
    unique.into_iter().collect()
}

pub(crate) fn evaluate_lock_bypass(
    lock_type: PageLockType,
    is_author: bool,
    has_allowed_role: bool,
    can_bypass_permission: bool,
) -> bool {
    match lock_type {
        PageLockType::Wikidot | PageLockType::PermissionOnly => can_bypass_permission,
        PageLockType::AuthorOrPermissionOnly => is_author || can_bypass_permission,
        PageLockType::RoleOrPermissionOnly => has_allowed_role || can_bypass_permission,
        PageLockType::AuthorOrRoleOrPermissionOnly => {
            is_author || has_allowed_role || can_bypass_permission
        }
    }
}

#[cfg(test)]
mod bypass_tests;

#[cfg(test)]
mod lifecycle_tests;

#[cfg(test)]
mod fine_grained_lock_tests {
    use super::{evaluate_lock_bypass, normalize_role_ids};
    use crate::types::PageLockType;

    #[test]
    fn evaluate_lock_bypass_enforces_fine_grained_policies() {
        assert!(!evaluate_lock_bypass(
            PageLockType::RoleOrPermissionOnly,
            true,
            false,
            false,
        ));
        assert!(evaluate_lock_bypass(
            PageLockType::RoleOrPermissionOnly,
            false,
            true,
            false,
        ));
        assert!(evaluate_lock_bypass(
            PageLockType::AuthorOrRoleOrPermissionOnly,
            true,
            false,
            false,
        ));
        assert!(evaluate_lock_bypass(
            PageLockType::AuthorOrRoleOrPermissionOnly,
            false,
            true,
            false,
        ));
        assert!(!evaluate_lock_bypass(
            PageLockType::AuthorOrRoleOrPermissionOnly,
            false,
            false,
            false,
        ));
        assert!(evaluate_lock_bypass(
            PageLockType::AuthorOrRoleOrPermissionOnly,
            false,
            false,
            true,
        ));
    }

    #[test]
    fn normalize_role_ids_deduplicates_sorts_and_filters_non_positive() {
        assert_eq!(normalize_role_ids(vec![5, 2, 5, 0, -1, 3]), vec![2, 3, 5]);
    }
}

#[cfg(test)]
mod batching_tests {
    use super::*;
    use crate::services::context::test_state::{
        inserted_id_row, sample_page, state_with_database,
    };
    use sea_orm::{DbErr, MockDatabase, MockExecResult, TransactionTrait};
    use std::net::Ipv4Addr;
    use time::OffsetDateTime;

    const IP_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn active_lock() -> PageLockModel {
        PageLockModel {
            page_lock_id: 7,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            expires_at: None,
            from_wikidot: false,
            lock_type: PageLockType::PermissionOnly,
            page_id: 10,
            user_id: SYSTEM_USER_ID,
            reason: String::new(),
            allowed_role_ids: Vec::new(),
        }
    }

    fn whitelisted(user_id: i64) -> page_lock_whitelist::Model {
        page_lock_whitelist::Model {
            page_lock_whitelist_id: user_id,
            page_lock_id: 7,
            user_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[tokio::test]
    async fn whitelist_users_are_checked_and_added_with_one_statement_each() {
        let done = MockExecResult {
            last_insert_id: 0,
            rows_affected: 1,
        };
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([[active_lock()]])
            .append_query_results(
                [[3_i64, 4, 5].map(|id| inserted_id_row("user_id", id))],
            )
            .append_query_results([[whitelisted(3)]])
            .append_query_results([[inserted_id_row("event_id", 1)]])
            .append_query_results([[sample_page()]])
            .append_query_results([[active_lock()]])
            .append_query_results([Vec::<page_lock_whitelist::Model>::new()])
            .append_query_results([[inserted_id_row("event_id", 2)]])
            .append_exec_results([done.clone(), done.clone(), done])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        for users in [vec![5, 3, 4, 5], Vec::new()] {
            let expected = users.iter().copied().collect::<BTreeSet<_>>();
            let saved = PageLockService::set_whitelist(
                &ctx,
                1,
                SYSTEM_USER_ID,
                Reference::Id(10),
                users,
                IP_ADDRESS,
            )
            .await
            .unwrap();
            assert_eq!(saved, expected.into_iter().collect::<Vec<_>>());
        }
        drop(ctx);
        drop(transaction);

        let statements = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        let inserts = statements
            .iter()
            .filter(|sql| sql.contains("INSERT INTO page_lock_whitelist"))
            .collect::<Vec<_>>();
        assert_eq!(inserts.len(), 1, "{statements:?}");
        assert!(inserts[0].contains("ARRAY [4,5]"), "{}", inserts[0]);
        assert_eq!(
            statements
                .iter()
                .filter(|sql| sql.contains("\"known_user\""))
                .count(),
            1,
        );
    }

    #[tokio::test]
    async fn whitelist_reports_the_lowest_unknown_user() {
        let done = MockExecResult {
            last_insert_id: 0,
            rows_affected: 1,
        };
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([[active_lock()]])
            .append_query_results([[inserted_id_row("user_id", 3)]])
            .append_query_results([[sample_page()]])
            .append_query_results([[active_lock()]])
            .append_query_errors([DbErr::Custom("user query failed".to_owned())])
            .append_exec_results([done.clone(), done])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let set_whitelist = || {
            PageLockService::set_whitelist(
                &ctx,
                1,
                SYSTEM_USER_ID,
                Reference::Id(10),
                vec![9, 8, 3],
                IP_ADDRESS,
            )
        };

        let error = set_whitelist()
            .await
            .expect_err("users 8 and 9 are unknown");
        assert_eq!(error.error_type, ErrorType::UserNotFound);
        assert!(error.to_string().contains("user ID 8"), "{error}");
        let error = set_whitelist()
            .await
            .expect_err("a failed user query should be reported");
        assert_eq!(error.error_type, ErrorType::PageLock);
    }

    #[tokio::test]
    async fn pages_with_active_lock_are_found_with_one_query() {
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[10_i64, 12].map(|id| inserted_id_row("page_id", id))])
            .append_query_errors([DbErr::Custom("lock query failed".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let locked = PageLockService::pages_with_active_lock(&ctx, &[10, 11, 12])
            .await
            .unwrap();
        assert_eq!(locked, HashSet::from([10, 12]));
        let error = PageLockService::pages_with_active_lock(&ctx, &[10])
            .await
            .expect_err("a failed lock query should be reported");
        assert_eq!(error.error_type, ErrorType::PageLock);
    }
}
