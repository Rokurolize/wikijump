/*
 * services/user/service/rename.rs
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

use super::UserService;
use super::validation::{
    NameChangeAllowance, check_user_name, evaluate_name_change_allowance, get_user_slug,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::user::{self, Entity as WikijumpUser, Model as WikijumpUserModel};
use crate::services::ServiceContext;
use crate::services::alias::CreateAlias;
use crate::services::audit::ObjectScope;
use crate::services::filter::FilterFlag;
use crate::services::{AliasService, SiteUsernameRuleService};
use crate::types::AliasType;
use crate::utils::now;
use sea_orm::{ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, Set};
use std::cmp;
use std::net::IpAddr;

impl UserService {
    pub(super) async fn update_name(
        ctx: &ServiceContext<'_>,
        new_name: String,
        user: &WikijumpUserModel,
        model: &mut user::ActiveModel,
        should_check_filter: bool,
        ip_address: IpAddr,
        override_requested: bool,
    ) -> Result<Vec<FilterFlag>> {
        let new_slug = get_user_slug(&new_name, user.user_type);
        let old_slug = &user.slug;

        check_user_name(ctx.config(), &new_slug, &new_name)?;

        let make_error = || {
            Error::new(
                format!("failed to update name '{}' -> '{}'", old_slug, new_slug),
                ErrorType::User,
            )
        };

        let filter_flags = if should_check_filter || override_requested {
            Self::run_name_filter(
                ctx,
                &new_name,
                &new_slug,
                ObjectScope::User(user.user_id),
                ip_address,
                override_requested,
            )
            .await
            .or_raise(make_error)?
        } else {
            Vec::new()
        };

        if new_slug == user.slug {
            debug!("User slug is the same, rename is free");

            if new_name != user.name {
                super::super::UsernameHistoryService::record_change(
                    ctx,
                    user.user_id,
                    &user.name,
                    old_slug,
                    &new_name,
                    &new_slug,
                    user.user_id,
                )
                .await
                .or_raise(make_error)?;
            }

            model.name = Set(new_name);
            return Ok(filter_flags);
        }

        let slug_owner = WikijumpUser::find()
            .filter(
                Condition::all()
                    .add(user::Column::Slug.eq(new_slug.as_str()))
                    .add(user::Column::DeletedAt.is_null())
                    .add(user::Column::UserId.ne(user.user_id)),
            )
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;

        if slug_owner.is_some() {
            error!("User slug '{new_slug}' is held by another user, cannot rename");
            bail!(Error::new(
                format!(
                    "cannot rename user, another user already has the slug '{new_slug}'"
                ),
                ErrorType::UserExists,
            ));
        }

        Self::check_slug_confusable(ctx, &new_slug, Some(user.user_id))
            .await
            .or_raise(make_error)?;

        if let Some(alias) = AliasService::get_optional(ctx, AliasType::User, &new_slug)
            .await
            .or_raise(make_error)?
        {
            if alias.target_id != user.user_id {
                error!(
                    "User slug '{new_slug}' is a past alias of another user, cannot rename"
                );
                bail!(Error::new(
                    format!(
                        "cannot rename user, the slug '{new_slug}' is a past name of another user"
                    ),
                    ErrorType::UserExists,
                ));
            }

            debug!("User slug is a past alias, rename is free");

            AliasService::swap(ctx, alias, old_slug, user.user_id)
                .await
                .or_raise(make_error)?;

            super::super::UsernameHistoryService::record_change(
                ctx,
                user.user_id,
                &user.name,
                old_slug,
                &new_name,
                &new_slug,
                user.user_id,
            )
            .await
            .or_raise(make_error)?;

            model.name = Set(new_name);
            model.slug = Set(new_slug);
            model.last_renamed_at = Set(Some(now()));

            return Ok(filter_flags);
        }

        let current_time = now();
        let cooldown = ctx
            .config()
            .name_change_cooldown
            .or(ctx.config().refill_name_change);
        match evaluate_name_change_allowance(
            user.name_changes_left,
            user.last_renamed_at,
            user.last_name_change_added_at,
            cooldown,
            current_time,
        ) {
            NameChangeAllowance::AllowedByToken => {
                debug!(
                    "Creating user alias for '{old_slug}' -> '{new_slug}', deducting name change"
                );
                model.name_changes_left = Set(user.name_changes_left - 1);
            }
            NameChangeAllowance::AllowedByCooldown => {
                debug!(
                    "Creating user alias for '{old_slug}' -> '{new_slug}' after name-change cooldown elapsed"
                );
                model.last_name_change_added_at = Set(current_time);
            }
            NameChangeAllowance::OnCooldown { next_available_at } => {
                error!(
                    "User ID {} is on name-change cooldown until {}",
                    user.user_id, next_available_at
                );
                bail!(Error::new(
                    format!(
                        "failed to rename user, user '{}' (ID {}) must wait until {} before changing name again",
                        user.slug, user.user_id, next_available_at,
                    ),
                    ErrorType::InsufficientNameChanges,
                ));
            }
            NameChangeAllowance::Exhausted => {
                error!("User ID {} has no remaining name changes", user.user_id);
                bail!(Error::new(
                    format!(
                        "failed to rename user, user '{}' (ID {}) has no remaining name changes",
                        user.slug, user.user_id,
                    ),
                    ErrorType::InsufficientNameChanges,
                ));
            }
        }

        SiteUsernameRuleService::check_username_for_user_sites(
            ctx,
            user.user_id,
            &new_name,
            &new_slug,
        )
        .await
        .or_raise(make_error)?;

        model.last_renamed_at = Set(Some(current_time));
        model.name = Set(new_name.clone());
        model.slug = Set(new_slug.clone());
        model.last_renamed_at = Set(Some(now()));

        super::super::UsernameHistoryService::record_change(
            ctx,
            user.user_id,
            &user.name,
            old_slug,
            &new_name,
            &new_slug,
            user.user_id,
        )
        .await
        .or_raise(make_error)?;

        AliasService::create_for_pending_target_rename(
            ctx,
            CreateAlias {
                slug: str!(old_slug),
                alias_type: AliasType::User,
                target_id: user.user_id,
                created_by: user.user_id,
                bypass_filter: !should_check_filter,
                ip_address,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(filter_flags)
    }

    pub async fn refresh_name_change_tokens(ctx: &ServiceContext<'_>) -> Result<()> {
        info!("Refreshing name change tokens for all users who need one");

        let needs_token_time = match ctx.config().refill_name_change {
            Some(refill_name_change) => now() - refill_name_change,
            None => return Ok(()),
        };

        let make_error = || {
            Error::new(
                "failed to refresh name tokens for all users",
                ErrorType::User,
            )
        };

        let txn = ctx.transaction();
        let max_name_changes = ctx.config().maximum_name_changes;
        let users = WikijumpUser::find()
            .filter(
                Condition::all()
                    .add(user::Column::DeletedAt.is_null())
                    .add(user::Column::NameChangesLeft.lt(max_name_changes))
                    .add(user::Column::LastNameChangeAddedAt.lte(needs_token_time)),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        debug!(
            "Found {} users in need of a name refresh token",
            users.len(),
        );

        for user in users {
            Self::add_name_change_token(ctx, &user)
                .await
                .or_raise(make_error)?;
        }

        Ok(())
    }

    pub async fn add_name_change_token(
        ctx: &ServiceContext<'_>,
        user: &WikijumpUserModel,
    ) -> Result<i16> {
        let txn = ctx.transaction();
        let max_name_changes = ctx.config().maximum_name_changes;
        let name_changes = cmp::min(user.name_changes_left + 1, max_name_changes);
        let current_time = now();
        let model = user::ActiveModel {
            user_id: Set(user.user_id),
            name_changes_left: Set(name_changes),
            last_name_change_added_at: Set(current_time),
            updated_at: Set(Some(current_time)),
            revision: Set(user.revision + 1),
            ..Default::default()
        };

        info!(
            "Adding name change token to user ID {} (was {}, now {}, max {})",
            user.user_id, user.name_changes_left, name_changes, max_name_changes,
        );

        model.update(txn).await.or_raise(|| {
            Error::new(
                format!(
                    "failed to add name change token to user '{}' (ID {}), now {} tokens",
                    user.slug, user.user_id, name_changes,
                ),
                ErrorType::User,
            )
        })?;
        Ok(name_changes)
    }
}

#[cfg(test)]
mod tests;
