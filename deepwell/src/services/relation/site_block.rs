/*
 * services/relation/site_block.rs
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
use super::site_member::GetSiteMember;
use super::structs::{RelationDirection, RelationObject, RelationReference};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::relation::Model as RelationModel;
use crate::models::site::Entity as Site;
use crate::models::user::{self, Entity as WikijumpUser};
use crate::services::ServiceContext;
use crate::services::user::nfkc_email_eq;
use crate::types::{RelationObjectType, RelationType, UserType};
use deepwell_relation_impl_derive::impl_relation;
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter};
use serde::Serialize;
use std::collections::BTreeSet;
use time::OffsetDateTime;

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteBlockSiteView {
    pub site_id: i64,
    pub name: String,
    pub slug: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteBlockView {
    pub relation_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub site: SiteBlockSiteView,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteBlockListView {
    pub blocks: Vec<SiteBlockView>,
}

impl_relation! {
    name => SiteBlock,
    dest => site_id: Site,
    from => blocking_user_id: User,
    create_fn => private,
    remove_fn => private,
}

impl RelationService {
    pub async fn create_owned_site_block(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<SiteBlockView> {
        if Self::site_member_exists(ctx, GetSiteMember { site_id, user_id })
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check site membership before creating a site block",
                    ErrorType::SiteBlockRelation,
                )
            })?
        {
            bail!(Error::new(
                format!(
                    "user ID {user_id} cannot block site ID {site_id} while a member"
                ),
                ErrorType::SiteBlockMember,
            ));
        }

        Self::create_site_block_inner(
            ctx,
            CreateSiteBlock {
                site_id,
                blocking_user_id: user_id,
                created_by: user_id,
            },
        )
        .await
        .or_raise(|| {
            Error::new("failed to create site block", ErrorType::SiteBlockRelation)
        })?;

        let relation = Self::get_site_block(
            ctx,
            GetSiteBlock {
                site_id,
                blocking_user_id: user_id,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to load created site block",
                ErrorType::SiteBlockRelation,
            )
        })?;
        Self::site_block_view(ctx, relation).await
    }

    pub async fn remove_owned_site_block(
        ctx: &ServiceContext<'_>,
        relation_id: i64,
        user_id: i64,
    ) -> Result<bool> {
        let relation = Self::get_optional(ctx, RelationReference::Id(relation_id))
            .await
            .or_raise(|| {
                Error::new("failed to load site block", ErrorType::SiteBlockRelation)
            })?;
        let owned = relation.as_ref().is_some_and(|relation| {
            relation.relation_type == RelationType::SiteBlock
                && relation.dest_type == RelationObjectType::Site
                && relation.from_type == RelationObjectType::User
                && relation.from_id == user_id
        });
        if !owned {
            bail!(Error::new(
                "site block does not exist",
                ErrorType::RelationNotFound,
            ));
        }
        let relation = relation.expect("ownership checked above");

        Self::remove_site_block_inner(
            ctx,
            RemoveSiteBlock {
                site_id: relation.dest_id,
                blocking_user_id: relation.from_id,
                removed_by: user_id,
            },
        )
        .await
        .or_raise(|| {
            Error::new("failed to remove site block", ErrorType::SiteBlockRelation)
        })?;
        Ok(true)
    }

    pub async fn list_owned_site_blocks(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<SiteBlockListView> {
        let relations = Self::get_site_block_entries(
            ctx,
            RelationObject::User(user_id),
            RelationDirection::From,
        )
        .await
        .or_raise(|| {
            Error::new("failed to list site blocks", ErrorType::SiteBlockRelation)
        })?;

        let mut blocks = Vec::with_capacity(relations.len());
        for relation in relations {
            blocks.push(Self::site_block_view(ctx, relation).await?);
        }
        Ok(SiteBlockListView { blocks })
    }

    async fn site_block_view(
        ctx: &ServiceContext<'_>,
        relation: RelationModel,
    ) -> Result<SiteBlockView> {
        let site = Site::find_by_id(relation.dest_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load blocked site", ErrorType::SiteBlockRelation)
            })?
            .ok_or_else(|| {
                Error::new("blocked site does not exist", ErrorType::SiteNotFound)
            })?;

        Ok(SiteBlockView {
            relation_id: relation.relation_id,
            created_at: relation.created_at,
            site: SiteBlockSiteView {
                site_id: site.site_id,
                name: site.name,
                slug: site.slug,
            },
        })
    }

    pub async fn recipient_blocks_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        recipient_user_id: i64,
    ) -> Result<bool> {
        Self::site_block_exists(
            ctx,
            GetSiteBlock {
                site_id,
                blocking_user_id: recipient_user_id,
            },
        )
        .await
    }

    pub async fn site_blocked_recipient_ids(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        recipient_user_ids: impl IntoIterator<Item = i64>,
    ) -> Result<BTreeSet<i64>> {
        let mut blocked = BTreeSet::new();
        for recipient_user_id in recipient_user_ids {
            if Self::recipient_blocks_site(ctx, site_id, recipient_user_id).await? {
                blocked.insert(recipient_user_id);
            }
        }
        Ok(blocked)
    }

    pub async fn site_communication_blocked_for_email(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        email: &str,
    ) -> Result<bool> {
        let recipient_user_id = WikijumpUser::find()
            .filter(
                Condition::all()
                    .add(nfkc_email_eq(email))
                    .add(user::Column::UserType.eq(UserType::Regular))
                    .add(user::Column::DeletedAt.is_null()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to resolve site communication recipient email",
                    ErrorType::SiteBlockRelation,
                )
            })?
            .map(|user| user.user_id);
        match recipient_user_id {
            Some(user_id) => Self::recipient_blocks_site(ctx, site_id, user_id).await,
            None => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_block_view_serializes_site_identity_and_relation_id() {
        let view = SiteBlockView {
            relation_id: 42,
            created_at: OffsetDateTime::UNIX_EPOCH,
            site: SiteBlockSiteView {
                site_id: 7,
                name: "Example Wiki".to_owned(),
                slug: "example-wiki".to_owned(),
            },
        };
        let json = serde_json::to_value(&view).expect("SiteBlockView should serialize");
        assert_eq!(json["relation_id"], 42);
        assert_eq!(json["site"]["site_id"], 7);
        assert_eq!(json["site"]["slug"], "example-wiki");
    }
}
