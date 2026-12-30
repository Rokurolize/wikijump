/*
 * services/user/service/moderation.rs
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

use super::validation::{is_protected_from_platform_ban, normalize_platform_ban_reason};
use super::{DISABLED_PASSWORD_HASH, UserService};
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::user::{self, Entity as WikijumpUser, Model as WikijumpUserModel};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::{AliasService, SessionService};
use crate::types::Reference;
use crate::types::{AliasType, UserType};
use crate::utils::now;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, ExprTrait, QueryFilter, Set,
};
use std::net::IpAddr;

impl UserService {
    pub async fn delete(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
        deleting_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<WikijumpUserModel> {
        let txn = ctx.transaction();

        let user = Self::get_real(ctx, reference)
            .await
            .or_raise(|| Error::new("failed to delete user", ErrorType::User))?;

        info!("Deleting user with ID {}", user.user_id);

        let make_error = || {
            Error::new(
                format!(
                    "failed to delete user '{}' (ID {})",
                    user.slug, user.user_id,
                ),
                ErrorType::User,
            )
        };

        AliasService::remove_all(ctx, AliasType::User, user.user_id)
            .await
            .or_raise(make_error)?;

        let deletion = WikijumpUser::update_many()
            .col_expr(user::Column::DeletedAt, Expr::value(Some(now())))
            .col_expr(
                user::Column::Revision,
                Expr::col(user::Column::Revision).add(1),
            )
            .filter(
                Condition::all()
                    .add(user::Column::UserId.eq(user.user_id))
                    .add(user::Column::DeletedAt.is_null()),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?;

        match deletion.rows_affected {
            0 => {}
            1 => {
                AuditService::log(
                    ctx,
                    ip_address,
                    AuditEvent::UserDelete {
                        user_id: user.user_id,
                        deleting_user_id,
                    },
                )
                .await
                .or_raise(make_error)?;
                Self::invalidate_avatar_cache(ctx, user.user_id)
                    .await
                    .or_raise(make_error)?;
            }
            rows_affected => {
                return Err(Error::new(
                    format!(
                        "user deletion updated {rows_affected} rows for user ID {}",
                        user.user_id,
                    ),
                    ErrorType::User,
                )
                .into());
            }
        }

        Self::get_real(ctx, Reference::Id(user.user_id))
            .await
            .or_raise(make_error)
    }

    pub async fn convert_to_memorial(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<WikijumpUserModel> {
        let user = Self::get_real(ctx, reference).await.or_raise(|| {
            Error::new(
                "failed to load user for memorial conversion",
                ErrorType::User,
            )
        })?;
        if user.deleted_at.is_some() {
            bail!(Error::new(
                "cannot convert a deleted user into a memorial account",
                ErrorType::BadRequest,
            ));
        }
        if user.user_type != UserType::Regular {
            bail!(Error::new(
                format!(
                    "only regular users can be converted to memorial accounts (found {:?})",
                    user.user_type,
                ),
                ErrorType::UserWrongType,
            ));
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to convert user ID {} to memorial account",
                    user.user_id
                ),
                ErrorType::User,
            )
        };

        SessionService::invalidate_all(ctx, user.user_id)
            .await
            .or_raise(make_error)?;

        let model = user::ActiveModel {
            user_id: Set(user.user_id),
            user_type: Set(UserType::Memorial),
            password: Set(str!(DISABLED_PASSWORD_HASH)),
            updated_at: Set(Some(now())),
            revision: Set(user.revision + 1),
            ..Default::default()
        };
        let updated = model.update(ctx.transaction()).await.or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::UserConvertMemorial {
                user_id: user.user_id,
                actor_user_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(updated)
    }

    pub async fn set_platform_ban(
        ctx: &ServiceContext<'_>,
        input: super::super::structs::SetPlatformBan,
    ) -> Result<WikijumpUserModel> {
        use crate::constants::ADMIN_USER_ID;

        if input.actor_user_id != ADMIN_USER_ID {
            bail!(Error::new(
                "only platform administrators may update platform ban status",
                ErrorType::PermissionDenied,
            ));
        }
        if is_protected_from_platform_ban(input.user_id) {
            bail!(Error::new(
                "system and administrator accounts cannot be platform-banned",
                ErrorType::PermissionDenied,
            ));
        }

        let reason = if input.banned {
            normalize_platform_ban_reason(input.reason.as_deref())?
        } else {
            None
        };

        let make_error = || {
            Error::new(
                format!(
                    "failed to update platform ban status for user ID {}",
                    input.user_id
                ),
                ErrorType::User,
            )
        };

        let txn = ctx.transaction();
        let existing = WikijumpUser::find_by_id(input.user_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_raise(|| {
                Error::new(
                    format!("user ID {} not found", input.user_id),
                    ErrorType::UserNotFound,
                )
            })?;

        let next_revision = existing.revision + 1;
        let mut model = sea_orm::IntoActiveModel::into_active_model(existing);
        if input.banned {
            model.platform_banned_at = Set(Some(now()));
            model.platform_ban_reason = Set(reason.clone());
            model.platform_banned_by = Set(Some(input.actor_user_id));
        } else {
            model.platform_banned_at = Set(None);
            model.platform_ban_reason = Set(None);
            model.platform_banned_by = Set(None);
        }
        model.updated_at = Set(Some(now()));
        model.revision = Set(next_revision);

        let updated = model.update(txn).await.or_raise(make_error)?;

        if input.banned {
            SessionService::invalidate_all(ctx, input.user_id)
                .await
                .or_raise(make_error)?;
        }

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::UserPlatformBanUpdate {
                user_id: input.user_id,
                actor_user_id: input.actor_user_id,
                banned: input.banned,
                reason: reason.as_deref(),
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(updated)
    }
}

#[cfg(test)]
mod tests {
    use super::UserService;
    use crate::services::ServiceContext;
    use crate::services::context::test_state::{
        inserted_id_row, sample_user, state_with_redis_reply,
    };
    use crate::types::Reference;
    use sea_orm::{DbBackend, MockDatabase, MockExecResult, TransactionTrait};
    use std::net::{IpAddr, Ipv4Addr};
    use time::OffsetDateTime;

    #[tokio::test]
    async fn delete_invalidates_the_cached_avatar() {
        let deleted = sample_user(42);
        let deleted = crate::models::user::Model {
            deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..deleted
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_user(42)]])
            .append_query_results([vec![inserted_id_row("event_id", 1)]])
            .append_query_results([[deleted]])
            .append_exec_results([
                MockExecResult {
                    last_insert_id: 0,
                    rows_affected: 0,
                },
                MockExecResult {
                    last_insert_id: 0,
                    rows_affected: 1,
                },
            ])
            .into_connection();
        let state = state_with_redis_reply(database.clone(), b":1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let user = UserService::delete(
            &ctx,
            Reference::Id(42),
            7,
            IpAddr::V4(Ipv4Addr::LOCALHOST),
        )
        .await
        .unwrap();
        assert_eq!(user.user_id, 42);
        assert!(user.deleted_at.is_some());
    }
}
