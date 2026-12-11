/*
 * services/relation/user_block.rs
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

use super::RelationService;
use super::structs::{RelationDirection, RelationObject, RelationReference};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::relation::Model as RelationModel;
use crate::services::audit::AuditEvent;
use crate::services::{AuditService, ServiceContext};
use crate::types::RelationType;
use deepwell_relation_impl_derive::impl_relation;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde::Serialize;
use std::net::IpAddr;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct UserBlockData {
    pub reason: String,
}

impl_relation! {
    name => UserBlock,
    dest => blocked_user: User,
    from => blocking_user: User,
    data => UserBlockData,
    create_fn => private,
}

impl RelationService {
    /// Directly blocks `blocked_user_id` on behalf of `blocking_user_id`.
    pub async fn user_block_set(
        ctx: &ServiceContext<'_>,
        blocking_user_id: i64,
        blocked_user_id: i64,
        reason: String,
        ip_address: IpAddr,
    ) -> Result<()> {
        if blocking_user_id == blocked_user_id {
            bail!(Error::new(
                "users cannot block themselves",
                ErrorType::BadRequest,
            ));
        }
        let trimmed_reason = reason.trim().to_owned();
        let metadata = UserBlockData {
            reason: trimmed_reason.clone(),
        };
        Self::create_user_block_inner(
            ctx,
            CreateUserBlockInner {
                blocked_user: blocked_user_id,
                blocking_user: blocking_user_id,
                metadata: &metadata,
                created_by: blocking_user_id,
            },
        )
        .await?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::UserBlockCreated {
                blocking_user_id,
                blocked_user_id,
                reason: &trimmed_reason,
            },
        )
        .await?;
        Ok(())
    }

    /// Directly unblocks `blocked_user_id` on behalf of `blocking_user_id`.
    pub async fn user_block_remove(
        ctx: &ServiceContext<'_>,
        blocking_user_id: i64,
        blocked_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<bool> {
        let existing = Self::get_optional_user_block(
            ctx,
            GetUserBlock {
                blocked_user: blocked_user_id,
                blocking_user: blocking_user_id,
            },
        )
        .await?;
        if existing.is_none() {
            return Ok(false);
        }
        Self::remove_user_block(
            ctx,
            RemoveUserBlock {
                blocked_user: blocked_user_id,
                blocking_user: blocking_user_id,
                removed_by: blocking_user_id,
            },
        )
        .await?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::UserBlockRemoved {
                blocking_user_id,
                blocked_user_id,
            },
        )
        .await?;
        Ok(true)
    }

    /// Returns whether `blocking_user_id` has blocked `target_user_id` (and whether the reverse holds).
    pub async fn user_block_status(
        ctx: &ServiceContext<'_>,
        blocking_user_id: i64,
        target_user_id: i64,
    ) -> Result<(bool, bool)> {
        let blocked_by_me = Self::user_block_exists(
            ctx,
            GetUserBlock {
                blocked_user: target_user_id,
                blocking_user: blocking_user_id,
            },
        )
        .await?;
        let blocked_by_them = Self::user_block_exists(
            ctx,
            GetUserBlock {
                blocked_user: blocking_user_id,
                blocking_user: target_user_id,
            },
        )
        .await?;
        Ok((blocked_by_me, blocked_by_them))
    }

    /// Lists all active user IDs currently blocked by `blocking_user_id`.
    pub async fn user_block_list_ids(
        ctx: &ServiceContext<'_>,
        blocking_user_id: i64,
    ) -> Result<Vec<i64>> {
        let txn = ctx.transaction();
        let rows = crate::models::relation::Entity::find()
            .filter(
                crate::models::relation::Column::RelationType.eq(RelationType::UserBlock),
            )
            .filter(crate::models::relation::Column::FromId.eq(blocking_user_id))
            .filter(crate::models::relation::Column::DeletedAt.is_null())
            .filter(crate::models::relation::Column::OverwrittenAt.is_null())
            .order_by_desc(crate::models::relation::Column::CreatedAt)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to list blocked users", ErrorType::DatabaseQuery)
            })?;
        Ok(rows.into_iter().map(|r| r.dest_id).collect())
    }

    pub async fn create_user_block(
        ctx: &ServiceContext<'_>,
        input: CreateUserBlock,
    ) -> Result<RelationModel> {
        let blocked_user = input.blocked_user;
        let blocking_user = input.blocking_user;
        let actor_user_id = input.created_by;
        Self::create_user_block_inner(
            ctx,
            CreateUserBlockInner {
                blocked_user,
                blocking_user,
                created_by: actor_user_id,
                metadata: &input.metadata,
            },
        )
        .await?;
        Self::sever_social_relations_between(
            ctx,
            blocking_user,
            blocked_user,
            actor_user_id,
        )
        .await?;
        Self::get_user_block(
            ctx,
            GetUserBlock {
                blocked_user,
                blocking_user,
            },
        )
        .await
    }

    pub async fn sever_social_relations_between(
        ctx: &ServiceContext<'_>,
        user_id_1: i64,
        user_id_2: i64,
        removed_by: i64,
    ) -> Result<usize> {
        let mut removed = 0usize;
        for relation_type in [
            RelationType::UserContact,
            RelationType::UserContactRequest,
            RelationType::UserFollow,
        ] {
            for (dest, from) in [(user_id_1, user_id_2), (user_id_2, user_id_1)] {
                let reference = RelationReference::Relationship {
                    relation_type,
                    dest: RelationObject::User(dest),
                    from: RelationObject::User(from),
                };
                if Self::exists(ctx, reference).await? {
                    Self::remove(ctx, reference, removed_by).await?;
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }

    pub async fn check_user_block(
        ctx: &ServiceContext<'_>,
        user_id_1: i64,
        user_id_2: i64,
        action: &str,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to check for user block between user ID {} ↔ user ID {}, cannot {}",
                    user_id_1, user_id_2, action,
                ),
                ErrorType::UserBlockRelation,
            )
        };

        macro_rules! obj {
            ($first:expr, $second:expr $(,)?) => {
                GetUserBlock {
                    blocked_user: $first,
                    blocking_user: $second,
                }
            };
        }

        macro_rules! check_user_block_exists {
            ($first:expr, $second:expr $(,)?) => {
                Self::user_block_exists(ctx, obj!($first, $second))
                    .await
                    .or_raise(make_error)?
            };
        }

        if check_user_block_exists!(user_id_1, user_id_2)
            || check_user_block_exists!(user_id_2, user_id_1)
        {
            error!(
                "User ID {user_id_1} cannot {action} user ID {user_id_2} because there is a block"
            );
            bail!(Error::new(
                format!(
                    "cannot {} because there is a block between user ID {} ↔ user ID {}",
                    action, user_id_1, user_id_2,
                ),
                ErrorType::UserBlockedUser,
            ));
        }

        Ok(())
    }
}
