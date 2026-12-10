/*
 * services/role/sync.rs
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

use super::service::RoleService;
use super::structs::{
    RemoveSiteStaffSync, RemoveSiteStaffSyncOutput, SetSiteStaffSync,
    SiteStaffSyncConfig, SiteStaffSyncOutput, SiteStaffSyncSummary,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::role::{self, Entity as Role, Model as RoleModel};
use crate::models::role_permission::{self, Entity as RolePermission};
use crate::models::site_staff_sync::{self, Entity as SiteStaffSync};
use crate::models::user_role::{self, Entity as UserRole};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::permission::PermissionCache;
use crate::services::role::is_reserved_role_name;
use crate::utils::now;
use sea_orm::sea_query::Expr;
use sea_orm::{ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, Set};
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

pub fn validate_staff_sync_link(target_site_id: i64, source_site_id: i64) -> Result<()> {
    if target_site_id == source_site_id {
        bail!(Error::new(
            "a site cannot synchronize staff from itself",
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

pub fn has_sync_cycle(
    target_site_id: i64,
    source_site_id: i64,
    existing_links: &HashMap<i64, i64>,
) -> bool {
    let mut cursor = Some(source_site_id);
    let mut visited = HashSet::new();
    while let Some(site_id) = cursor {
        if site_id == target_site_id {
            return true;
        }
        if !visited.insert(site_id) {
            return true;
        }
        cursor = existing_links.get(&site_id).copied();
    }
    false
}

fn config_from_model(model: site_staff_sync::Model) -> SiteStaffSyncConfig {
    SiteStaffSyncConfig {
        target_site_id: model.target_site_id,
        source_site_id: model.source_site_id,
        created_by: model.created_by,
        created_at: model.created_at,
        updated_at: model.updated_at,
    }
}

impl RoleService {
    pub async fn get_staff_sync(
        ctx: &ServiceContext<'_>,
        target_site_id: i64,
    ) -> Result<Option<SiteStaffSyncConfig>> {
        let row = SiteStaffSync::find_by_id(target_site_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site staff sync configuration",
                    ErrorType::Role,
                )
            })?;
        Ok(row.map(config_from_model))
    }

    pub async fn set_staff_sync(
        ctx: &ServiceContext<'_>,
        input: SetSiteStaffSync,
    ) -> Result<SiteStaffSyncOutput> {
        validate_staff_sync_link(input.target_site_id, input.source_site_id)?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to configure staff sync from site {} to site {}",
                    input.source_site_id, input.target_site_id,
                ),
                ErrorType::Role,
            )
        };

        let all_links = SiteStaffSync::find()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let link_map: HashMap<i64, i64> = all_links
            .into_iter()
            .map(|row| (row.target_site_id, row.source_site_id))
            .collect();
        if has_sync_cycle(input.target_site_id, input.source_site_id, &link_map) {
            bail!(Error::new(
                "staff sync link would create a synchronization cycle",
                ErrorType::BadRequest,
            ));
        }

        let ts = now();
        let existing = SiteStaffSync::find_by_id(input.target_site_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let saved = match existing {
            Some(existing) => site_staff_sync::ActiveModel {
                target_site_id: Set(existing.target_site_id),
                source_site_id: Set(input.source_site_id),
                created_by: Set(input.actor_user_id),
                updated_at: Set(ts),
                ..Default::default()
            }
            .update(ctx.transaction())
            .await
            .or_raise(make_error)?,
            None => site_staff_sync::ActiveModel {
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
            AuditEvent::SiteStaffSyncSet {
                target_site_id: input.target_site_id,
                source_site_id: input.source_site_id,
                actor_user_id: input.actor_user_id,
            },
        )
        .await
        .or_raise(make_error)?;

        let summary = Self::sync_staff_from_source(
            ctx,
            input.target_site_id,
            input.actor_user_id,
            input.ip_address,
        )
        .await
        .or_raise(make_error)?;

        Ok(SiteStaffSyncOutput {
            config: config_from_model(saved),
            summary,
        })
    }

    pub async fn remove_staff_sync(
        ctx: &ServiceContext<'_>,
        input: RemoveSiteStaffSync,
    ) -> Result<RemoveSiteStaffSyncOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to remove staff sync for site {}",
                    input.target_site_id,
                ),
                ErrorType::Role,
            )
        };

        let existing = SiteStaffSync::find_by_id(input.target_site_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "site {} does not have staff synchronization enabled",
                        input.target_site_id,
                    ),
                    ErrorType::BadRequest,
                )
            })?;

        let source_site_id = existing.source_site_id;
        SiteStaffSync::delete_by_id(input.target_site_id)
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let mut assignments_revoked = 0usize;
        if !input.keep_synced_roles {
            let target_roles = Role::find()
                .filter(
                    Condition::all()
                        .add(role::Column::SiteId.eq(input.target_site_id))
                        .add(role::Column::DeletedAt.is_null())
                        .add(role::Column::IsVirtual.eq(false)),
                )
                .all(ctx.transaction())
                .await
                .or_raise(make_error)?;
            let custom_role_ids: Vec<i64> = target_roles
                .into_iter()
                .filter(|r| !is_reserved_role_name(&r.name))
                .map(|r| r.role_id)
                .collect();
            if !custom_role_ids.is_empty() {
                let res = UserRole::update_many()
                    .col_expr(user_role::Column::DeletedAt, Expr::value(Some(now())))
                    .filter(
                        Condition::all()
                            .add(user_role::Column::SiteId.eq(input.target_site_id))
                            .add(user_role::Column::RoleId.is_in(custom_role_ids))
                            .add(user_role::Column::DeletedAt.is_null()),
                    )
                    .exec(ctx.transaction())
                    .await
                    .or_raise(make_error)?;
                assignments_revoked = res.rows_affected as usize;
            }
            PermissionCache::defer_invalidate_site(ctx, input.target_site_id)
                .or_raise(make_error)?;
        }

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::SiteStaffSyncRemove {
                target_site_id: input.target_site_id,
                source_site_id,
                actor_user_id: input.actor_user_id,
                keep_synced_roles: input.keep_synced_roles,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(RemoveSiteStaffSyncOutput {
            target_site_id: input.target_site_id,
            source_site_id,
            keep_synced_roles: input.keep_synced_roles,
            assignments_revoked,
        })
    }

    pub async fn sync_staff_from_source(
        ctx: &ServiceContext<'_>,
        target_site_id: i64,
        actor_user_id: i64,
        _ip_address: IpAddr,
    ) -> Result<SiteStaffSyncSummary> {
        let make_error = || {
            Error::new(
                format!("failed to synchronize staff for site {target_site_id}"),
                ErrorType::Role,
            )
        };

        let sync_row = SiteStaffSync::find_by_id(target_site_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "site {target_site_id} does not have staff synchronization enabled",
                    ),
                    ErrorType::BadRequest,
                )
            })?;
        let source_site_id = sync_row.source_site_id;
        let txn = ctx.transaction();
        let ts = now();

        let source_roles = Role::find()
            .filter(
                Condition::all()
                    .add(role::Column::SiteId.eq(source_site_id))
                    .add(role::Column::DeletedAt.is_null())
                    .add(role::Column::IsVirtual.eq(false)),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;
        let target_roles = Role::find()
            .filter(
                Condition::all()
                    .add(role::Column::SiteId.eq(target_site_id))
                    .add(role::Column::DeletedAt.is_null())
                    .add(role::Column::IsVirtual.eq(false)),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let mut target_by_name: HashMap<String, RoleModel> = target_roles
            .into_iter()
            .map(|r| (r.name.clone(), r))
            .collect();
        let mut source_to_target_role_id: HashMap<i64, i64> = HashMap::new();

        let mut summary = SiteStaffSyncSummary {
            target_site_id,
            source_site_id,
            ..Default::default()
        };

        for src_role in &source_roles {
            if let Some(existing) = target_by_name.get(&src_role.name) {
                source_to_target_role_id.insert(src_role.role_id, existing.role_id);
                if existing.description != src_role.description
                    || existing.require_mfa != src_role.require_mfa
                {
                    role::ActiveModel {
                        role_id: Set(existing.role_id),
                        description: Set(src_role.description.clone()),
                        require_mfa: Set(src_role.require_mfa),
                        revision: Set(existing.revision + 1),
                        updated_at: Set(Some(ts)),
                        ..Default::default()
                    }
                    .update(txn)
                    .await
                    .or_raise(make_error)?;
                    summary.roles_updated += 1;
                }
            } else {
                let created = role::ActiveModel {
                    site_id: Set(target_site_id),
                    name: Set(src_role.name.clone()),
                    description: Set(src_role.description.clone()),
                    is_virtual: Set(false),
                    require_mfa: Set(src_role.require_mfa),
                    parent_role_id: Set(None),
                    created_at: Set(ts),
                    ..Default::default()
                }
                .insert(txn)
                .await
                .or_raise(make_error)?;
                source_to_target_role_id.insert(src_role.role_id, created.role_id);
                target_by_name.insert(created.name.clone(), created);
                summary.roles_created += 1;
            }
        }

        for src_role in &source_roles {
            let Some(&target_role_id) = source_to_target_role_id.get(&src_role.role_id)
            else {
                continue;
            };
            let mapped_parent = src_role
                .parent_role_id
                .and_then(|pid| source_to_target_role_id.get(&pid).copied());
            role::ActiveModel {
                role_id: Set(target_role_id),
                parent_role_id: Set(mapped_parent),
                ..Default::default()
            }
            .update(txn)
            .await
            .or_raise(make_error)?;
        }

        let source_perms = RolePermission::find()
            .filter(
                Condition::all()
                    .add(role_permission::Column::SiteId.eq(source_site_id))
                    .add(role_permission::Column::ResourceCategoryId.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        for (&src_role_id, &target_role_id) in &source_to_target_role_id {
            RolePermission::delete_many()
                .filter(
                    Condition::all()
                        .add(role_permission::Column::SiteId.eq(target_site_id))
                        .add(role_permission::Column::RoleId.eq(target_role_id))
                        .add(role_permission::Column::ResourceCategoryId.is_null()),
                )
                .exec(txn)
                .await
                .or_raise(make_error)?;

            for perm in source_perms.iter().filter(|p| p.role_id == src_role_id) {
                role_permission::ActiveModel {
                    site_id: Set(target_site_id),
                    role_id: Set(target_role_id),
                    resource_type: Set(perm.resource_type),
                    resource_category_id: Set(None),
                    action: Set(perm.action),
                    ..Default::default()
                }
                .insert(txn)
                .await
                .or_raise(make_error)?;
                summary.permissions_synced += 1;
            }
        }

        let source_assignments = UserRole::find()
            .filter(
                Condition::all()
                    .add(user_role::Column::SiteId.eq(source_site_id))
                    .add(user_role::Column::DeletedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;
        let target_assignments = UserRole::find()
            .filter(
                Condition::all()
                    .add(user_role::Column::SiteId.eq(target_site_id))
                    .add(user_role::Column::DeletedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let desired: HashSet<(i64, i64)> = source_assignments
            .iter()
            .filter_map(|ua| {
                source_to_target_role_id
                    .get(&ua.role_id)
                    .map(|&target_role_id| (ua.user_id, target_role_id))
            })
            .collect();
        let current: HashSet<(i64, i64)> = target_assignments
            .iter()
            .map(|ua| (ua.user_id, ua.role_id))
            .collect();

        for &(user_id, target_role_id) in desired.difference(&current) {
            user_role::ActiveModel {
                user_id: Set(user_id),
                role_id: Set(target_role_id),
                site_id: Set(target_site_id),
                assigned_at: Set(ts),
                assigned_by: Set(actor_user_id),
                expires_at: Set(None),
                deleted_at: Set(None),
            }
            .insert(txn)
            .await
            .or_raise(make_error)?;
            summary.assignments_granted += 1;
        }

        let managed_target_role_ids: HashSet<i64> =
            source_to_target_role_id.values().copied().collect();
        for &(user_id, target_role_id) in current.difference(&desired) {
            if !managed_target_role_ids.contains(&target_role_id) {
                continue;
            }
            UserRole::update_many()
                .col_expr(user_role::Column::DeletedAt, Expr::value(Some(ts)))
                .filter(
                    Condition::all()
                        .add(user_role::Column::SiteId.eq(target_site_id))
                        .add(user_role::Column::UserId.eq(user_id))
                        .add(user_role::Column::RoleId.eq(target_role_id))
                        .add(user_role::Column::DeletedAt.is_null()),
                )
                .exec(txn)
                .await
                .or_raise(make_error)?;
            summary.assignments_revoked += 1;
        }

        PermissionCache::defer_invalidate_site(ctx, target_site_id)
            .or_raise(make_error)?;

        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_staff_sync_rejects_self_link() {
        let err = validate_staff_sync_link(10, 10).unwrap_err();
        assert_eq!(err.error_type, ErrorType::BadRequest);
        assert!(validate_staff_sync_link(10, 20).is_ok());
    }

    #[test]
    fn sync_cycle_detection_blocks_direct_and_transitive_cycles() {
        let mut links = HashMap::new();
        links.insert(2, 1);
        links.insert(3, 2);

        assert!(has_sync_cycle(1, 2, &links));
        assert!(has_sync_cycle(1, 3, &links));
        assert!(!has_sync_cycle(4, 3, &links));
        assert!(!has_sync_cycle(4, 1, &links));
    }
}
