/*
 * services/relation/user_custodian.rs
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
use crate::models::user::Model as UserModel;
use crate::services::ServiceContext;
use crate::types::{RelationObjectType, RelationType, UserType};
use deepwell_relation_impl_derive::impl_relation;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use time::OffsetDateTime;

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct UserCustodianMetadata {
    #[serde(default)]
    pub note: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct UserCustodian {
    pub relation_id: i64,
    pub managed_user_id: i64,
    pub custodian_user_id: i64,
    pub created_by: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(flatten)]
    pub metadata: UserCustodianMetadata,
}

impl_relation! {
    name => UserCustodian,
    dest => managed_user_id: User,
    from => custodian_user_id: User,
    data => UserCustodianMetadata,
    create_fn => private_only,
}

/// Resolves the effective active custodians for `target_user_id`.
///
/// If a direct custodian is itself inactive (e.g. memorial or deleted), their
/// own custodians inherit authority transitively, with cycle protection.
pub fn resolve_effective_custodians(
    target_user_id: i64,
    direct_custodians_by_user: &HashMap<i64, Vec<i64>>,
    inactive_users: &HashSet<i64>,
) -> BTreeSet<i64> {
    let mut effective = BTreeSet::new();
    let mut visited = HashSet::from([target_user_id]);
    let mut queue = vec![target_user_id];

    while let Some(user_id) = queue.pop() {
        if let Some(custodians) = direct_custodians_by_user.get(&user_id) {
            for &custodian_id in custodians {
                if !visited.insert(custodian_id) {
                    continue;
                }
                if inactive_users.contains(&custodian_id) {
                    queue.push(custodian_id);
                } else {
                    effective.insert(custodian_id);
                }
            }
        }
    }

    effective
}

impl RelationService {
    pub async fn add_user_custodian(
        ctx: &ServiceContext<'_>,
        managed_user: &UserModel,
        custodian_user: &UserModel,
        created_by: i64,
        metadata: &UserCustodianMetadata,
    ) -> Result<()> {
        if managed_user.user_id == custodian_user.user_id {
            bail!(Error::new(
                "a user cannot be their own custodian",
                ErrorType::BadRequest,
            ));
        }
        if !matches!(
            managed_user.user_type,
            UserType::Regular | UserType::Memorial
        ) {
            bail!(Error::new(
                "only regular or memorial accounts can have custodians",
                ErrorType::UserWrongType,
            ));
        }
        if custodian_user.user_type != UserType::Regular
            || custodian_user.deleted_at.is_some()
        {
            bail!(Error::new(
                "custodian must be an active regular user",
                ErrorType::UserWrongType,
            ));
        }

        Self::create_user_custodian_inner(
            ctx,
            CreateUserCustodianInner {
                managed_user_id: managed_user.user_id,
                custodian_user_id: custodian_user.user_id,
                metadata,
                created_by,
            },
        )
        .await
        .or_raise(|| Error::new("failed to add user custodian", ErrorType::User))
    }

    pub async fn get_custodians_for_user(
        ctx: &ServiceContext<'_>,
        managed_user_id: i64,
    ) -> Result<Vec<UserCustodian>> {
        let models = Self::get_user_custodian_entries(
            ctx,
            RelationObject::User(managed_user_id),
            RelationDirection::Dest,
        )
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to list custodians for user ID {managed_user_id}"),
                ErrorType::User,
            )
        })?;
        models_to_custodians(models)
    }

    pub async fn get_users_managed_by_custodian(
        ctx: &ServiceContext<'_>,
        custodian_user_id: i64,
    ) -> Result<Vec<UserCustodian>> {
        let models = Self::get_user_custodian_entries(
            ctx,
            RelationObject::User(custodian_user_id),
            RelationDirection::From,
        )
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to list accounts managed by custodian ID {custodian_user_id}",
                ),
                ErrorType::User,
            )
        })?;
        models_to_custodians(models)
    }
}

fn models_to_custodians(models: Vec<RelationModel>) -> Result<Vec<UserCustodian>> {
    models
        .into_iter()
        .map(|model| {
            debug_assert_eq!(model.relation_type, RelationType::UserCustodian);
            debug_assert_eq!(model.dest_type, RelationObjectType::User);
            debug_assert_eq!(model.from_type, RelationObjectType::User);
            let metadata: UserCustodianMetadata = serde_json::from_value(model.metadata)
                .or_raise(|| {
                    Error::new("failed to parse custodian metadata", ErrorType::User)
                })?;
            Ok(UserCustodian {
                relation_id: model.relation_id,
                managed_user_id: model.dest_id,
                custodian_user_id: model.from_id,
                created_by: model.created_by,
                created_at: model.created_at,
                metadata,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_effective_custodians_handles_transitive_inactive_chain_and_cycles() {
        let mut edges = HashMap::new();
        edges.insert(1, vec![2, 3]);
        edges.insert(2, vec![4, 1]);
        edges.insert(4, vec![5]);

        let inactive = HashSet::from([1, 2, 4]);
        let effective = resolve_effective_custodians(1, &edges, &inactive);
        assert_eq!(effective, BTreeSet::from([3, 5]));
    }
}
