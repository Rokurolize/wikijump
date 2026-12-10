/*
 * services/relation/user_follow.rs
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
use super::user_contact::{UserContactUserView, contact_user_view};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::relation::Model as RelationModel;
use crate::services::{MutationAuthorization, ServiceContext};
use crate::types::RelationType;
use deepwell_relation_impl_derive::impl_relation;
use serde::Serialize;
use std::collections::BTreeSet;
use time::OffsetDateTime;

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserFollowView {
    pub relation_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub user: UserContactUserView,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserFollowListView {
    pub following: Vec<UserFollowView>,
    pub followers: Vec<UserFollowView>,
}

impl_relation! {
    name => UserFollow,
    dest => followed_user: User,
    from => following_user: User,
    create_fn => private,
}

impl RelationService {
    pub async fn follow_user(
        ctx: &ServiceContext<'_>,
        target_user_id: i64,
    ) -> Result<UserFollowView> {
        let actor_user_id =
            MutationAuthorization::require_authenticated(ctx, "follow a user")?;
        if actor_user_id == target_user_id {
            bail!(Error::new("cannot follow yourself", ErrorType::BadRequest,));
        }
        let users =
            Self::local_contact_users(ctx, &[actor_user_id, target_user_id]).await?;
        if !users.contains_key(&actor_user_id) {
            bail!(Error::new(
                "the authenticated user does not have a local account",
                ErrorType::UserNotFound,
            ));
        }
        if !users.contains_key(&target_user_id) {
            if Self::imported_user_exists(ctx, target_user_id).await? {
                bail!(Error::new(
                    format!(
                        "user ID {target_user_id} is an imported identity without a local account"
                    ),
                    ErrorType::UserContactTargetUnavailable,
                ));
            }
            bail!(Error::new(
                format!("follow target user ID {target_user_id} does not exist"),
                ErrorType::UserNotFound,
            ));
        }

        Self::check_user_block(ctx, actor_user_id, target_user_id, "follow").await?;

        if Self::user_follow_exists(
            ctx,
            GetUserFollow {
                followed_user: target_user_id,
                following_user: actor_user_id,
            },
        )
        .await?
        {
            bail!(Error::new(
                "you are already following this user",
                ErrorType::BadRequest,
            ));
        }

        Self::create_user_follow_inner(
            ctx,
            CreateUserFollow {
                followed_user: target_user_id,
                following_user: actor_user_id,
                created_by: actor_user_id,
            },
        )
        .await?;

        let relation = Self::get_user_follow(
            ctx,
            GetUserFollow {
                followed_user: target_user_id,
                following_user: actor_user_id,
            },
        )
        .await?;

        Ok(UserFollowView {
            relation_id: relation.relation_id,
            created_at: relation.created_at,
            user: contact_user_view(&users, target_user_id)?,
        })
    }

    pub async fn unfollow_user(
        ctx: &ServiceContext<'_>,
        target_user_id: i64,
    ) -> Result<bool> {
        let actor_user_id =
            MutationAuthorization::require_authenticated(ctx, "unfollow a user")?;
        let exists = Self::user_follow_exists(
            ctx,
            GetUserFollow {
                followed_user: target_user_id,
                following_user: actor_user_id,
            },
        )
        .await?;
        if !exists {
            bail!(Error::new(
                "follow relation does not exist",
                ErrorType::RelationNotFound,
            ));
        }
        Self::remove_user_follow(
            ctx,
            RemoveUserFollow {
                followed_user: target_user_id,
                following_user: actor_user_id,
                removed_by: actor_user_id,
            },
        )
        .await?;
        Ok(true)
    }

    pub async fn list_user_follows(
        ctx: &ServiceContext<'_>,
    ) -> Result<UserFollowListView> {
        let actor_user_id =
            MutationAuthorization::require_authenticated(ctx, "list user follows")?;
        let object = RelationObject::User(actor_user_id);
        let following_models = Self::get_entries(
            ctx,
            RelationType::UserFollow,
            object,
            RelationDirection::From,
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to list followed users",
                ErrorType::UserFollowRelation,
            )
        })?;
        let follower_models = Self::get_entries(
            ctx,
            RelationType::UserFollow,
            object,
            RelationDirection::Dest,
        )
        .await
        .or_raise(|| {
            Error::new("failed to list followers", ErrorType::UserFollowRelation)
        })?;

        let mut user_ids = BTreeSet::new();
        for relation in &following_models {
            user_ids.insert(relation.dest_id);
        }
        for relation in &follower_models {
            user_ids.insert(relation.from_id);
        }
        let users = Self::contact_users_by_id(ctx, user_ids).await?;

        let mut following = Vec::with_capacity(following_models.len());
        for relation in following_models {
            if let Ok(user) = contact_user_view(&users, relation.dest_id) {
                following.push(UserFollowView {
                    relation_id: relation.relation_id,
                    created_at: relation.created_at,
                    user,
                });
            }
        }
        let mut followers = Vec::with_capacity(follower_models.len());
        for relation in follower_models {
            if let Ok(user) = contact_user_view(&users, relation.from_id) {
                followers.push(UserFollowView {
                    relation_id: relation.relation_id,
                    created_at: relation.created_at,
                    user,
                });
            }
        }

        Ok(UserFollowListView {
            following,
            followers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_view_serializes_without_email() {
        let view = UserFollowListView {
            following: vec![UserFollowView {
                relation_id: 5,
                created_at: OffsetDateTime::UNIX_EPOCH,
                user: UserContactUserView {
                    user_id: 21,
                    name: "Bob".to_owned(),
                    slug: "bob".to_owned(),
                },
            }],
            followers: Vec::new(),
        };
        let json =
            serde_json::to_value(&view).expect("UserFollowListView should serialize");
        assert_eq!(json["following"][0]["user"]["slug"], "bob");
        assert!(json["following"][0]["user"].get("email").is_none());
    }
}
