/*
 * services/relation/site_member.rs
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
use super::site_ban::GetSiteBan;
use super::structs::{
    RelationDirection, RelationObject, RelationReference, relation_type_condition,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::relation::{self, Entity as Relation, Model as RelationModel};
use crate::models::user_role::{self, Entity as UserRole};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::role::{RevokeUserRoleInput, RoleService};
use crate::types::{RelationObjectType, RelationType};
use deepwell_relation_impl_derive::impl_relation;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde::Serialize;
use std::net::IpAddr;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "cause", content = "user_id")]
pub enum SiteMemberAccepted {
    CreatedSite,
    SelfJoined,
    Password,
    Accepted(i64),
    Invitation(i64),
    Imported,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteMemberData {
    pub accepted: SiteMemberAccepted,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SiteMemberRemovalKind {
    Left,
    Revoked,
    Banned,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteMemberStoredMetadata {
    pub accepted: SiteMemberAccepted,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_kind: Option<SiteMemberRemovalKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_reason: Option<String>,
}

impl SiteMemberStoredMetadata {
    pub fn with_removal(mut self, kind: SiteMemberRemovalKind, reason: &str) -> Self {
        self.removed_kind = Some(kind);
        let trimmed = reason.trim();
        self.removed_reason = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }
}

impl_relation! {
    name => SiteMember,
    dest => site_id: Site,
    from => user_id: User,
    data => SiteMemberData,
    create_fn => private,
    remove_fn => private,
}

impl RelationService {
    pub async fn create_site_member(
        ctx: &ServiceContext<'_>,
        CreateSiteMember {
            site_id,
            user_id,
            metadata,
            created_by,
        }: CreateSiteMember,
        ip_address: IpAddr,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to add user ID {} as member of site ID {}, created by user ID {}",
                    user_id, site_id, created_by,
                ),
                ErrorType::SiteMemberRelation,
            )
        };

        Self::check_site_ban(ctx, GetSiteBan { site_id, user_id }, "join")
            .await
            .or_raise(make_error)?;

        if !matches!(
            metadata.accepted,
            crate::services::relation::SiteMemberAccepted::CreatedSite
                | crate::services::relation::SiteMemberAccepted::Imported
        ) && let Ok(user) =
            crate::services::UserService::get(ctx, crate::types::Reference::Id(user_id))
                .await
        {
            let (username, slug) = match &user {
                crate::services::user::User::Wikijump(u) => {
                    (u.name.as_str(), u.slug.as_str())
                }
                crate::services::user::User::Wikidot(u) => (
                    u.name.as_deref().unwrap_or(""),
                    u.slug.as_deref().unwrap_or(""),
                ),
            };
            crate::services::SiteUsernameRuleService::check_username_for_site(
                ctx, site_id, username, slug,
            )
            .await?;
        }

        Self::create_site_member_inner(
            ctx,
            CreateSiteMemberInner {
                site_id,
                user_id,
                created_by,
                metadata: &metadata,
            },
        )
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::JoinSiteMember {
                user_id,
                site_id,
                joining_user_id: created_by,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(())
    }

    pub async fn remove_site_member(
        ctx: &ServiceContext<'_>,
        RemoveSiteMember {
            site_id,
            user_id,
            removed_by,
        }: RemoveSiteMember,
        ip_address: IpAddr,
        reason: &str,
    ) -> Result<RelationModel> {
        let kind = if removed_by == user_id {
            SiteMemberRemovalKind::Left
        } else {
            SiteMemberRemovalKind::Revoked
        };
        Self::remove_site_member_with_kind(
            ctx,
            RemoveSiteMember {
                site_id,
                user_id,
                removed_by,
            },
            ip_address,
            reason,
            kind,
        )
        .await
    }

    pub async fn remove_site_member_with_kind(
        ctx: &ServiceContext<'_>,
        RemoveSiteMember {
            site_id,
            user_id,
            removed_by,
        }: RemoveSiteMember,
        ip_address: IpAddr,
        reason: &str,
        removal_kind: SiteMemberRemovalKind,
    ) -> Result<RelationModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to remove user ID {} as member of site ID {}, removed by user ID {}",
                    user_id, site_id, removed_by,
                ),
                ErrorType::SiteMemberRelation,
            )
        };

        let mut model = Self::remove_site_member_inner(
            ctx,
            RemoveSiteMember {
                site_id,
                user_id,
                removed_by,
            },
        )
        .await
        .or_raise(make_error)?;

        if let Ok(parsed) =
            serde_json::from_value::<SiteMemberStoredMetadata>(model.metadata.clone())
        {
            let updated_meta = parsed.with_removal(removal_kind, reason);
            let updated_json =
                serde_json::to_value(&updated_meta).or_raise(make_error)?;
            let active = relation::ActiveModel {
                relation_id: Set(model.relation_id),
                metadata: Set(updated_json),
                ..Default::default()
            };
            model = active
                .update(ctx.transaction())
                .await
                .or_raise(make_error)?;
        }

        let user_roles = UserRole::find()
            .filter(
                Condition::all()
                    .add(user_role::Column::UserId.eq(user_id))
                    .add(user_role::Column::SiteId.eq(site_id))
                    .add(user_role::Column::DeletedAt.is_null()),
            )
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        for user_role in user_roles {
            RoleService::revoke_role_from_user(
                ctx,
                RevokeUserRoleInput {
                    user_id,
                    role_id: user_role.role_id,
                    site_id,
                    revoking_user_id: removed_by,
                    ip_address,
                },
            )
            .await
            .or_raise(make_error)?;
        }

        let event = if user_id == removed_by {
            AuditEvent::LeaveSiteMember { user_id, site_id }
        } else {
            AuditEvent::RemoveSiteMember {
                user_id,
                site_id,
                removing_user_id: removed_by,
                reason,
            }
        };
        AuditService::log(ctx, ip_address, event)
            .await
            .or_raise(make_error)?;

        Ok(model)
    }

    pub async fn list_site_member_history(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        site_id: Option<i64>,
    ) -> Result<Vec<RelationModel>> {
        let mut condition = Condition::all()
            .add(relation_type_condition(RelationType::SiteMember))
            .add(relation::Column::FromType.eq(RelationObjectType::User))
            .add(relation::Column::FromId.eq(user_id))
            .add(relation::Column::DestType.eq(RelationObjectType::Site));
        if let Some(site_id) = site_id {
            condition = condition.add(relation::Column::DestId.eq(site_id));
        }

        Relation::find()
            .filter(condition)
            .order_by_asc(relation::Column::CreatedAt)
            .order_by_asc(relation::Column::RelationId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load membership history for user ID {user_id}"),
                    ErrorType::SiteMemberRelation,
                )
            })
    }

    pub async fn list_active_site_memberships_for_user(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Vec<RelationModel>> {
        Relation::find()
            .filter(
                Condition::all()
                    .add(relation_type_condition(RelationType::SiteMember))
                    .add(relation::Column::FromType.eq(RelationObjectType::User))
                    .add(relation::Column::FromId.eq(user_id))
                    .add(relation::Column::DestType.eq(RelationObjectType::Site))
                    .add(relation::Column::OverwrittenAt.is_null())
                    .add(relation::Column::DeletedAt.is_null()),
            )
            .order_by_asc(relation::Column::CreatedAt)
            .order_by_asc(relation::Column::RelationId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to list active site memberships for user ID {user_id}"
                    ),
                    ErrorType::SiteMemberRelation,
                )
            })
    }

    pub async fn list_active_site_bans_for_user(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Vec<RelationModel>> {
        Relation::find()
            .filter(
                Condition::all()
                    .add(relation_type_condition(RelationType::SiteBan))
                    .add(relation::Column::FromType.eq(RelationObjectType::User))
                    .add(relation::Column::FromId.eq(user_id))
                    .add(relation::Column::DestType.eq(RelationObjectType::Site))
                    .add(relation::Column::OverwrittenAt.is_null())
                    .add(relation::Column::DeletedAt.is_null()),
            )
            .order_by_desc(relation::Column::CreatedAt)
            .order_by_desc(relation::Column::RelationId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to list active site bans for user ID {user_id}"),
                    ErrorType::SiteBanRelation,
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::relation_type_condition;
    use crate::models::relation;
    use crate::types::RelationType;
    use sea_orm::{DatabaseBackend, EntityTrait, QueryFilter, QueryTrait};

    #[test]
    fn site_member_queries_match_legacy_and_namespaced_database_values() {
        let statement = relation::Entity::find()
            .filter(relation_type_condition(RelationType::SiteMember))
            .build(DatabaseBackend::Postgres);

        let sql = statement.to_string();
        assert!(
            sql.contains(r#""relation"."relation_type" IN ('member', 'site-member')"#),
            "{sql}"
        );
    }

    #[tokio::test]
    async fn site_member_service_queries_match_legacy_and_namespaced_database_values() {
        use super::RelationService;
        use crate::services::context::test_database::TestDatabase;

        let runtime = TestDatabase::new().start().await;
        let ctx = runtime.ctx();

        assert!(
            RelationService::list_site_member_history(&ctx, 7, Some(1))
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            RelationService::list_active_site_memberships_for_user(&ctx, 7)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            RelationService::list_active_site_bans_for_user(&ctx, 7)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            runtime.count(r#""relation"."relation_type" IN ('member', 'site-member')"#),
            2,
        );
        assert_eq!(
            runtime.count(r#""relation"."relation_type" IN ('ban', 'site-ban')"#),
            1,
        );
    }
}
