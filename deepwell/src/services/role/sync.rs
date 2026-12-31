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
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter,
    Set, Statement,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use time::OffsetDateTime;

const STAFF_SYNC_INSERT_BATCH: usize = 5_000;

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

        let target_by_name: HashMap<String, RoleModel> = target_roles
            .into_iter()
            .map(|r| (r.name.clone(), r))
            .collect();
        let mut source_to_target_role_id: HashMap<i64, i64> = HashMap::new();

        let mut summary = SiteStaffSyncSummary {
            target_site_id,
            source_site_id,
            ..Default::default()
        };

        let mut updated_roles = (Vec::new(), Vec::new(), Vec::new());
        let mut created_roles = Vec::new();
        for src_role in &source_roles {
            if let Some(existing) = target_by_name.get(&src_role.name) {
                source_to_target_role_id.insert(src_role.role_id, existing.role_id);
                if existing.description != src_role.description
                    || existing.require_mfa != src_role.require_mfa
                {
                    updated_roles.0.push(existing.role_id);
                    updated_roles.1.push(src_role.description.clone());
                    updated_roles.2.push(src_role.require_mfa);
                }
            } else {
                created_roles.push(role::ActiveModel {
                    site_id: Set(target_site_id),
                    name: Set(src_role.name.clone()),
                    description: Set(src_role.description.clone()),
                    is_virtual: Set(false),
                    require_mfa: Set(src_role.require_mfa),
                    parent_role_id: Set(None),
                    created_at: Set(ts),
                    ..Default::default()
                });
            }
        }

        if !updated_roles.0.is_empty() {
            summary.roles_updated = updated_roles.0.len();
            let (role_ids, descriptions, require_mfa) = updated_roles;
            txn.execute_raw(Statement::from_sql_and_values(
                txn.get_database_backend(),
                r#"
                UPDATE role
                SET description = source.description,
                    require_mfa = source.require_mfa,
                    revision = role.revision + 1,
                    updated_at = $4
                FROM UNNEST($1::BIGINT[], $2::TEXT[], $3::BOOLEAN[])
                    AS source (role_id, description, require_mfa)
                WHERE role.role_id = source.role_id
                "#,
                [
                    role_ids.into(),
                    descriptions.into(),
                    require_mfa.into(),
                    ts.into(),
                ],
            ))
            .await
            .or_raise(make_error)?;
        }
        if !created_roles.is_empty() {
            summary.roles_created = created_roles.len();
            let source_by_name = source_roles
                .iter()
                .map(|src_role| (src_role.name.as_str(), src_role.role_id))
                .collect::<HashMap<_, _>>();
            let created = Role::insert_many(created_roles)
                .exec_with_returning(txn)
                .await
                .or_raise(make_error)?;
            source_to_target_role_id.extend(created.iter().filter_map(|created| {
                source_by_name
                    .get(created.name.as_str())
                    .map(|&source_role_id| (source_role_id, created.role_id))
            }));
        }

        let mut parented_roles = (Vec::new(), Vec::new());
        let mut top_level_role_ids = Vec::new();
        for src_role in &source_roles {
            let Some(&target_role_id) = source_to_target_role_id.get(&src_role.role_id)
            else {
                continue;
            };
            let mapped_parent = src_role
                .parent_role_id
                .and_then(|pid| source_to_target_role_id.get(&pid).copied());
            match mapped_parent {
                Some(parent_role_id) => {
                    parented_roles.0.push(target_role_id);
                    parented_roles.1.push(parent_role_id);
                }
                None => top_level_role_ids.push(target_role_id),
            }
        }
        if !parented_roles.0.is_empty() {
            let (role_ids, parent_role_ids) = parented_roles;
            txn.execute_raw(Statement::from_sql_and_values(
                txn.get_database_backend(),
                r#"
                UPDATE role
                SET parent_role_id = source.parent_role_id
                FROM UNNEST($1::BIGINT[], $2::BIGINT[])
                    AS source (role_id, parent_role_id)
                WHERE role.role_id = source.role_id
                  AND role.parent_role_id IS DISTINCT FROM source.parent_role_id
                "#,
                [role_ids.into(), parent_role_ids.into()],
            ))
            .await
            .or_raise(make_error)?;
        }
        if !top_level_role_ids.is_empty() {
            Role::update_many()
                .col_expr(role::Column::ParentRoleId, Expr::value(None::<i64>))
                .filter(role::Column::RoleId.eq_any(top_level_role_ids))
                .filter(role::Column::ParentRoleId.is_not_null())
                .exec(txn)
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

        let managed_target_role_ids: HashSet<i64> =
            source_to_target_role_id.values().copied().collect();
        if !managed_target_role_ids.is_empty() {
            RolePermission::delete_many()
                .filter(
                    Condition::all()
                        .add(role_permission::Column::SiteId.eq(target_site_id))
                        .add(
                            role_permission::Column::RoleId
                                .eq_any(managed_target_role_ids.iter().copied()),
                        )
                        .add(role_permission::Column::ResourceCategoryId.is_null()),
                )
                .exec(txn)
                .await
                .or_raise(make_error)?;
        }
        let mut permissions = source_perms
            .iter()
            .filter_map(|perm| {
                let &target_role_id = source_to_target_role_id.get(&perm.role_id)?;
                Some(role_permission::ActiveModel {
                    site_id: Set(target_site_id),
                    role_id: Set(target_role_id),
                    resource_type: Set(perm.resource_type),
                    resource_category_id: Set(None),
                    action: Set(perm.action),
                    ..Default::default()
                })
            })
            .collect::<Vec<_>>();
        summary.permissions_synced = permissions.len();
        while !permissions.is_empty() {
            let batch =
                permissions.drain(..permissions.len().min(STAFF_SYNC_INSERT_BATCH));
            RolePermission::insert_many(batch)
                .exec_without_returning(txn)
                .await
                .or_raise(make_error)?;
        }

        let source_assignments = UserRole::find()
            .filter(
                Condition::all()
                    .add(user_role::Column::SiteId.eq(source_site_id))
                    .add(Self::assignment_in_force(ts)),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;
        let target_assignments = UserRole::find()
            .filter(
                Condition::all()
                    .add(user_role::Column::SiteId.eq(target_site_id))
                    .add(Self::assignment_in_force(ts)),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let desired: BTreeMap<(i64, i64), Option<OffsetDateTime>> = source_assignments
            .iter()
            .filter_map(|ua| {
                source_to_target_role_id
                    .get(&ua.role_id)
                    .map(|&target_role_id| ((ua.user_id, target_role_id), ua.expires_at))
            })
            .collect();
        let current: BTreeMap<(i64, i64), user_role::Model> = target_assignments
            .into_iter()
            .map(|ua| ((ua.user_id, ua.role_id), ua))
            .collect();

        let mut granted = desired
            .iter()
            .filter(|(key, _)| !current.contains_key(*key))
            .map(
                |(&(user_id, target_role_id), &expires_at)| user_role::ActiveModel {
                    user_id: Set(user_id),
                    role_id: Set(target_role_id),
                    site_id: Set(target_site_id),
                    assigned_at: Set(ts),
                    assigned_by: Set(actor_user_id),
                    expires_at: Set(expires_at),
                    deleted_at: Set(None),
                },
            )
            .collect::<Vec<_>>();
        summary.assignments_granted = granted.len();
        while !granted.is_empty() {
            let batch = granted.drain(..granted.len().min(STAFF_SYNC_INSERT_BATCH));
            UserRole::insert_many(batch)
                .on_conflict(Self::replace_lapsed_assignment(ts))
                .exec_without_returning(txn)
                .await
                .or_raise(make_error)?;
        }

        let (set_expiry, clear_expiry): (Vec<_>, Vec<_>) = desired
            .iter()
            .filter_map(|(&(user_id, role_id), &expires_at)| {
                current
                    .get(&(user_id, role_id))
                    .filter(|assignment| assignment.expires_at != expires_at)
                    .map(|_| (user_id, role_id, expires_at))
            })
            .partition(|(_, _, expires_at)| expires_at.is_some());
        if !set_expiry.is_empty() {
            let user_ids: Vec<i64> =
                set_expiry.iter().map(|(user_id, _, _)| *user_id).collect();
            let role_ids: Vec<i64> =
                set_expiry.iter().map(|(_, role_id, _)| *role_id).collect();
            let expires_at: Vec<OffsetDateTime> = set_expiry
                .iter()
                .filter_map(|(_, _, expires_at)| *expires_at)
                .collect();
            txn.execute_raw(Statement::from_sql_and_values(
                txn.get_database_backend(),
                r#"
                UPDATE user_role
                SET expires_at = source.expires_at
                FROM UNNEST($2::BIGINT[], $3::BIGINT[], $4::TIMESTAMPTZ[])
                    AS source (user_id, role_id, expires_at)
                WHERE user_role.site_id = $1
                  AND user_role.user_id = source.user_id
                  AND user_role.role_id = source.role_id
                  AND user_role.deleted_at IS NULL
                  AND user_role.expires_at IS DISTINCT FROM source.expires_at
                "#,
                [
                    target_site_id.into(),
                    user_ids.into(),
                    role_ids.into(),
                    expires_at.into(),
                ],
            ))
            .await
            .or_raise(make_error)?;
        }
        if !clear_expiry.is_empty() {
            let user_ids: Vec<i64> = clear_expiry
                .iter()
                .map(|(user_id, _, _)| *user_id)
                .collect();
            let role_ids: Vec<i64> = clear_expiry
                .iter()
                .map(|(_, role_id, _)| *role_id)
                .collect();
            txn.execute_raw(Statement::from_sql_and_values(
                txn.get_database_backend(),
                r#"
                UPDATE user_role
                SET expires_at = NULL
                FROM UNNEST($2::BIGINT[], $3::BIGINT[]) AS cleared (user_id, role_id)
                WHERE user_role.site_id = $1
                  AND user_role.user_id = cleared.user_id
                  AND user_role.role_id = cleared.role_id
                  AND user_role.deleted_at IS NULL
                  AND user_role.expires_at IS NOT NULL
                "#,
                [target_site_id.into(), user_ids.into(), role_ids.into()],
            ))
            .await
            .or_raise(make_error)?;
        }

        let (user_ids, role_ids): (Vec<i64>, Vec<i64>) = current
            .keys()
            .filter(|key| !desired.contains_key(*key))
            .filter(|(_, role_id)| managed_target_role_ids.contains(role_id))
            .copied()
            .unzip();
        if !user_ids.is_empty() {
            summary.assignments_revoked = user_ids.len();
            txn.execute_raw(Statement::from_sql_and_values(
                txn.get_database_backend(),
                r#"
                UPDATE user_role
                SET deleted_at = $4
                FROM UNNEST($2::BIGINT[], $3::BIGINT[]) AS revoked (user_id, role_id)
                WHERE user_role.site_id = $1
                  AND user_role.user_id = revoked.user_id
                  AND user_role.role_id = revoked.role_id
                  AND user_role.deleted_at IS NULL
                "#,
                [
                    target_site_id.into(),
                    user_ids.into(),
                    role_ids.into(),
                    ts.into(),
                ],
            ))
            .await
            .or_raise(make_error)?;
        }

        PermissionCache::defer_invalidate_site(ctx, target_site_id)
            .or_raise(make_error)?;

        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::SYSTEM_IP_ADDRESS;
    use crate::services::context::test_state::state_with_database;
    use crate::types::{Action, Resource};
    use sea_orm::{DbBackend, MockDatabase, MockExecResult, TransactionTrait};
    use time::OffsetDateTime;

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

    const SOURCE: i64 = 2;
    const TARGET: i64 = 1;

    fn role_model(
        role_id: i64,
        site_id: i64,
        name: &str,
        parent_role_id: Option<i64>,
    ) -> RoleModel {
        RoleModel {
            role_id,
            site_id,
            name: name.to_owned(),
            description: String::new(),
            from_wikidot: false,
            is_virtual: false,
            require_mfa: false,
            parent_role_id,
            revision: 0,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
        }
    }

    fn permission(role_id: i64, action: Action) -> role_permission::Model {
        role_permission::Model {
            permission_id: role_id,
            role_id,
            site_id: SOURCE,
            resource_type: Resource::Page,
            resource_category_id: None,
            action,
        }
    }

    fn assignment_with_expiry(
        user_id: i64,
        role_id: i64,
        site_id: i64,
        expires_at: Option<OffsetDateTime>,
    ) -> user_role::Model {
        user_role::Model {
            user_id,
            role_id,
            site_id,
            assigned_at: OffsetDateTime::UNIX_EPOCH,
            assigned_by: 1,
            expires_at,
            deleted_at: None,
        }
    }

    fn assignment(user_id: i64, role_id: i64, site_id: i64) -> user_role::Model {
        assignment_with_expiry(user_id, role_id, site_id, None)
    }

    fn sync_row() -> site_staff_sync::Model {
        site_staff_sync::Model {
            target_site_id: TARGET,
            source_site_id: SOURCE,
            created_by: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    async fn sync(db: MockDatabase) -> (Result<SiteStaffSyncSummary>, Vec<String>) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let summary =
            RoleService::sync_staff_from_source(&ctx, TARGET, 1, SYSTEM_IP_ADDRESS).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let writes = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(|statement| {
                let sql = statement.to_string();
                sql.split_whitespace().collect::<Vec<_>>().join(" ")
            })
            .filter(|sql| {
                ["INSERT", "UPDATE", "DELETE"]
                    .iter()
                    .any(|verb| sql.starts_with(verb))
            })
            .collect();
        (summary, writes)
    }

    #[tokio::test]
    async fn sync_writes_each_table_in_bulk() {
        let changed = RoleModel {
            description: "renewed".to_owned(),
            require_mfa: true,
            ..role_model(21, SOURCE, "kept", None)
        };
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sync_row()]])
            .append_query_results([[
                changed,
                role_model(22, SOURCE, "first", Some(21)),
                role_model(23, SOURCE, "second", Some(22)),
                role_model(24, SOURCE, "third", Some(99)),
            ]])
            .append_query_results([[
                role_model(11, TARGET, "kept", None),
                role_model(12, TARGET, "unmanaged", None),
            ]])
            .append_query_results([[
                role_model(15, TARGET, "third", None),
                role_model(14, TARGET, "second", None),
                role_model(13, TARGET, "first", None),
            ]])
            .append_query_results([[
                permission(21, Action::View),
                permission(22, Action::Edit),
                permission(99, Action::Edit),
            ]])
            .append_query_results([[
                assignment(7, 21, SOURCE),
                assignment(8, 22, SOURCE),
                assignment(9, 99, SOURCE),
            ]])
            .append_query_results([[
                assignment(7, 11, TARGET),
                assignment(5, 11, TARGET),
                assignment(6, 12, TARGET),
            ]])
            .append_exec_results((0..7).map(|_| MockExecResult {
                last_insert_id: 1,
                rows_affected: 1,
            }));
        let (summary, writes) = sync(db).await;
        let summary = summary.unwrap();
        assert_eq!(summary.roles_updated, 1);
        assert_eq!(summary.roles_created, 3);
        assert_eq!(summary.permissions_synced, 2);
        assert_eq!(summary.assignments_granted, 1);
        assert_eq!(summary.assignments_revoked, 1);

        assert_eq!(writes.len(), 8, "{writes:?}");
        assert!(writes[0].contains("ARRAY [11]"), "{}", writes[0]);
        assert!(
            writes[1].starts_with("INSERT INTO \"role\""),
            "{}",
            writes[1]
        );
        assert!(writes[2].contains("ARRAY [13,14]"), "{}", writes[2]);
        assert!(writes[2].contains("ARRAY [11,13]"), "{}", writes[2]);
        assert!(writes[3].contains("ARRAY [11,15]"), "{}", writes[3]);
        assert!(writes[4].starts_with("DELETE FROM \"role_permission\""));
        assert!(writes[5].starts_with("INSERT INTO \"role_permission\""));
        assert!(writes[6].contains("(8, 13, 1,"), "{}", writes[6]);
        assert!(writes[7].contains("ARRAY [5]"), "{}", writes[7]);
    }

    #[tokio::test]
    async fn sync_without_source_roles_writes_nothing() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sync_row()]])
            .append_query_results([Vec::<RoleModel>::new()])
            .append_query_results([[role_model(11, TARGET, "unmanaged", None)]])
            .append_query_results([Vec::<role_permission::Model>::new()])
            .append_query_results([Vec::<user_role::Model>::new()])
            .append_query_results([[assignment(6, 11, TARGET)]]);
        let (summary, writes) = sync(db).await;
        assert_eq!(summary.unwrap().assignments_revoked, 0);
        assert!(writes.is_empty(), "{writes:?}");
    }

    #[tokio::test]
    async fn sync_propagates_and_clears_assignment_expiry() {
        let expires = time::macros::datetime!(2099-01-01 00:00 UTC);
        let lapsed = time::macros::datetime!(2020-01-01 00:00 UTC);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sync_row()]])
            .append_query_results([[role_model(21, SOURCE, "kept", None)]])
            .append_query_results([[role_model(11, TARGET, "kept", None)]])
            .append_query_results([Vec::<role_permission::Model>::new()])
            .append_query_results([[
                assignment_with_expiry(7, 21, SOURCE, Some(expires)),
                assignment_with_expiry(8, 21, SOURCE, Some(expires)),
                assignment_with_expiry(9, 21, SOURCE, None),
            ]])
            .append_query_results([[
                assignment_with_expiry(7, 11, TARGET, None),
                assignment_with_expiry(9, 11, TARGET, Some(lapsed)),
            ]])
            .append_exec_results((0..5).map(|_| MockExecResult {
                last_insert_id: 1,
                rows_affected: 1,
            }));
        let (summary, writes) = sync(db).await;
        let summary = summary.unwrap();
        assert_eq!(summary.assignments_granted, 1);
        assert_eq!(summary.assignments_revoked, 0);

        let insert = writes
            .iter()
            .find(|sql| sql.starts_with("INSERT INTO \"user_role\""))
            .unwrap();
        assert!(insert.contains("(8, 11, 1,"), "{insert}");
        assert!(insert.contains("2099-01-01"), "{insert}");

        let set_update = writes
            .iter()
            .find(|sql| sql.contains("SET expires_at = source.expires_at"))
            .unwrap();
        assert!(set_update.contains("ARRAY [7]"), "{set_update}");
        assert!(set_update.contains("ARRAY [11]"), "{set_update}");
        assert!(set_update.contains("TIMESTAMPTZ[]"), "{set_update}");
        assert!(set_update.contains("2099-01-01"), "{set_update}");

        let clear_update = writes
            .iter()
            .find(|sql| sql.starts_with("UPDATE user_role SET expires_at = NULL"))
            .unwrap();
        assert!(clear_update.contains("ARRAY [9]"), "{clear_update}");
        assert!(clear_update.contains("ARRAY [11]"), "{clear_update}");
    }
}
