/*
 * services/relation/user_contact.rs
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
use crate::models::user::{self, Entity as WikijumpUser, Model as UserModel};
use crate::models::wikidot_user::{self, Entity as WikidotUser};
use crate::services::{
    AuthenticationAttemptService, MutationAuthorization, ServiceContext,
};
use crate::types::{RelationObjectType, RelationType};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

const CONTACT_REQUEST_REQUESTER_RATE_LIMIT: i64 = 20;
const CONTACT_REQUEST_TARGET_RATE_LIMIT: i64 = 50;
const CONTACT_REQUEST_RATE_WINDOW_SECONDS: i64 = 3600;

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserContactUserView {
    pub user_id: i64,
    pub name: String,
    pub slug: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserContactView {
    pub relation_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub user: UserContactUserView,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserContactRequestView {
    pub relation_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub user: UserContactUserView,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserContactListView {
    pub contacts: Vec<UserContactView>,
    pub incoming_requests: Vec<UserContactRequestView>,
    pub outgoing_requests: Vec<UserContactRequestView>,
}

impl RelationService {
    pub async fn send_user_contact_request(
        ctx: &ServiceContext<'_>,
        recipient_user_id: i64,
    ) -> Result<UserContactRequestView> {
        let actor_user_id =
            MutationAuthorization::require_authenticated(ctx, "send a contact request")?;
        let users =
            Self::local_contact_users(ctx, &[actor_user_id, recipient_user_id]).await?;
        if !users.contains_key(&actor_user_id) {
            bail!(Error::new(
                "the authenticated contact requester does not have a local account",
                ErrorType::UserNotFound,
            ));
        }
        if !users.contains_key(&recipient_user_id) {
            if Self::imported_user_exists(ctx, recipient_user_id).await? {
                bail!(Error::new(
                    format!(
                        "user ID {recipient_user_id} is an imported identity without a local account"
                    ),
                    ErrorType::UserContactTargetUnavailable,
                ));
            }
            bail!(Error::new(
                format!(
                    "contact request target user ID {recipient_user_id} does not exist"
                ),
                ErrorType::UserNotFound,
            ));
        }
        if actor_user_id == recipient_user_id {
            bail!(Error::new(
                "cannot send a contact request to yourself",
                ErrorType::BadRequest,
            ));
        }
        if Self::user_contact_exists_between(ctx, actor_user_id, recipient_user_id)
            .await?
        {
            bail!(Error::new(
                "these users are already contacts",
                ErrorType::BadRequest,
            ));
        }
        if Self::user_contact_request_exists(ctx, recipient_user_id, actor_user_id)
            .await?
        {
            bail!(Error::new(
                "this contact request has already been sent",
                ErrorType::BadRequest,
            ));
        }
        if Self::user_contact_request_exists(ctx, actor_user_id, recipient_user_id)
            .await?
        {
            bail!(Error::new(
                "this user has already sent you a contact request",
                ErrorType::BadRequest,
            ));
        }

        Self::check_user_block(
            ctx,
            actor_user_id,
            recipient_user_id,
            "send a contact request to",
        )
        .await?;

        let requester_bucket =
            AuthenticationAttemptService::contact_request_user_bucket(actor_user_id);
        let target_bucket = AuthenticationAttemptService::contact_request_target_bucket(
            recipient_user_id,
        );
        if !AuthenticationAttemptService::reserve(
            ctx,
            &requester_bucket,
            CONTACT_REQUEST_REQUESTER_RATE_LIMIT,
            CONTACT_REQUEST_RATE_WINDOW_SECONDS,
        )
        .await?
            || !AuthenticationAttemptService::reserve(
                ctx,
                &target_bucket,
                CONTACT_REQUEST_TARGET_RATE_LIMIT,
                CONTACT_REQUEST_RATE_WINDOW_SECONDS,
            )
            .await?
        {
            bail!(Error::new(
                "too many contact requests",
                ErrorType::RateLimited,
            ));
        }

        let relation = Self::create(
            ctx,
            RelationType::UserContactRequest,
            RelationObject::User(recipient_user_id),
            RelationObject::User(actor_user_id),
            actor_user_id,
            &(),
        )
        .await
        .or_raise(|| {
            Error::new("failed to create user contact request", ErrorType::Relation)
        })?;

        Self::contact_request_view(ctx, relation, actor_user_id, recipient_user_id).await
    }

    pub async fn accept_user_contact_request(
        ctx: &ServiceContext<'_>,
        relation_id: i64,
    ) -> Result<UserContactView> {
        let actor_user_id = MutationAuthorization::require_authenticated(
            ctx,
            "accept a contact request",
        )?;
        let request = Self::active_user_relation(
            ctx,
            relation_id,
            RelationType::UserContactRequest,
        )
        .await?;
        if request.dest_id != actor_user_id {
            bail!(Error::new(
                "only the recipient can accept this contact request",
                ErrorType::PermissionDenied,
            ));
        }

        let recipient_user_id = request.dest_id;
        let requester_user_id = request.from_id;
        Self::check_user_block(
            ctx,
            recipient_user_id,
            requester_user_id,
            "accept a contact request from",
        )
        .await?;

        if Self::user_contact_exists_between(ctx, requester_user_id, recipient_user_id)
            .await?
        {
            bail!(Error::new(
                "these users are already contacts",
                ErrorType::BadRequest,
            ));
        }

        Self::remove(ctx, RelationReference::Id(relation_id), actor_user_id)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to retire an accepted user contact request",
                    ErrorType::Relation,
                )
            })?;
        let contact = Self::create(
            ctx,
            RelationType::UserContact,
            RelationObject::User(recipient_user_id),
            RelationObject::User(requester_user_id),
            actor_user_id,
            &(),
        )
        .await
        .or_raise(|| Error::new("failed to create user contact", ErrorType::Relation))?;

        Self::contact_view(ctx, contact, recipient_user_id, requester_user_id).await
    }

    pub async fn decline_user_contact_request(
        ctx: &ServiceContext<'_>,
        relation_id: i64,
    ) -> Result<bool> {
        let actor_user_id = MutationAuthorization::require_authenticated(
            ctx,
            "decline a contact request",
        )?;
        let request = Self::active_user_relation(
            ctx,
            relation_id,
            RelationType::UserContactRequest,
        )
        .await?;
        if request.dest_id != actor_user_id {
            bail!(Error::new(
                "only the recipient can decline this contact request",
                ErrorType::PermissionDenied,
            ));
        }

        Self::remove(ctx, RelationReference::Id(relation_id), actor_user_id)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to decline user contact request",
                    ErrorType::Relation,
                )
            })?;
        Ok(true)
    }

    pub async fn cancel_user_contact_request(
        ctx: &ServiceContext<'_>,
        relation_id: i64,
    ) -> Result<bool> {
        let actor_user_id = MutationAuthorization::require_authenticated(
            ctx,
            "cancel a contact request",
        )?;
        let request = Self::active_user_relation(
            ctx,
            relation_id,
            RelationType::UserContactRequest,
        )
        .await?;
        if request.from_id != actor_user_id {
            bail!(Error::new(
                "only the requester can cancel this contact request",
                ErrorType::PermissionDenied,
            ));
        }

        Self::remove(ctx, RelationReference::Id(relation_id), actor_user_id)
            .await
            .or_raise(|| {
                Error::new("failed to cancel user contact request", ErrorType::Relation)
            })?;
        Ok(true)
    }

    pub async fn remove_user_contact(
        ctx: &ServiceContext<'_>,
        relation_id: i64,
    ) -> Result<bool> {
        let actor_user_id =
            MutationAuthorization::require_authenticated(ctx, "remove a contact")?;
        let contact =
            Self::active_user_relation(ctx, relation_id, RelationType::UserContact)
                .await?;
        if contact.dest_id != actor_user_id && contact.from_id != actor_user_id {
            bail!(Error::new(
                "only a participant can remove this contact",
                ErrorType::PermissionDenied,
            ));
        }

        Self::remove(ctx, RelationReference::Id(relation_id), actor_user_id)
            .await
            .or_raise(|| {
                Error::new("failed to remove user contact", ErrorType::Relation)
            })?;
        Ok(true)
    }

    pub async fn list_user_contacts(
        ctx: &ServiceContext<'_>,
    ) -> Result<UserContactListView> {
        let actor_user_id =
            MutationAuthorization::require_authenticated(ctx, "list contacts")?;
        let object = RelationObject::User(actor_user_id);
        let mut contact_models = Self::get_entries(
            ctx,
            RelationType::UserContact,
            object,
            RelationDirection::Dest,
        )
        .await
        .or_raise(|| Error::new("failed to list user contacts", ErrorType::Relation))?;
        contact_models.extend(
            Self::get_entries(
                ctx,
                RelationType::UserContact,
                object,
                RelationDirection::From,
            )
            .await
            .or_raise(|| {
                Error::new("failed to list user contacts", ErrorType::Relation)
            })?,
        );
        contact_models
            .sort_by_key(|relation| (relation.created_at, relation.relation_id));
        contact_models.dedup_by_key(|relation| relation.relation_id);

        let incoming_models = Self::get_entries(
            ctx,
            RelationType::UserContactRequest,
            object,
            RelationDirection::Dest,
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to list incoming contact requests",
                ErrorType::Relation,
            )
        })?;
        let outgoing_models = Self::get_entries(
            ctx,
            RelationType::UserContactRequest,
            object,
            RelationDirection::From,
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to list outgoing contact requests",
                ErrorType::Relation,
            )
        })?;

        let mut user_ids = BTreeSet::new();
        for relation in &contact_models {
            user_ids.insert(counterpart_user_id(relation, actor_user_id));
        }
        for relation in &incoming_models {
            user_ids.insert(relation.from_id);
        }
        for relation in &outgoing_models {
            user_ids.insert(relation.dest_id);
        }
        let users = Self::contact_users_by_id(ctx, user_ids).await?;

        let mut contacts = Vec::with_capacity(contact_models.len());
        for relation in contact_models {
            let counterpart = counterpart_user_id(&relation, actor_user_id);
            contacts.push(UserContactView {
                relation_id: relation.relation_id,
                created_at: relation.created_at,
                user: contact_user_view(&users, counterpart)?,
            });
        }
        let mut incoming_requests = Vec::with_capacity(incoming_models.len());
        for relation in incoming_models {
            incoming_requests.push(UserContactRequestView {
                relation_id: relation.relation_id,
                created_at: relation.created_at,
                user: contact_user_view(&users, relation.from_id)?,
            });
        }
        let mut outgoing_requests = Vec::with_capacity(outgoing_models.len());
        for relation in outgoing_models {
            outgoing_requests.push(UserContactRequestView {
                relation_id: relation.relation_id,
                created_at: relation.created_at,
                user: contact_user_view(&users, relation.dest_id)?,
            });
        }

        Ok(UserContactListView {
            contacts,
            incoming_requests,
            outgoing_requests,
        })
    }

    async fn contact_request_view(
        ctx: &ServiceContext<'_>,
        relation: RelationModel,
        actor_user_id: i64,
        recipient_user_id: i64,
    ) -> Result<UserContactRequestView> {
        debug_assert_eq!(relation.dest_id, recipient_user_id);
        debug_assert_eq!(relation.from_id, actor_user_id);
        let users = Self::local_contact_users(ctx, &[recipient_user_id]).await?;
        Ok(UserContactRequestView {
            relation_id: relation.relation_id,
            created_at: relation.created_at,
            user: contact_user_view(&users, recipient_user_id)?,
        })
    }

    async fn contact_view(
        ctx: &ServiceContext<'_>,
        relation: RelationModel,
        actor_user_id: i64,
        counterpart: i64,
    ) -> Result<UserContactView> {
        debug_assert_eq!(relation.dest_id, actor_user_id);
        debug_assert_eq!(relation.from_id, counterpart);
        let users = Self::local_contact_users(ctx, &[counterpart]).await?;
        Ok(UserContactView {
            relation_id: relation.relation_id,
            created_at: relation.created_at,
            user: contact_user_view(&users, counterpart)?,
        })
    }

    async fn active_user_relation(
        ctx: &ServiceContext<'_>,
        relation_id: i64,
        relation_type: RelationType,
    ) -> Result<RelationModel> {
        let relation = Self::get(ctx, RelationReference::Id(relation_id)).await?;
        if relation.relation_type != relation_type
            || relation.dest_type != RelationObjectType::User
            || relation.from_type != RelationObjectType::User
        {
            bail!(Error::new(
                format!(
                    "relation ID {relation_id} is not an active user contact relation"
                ),
                ErrorType::RelationNotFound,
            ));
        }
        Ok(relation)
    }

    async fn user_contact_exists_between(
        ctx: &ServiceContext<'_>,
        user_id_1: i64,
        user_id_2: i64,
    ) -> Result<bool> {
        for (dest, from) in [(user_id_1, user_id_2), (user_id_2, user_id_1)] {
            if Self::exists(
                ctx,
                RelationReference::Relationship {
                    relation_type: RelationType::UserContact,
                    dest: RelationObject::User(dest),
                    from: RelationObject::User(from),
                },
            )
            .await?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn user_contact_request_exists(
        ctx: &ServiceContext<'_>,
        recipient_user_id: i64,
        requester_user_id: i64,
    ) -> Result<bool> {
        Self::exists(
            ctx,
            RelationReference::Relationship {
                relation_type: RelationType::UserContactRequest,
                dest: RelationObject::User(recipient_user_id),
                from: RelationObject::User(requester_user_id),
            },
        )
        .await
    }

    pub(super) async fn local_contact_users(
        ctx: &ServiceContext<'_>,
        user_ids: &[i64],
    ) -> Result<BTreeMap<i64, UserModel>> {
        let ids = user_ids.iter().copied().collect::<BTreeSet<_>>();
        Self::contact_users_by_id(ctx, ids).await
    }

    pub(super) async fn contact_users_by_id(
        ctx: &ServiceContext<'_>,
        user_ids: BTreeSet<i64>,
    ) -> Result<BTreeMap<i64, UserModel>> {
        if user_ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let users = WikijumpUser::find()
            .filter(user::Column::UserId.is_in(user_ids.iter().copied()))
            .filter(user::Column::DeletedAt.is_null())
            .all(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load contact users", ErrorType::User))?;
        Ok(users.into_iter().map(|user| (user.user_id, user)).collect())
    }

    pub(super) async fn imported_user_exists(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<bool> {
        let Ok(user_id) = i32::try_from(user_id) else {
            return Ok(false);
        };
        WikidotUser::find_by_id(user_id)
            .filter(wikidot_user::Column::IsDeleted.eq(false))
            .one(ctx.transaction())
            .await
            .map(|user| user.is_some())
            .or_raise(|| {
                Error::new("failed to check imported user identity", ErrorType::User)
            })
    }
}

fn counterpart_user_id(relation: &RelationModel, actor_user_id: i64) -> i64 {
    if relation.dest_id == actor_user_id {
        relation.from_id
    } else {
        relation.dest_id
    }
}

pub(super) fn contact_user_view(
    users: &BTreeMap<i64, UserModel>,
    user_id: i64,
) -> Result<UserContactUserView> {
    let user = users.get(&user_id).ok_or_else(|| {
        Error::new(
            format!("contact user ID {user_id} does not have an active local account"),
            ErrorType::UserNotFound,
        )
    })?;
    Ok(UserContactUserView {
        user_id: user.user_id,
        name: user.name.clone(),
        slug: user.slug.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_user_view_never_exposes_email_field() {
        let view = UserContactView {
            relation_id: 99,
            created_at: OffsetDateTime::UNIX_EPOCH,
            user: UserContactUserView {
                user_id: 12,
                name: "Alice".to_owned(),
                slug: "alice".to_owned(),
            },
        };
        let json = serde_json::to_value(&view).expect("UserContactView should serialize");
        assert_eq!(json["user"]["user_id"], 12);
        assert_eq!(json["user"]["name"], "Alice");
        assert_eq!(json["user"]["slug"], "alice");
        assert!(json["user"].get("email").is_none());
    }

    #[test]
    fn counterpart_user_id_resolves_both_directions() {
        let relation = RelationModel {
            relation_id: 1,
            relation_type: RelationType::UserContact,
            dest_type: RelationObjectType::User,
            dest_id: 10,
            from_type: RelationObjectType::User,
            from_id: 20,
            metadata: serde_json::json!({}),
            created_at: OffsetDateTime::UNIX_EPOCH,
            created_by: 10,
            overwritten_at: None,
            overwritten_by: None,
            deleted_at: None,
            deleted_by: None,
        };
        assert_eq!(counterpart_user_id(&relation, 10), 20);
        assert_eq!(counterpart_user_id(&relation, 20), 10);
    }
}
