/*
 * services/user/service/auth.rs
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

use super::super::structs::{
    AdminResetPasswordOutcome, PasswordChangeOutcome, UpdateUserBody,
};
use super::UserService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::user::{self, Entity as WikijumpUser, Model as WikijumpUserModel};
use crate::services::ServiceContext;
use crate::services::{PasswordService, SessionService};
use crate::types::{Maybe, Reference};
use crate::utils::now;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ActiveValue, ColumnTrait, Condition, EntityTrait, ExprTrait,
    QueryFilter, Set,
};
use std::net::IpAddr;

impl UserService {
    pub async fn change_password(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        current_password: &str,
        session_token: &str,
        new_password: String,
        ip_address: IpAddr,
    ) -> Result<PasswordChangeOutcome> {
        PasswordService::validate_account_password_with_config(
            ctx.config(),
            &new_password,
        )?;

        let user = Self::get_real_for_update(ctx, Reference::Id(user_id))
            .await
            .or_raise(|| Error::new("failed to change the password", ErrorType::User))?;

        if !PasswordService::matches_stored_hash(current_password, &user.password).await?
        {
            bail!(Error::new(
                "the current password does not match the locked account row",
                ErrorType::InvalidAuthentication,
            ));
        }

        if PasswordService::matches_stored_hash(&new_password, &user.password).await? {
            return Ok(PasswordChangeOutcome {
                password_changed: false,
                other_sessions_revoked: 0,
            });
        }

        Self::update(
            ctx,
            Reference::Id(user_id),
            ip_address,
            UpdateUserBody {
                password: Maybe::Set(new_password),
                ..Default::default()
            },
        )
        .await
        .or_raise(|| Error::new("failed to change the password", ErrorType::User))?;

        let other_sessions_revoked =
            SessionService::invalidate_others(ctx, session_token, user_id)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to revoke the account's other sessions",
                        ErrorType::User,
                    )
                })?;

        Ok(PasswordChangeOutcome {
            password_changed: true,
            other_sessions_revoked,
        })
    }

    pub fn require_platform_admin_actor(actor_user_id: i64) -> Result<()> {
        if actor_user_id != crate::constants::ADMIN_USER_ID {
            bail!(Error::new(
                "resetting another user's password requires platform administrator privileges",
                ErrorType::PermissionDenied,
            ));
        }
        Ok(())
    }

    /// Allows a platform administrator (not a site-level admin) to reset
    /// another user's password when the user cannot complete self-service
    /// recovery, revoking all active sessions for that account.
    pub async fn admin_reset_password(
        ctx: &ServiceContext<'_>,
        actor_user_id: i64,
        target_user: Reference<'_>,
        new_password: String,
        ip_address: IpAddr,
    ) -> Result<AdminResetPasswordOutcome> {
        Self::require_platform_admin_actor(actor_user_id)?;
        PasswordService::validate_account_password_with_config(
            ctx.config(),
            &new_password,
        )?;

        let make_error = || {
            Error::new(
                "failed to reset user password as platform administrator",
                ErrorType::User,
            )
        };

        let user = Self::get_real_for_update(ctx, target_user)
            .await
            .or_raise(make_error)?;

        Self::update(
            ctx,
            Reference::Id(user.user_id),
            ip_address,
            UpdateUserBody {
                password: Maybe::Set(new_password),
                ..Default::default()
            },
        )
        .await
        .or_raise(make_error)?;

        let sessions_revoked = SessionService::invalidate_all(ctx, user.user_id)
            .await
            .or_raise(make_error)?;

        Ok(AdminResetPasswordOutcome {
            user_id: user.user_id,
            sessions_revoked,
        })
    }

    pub async fn set_mfa_secrets(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        multi_factor_secret: ActiveValue<Option<String>>,
        multi_factor_recovery_codes: ActiveValue<Option<Vec<String>>>,
    ) -> Result<()> {
        info!("Setting MFA secret fields for user ID {user_id}");

        let txn = ctx.transaction();
        let model = user::ActiveModel {
            multi_factor_secret,
            multi_factor_recovery_codes,
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        WikijumpUser::update_many()
            .set(model)
            .col_expr(
                user::Column::Revision,
                Expr::col(user::Column::Revision).add(1),
            )
            .filter(user::Column::UserId.eq(user_id))
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to set MFA secrets for user ID {}", user_id),
                    ErrorType::UserMfa,
                )
            })?;

        Ok(())
    }

    pub async fn set_mfa_secrets_if_unset(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        multi_factor_secret: Option<String>,
        multi_factor_recovery_codes: Option<Vec<String>>,
    ) -> Result<bool> {
        info!("Conditionally setting MFA secret fields for user ID {user_id}");

        let txn = ctx.transaction();
        let model = user::ActiveModel {
            multi_factor_secret: Set(multi_factor_secret),
            multi_factor_recovery_codes: Set(multi_factor_recovery_codes),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        let rows_affected = WikijumpUser::update_many()
            .set(model)
            .col_expr(
                user::Column::Revision,
                Expr::col(user::Column::Revision).add(1),
            )
            .filter(user::Column::UserId.eq(user_id))
            .filter(user::Column::MultiFactorSecret.is_null())
            .filter(user::Column::MultiFactorRecoveryCodes.is_null())
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to set MFA secrets for user ID {}", user_id),
                    ErrorType::UserMfa,
                )
            })?
            .rows_affected;

        Ok(rows_affected > 0)
    }

    pub async fn set_mfa_last_totp_step(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        multi_factor_last_totp_step: ActiveValue<Option<i64>>,
    ) -> Result<()> {
        info!("Setting MFA last TOTP step for user ID {user_id}");

        let txn = ctx.transaction();
        let model = user::ActiveModel {
            multi_factor_last_totp_step,
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        WikijumpUser::update_many()
            .set(model)
            .col_expr(
                user::Column::Revision,
                Expr::col(user::Column::Revision).add(1),
            )
            .filter(user::Column::UserId.eq(user_id))
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to set MFA last TOTP step for user ID {}", user_id),
                    ErrorType::UserMfa,
                )
            })?;

        Ok(())
    }

    pub async fn advance_mfa_last_totp_step(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        step: i64,
    ) -> Result<bool> {
        info!("Advancing MFA last TOTP step for user ID {user_id}");

        let txn = ctx.transaction();
        let model = user::ActiveModel {
            multi_factor_last_totp_step: Set(Some(step)),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        let rows_affected = WikijumpUser::update_many()
            .set(model)
            .col_expr(
                user::Column::Revision,
                Expr::col(user::Column::Revision).add(1),
            )
            .filter(user::Column::UserId.eq(user_id))
            .filter(
                Condition::any()
                    .add(user::Column::MultiFactorLastTotpStep.is_null())
                    .add(user::Column::MultiFactorLastTotpStep.lt(step)),
            )
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to advance MFA last TOTP step for user ID {}",
                        user_id
                    ),
                    ErrorType::UserMfa,
                )
            })?
            .rows_affected;

        Ok(rows_affected > 0)
    }

    pub async fn remove_recovery_code(
        ctx: &ServiceContext<'_>,
        user: &WikijumpUserModel,
        recovery_code: &str,
    ) -> Result<()> {
        let txn = ctx.transaction();
        info!("Removing recovery code from user ID {}", user.user_id);

        if let Some(current_codes) = &user.multi_factor_recovery_codes {
            let updated_codes = current_codes
                .iter()
                .filter(|code| code.as_str() != recovery_code)
                .map(String::from)
                .collect::<Vec<_>>();

            let model = user::ActiveModel {
                user_id: Set(user.user_id),
                multi_factor_recovery_codes: Set(Some(updated_codes)),
                updated_at: Set(Some(now())),
                revision: Set(user.revision + 1),
                ..Default::default()
            };
            model.update(txn).await.or_raise(|| {
                Error::new("failed to remove a user recovery code", ErrorType::UserMfa)
            })?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests;
