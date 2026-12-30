/*
 * services/user/service/lookup.rs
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

use super::super::structs::User;
use super::UserService;
use super::validation::nfkc_email_eq;
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::user::{self, Entity as WikijumpUser, Model as WikijumpUserModel};
use crate::models::wikidot_user::{self, Entity as WikidotUser};
use crate::services::AliasService;
use crate::services::ServiceContext;
use crate::types::Reference;
use crate::types::{AliasType, UserType};
use pastey::paste;
use redis::AsyncCommands;
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QuerySelect};
use std::collections::{BTreeMap, BTreeSet};

impl UserService {
    pub fn ensure_verified_for_authenticated_session(
        user: &WikijumpUserModel,
    ) -> Result<()> {
        if user.user_type == UserType::Regular && user.email_verified_at.is_none() {
            bail!(Error::new(
                "failed to authenticate user",
                ErrorType::InvalidAuthentication,
            ));
        }

        Ok(())
    }

    pub async fn get_public_identities(
        ctx: &ServiceContext<'_>,
        user_ids: &BTreeSet<i64>,
    ) -> Result<BTreeMap<i64, ftml::data::UserInfo<'static>>> {
        if user_ids.is_empty() {
            return Ok(BTreeMap::new());
        }

        let txn = ctx.transaction();
        let make_error =
            || Error::new("failed to get public user identities", ErrorType::User);
        let wikijump_users = WikijumpUser::find()
            .filter(user::Column::UserId.is_in(user_ids.iter().copied()))
            .all(txn)
            .await
            .or_raise(make_error)?;
        let wikijump_user_ids = wikijump_users
            .iter()
            .map(|user| user.user_id)
            .collect::<BTreeSet<_>>();
        let mut identities = wikijump_users
            .into_iter()
            .filter_map(|user| User::Wikijump(Box::new(user)).into_public_identity())
            .map(|identity| (identity.user_id, identity))
            .collect::<BTreeMap<_, _>>();

        let wikidot_ids = user_ids
            .iter()
            .filter(|user_id| !wikijump_user_ids.contains(user_id))
            .filter_map(|user_id| i32::try_from(*user_id).ok())
            .collect::<BTreeSet<_>>();
        if wikidot_ids.is_empty() {
            return Ok(identities);
        }
        let wikidot_users = WikidotUser::find()
            .filter(wikidot_user::Column::UserId.is_in(wikidot_ids))
            .all(txn)
            .await
            .or_raise(make_error)?;
        identities.extend(
            wikidot_users
                .into_iter()
                .filter_map(|user| User::Wikidot(Box::new(user)).into_public_identity())
                .map(|identity| (identity.user_id, identity)),
        );
        Ok(identities)
    }

    pub async fn get_public_identities_or_tombstones(
        ctx: &ServiceContext<'_>,
        user_ids: &BTreeSet<i64>,
    ) -> Result<BTreeMap<i64, Option<ftml::data::UserInfo<'static>>>> {
        let identities = Self::get_public_identities(ctx, user_ids).await?;
        let missing_ids = user_ids
            .iter()
            .copied()
            .filter(|user_id| !identities.contains_key(user_id))
            .collect::<BTreeSet<_>>();
        if missing_ids.is_empty() {
            return Ok(identities
                .into_iter()
                .map(|(user_id, identity)| (user_id, Some(identity)))
                .collect());
        }

        let txn = ctx.transaction();
        let make_error =
            || Error::new("failed to get deleted user identities", ErrorType::User);
        let mut deleted = BTreeSet::new();
        let wikijump_users = WikijumpUser::find()
            .filter(user::Column::UserId.is_in(missing_ids.iter().copied()))
            .filter(user::Column::DeletedAt.is_not_null())
            .all(txn)
            .await
            .or_raise(make_error)?;
        deleted.extend(wikijump_users.iter().map(|user| user.user_id));

        let wikidot_ids = missing_ids
            .iter()
            .filter_map(|user_id| i32::try_from(*user_id).ok())
            .collect::<Vec<_>>();
        if !wikidot_ids.is_empty() {
            let wikidot_users = WikidotUser::find()
                .filter(wikidot_user::Column::UserId.is_in(wikidot_ids))
                .filter(wikidot_user::Column::IsDeleted.eq(true))
                .all(txn)
                .await
                .or_raise(make_error)?;
            deleted.extend(wikidot_users.iter().map(|user| i64::from(user.user_id)));
        }

        let mut resolved = identities
            .into_iter()
            .map(|(user_id, identity)| (user_id, Some(identity)))
            .collect::<BTreeMap<_, _>>();
        for user_id in missing_ids {
            if deleted.contains(&user_id) {
                resolved.insert(user_id, None);
            }
        }
        Ok(resolved)
    }

    pub async fn invalidate_avatar_cache(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<()> {
        Self::invalidate_avatar_caches(ctx, &[user_id]).await
    }

    /// Drop WWS's cached avatar hash for every listed user in one DEL, so
    /// no avatar update or removal path leaves a stale hash behind for an
    /// old If-None-Match to draw a 304 against until the cache TTL.
    pub async fn invalidate_avatar_caches(
        ctx: &ServiceContext<'_>,
        user_ids: &[i64],
    ) -> Result<()> {
        if user_ids.is_empty() {
            return Ok(());
        }
        let keys = user_ids
            .iter()
            .map(|user_id| format!("user_avatar:{user_id}"))
            .collect::<Vec<_>>();
        let mut redis = ctx.redis();
        let _: usize = redis.del(keys).await.or_raise(|| {
            Error::new(
                format!(
                    "failed to invalidate cached avatars for {} users",
                    user_ids.len(),
                ),
                ErrorType::RedisQuery,
            )
        })?;
        Ok(())
    }

    #[inline]
    pub async fn exists(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<bool> {
        Self::get_optional(ctx, reference)
            .await
            .map(|user| user.is_some())
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<Option<User>> {
        let txn = ctx.transaction();
        let make_error = || Error::new("failed to get user", ErrorType::User);
        let reference = Self::resolve_user_reference(ctx, reference).await?;
        let wikijump_user = Self::get_real_optional_resolved(ctx, &reference).await?;

        if let Some(user) = wikijump_user {
            if matches!(user.user_type, UserType::Regular | UserType::Bot) {
                debug!("Found Wikijump user");
                return Ok(Some(User::Wikijump(Box::new(user))));
            }

            if let Reference::Slug(slug) = &reference {
                let mut wikidot_users = WikidotUser::find()
                    .filter(
                        Condition::all()
                            .add(wikidot_user::Column::Slug.eq(slug.as_ref()))
                            .add(wikidot_user::Column::IsDeleted.eq(false)),
                    )
                    .limit(2)
                    .all(txn)
                    .await
                    .or_raise(make_error)?;
                let wikidot_user = match wikidot_users.len() {
                    0 => None,
                    1 => wikidot_users.pop(),
                    _ => {
                        error!(
                            "Multiple non-deleted Wikidot users share a slug, refusing ambiguous resolution"
                        );
                        return Err(make_error().into());
                    }
                };
                if wikidot_user.is_some() {
                    return Ok(wikidot_user.map(|user| User::Wikidot(Box::new(user))));
                }
            }

            debug!("Found Wikijump user");
            return Ok(Some(User::Wikijump(Box::new(user))));
        }

        fn i64_to_i32(value: i64) -> Option<i32> {
            value.try_into().ok()
        }

        let wikidot_user = match &reference {
            Reference::Id(id) => match i64_to_i32(*id) {
                None => None,

                Some(id) => WikidotUser::find_by_id(id)
                    .filter(wikidot_user::Column::IsDeleted.eq(false))
                    .one(txn)
                    .await
                    .or_raise(make_error)?,
            },

            Reference::Slug(slug) => {
                let mut wikidot_users = WikidotUser::find()
                    .filter(
                        Condition::all()
                            .add(wikidot_user::Column::Slug.eq(slug.as_ref()))
                            .add(wikidot_user::Column::IsDeleted.eq(false)),
                    )
                    .limit(2)
                    .all(txn)
                    .await
                    .or_raise(make_error)?;
                match wikidot_users.len() {
                    0 => None,
                    1 => wikidot_users.pop(),
                    _ => {
                        error!(
                            "Multiple non-deleted Wikidot users share a slug, refusing ambiguous resolution"
                        );
                        return Err(make_error().into());
                    }
                }
            }
        };

        Ok(wikidot_user.map(|user| User::Wikidot(Box::new(user))))
    }

    async fn resolve_user_reference<'a>(
        ctx: &ServiceContext<'_>,
        reference: Reference<'a>,
    ) -> Result<Reference<'a>> {
        let Reference::Slug(slug) = reference else {
            return Ok(reference);
        };
        let make_error = || Error::new("failed to get user", ErrorType::User);
        match AliasService::get_optional(ctx, AliasType::User, &slug)
            .await
            .or_raise(make_error)?
        {
            Some(alias) => Ok(Reference::Id(alias.target_id)),
            None => Ok(Reference::Slug(slug)),
        }
    }

    async fn get_real_optional_resolved(
        ctx: &ServiceContext<'_>,
        reference: &Reference<'_>,
    ) -> Result<Option<WikijumpUserModel>> {
        let txn = ctx.transaction();
        let make_error = || Error::new("failed to get user", ErrorType::User);
        match reference {
            Reference::Id(id) => WikijumpUser::find_by_id(*id)
                .one(txn)
                .await
                .or_raise(make_error),
            Reference::Slug(slug) => WikijumpUser::find()
                .filter(
                    Condition::all()
                        .add(user::Column::Slug.eq(slug.as_ref()))
                        .add(user::Column::DeletedAt.is_null()),
                )
                .one(txn)
                .await
                .or_raise(make_error),
        }
    }

    pub(super) async fn get_real_for_update(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<WikijumpUserModel> {
        let reference = Self::resolve_user_reference(ctx, reference).await?;
        let txn = ctx.transaction();
        let make_error = || Error::new("failed to lock user for update", ErrorType::User);
        let user = match reference {
            Reference::Id(id) => WikijumpUser::find_by_id(id)
                .lock_exclusive()
                .one(txn)
                .await
                .or_raise(make_error)?,
            Reference::Slug(slug) => WikijumpUser::find()
                .filter(
                    Condition::all()
                        .add(user::Column::Slug.eq(slug.as_ref()))
                        .add(user::Column::DeletedAt.is_null()),
                )
                .lock_exclusive()
                .one(txn)
                .await
                .or_raise(make_error)?,
        };

        user.ok_or_raise(|| Error::new("user does not exist", ErrorType::UserNotFound))
    }

    #[inline]
    pub async fn get(ctx: &ServiceContext<'_>, reference: Reference<'_>) -> Result<User> {
        find_or_error!(Self::get_optional(ctx, reference), "user", User)
    }

    #[inline]
    pub async fn get_real_optional(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<Option<WikijumpUserModel>> {
        let reference = Self::resolve_user_reference(ctx, reference).await?;
        Self::get_real_optional_resolved(ctx, &reference).await
    }

    pub async fn get_real_optional_by_email(
        ctx: &ServiceContext<'_>,
        email: &str,
    ) -> Result<Option<WikijumpUserModel>> {
        WikijumpUser::find()
            .filter(
                Condition::all()
                    .add(user::Column::Email.eq(email))
                    .add(user::Column::UserType.eq(UserType::Regular))
                    .add(user::Column::DeletedAt.is_null()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to look up user by email", ErrorType::User))
    }

    pub async fn get_real_email_claimants(
        ctx: &ServiceContext<'_>,
        email: &str,
    ) -> Result<Vec<WikijumpUserModel>> {
        WikijumpUser::find()
            .filter(
                Condition::all()
                    .add(nfkc_email_eq(email))
                    .add(user::Column::UserType.eq(UserType::Regular))
                    .add(user::Column::DeletedAt.is_null()),
            )
            .all(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to look up users by email", ErrorType::User))
    }

    #[inline]
    pub async fn get_real(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<WikijumpUserModel> {
        find_or_error!(Self::get_real_optional(ctx, reference), "user", User)
    }

    pub(crate) async fn verified_email_owner_exists(
        ctx: &ServiceContext<'_>,
        email: &str,
        exclude_user_id: Option<i64>,
    ) -> Result<bool> {
        let mut condition = Condition::all()
            .add(nfkc_email_eq(email))
            .add(user::Column::UserType.eq(UserType::Regular))
            .add(user::Column::EmailVerifiedAt.is_not_null())
            .add(user::Column::DeletedAt.is_null());

        if let Some(user_id) = exclude_user_id {
            condition = condition.add(user::Column::UserId.ne(user_id));
        }

        WikijumpUser::find()
            .filter(condition)
            .one(ctx.transaction())
            .await
            .map(|user| user.is_some())
            .or_raise(|| {
                Error::new("failed to check verified email ownership", ErrorType::User)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::UserService;
    use crate::services::ServiceContext;
    use crate::services::context::test_state::state_with_redis_reply;
    use sea_orm::{DbBackend, MockDatabase, TransactionTrait};

    #[tokio::test]
    async fn invalidate_avatar_caches_dels_every_listed_user() {
        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_redis_reply(database.clone(), b":2\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        UserService::invalidate_avatar_caches(&ctx, &[7, 8])
            .await
            .unwrap();
        UserService::invalidate_avatar_cache(&ctx, 7).await.unwrap();
    }

    #[tokio::test]
    async fn invalidate_avatar_caches_with_no_users_touches_nothing() {
        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_redis_reply(database.clone(), b":0\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        UserService::invalidate_avatar_caches(&ctx, &[])
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn invalidate_avatar_caches_reports_redis_failures() {
        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_redis_reply(database.clone(), b"$3\r\nfoo\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            UserService::invalidate_avatar_caches(&ctx, &[7])
                .await
                .is_err()
        );
    }
}
