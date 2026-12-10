/*
 * services/relation/site_ban_sync.rs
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
use super::site_ban::{CreateSiteBan, GetSiteBan, RemoveSiteBan, SiteBanData};
use super::structs::relation_type_condition;
use crate::constants::SYSTEM_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::relation::{self, Entity as Relation};
use crate::models::site_ban_mirror::{self, Entity as SiteBanMirror};
use crate::models::site_ban_sync::{self, Entity as SiteBanSync};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::role::has_sync_cycle;
use crate::types::RelationType;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    Set,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone)]
pub struct SetSiteBanSync {
    pub target_site_id: i64,
    pub source_site_id: i64,
    pub actor_user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RemoveSiteBanSync {
    pub target_site_id: i64,
    pub actor_user_id: i64,
    #[serde(default = "default_keep_mirrored_bans")]
    pub keep_mirrored_bans: bool,
    #[serde(default)]
    pub reason: String,
    pub ip_address: IpAddr,
}

const fn default_keep_mirrored_bans() -> bool {
    true
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteBanSyncConfig {
    pub target_site_id: i64,
    pub source_site_id: i64,
    pub created_by: i64,
    pub mirrored_ban_count: u64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Serialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteBanSyncSummary {
    pub target_site_id: i64,
    pub source_site_id: i64,
    pub bans_mirrored: usize,
    pub bans_removed: usize,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteBanSyncOutput {
    pub config: SiteBanSyncConfig,
    pub summary: SiteBanSyncSummary,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct RemoveSiteBanSyncOutput {
    pub target_site_id: i64,
    pub source_site_id: i64,
    pub keep_mirrored_bans: bool,
    pub bans_removed: usize,
}

pub fn validate_ban_sync_link(target_site_id: i64, source_site_id: i64) -> Result<()> {
    if target_site_id == source_site_id {
        bail!(Error::new(
            "a site cannot mirror its own ban list",
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

impl RelationService {
    pub async fn get_site_ban_sync(
        ctx: &ServiceContext<'_>,
        target_site_id: i64,
    ) -> Result<Option<SiteBanSyncConfig>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to load ban sync configuration for site {target_site_id}"
                ),
                ErrorType::SiteBanRelation,
            )
        };
        let Some(row) = SiteBanSync::find_by_id(target_site_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
        else {
            return Ok(None);
        };
        let mirrored_ban_count = SiteBanMirror::find()
            .filter(site_ban_mirror::Column::TargetSiteId.eq(target_site_id))
            .count(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(Some(SiteBanSyncConfig {
            target_site_id: row.target_site_id,
            source_site_id: row.source_site_id,
            created_by: row.created_by,
            mirrored_ban_count,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }

    pub async fn set_site_ban_sync(
        ctx: &ServiceContext<'_>,
        input: SetSiteBanSync,
    ) -> Result<SiteBanSyncOutput> {
        validate_ban_sync_link(input.target_site_id, input.source_site_id)?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to configure ban sync from site {} to site {}",
                    input.source_site_id, input.target_site_id,
                ),
                ErrorType::SiteBanRelation,
            )
        };

        let all_links = SiteBanSync::find()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let link_map: HashMap<i64, i64> = all_links
            .into_iter()
            .map(|row| (row.target_site_id, row.source_site_id))
            .collect();
        if has_sync_cycle(input.target_site_id, input.source_site_id, &link_map) {
            bail!(Error::new(
                "ban sync link would create a synchronization cycle",
                ErrorType::BadRequest,
            ));
        }

        let ts = now();
        let existing = SiteBanSync::find_by_id(input.target_site_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let saved = match existing {
            Some(existing) => site_ban_sync::ActiveModel {
                target_site_id: Set(existing.target_site_id),
                source_site_id: Set(input.source_site_id),
                created_by: Set(input.actor_user_id),
                updated_at: Set(ts),
                ..Default::default()
            }
            .update(ctx.transaction())
            .await
            .or_raise(make_error)?,
            None => site_ban_sync::ActiveModel {
                target_site_id: Set(input.target_site_id),
                source_site_id: Set(input.source_site_id),
                created_by: Set(input.actor_user_id),
                created_at: Set(ts),
                updated_at: Set(ts),
            }
            .insert(ctx.transaction())
            .await
            .or_raise(make_error)?,
        };

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::SiteBanSyncSet {
                target_site_id: input.target_site_id,
                source_site_id: input.source_site_id,
                actor_user_id: input.actor_user_id,
            },
        )
        .await
        .or_raise(make_error)?;

        let summary = Self::sync_site_bans_from_source(
            ctx,
            input.target_site_id,
            input.actor_user_id,
            input.ip_address,
        )
        .await
        .or_raise(make_error)?;

        let mirrored_ban_count = SiteBanMirror::find()
            .filter(site_ban_mirror::Column::TargetSiteId.eq(input.target_site_id))
            .count(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Ok(SiteBanSyncOutput {
            config: SiteBanSyncConfig {
                target_site_id: saved.target_site_id,
                source_site_id: saved.source_site_id,
                created_by: saved.created_by,
                mirrored_ban_count,
                created_at: saved.created_at,
                updated_at: saved.updated_at,
            },
            summary,
        })
    }

    pub async fn remove_site_ban_sync(
        ctx: &ServiceContext<'_>,
        input: RemoveSiteBanSync,
    ) -> Result<RemoveSiteBanSyncOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to remove ban sync for site {}",
                    input.target_site_id,
                ),
                ErrorType::SiteBanRelation,
            )
        };

        let existing = SiteBanSync::find_by_id(input.target_site_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "site {} does not have ban list synchronization enabled",
                        input.target_site_id,
                    ),
                    ErrorType::BadRequest,
                )
            })?;
        let source_site_id = existing.source_site_id;

        SiteBanSync::delete_by_id(input.target_site_id)
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let mirrors = SiteBanMirror::find()
            .filter(site_ban_mirror::Column::TargetSiteId.eq(input.target_site_id))
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        SiteBanMirror::delete_many()
            .filter(site_ban_mirror::Column::TargetSiteId.eq(input.target_site_id))
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let mut bans_removed = 0usize;
        if !input.keep_mirrored_bans {
            let reason = if input.reason.trim().is_empty() {
                "Mirrored ban list synchronization disabled"
            } else {
                input.reason.as_str()
            };
            for mirror in mirrors {
                if Self::get_optional_site_ban(
                    ctx,
                    GetSiteBan {
                        site_id: input.target_site_id,
                        user_id: mirror.user_id,
                    },
                )
                .await
                .or_raise(make_error)?
                .is_some()
                {
                    Self::remove_site_ban(
                        ctx,
                        RemoveSiteBan {
                            site_id: input.target_site_id,
                            user_id: mirror.user_id,
                            removed_by: input.actor_user_id,
                        },
                        input.ip_address,
                        reason,
                    )
                    .await
                    .or_raise(make_error)?;
                    bans_removed += 1;
                }
            }
        }

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::SiteBanSyncRemove {
                target_site_id: input.target_site_id,
                source_site_id,
                actor_user_id: input.actor_user_id,
                keep_mirrored_bans: input.keep_mirrored_bans,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(RemoveSiteBanSyncOutput {
            target_site_id: input.target_site_id,
            source_site_id,
            keep_mirrored_bans: input.keep_mirrored_bans,
            bans_removed,
        })
    }

    pub async fn sync_site_bans_from_source(
        ctx: &ServiceContext<'_>,
        target_site_id: i64,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<SiteBanSyncSummary> {
        let make_error = || {
            Error::new(
                format!("failed to sync bans for site {target_site_id}"),
                ErrorType::SiteBanRelation,
            )
        };

        let sync_row = SiteBanSync::find_by_id(target_site_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "site {target_site_id} does not have ban list synchronization enabled",
                    ),
                    ErrorType::BadRequest,
                )
            })?;
        let source_site_id = sync_row.source_site_id;
        let today = now().date();

        let source_bans = Relation::find()
            .filter(
                Condition::all()
                    .add(relation_type_condition(RelationType::SiteBan))
                    .add(relation::Column::DestId.eq(source_site_id))
                    .add(relation::Column::DeletedAt.is_null())
                    .add(relation::Column::OverwrittenAt.is_null()),
            )
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let mut active_source_users = HashSet::new();
        let mut bans_mirrored = 0usize;

        for ban in source_bans {
            let metadata: SiteBanData =
                serde_json::from_value(ban.metadata).or_raise(make_error)?;
            if metadata.banned_until.is_some_and(|until| until < today) {
                continue;
            }
            let user_id = ban.from_id;
            active_source_users.insert(user_id);

            let already_banned = Self::active_site_ban_exists(
                ctx,
                GetSiteBan {
                    site_id: target_site_id,
                    user_id,
                },
            )
            .await
            .or_raise(make_error)?;

            if !already_banned {
                Self::create_site_ban(
                    ctx,
                    CreateSiteBan {
                        site_id: target_site_id,
                        user_id,
                        metadata,
                        created_by: actor_user_id,
                    },
                    ip_address,
                )
                .await
                .or_raise(make_error)?;
                Self::upsert_ban_mirror(ctx, target_site_id, source_site_id, user_id)
                    .await
                    .or_raise(make_error)?;
                bans_mirrored += 1;
            }
        }

        let existing_mirrors = SiteBanMirror::find()
            .filter(site_ban_mirror::Column::TargetSiteId.eq(target_site_id))
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let mut bans_removed = 0usize;
        for mirror in existing_mirrors {
            if !active_source_users.contains(&mirror.user_id) {
                SiteBanMirror::delete_by_id((target_site_id, mirror.user_id))
                    .exec(ctx.transaction())
                    .await
                    .or_raise(make_error)?;
                if Self::get_optional_site_ban(
                    ctx,
                    GetSiteBan {
                        site_id: target_site_id,
                        user_id: mirror.user_id,
                    },
                )
                .await
                .or_raise(make_error)?
                .is_some()
                {
                    Self::remove_site_ban(
                        ctx,
                        RemoveSiteBan {
                            site_id: target_site_id,
                            user_id: mirror.user_id,
                            removed_by: actor_user_id,
                        },
                        ip_address,
                        "Mirrored ban removed on source site",
                    )
                    .await
                    .or_raise(make_error)?;
                    bans_removed += 1;
                }
            }
        }

        Ok(SiteBanSyncSummary {
            target_site_id,
            source_site_id,
            bans_mirrored,
            bans_removed,
        })
    }

    pub(crate) async fn propagate_mirrored_site_ban(
        ctx: &ServiceContext<'_>,
        source_site_id: i64,
        user_id: i64,
        metadata: &SiteBanData,
        ip_address: IpAddr,
    ) -> Result<()> {
        let mut queue = vec![source_site_id];
        let mut visited = HashSet::from([source_site_id]);

        while let Some(current_source) = queue.pop() {
            let targets = SiteBanSync::find()
                .filter(site_ban_sync::Column::SourceSiteId.eq(current_source))
                .all(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load mirrored ban targets",
                        ErrorType::SiteBanRelation,
                    )
                })?;
            for link in targets {
                if !visited.insert(link.target_site_id) {
                    continue;
                }
                let already_banned = Self::active_site_ban_exists(
                    ctx,
                    GetSiteBan {
                        site_id: link.target_site_id,
                        user_id,
                    },
                )
                .await?;
                if !already_banned {
                    Self::create_site_ban_without_propagation(
                        ctx,
                        CreateSiteBan {
                            site_id: link.target_site_id,
                            user_id,
                            metadata: metadata.clone(),
                            created_by: SYSTEM_USER_ID,
                        },
                        ip_address,
                    )
                    .await?;
                    Self::upsert_ban_mirror(
                        ctx,
                        link.target_site_id,
                        current_source,
                        user_id,
                    )
                    .await?;
                }
                queue.push(link.target_site_id);
            }
        }
        Ok(())
    }

    pub(crate) async fn propagate_mirrored_site_unban(
        ctx: &ServiceContext<'_>,
        source_site_id: i64,
        user_id: i64,
        ip_address: IpAddr,
        reason: &str,
    ) -> Result<()> {
        let mut queue = vec![source_site_id];
        let mut visited = HashSet::from([source_site_id]);

        while let Some(current_source) = queue.pop() {
            let mirrors = SiteBanMirror::find()
                .filter(
                    Condition::all()
                        .add(site_ban_mirror::Column::SourceSiteId.eq(current_source))
                        .add(site_ban_mirror::Column::UserId.eq(user_id)),
                )
                .all(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load mirrored bans for removal",
                        ErrorType::SiteBanRelation,
                    )
                })?;
            for mirror in mirrors {
                if !visited.insert(mirror.target_site_id) {
                    continue;
                }
                SiteBanMirror::delete_by_id((mirror.target_site_id, user_id))
                    .exec(ctx.transaction())
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to delete mirrored ban record",
                            ErrorType::SiteBanRelation,
                        )
                    })?;
                if Self::get_optional_site_ban(
                    ctx,
                    GetSiteBan {
                        site_id: mirror.target_site_id,
                        user_id,
                    },
                )
                .await?
                .is_some()
                {
                    Self::remove_site_ban_without_propagation(
                        ctx,
                        RemoveSiteBan {
                            site_id: mirror.target_site_id,
                            user_id,
                            removed_by: SYSTEM_USER_ID,
                        },
                        ip_address,
                        reason,
                    )
                    .await?;
                }
                queue.push(mirror.target_site_id);
            }
        }
        Ok(())
    }

    async fn upsert_ban_mirror(
        ctx: &ServiceContext<'_>,
        target_site_id: i64,
        source_site_id: i64,
        user_id: i64,
    ) -> Result<()> {
        let existing = SiteBanMirror::find_by_id((target_site_id, user_id))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query site ban mirror record",
                    ErrorType::SiteBanRelation,
                )
            })?;
        if existing.is_none() {
            site_ban_mirror::ActiveModel {
                target_site_id: Set(target_site_id),
                source_site_id: Set(source_site_id),
                user_id: Set(user_id),
                created_at: Set(now()),
            }
            .insert(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to record mirrored site ban",
                    ErrorType::SiteBanRelation,
                )
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_ban_sync_rejects_self_link() {
        let err = validate_ban_sync_link(7, 7).unwrap_err();
        assert_eq!(err.error_type, ErrorType::BadRequest);
        assert!(validate_ban_sync_link(7, 8).is_ok());
    }

    #[test]
    fn remove_site_ban_sync_defaults_to_keeping_mirrored_bans() {
        let input: RemoveSiteBanSync = serde_json::from_str(
            r#"{"target_site_id":2,"actor_user_id":1,"ip_address":"127.0.0.1"}"#,
        )
        .unwrap();
        assert!(input.keep_mirrored_bans);
        assert!(input.reason.is_empty());
    }
}
