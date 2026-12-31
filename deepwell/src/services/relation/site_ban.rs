/*
 * services/relation/site_ban.rs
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
use super::site_member::{GetSiteMember, RemoveSiteMember, SiteMemberRemovalKind};
use super::structs::{
    RelationDirection, RelationObject, RelationReference, relation_type_condition,
};
use crate::constants::{SYSTEM_IP_ADDRESS, SYSTEM_USER_ID};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::relation::{self, Entity as Relation, Model as RelationModel};
use crate::models::user::{self, Entity as User};
use crate::models::user_role::{self, Entity as UserRole};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::role::{RevokeUserRoleInput, RoleService};
use crate::services::user::{User as AccountUser, UserService};
use crate::types::{Reference, RelationType};
use crate::utils::now;
use deepwell_relation_impl_derive::impl_relation;
use sea_orm::sea_query::{Expr, Func};
use sea_orm::{ColumnTrait, Condition, EntityTrait, ExprTrait, QueryFilter};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::net::IpAddr;
use time::Date;

pub const SITE_BAN_BATCH_MAX_TARGETS: usize = 100;

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteBanData {
    pub banned_until: Option<Date>,
    pub public_reason: String,
    pub private_reason: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub age_requirement_ban: bool,
}

impl<'de> Deserialize<'de> for SiteBanData {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct SiteBanDataFields {
            banned_until: Option<Date>,
            public_reason: Option<String>,
            private_reason: Option<String>,
            reason: Option<String>,
            #[serde(default)]
            age_requirement_ban: bool,
        }

        let fields = SiteBanDataFields::deserialize(deserializer)?;
        Ok(SiteBanData {
            banned_until: fields.banned_until,
            public_reason: fields.public_reason.unwrap_or_default(),
            private_reason: fields.private_reason.or(fields.reason).unwrap_or_default(),
            age_requirement_ban: fields.age_requirement_ban,
        })
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreateSiteBanBatch {
    pub site_id: i64,
    pub user_ids: Vec<i64>,
    pub metadata: SiteBanData,
    pub created_by: i64,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SiteBanBatchOutcome {
    Banned,
    AlreadyBanned,
    NotFound,
    /// Reserved for target-specific authorization failures. Single-ban
    /// authorization is site-wide and target-independent, so the current batch
    /// implementation never emits this outcome.
    NotPermitted,
    Invalid,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteBanBatchTargetResult {
    pub user_id: i64,
    pub outcome: SiteBanBatchOutcome,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteBanBatchResult {
    pub site_id: i64,
    pub results: Vec<SiteBanBatchTargetResult>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RemoveSiteBanBatch {
    pub site_id: i64,
    pub user_ids: Vec<i64>,
    pub removed_by: i64,
    pub reason: String,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SiteBanRemoveBatchOutcome {
    Removed,
    NotBanned,
    Invalid,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteBanRemoveBatchTargetResult {
    pub user_id: i64,
    pub outcome: SiteBanRemoveBatchOutcome,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteBanRemoveBatchResult {
    pub site_id: i64,
    pub results: Vec<SiteBanRemoveBatchTargetResult>,
}

impl_relation! {
    name => SiteBan,
    dest => site_id: Site,
    from => user_id: User,
    data => SiteBanData,
    create_fn => private,
    remove_fn => private,
}

impl RelationService {
    pub fn validate_site_ban_batch_user_ids(user_ids: &[i64]) -> Result<()> {
        if user_ids.is_empty() {
            return Err(Error::new(
                "site ban batch must contain at least one user ID",
                ErrorType::BadRequest,
            )
            .into());
        }
        if user_ids.len() > SITE_BAN_BATCH_MAX_TARGETS {
            return Err(Error::new(
                format!(
                    "site ban batch cannot contain more than {} user IDs",
                    SITE_BAN_BATCH_MAX_TARGETS,
                ),
                ErrorType::BadRequest,
            )
            .into());
        }

        let mut unique_user_ids = HashSet::with_capacity(user_ids.len());
        for user_id in user_ids {
            if !unique_user_ids.insert(*user_id) {
                return Err(Error::new(
                    format!("site ban batch contains duplicate user ID {user_id}"),
                    ErrorType::BadRequest,
                )
                .into());
            }
        }
        Ok(())
    }

    pub async fn create_site_ban_batch(
        ctx: &ServiceContext<'_>,
        CreateSiteBanBatch {
            site_id,
            user_ids,
            metadata,
            created_by,
        }: CreateSiteBanBatch,
        ip_address: IpAddr,
    ) -> Result<SiteBanBatchResult> {
        Self::validate_site_ban_batch_user_ids(&user_ids)?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to create batch bans from site ID {} as created by ID {}",
                    site_id, created_by,
                ),
                ErrorType::SiteBanRelation,
            )
        };
        let today = now().date();
        let mut results = Vec::with_capacity(user_ids.len());

        for user_id in user_ids {
            if user_id == 0 {
                results.push(SiteBanBatchTargetResult {
                    user_id,
                    outcome: SiteBanBatchOutcome::Invalid,
                });
                continue;
            }

            let target = UserService::get_optional(ctx, Reference::Id(user_id))
                .await
                .or_raise(make_error)?;
            let target_is_active = match target {
                Some(AccountUser::Wikijump(user)) => user.deleted_at.is_none(),
                Some(AccountUser::Wikidot(user)) => !user.is_deleted,
                None => false,
            };
            if !target_is_active {
                results.push(SiteBanBatchTargetResult {
                    user_id,
                    outcome: SiteBanBatchOutcome::NotFound,
                });
                continue;
            }

            let existing_ban =
                Self::get_optional_site_ban(ctx, GetSiteBan { site_id, user_id })
                    .await
                    .or_raise(make_error)?;
            if let Some(existing_ban) = existing_ban {
                let existing_metadata: SiteBanData =
                    serde_json::from_value(existing_ban.metadata).or_raise(make_error)?;
                let currently_banned = match existing_metadata.banned_until {
                    Some(banned_until) => banned_until >= today,
                    None => true,
                };
                if currently_banned {
                    results.push(SiteBanBatchTargetResult {
                        user_id,
                        outcome: SiteBanBatchOutcome::AlreadyBanned,
                    });
                    continue;
                }
            }

            Self::create_site_ban(
                ctx,
                CreateSiteBan {
                    site_id,
                    user_id,
                    metadata: metadata.clone(),
                    created_by,
                },
                ip_address,
            )
            .await
            .or_raise(make_error)?;
            results.push(SiteBanBatchTargetResult {
                user_id,
                outcome: SiteBanBatchOutcome::Banned,
            });
        }

        Ok(SiteBanBatchResult { site_id, results })
    }

    pub async fn remove_site_ban_batch(
        ctx: &ServiceContext<'_>,
        RemoveSiteBanBatch {
            site_id,
            user_ids,
            removed_by,
            reason,
        }: RemoveSiteBanBatch,
        ip_address: IpAddr,
    ) -> Result<SiteBanRemoveBatchResult> {
        Self::validate_site_ban_batch_user_ids(&user_ids)?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to remove batch bans from site ID {} as removed by ID {}",
                    site_id, removed_by,
                ),
                ErrorType::SiteBanRelation,
            )
        };
        let mut results = Vec::with_capacity(user_ids.len());

        for user_id in user_ids {
            if user_id == 0 {
                results.push(SiteBanRemoveBatchTargetResult {
                    user_id,
                    outcome: SiteBanRemoveBatchOutcome::Invalid,
                });
                continue;
            }

            let existing =
                Self::get_optional_site_ban(ctx, GetSiteBan { site_id, user_id })
                    .await
                    .or_raise(make_error)?;
            if existing.is_none() {
                results.push(SiteBanRemoveBatchTargetResult {
                    user_id,
                    outcome: SiteBanRemoveBatchOutcome::NotBanned,
                });
                continue;
            }

            Self::remove_site_ban(
                ctx,
                RemoveSiteBan {
                    site_id,
                    user_id,
                    removed_by,
                },
                ip_address,
                &reason,
            )
            .await
            .or_raise(make_error)?;
            results.push(SiteBanRemoveBatchTargetResult {
                user_id,
                outcome: SiteBanRemoveBatchOutcome::Removed,
            });
        }

        Ok(SiteBanRemoveBatchResult { site_id, results })
    }

    pub async fn active_site_ban_exists(
        ctx: &ServiceContext<'_>,
        body: GetSiteBan,
    ) -> Result<bool> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to check active ban of user ID {} in site ID {}",
                    body.user_id, body.site_id,
                ),
                ErrorType::SiteBanRelation,
            )
        };

        let Some(relation) = Self::get_optional_site_ban(ctx, body)
            .await
            .or_raise(make_error)?
        else {
            return Ok(false);
        };

        let metadata: SiteBanData =
            serde_json::from_value(relation.metadata).or_raise(make_error)?;

        Ok(match metadata.banned_until {
            Some(banned_until) => banned_until >= now().date(),
            None => true,
        })
    }

    pub async fn create_site_ban(
        ctx: &ServiceContext<'_>,
        input: CreateSiteBan,
        ip_address: IpAddr,
    ) -> Result<()> {
        let site_id = input.site_id;
        let user_id = input.user_id;
        let metadata = input.metadata.clone();
        Self::create_site_ban_without_propagation(ctx, input, ip_address).await?;
        if metadata
            .banned_until
            .is_none_or(|banned_until| banned_until >= now().date())
        {
            Self::propagate_mirrored_site_ban(
                ctx, site_id, user_id, &metadata, ip_address,
            )
            .await?;
        }
        Ok(())
    }

    pub(crate) async fn create_site_ban_without_propagation(
        ctx: &ServiceContext<'_>,
        CreateSiteBan {
            site_id,
            user_id,
            created_by,
            metadata,
        }: CreateSiteBan,
        ip_address: IpAddr,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to create ban from site ID {} → user ID {}, as created by ID {} (metadata {:?})",
                    site_id, user_id, created_by, metadata,
                ),
                ErrorType::SiteBanRelation,
            )
        };

        if metadata
            .banned_until
            .is_none_or(|banned_until| banned_until >= now().date())
        {
            if Self::site_member_exists(ctx, GetSiteMember { site_id, user_id })
                .await
                .or_raise(make_error)?
            {
                Self::remove_site_member_with_kind(
                    ctx,
                    RemoveSiteMember {
                        site_id,
                        user_id,
                        removed_by: created_by,
                    },
                    ip_address,
                    &metadata.public_reason,
                    SiteMemberRemovalKind::Banned,
                )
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
                        revoking_user_id: created_by,
                        ip_address,
                    },
                )
                .await
                .or_raise(make_error)?;
            }
        }

        Self::create_site_ban_inner(
            ctx,
            CreateSiteBanInner {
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
            AuditEvent::SiteBanCreate {
                site_id,
                user_id,
                banning_user_id: created_by,
                banned_until: metadata.banned_until,
                public_reason: &metadata.public_reason,
                private_reason_present: !metadata.private_reason.is_empty(),
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(())
    }

    pub async fn carry_over_site_bans(
        ctx: &ServiceContext<'_>,
        new_user_id: i64,
        email: &str,
        ip_address: IpAddr,
    ) -> Result<u64> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to carry over site bans to re-registered user ID {new_user_id}",
                ),
                ErrorType::SiteBanRelation,
            )
        };

        let txn = ctx.transaction();

        let predecessors = User::find()
            .filter(
                Condition::all()
                    .add(user::Column::DeletedAt.is_not_null())
                    .add(user::Column::UserId.ne(new_user_id))
                    .add(
                        Expr::expr(Func::lower(Expr::col(user::Column::Email)))
                            .eq(email.to_lowercase()),
                    ),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        if predecessors.is_empty() {
            return Ok(0);
        }

        let predecessor_ids: Vec<i64> =
            predecessors.iter().map(|user| user.user_id).collect();

        let bans = Relation::find()
            .filter(
                Condition::all()
                    .add(relation_type_condition(RelationType::SiteBan))
                    .add(relation::Column::FromId.is_in(predecessor_ids))
                    .add(relation::Column::DeletedAt.is_null())
                    .add(relation::Column::OverwrittenAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let today = now().date();
        let mut carried_sites = HashSet::new();
        let mut carried = 0;

        for ban in bans {
            let metadata: SiteBanData =
                serde_json::from_value(ban.metadata).or_raise(make_error)?;

            if metadata.banned_until.is_some_and(|until| until < today) {
                continue;
            }

            let site_id = ban.dest_id;
            if !carried_sites.insert(site_id) {
                continue;
            }

            let existing = Self::get_optional_site_ban(
                ctx,
                GetSiteBan {
                    site_id,
                    user_id: new_user_id,
                },
            )
            .await
            .or_raise(make_error)?;

            if existing.is_some() {
                continue;
            }

            Self::create_site_ban(
                ctx,
                CreateSiteBan {
                    site_id,
                    user_id: new_user_id,
                    created_by: SYSTEM_USER_ID,
                    metadata,
                },
                ip_address,
            )
            .await
            .or_raise(make_error)?;

            carried += 1;
        }

        if carried > 0 {
            info!(
                "Carried over {carried} site ban(s) to re-registered user ID {new_user_id}",
            );
        }

        Ok(carried)
    }

    pub async fn remove_site_ban(
        ctx: &ServiceContext<'_>,
        input: RemoveSiteBan,
        ip_address: IpAddr,
        reason: &str,
    ) -> Result<RelationModel> {
        let site_id = input.site_id;
        let user_id = input.user_id;
        let relation =
            Self::remove_site_ban_without_propagation(ctx, input, ip_address, reason)
                .await?;
        Self::propagate_mirrored_site_unban(ctx, site_id, user_id, ip_address, reason)
            .await?;
        Ok(relation)
    }

    pub(crate) async fn remove_site_ban_without_propagation(
        ctx: &ServiceContext<'_>,
        RemoveSiteBan {
            site_id,
            user_id,
            removed_by,
        }: RemoveSiteBan,
        ip_address: IpAddr,
        reason: &str,
    ) -> Result<RelationModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to remove ban from site ID {} for user ID {}, as removed by ID {}",
                    site_id, user_id, removed_by,
                ),
                ErrorType::SiteBanRelation,
            )
        };

        let relation = Self::remove_site_ban_inner(
            ctx,
            RemoveSiteBan {
                site_id,
                user_id,
                removed_by,
            },
        )
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteBanRemove {
                relation_id: relation.relation_id,
                site_id,
                user_id,
                unbanning_user_id: removed_by,
                reason,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(relation)
    }

    pub async fn lift_expired_site_ban_if_current(
        ctx: &ServiceContext<'_>,
        site_ban: RelationModel,
    ) -> Result<bool> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to lift expired site-ban relation ID {}",
                    site_ban.relation_id,
                ),
                ErrorType::SiteBanRelation,
            )
        };

        let metadata: SiteBanData =
            serde_json::from_value(site_ban.metadata.clone()).or_raise(make_error)?;
        let Some(banned_until) = metadata.banned_until else {
            return Ok(false);
        };
        if banned_until > now().date() {
            return Ok(false);
        }

        let result = Relation::update_many()
            .col_expr(relation::Column::DeletedAt, Expr::value(Some(now())))
            .col_expr(
                relation::Column::DeletedBy,
                Expr::value(Some(SYSTEM_USER_ID)),
            )
            .filter(
                Condition::all()
                    .add(relation::Column::RelationId.eq(site_ban.relation_id))
                    .add(relation_type_condition(RelationType::SiteBan))
                    .add(relation::Column::OverwrittenAt.is_null())
                    .add(relation::Column::DeletedAt.is_null()),
            )
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        match result.rows_affected {
            0 => return Ok(false),
            1 => {}
            rows_affected => {
                bail!(Error::new(
                    format!(
                        "expired site-ban cleanup updated {rows_affected} rows for relation ID {}",
                        site_ban.relation_id,
                    ),
                    ErrorType::SiteBanRelation,
                ));
            }
        }

        Self::invalidate_permission_cache_for_relation(ctx, &site_ban)
            .await
            .or_raise(make_error)?;
        AuditService::log(
            ctx,
            SYSTEM_IP_ADDRESS,
            AuditEvent::SiteBanRemove {
                relation_id: site_ban.relation_id,
                site_id: site_ban.dest_id,
                user_id: site_ban.from_id,
                unbanning_user_id: SYSTEM_USER_ID,
                reason: "Site ban expired",
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(true)
    }

    pub async fn check_site_ban(
        ctx: &ServiceContext<'_>,
        body: GetSiteBan,
        action: &str,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to check for ban of user ID {} in site ID {}",
                    body.user_id, body.site_id,
                ),
                ErrorType::SiteBanRelation,
            )
        };

        if Self::active_site_ban_exists(ctx, body)
            .await
            .or_raise(make_error)?
        {
            error!(
                "User ID {} cannot {} because they are banned on site ID {}",
                body.user_id, action, body.site_id,
            );
            bail!(Error::new(
                format!(
                    "cannot {} because user ID {} is banned on site ID {}",
                    action, body.user_id, body.site_id
                ),
                ErrorType::SiteBannedUser,
            ));
        }

        Ok(())
    }

    pub async fn lift_expired_site_bans(ctx: &ServiceContext<'_>) -> Result<u64> {
        info!("Lifting expired site bans");

        let make_error = || {
            Error::new(
                "failed to lift expired site bans",
                ErrorType::SiteBanRelation,
            )
        };

        let txn = ctx.transaction();

        let site_bans = Relation::find()
            .filter(
                Condition::all()
                    .add(relation_type_condition(RelationType::SiteBan))
                    .add(relation::Column::OverwrittenAt.is_null())
                    .add(relation::Column::DeletedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let mut lifted = 0;

        for site_ban in site_bans {
            if Self::lift_expired_site_ban_if_current(ctx, site_ban)
                .await
                .or_raise(make_error)?
            {
                lifted += 1;
            }
        }

        debug!("{lifted} expired site bans were lifted");
        Ok(lifted)
    }

    /// Returns the number of historical (unbanned or expired) bans a user has
    /// previously received on the given site.
    pub async fn count_prior_site_bans(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<u64> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to query prior site bans for user ID {user_id} on site ID {site_id}"
                ),
                ErrorType::SiteBanRelation,
            )
        };
        let today = now().date();
        let rows = Relation::find()
            .filter(
                Condition::all()
                    .add(relation_type_condition(RelationType::SiteBan))
                    .add(relation::Column::DestId.eq(site_id))
                    .add(relation::Column::FromId.eq(user_id)),
            )
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let mut prior_count = 0_u64;
        for row in rows {
            if row.deleted_at.is_some() {
                prior_count += 1;
                continue;
            }
            if row.overwritten_at.is_none()
                && let Ok(meta) = serde_json::from_value::<SiteBanData>(row.metadata)
                && meta.banned_until.is_some_and(|until| until <= today)
            {
                prior_count += 1;
            }
        }
        Ok(prior_count)
    }

    /// Lists all currently active age-requirement temporary bans on a site.
    pub async fn list_active_age_requirement_bans(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<(RelationModel, SiteBanData)>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to list active age-requirement site bans for site ID {site_id}"
                ),
                ErrorType::SiteBanRelation,
            )
        };
        let today = now().date();
        let rows = Relation::find()
            .filter(
                Condition::all()
                    .add(relation_type_condition(RelationType::SiteBan))
                    .add(relation::Column::DestId.eq(site_id))
                    .add(relation::Column::OverwrittenAt.is_null())
                    .add(relation::Column::DeletedAt.is_null()),
            )
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let mut results = Vec::new();
        for row in rows {
            let Ok(meta) = serde_json::from_value::<SiteBanData>(row.metadata.clone())
            else {
                continue;
            };
            if !meta.age_requirement_ban {
                continue;
            }
            if meta.banned_until.is_some_and(|until| until <= today) {
                continue;
            }
            results.push((row, meta));
        }
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{EntityTrait, QueryFilter, QueryTrait};

    #[test]
    fn validate_site_ban_batch_user_ids_checks_bounds_and_duplicates() {
        assert!(RelationService::validate_site_ban_batch_user_ids(&[1, 2, 3]).is_ok());
        assert!(RelationService::validate_site_ban_batch_user_ids(&[]).is_err());
        assert!(RelationService::validate_site_ban_batch_user_ids(&[1, 1]).is_err());
        let too_many: Vec<i64> = (1..=(SITE_BAN_BATCH_MAX_TARGETS as i64 + 1)).collect();
        assert!(RelationService::validate_site_ban_batch_user_ids(&too_many).is_err());
    }

    #[test]
    fn remove_site_ban_batch_outcome_serializes_snake_case() {
        let res = SiteBanRemoveBatchResult {
            site_id: 4,
            results: vec![
                SiteBanRemoveBatchTargetResult {
                    user_id: 10,
                    outcome: SiteBanRemoveBatchOutcome::Removed,
                },
                SiteBanRemoveBatchTargetResult {
                    user_id: 11,
                    outcome: SiteBanRemoveBatchOutcome::NotBanned,
                },
                SiteBanRemoveBatchTargetResult {
                    user_id: 0,
                    outcome: SiteBanRemoveBatchOutcome::Invalid,
                },
            ],
        };
        let json = serde_json::to_value(&res).unwrap();
        assert_eq!(json["results"][0]["outcome"], "removed");
        assert_eq!(json["results"][1]["outcome"], "not_banned");
        assert_eq!(json["results"][2]["outcome"], "invalid");
    }

    #[test]
    fn site_ban_data_defaults_and_roundtrips_age_requirement_flag() {
        let legacy: SiteBanData = serde_json::from_value(serde_json::json!({
            "banned_until": null,
            "public_reason": "spam",
            "private_reason": "internal"
        }))
        .unwrap();
        assert!(!legacy.age_requirement_ban);
        let serialized_legacy = serde_json::to_value(&legacy).unwrap();
        assert!(serialized_legacy.get("age_requirement_ban").is_none());

        let age_ban = SiteBanData {
            banned_until: Some(
                Date::from_calendar_date(2030, time::Month::March, 1).unwrap(),
            ),
            public_reason: "Underage applicant".to_owned(),
            private_reason: "Automatic age gate".to_owned(),
            age_requirement_ban: true,
        };
        let serialized = serde_json::to_value(&age_ban).unwrap();
        assert_eq!(serialized["age_requirement_ban"], true);
        let roundtrip: SiteBanData = serde_json::from_value(serialized).unwrap();
        assert_eq!(roundtrip, age_ban);
    }

    #[test]
    fn site_ban_queries_match_legacy_and_namespaced_database_values() {
        let statement = relation::Entity::find()
            .filter(relation_type_condition(RelationType::SiteBan))
            .build(sea_orm::DatabaseBackend::Postgres);

        let sql = statement.to_string();
        assert!(
            sql.contains(r#""relation"."relation_type" IN ('ban', 'site-ban')"#),
            "{sql}"
        );
    }

    #[tokio::test]
    async fn site_ban_service_queries_match_legacy_and_namespaced_database_values() {
        use crate::services::context::test_database::TestDatabase;
        use crate::services::context::test_state::sample_user;
        use crate::types::RelationObjectType;
        use std::net::Ipv4Addr;
        use time::OffsetDateTime;

        let expired_ban = RelationModel {
            relation_id: 9,
            relation_type: RelationType::SiteBan,
            dest_type: RelationObjectType::Site,
            dest_id: 1,
            from_type: RelationObjectType::User,
            from_id: 7,
            metadata: serde_json::json!({
                "banned_until": "2020-01-01",
                "public_reason": "expired",
                "private_reason": "expired"
            }),
            created_by: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        };
        let runtime = TestDatabase::new()
            .rows_once("FROM \"relation\"", [expired_ban])
            .affects("UPDATE \"relation\"", 0)
            .rows("FROM \"user\"", [sample_user(7)])
            .start()
            .await;
        let ctx = runtime.ctx();

        assert_eq!(
            RelationService::lift_expired_site_bans(&ctx).await.unwrap(),
            0
        );
        assert_eq!(
            RelationService::carry_over_site_bans(
                &ctx,
                8,
                "user@example.com",
                IpAddr::V4(Ipv4Addr::LOCALHOST),
            )
            .await
            .unwrap(),
            0,
        );
        assert_eq!(
            RelationService::count_prior_site_bans(&ctx, 1, 7)
                .await
                .unwrap(),
            0,
        );
        assert!(
            RelationService::list_active_age_requirement_bans(&ctx, 1)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            runtime.count(r#""relation"."relation_type" IN ('ban', 'site-ban')"#),
            5,
        );
    }
}
