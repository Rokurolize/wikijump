/*
 * services/role/service.rs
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

use super::structs::{
    DeleteRoleInput, GetUserRolesInput, GrantUserRoleInput, InternalCreateRoleInput,
    InternalReparentRoleInput, RevokeUserRoleInput, UpdateRoleInput,
};
use crate::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use crate::error::prelude::{OptionExt, Result, ResultExt};
use crate::error::{Error, ErrorType};
use crate::models::role::{self, Entity as Role, Model as RoleModel};
use crate::models::user_role;
use crate::models::user_role::{Entity as UserRole, Model as UserRoleModel};
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::permission::{PermissionCache, PermissionService};
use crate::services::relation::{GetPageAttributions, GetSiteBan, GetSiteMember};
use crate::services::role::{
    SystemRole, is_reserved_role_name, normalize_role_name_for_reservation,
};
use crate::services::{PageService, RelationService, ServiceContext};
use crate::types::Maybe;
use crate::types::Reference;
use crate::utils::now;
use pastey::paste;
use sea_orm::prelude::Expr;
use sea_orm::sea_query::{ExprTrait, OnConflict};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, JoinType, QueryFilter,
    QuerySelect, RelationTrait, Set,
};
use std::collections::HashMap;
use std::net::IpAddr;
use time::OffsetDateTime;

pub fn is_staff_role_name(name: &str) -> bool {
    normalize_role_name_for_reservation(name) == "staff"
}

pub fn has_independent_staff_role(role_names: &[&str]) -> bool {
    role_names.iter().any(|name| is_staff_role_name(name))
}

pub fn user_has_staff_designation(role_names: &[&str]) -> bool {
    role_names.iter().any(|name| {
        matches!(
            normalize_role_name_for_reservation(name).as_str(),
            "staff" | "moderator" | "admin"
        )
    })
}

#[derive(Debug)]
pub struct RoleService;

impl RoleService {
    /// The role assignments in force at `now`, neither revoked nor expired.
    pub(in crate::services) fn assignment_in_force(now: OffsetDateTime) -> Condition {
        Condition::all()
            .add(user_role::Column::DeletedAt.is_null())
            .add(
                Condition::any()
                    .add(user_role::Column::ExpiresAt.is_null())
                    .add(user_role::Column::ExpiresAt.gt(now)),
            )
    }

    /// Turns an insert over an assignment of the same role that was revoked or had
    /// expired by `now` into a fresh grant. An assignment in force is left alone.
    pub(in crate::services) fn replace_lapsed_assignment(
        now: OffsetDateTime,
    ) -> OnConflict {
        OnConflict::columns([user_role::Column::UserId, user_role::Column::RoleId])
            .update_columns([
                user_role::Column::SiteId,
                user_role::Column::AssignedAt,
                user_role::Column::AssignedBy,
                user_role::Column::ExpiresAt,
                user_role::Column::DeletedAt,
            ])
            .action_and_where(ExprTrait::or(
                user_role::Column::DeletedAt.is_not_null(),
                user_role::Column::ExpiresAt.lte(now),
            ))
            .to_owned()
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: InternalCreateRoleInput,
    ) -> Result<RoleModel> {
        Self::create_inner(ctx, input, false).await
    }

    pub async fn create_platform_owned(
        ctx: &ServiceContext<'_>,
        input: InternalCreateRoleInput,
    ) -> Result<RoleModel> {
        Self::create_inner(ctx, input, true).await
    }

    async fn create_inner(
        ctx: &ServiceContext<'_>,
        InternalCreateRoleInput {
            site_id,
            name,
            description,
            is_virtual,
            parent_role_id,
            creating_user_id,
            ip_address,
        }: InternalCreateRoleInput,
        allow_reserved_name: bool,
    ) -> Result<RoleModel> {
        if !allow_reserved_name && is_reserved_role_name(&name) {
            let normalized_name = normalize_role_name_for_reservation(&name);
            bail!(Error::new(
                format!("role name '{name}' is reserved as '{normalized_name}'"),
                ErrorType::RoleNameReserved,
            ));
        }

        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to create role '{}' in site ID {}", name, site_id,),
                ErrorType::Role,
            )
        };

        if let Some(parent_id) = parent_role_id {
            let parent_role = Self::get_for_update(ctx, site_id, parent_id.into())
                .await
                .or_raise(make_error)?;
            if parent_role.deleted_at.is_some() {
                bail!(Error::new(
                    format!("parent role ID {parent_id} in site ID {site_id} not found"),
                    ErrorType::RoleNotFound,
                ));
            }
        }

        let now = now();

        let model = role::ActiveModel {
            site_id: Set(site_id),
            name: Set(name.clone()),
            description: Set(description.clone().unwrap_or_default()),
            is_virtual: Set(is_virtual),
            created_at: Set(now),
            parent_role_id: Set(parent_role_id),
            ..Default::default()
        };

        let created_role = model.insert(txn).await.or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::RoleCreate {
                site_id: created_role.site_id,
                role_id: created_role.role_id,
                creating_user_id,
            },
        )
        .await
        .or_raise(make_error)?;
        PermissionCache::defer_invalidate_site(ctx, created_role.site_id)
            .or_raise(make_error)?;

        Ok(created_role)
    }

    pub async fn update(
        ctx: &ServiceContext<'_>,
        UpdateRoleInput {
            site_id,
            role_id,
            expected_role_revision,
            name,
            description,
            require_mfa,
            updating_user_id,
            ip_address,
        }: UpdateRoleInput,
    ) -> Result<RoleModel> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!(
                    "failed to update role ID {}, changed by user ID {}",
                    role_id, updating_user_id,
                ),
                ErrorType::Role,
            )
        };

        let role = Self::get_for_update(ctx, site_id, role_id.into())
            .await
            .or_raise(make_error)?;
        if expected_role_revision != role.revision {
            bail!(Error::new(
                format!(
                    "role changed since revision {expected_role_revision}; current revision is {}. Reload the admin page and retry",
                    role.revision,
                ),
                ErrorType::RoleRevisionConflict {
                    expected_revision: expected_role_revision,
                    current_revision: role.revision,
                },
            ));
        }

        let mut model = role::ActiveModel {
            role_id: Set(role_id),
            revision: Set(role.revision + 1),
            updated_at: Set(Some(now())),
            ..Default::default()
        };

        if let Maybe::Set(name_val) = &name {
            if name_val != &role.name
                && (is_reserved_role_name(&role.name) || is_reserved_role_name(name_val))
            {
                bail!(Error::new(
                    format!(
                        "cannot rename role ID {role_id} from '{}' to '{name_val}' because the name is reserved",
                        role.name,
                    ),
                    ErrorType::RoleNameReserved,
                ));
            }
            model.name = Set(name_val.clone());
        }

        if let Maybe::Set(description_val) = &description {
            model.description = Set(description_val.clone());
        }

        if let Maybe::Set(require_mfa_val) = require_mfa {
            model.require_mfa = Set(require_mfa_val);
        }

        let updated_role = model.update(txn).await.or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::RoleUpdate {
                role_id,
                name: name.to_option().map(String::as_str),
                description: description.to_option().map(String::as_str),
                updating_user_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(updated_role)
    }

    pub async fn set_require_mfa(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        role_id: i64,
        require_mfa: bool,
    ) -> Result<RoleModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to update require_mfa for role ID {role_id} in site ID {site_id}",
                ),
                ErrorType::Role,
            )
        };
        let role = Self::get_for_update(ctx, site_id, role_id.into())
            .await
            .or_raise(make_error)?;
        let model = role::ActiveModel {
            role_id: Set(role.role_id),
            require_mfa: Set(require_mfa),
            revision: Set(role.revision + 1),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(ctx.transaction()).await.or_raise(make_error)
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        DeleteRoleInput {
            site_id,
            role_id,
            deleting_user_id,
            reparent_children,
            ip_address,
        }: DeleteRoleInput,
    ) -> Result<RoleModel> {
        let txn = ctx.transaction();

        let role = Self::get_for_update(ctx, site_id, role_id.into())
            .await
            .or_raise(|| Error::new("failed to delete role", ErrorType::Role))?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to delete role ID {} by user ID {}",
                    role.role_id, deleting_user_id,
                ),
                ErrorType::Role,
            )
        };

        let child_roles = Role::find()
            .filter(
                Condition::all()
                    .add(role::Column::ParentRoleId.eq(role.role_id))
                    .add(role::Column::DeletedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        if !child_roles.is_empty() {
            if reparent_children {
                if let Some(parent_id) = role.parent_role_id {
                    Role::update_many()
                        .col_expr(
                            role::Column::ParentRoleId,
                            Expr::value(Some(parent_id)),
                        )
                        .filter(
                            Condition::all()
                                .add(role::Column::ParentRoleId.eq(role.role_id))
                                .add(role::Column::DeletedAt.is_null()),
                        )
                        .exec(txn)
                        .await
                        .or_raise(make_error)?;
                } else {
                    bail!(Error::new(
                        format!(
                            "cannot delete top-level role ID {} because it has child roles and reparenting is not possible",
                            role.role_id,
                        ),
                        ErrorType::DeleteRoleWithChildren,
                    ));
                }
            } else {
                bail!(Error::new(
                    format!(
                        "cannot delete role ID {} because it has child roles",
                        role.role_id,
                    ),
                    ErrorType::DeleteRoleWithChildren,
                ));
            }
        }

        UserRole::update_many()
            .col_expr(user_role::Column::DeletedAt, Expr::value(Some(now())))
            .filter(
                Condition::all()
                    .add(user_role::Column::RoleId.eq(role.role_id))
                    .add(user_role::Column::DeletedAt.is_null()),
            )
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new("failed to remove role from users", ErrorType::Role)
            })?;

        let deleted_role = role::ActiveModel {
            role_id: Set(role.role_id),
            revision: Set(role.revision + 1),
            deleted_at: Set(Some(now())),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::RoleDelete {
                role_id: role.role_id,
                deleting_user_id,
            },
        )
        .await
        .or_raise(make_error)?;
        PermissionCache::defer_invalidate_site(ctx, site_id).or_raise(make_error)?;

        Ok(deleted_role)
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<Option<RoleModel>> {
        let txn = ctx.transaction();

        let make_error = || Error::new("failed to get role", ErrorType::Role);

        let role = {
            let condition = match reference {
                Reference::Id(id) => Condition::from(role::Column::RoleId.eq(id)),
                Reference::Slug(slug) => Condition::all()
                    .add(role::Column::Name.eq(slug))
                    .add(role::Column::DeletedAt.is_null()),
            };

            Role::find()
                .filter(
                    Condition::all()
                        .add(condition)
                        .add(role::Column::SiteId.eq(site_id)),
                )
                .one(txn)
                .await
                .or_raise(make_error)?
        };

        Ok(role)
    }

    #[inline]
    pub async fn get(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<RoleModel> {
        find_or_error!(Self::get_optional(ctx, site_id, reference), "role", Role)
    }

    #[inline]
    pub async fn assert_exists(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<()> {
        let _ = Self::get(ctx, site_id, reference).await?;
        Ok(())
    }

    pub async fn get_for_update(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<RoleModel> {
        let role_id = match reference {
            Reference::Id(id) => id,
            Reference::Slug(slug) => {
                Self::get(ctx, site_id, Reference::Slug(slug))
                    .await?
                    .role_id
            }
        };

        Role::find()
            .filter(
                Condition::all()
                    .add(role::Column::RoleId.eq(role_id))
                    .add(role::Column::SiteId.eq(site_id)),
            )
            .lock_exclusive()
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to lock role", ErrorType::Role))?
            .ok_or_raise(|| {
                Error::new(
                    format!("role ID {role_id} in site ID {site_id} not found"),
                    ErrorType::RoleNotFound,
                )
            })
    }

    pub async fn grant_role_to_user(
        ctx: &ServiceContext<'_>,
        GrantUserRoleInput {
            user_id,
            role_id,
            site_id,
            assigning_user_id,
            expires_at,
            ip_address,
        }: GrantUserRoleInput,
    ) -> Result<UserRoleModel> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to grant role ID {} to user ID {}", role_id, user_id,),
                ErrorType::GrantUserRole,
            )
        };

        crate::services::RelationService::check_site_ban(
            ctx,
            crate::services::relation::GetSiteBan { site_id, user_id },
            "receive a site role",
        )
        .await
        .or_raise(make_error)?;

        if user_id != SYSTEM_USER_ID
            && user_id != ADMIN_USER_ID
            && assigning_user_id != SYSTEM_USER_ID
            && assigning_user_id != ADMIN_USER_ID
        {
            let is_member = crate::services::RelationService::site_member_exists(
                ctx,
                crate::services::relation::GetSiteMember { site_id, user_id },
            )
            .await
            .or_raise(make_error)?;

            if !is_member {
                bail!(Error::new(
                    format!("user ID {} is not a member of site ID {}", user_id, site_id),
                    ErrorType::SiteMembership,
                ));
            }
        }

        let role = Self::get(ctx, site_id, role_id.into()).await?;

        let assigned_at = now();
        let user_role = UserRole::insert(user_role::ActiveModel {
            user_id: Set(user_id),
            role_id: Set(role.role_id),
            site_id: Set(role.site_id),
            assigned_at: Set(assigned_at),
            assigned_by: Set(assigning_user_id),
            expires_at: Set(expires_at),
            deleted_at: Set(None),
        })
        .on_conflict(Self::replace_lapsed_assignment(assigned_at))
        .exec_with_returning(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::GrantUserRole {
                user_id,
                role_id,
                assigning_user_id,
                expires_at,
            },
        )
        .await
        .or_raise(make_error)?;
        PermissionCache::defer_invalidate_user(ctx, role.site_id, user_id)
            .or_raise(make_error)?;

        Ok(user_role)
    }

    pub async fn revoke_role_from_user(
        ctx: &ServiceContext<'_>,
        RevokeUserRoleInput {
            user_id,
            role_id,
            site_id,
            revoking_user_id,
            ip_address,
        }: RevokeUserRoleInput,
    ) -> Result<UserRoleModel> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!(
                    "failed to revoke role ID {} from user ID {}",
                    role_id, user_id,
                ),
                ErrorType::RevokeUserRole,
            )
        };

        let role = Self::get(ctx, site_id, role_id.into())
            .await
            .or_raise(make_error)?;

        let deleted_user_role = user_role::ActiveModel {
            user_id: Set(user_id),
            role_id: Set(role.role_id),
            deleted_at: Set(Some(now())),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::RevokeUserRole {
                user_id,
                role_id,
                revoking_user_id,
            },
        )
        .await
        .or_raise(make_error)?;
        PermissionCache::defer_invalidate_user(ctx, role.site_id, user_id)
            .or_raise(make_error)?;

        Ok(deleted_user_role)
    }

    pub async fn get_all_roles_for_user_and_site(
        ctx: &ServiceContext<'_>,
        input: GetUserRolesInput<'_>,
    ) -> Result<Vec<RoleModel>> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!(
                    "failed to get roles for user ID {:?} in site ID {}",
                    input.user_id, input.site_id
                ),
                ErrorType::Role,
            )
        };

        let is_banned = Self::site_ban_exists_for_input(ctx, &input)
            .await
            .or_raise(make_error)?;

        let mut roles = match input.user_id {
            Some(_) if is_banned => Vec::new(),
            Some(id) => Role::find()
                .join(JoinType::InnerJoin, role::Relation::UserRole.def())
                .filter(
                    Condition::all()
                        .add(user_role::Column::UserId.eq(id))
                        .add(role::Column::SiteId.eq(input.site_id))
                        .add(role::Column::DeletedAt.is_null())
                        .add(Self::assignment_in_force(now())),
                )
                .all(txn)
                .await
                .or_raise(make_error)?,
            None => Vec::new(),
        };

        let virtual_roles =
            Self::get_virtual_roles_for_user_with_ban_state(ctx, &input, is_banned)
                .await
                .or_raise(make_error)?;

        roles.extend(virtual_roles);

        info!(
            "User ID {:?} has these roles in site ID {}: {:?}",
            input.user_id,
            input.site_id,
            roles.iter().map(|r| &r.name).collect::<Vec<_>>()
        );

        Ok(roles)
    }

    pub async fn reparent_role(
        ctx: &ServiceContext<'_>,
        InternalReparentRoleInput {
            site_id,
            role_id,
            new_parent_id,
            reparenting_user_id,
            ip_address,
        }: InternalReparentRoleInput,
    ) -> Result<()> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!(
                    "failed to reparent role ID {} under parent ID {:?} in site ID {}",
                    role_id, new_parent_id, site_id,
                ),
                ErrorType::Role,
            )
        };

        let role = Self::get_for_update(ctx, site_id, role_id.into())
            .await
            .or_raise(make_error)?;

        if let Some(parent_id) = new_parent_id {
            if parent_id == role_id {
                bail!(Error::new(
                    format!("role ID {} cannot be its own parent", role_id),
                    ErrorType::CyclicRoleViolation {
                        role_id,
                        parent_role_id: parent_id
                    },
                ));
            }

            let parent_role = Self::get_for_update(ctx, site_id, parent_id.into())
                .await
                .or_raise(make_error)?;
            if parent_role.deleted_at.is_some() {
                bail!(Error::new(
                    format!(
                        "role ID {} cannot be parented under deleted role ID {}",
                        role_id, parent_id
                    ),
                    ErrorType::RoleNotFound,
                ));
            }

            Self::validate_child_role_subset_of_parent(ctx, role_id, parent_id)
                .await
                .or_raise(make_error)?;

            Self::validate_reparent_no_cycle(ctx, site_id, role_id, parent_id)
                .await
                .or_raise(make_error)?;
        }

        role::ActiveModel {
            role_id: Set(role_id),
            revision: Set(role.revision + 1),
            parent_role_id: Set(new_parent_id),
            updated_at: Set(Some(now())),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::RoleReparent {
                role_id,
                new_parent_id,
                reparenting_user_id,
            },
        )
        .await
        .or_raise(make_error)?;
        PermissionCache::defer_invalidate_site(ctx, site_id).or_raise(make_error)?;

        Ok(())
    }

    async fn validate_child_role_subset_of_parent(
        ctx: &ServiceContext<'_>,
        child_role_id: i64,
        parent_role_id: i64,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to validate permissions for child role ID {} and parent role ID {}",
                    child_role_id, parent_role_id,
                ),
                ErrorType::Role,
            )
        };

        let child_permissions = PermissionService::permissions_as_set(ctx, child_role_id)
            .await
            .or_raise(make_error)?;

        let parent_permissions =
            PermissionService::permissions_as_set(ctx, parent_role_id)
                .await
                .or_raise(make_error)?;

        if !child_permissions.is_subset(&parent_permissions) {
            bail!(Error::new(
                format!(
                    "cannot reparent role ID {} under role ID {} because the child role has permissions that the parent role does not have",
                    child_role_id, parent_role_id,
                ),
                ErrorType::RoleHierarchyViolation {
                    role_id: child_role_id,
                    parent_role_id,
                },
            ));
        }

        Ok(())
    }

    async fn validate_reparent_no_cycle(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        role_id: i64,
        parent_id: i64,
    ) -> Result<()> {
        if parent_id == role_id {
            bail!(Error::new(
                format!("role ID {} cannot be its own parent", role_id),
                ErrorType::CyclicRoleViolation {
                    role_id,
                    parent_role_id: parent_id,
                },
            ));
        }

        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!(
                    "failed to check reparent cycle for role ID {} in site ID {}",
                    role_id, site_id,
                ),
                ErrorType::Role,
            )
        };

        let roles: Vec<RoleModel> = Role::find()
            .filter(
                Condition::all()
                    .add(role::Column::SiteId.eq(site_id))
                    .add(role::Column::DeletedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let parent_map: HashMap<i64, i64> = roles
            .iter()
            .filter_map(|r| r.parent_role_id.map(|pid| (r.role_id, pid)))
            .collect();

        let mut current = parent_id;
        let mut visited = std::collections::HashSet::new();
        loop {
            if !visited.insert(current) {
                bail!(Error::new(
                    format!(
                        "reparenting role ID {} under role ID {} would create a cycle",
                        role_id, parent_id,
                    ),
                    ErrorType::CyclicRoleViolation {
                        role_id,
                        parent_role_id: parent_id,
                    },
                ));
            }

            match parent_map.get(&current) {
                Some(&pid) if pid == role_id => {
                    bail!(Error::new(
                        format!(
                            "reparenting role ID {} under role ID {} would create a cycle",
                            role_id, parent_id,
                        ),
                        ErrorType::CyclicRoleViolation {
                            role_id,
                            parent_role_id: parent_id,
                        },
                    ));
                }
                Some(&pid) => current = pid,
                None => break,
            }
        }

        Ok(())
    }

    pub async fn get_all_roles_for_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<RoleModel>> {
        let txn = ctx.transaction();

        let make_error = || Error::new("failed to get roles for site", ErrorType::Role);

        let roles = Role::find()
            .filter(
                Condition::all()
                    .add(role::Column::SiteId.eq(site_id))
                    .add(role::Column::DeletedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(roles)
    }

    async fn site_ban_exists_for_input(
        ctx: &ServiceContext<'_>,
        input: &GetUserRolesInput<'_>,
    ) -> Result<bool> {
        if let Some(user_id) = input.user_id {
            RelationService::active_site_ban_exists(
                ctx,
                GetSiteBan {
                    site_id: input.site_id,
                    user_id,
                },
            )
            .await
        } else {
            Ok(false)
        }
    }

    async fn get_virtual_roles_for_user_with_ban_state(
        ctx: &ServiceContext<'_>,
        input: &GetUserRolesInput<'_>,
        is_banned: bool,
    ) -> Result<Vec<RoleModel>> {
        let txn = ctx.transaction();

        let make_error = || Error::new("failed to apply virtual roles", ErrorType::Role);

        let virtual_roles = Role::find()
            .filter(
                Condition::all()
                    .add(role::Column::SiteId.eq(input.site_id))
                    .add(role::Column::IsVirtual.eq(true)),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let virtual_role_name_map = virtual_roles
            .into_iter()
            .map(|role| (role.name.clone(), role))
            .collect::<std::collections::HashMap<_, _>>();

        let is_logged_in = input.user_id.is_some();
        let is_member = if is_logged_in {
            let membership = RelationService::get_optional_site_member(
                ctx,
                GetSiteMember {
                    site_id: input.site_id,
                    user_id: input.user_id.unwrap(),
                },
            )
            .await
            .or_raise(make_error)?;

            membership.is_some()
        } else {
            false
        };
        let is_page_author = if is_member && let Some(page_ref) = &input.page_reference {
            if PageService::get_optional(ctx, input.site_id, page_ref.clone())
                .await
                .or_raise(make_error)?
                .is_some()
            {
                let attributions = RelationService::get_page_attributions(
                    ctx,
                    GetPageAttributions {
                        site_id: input.site_id,
                        page: page_ref.clone(),
                    },
                )
                .await
                .or_raise(make_error)?;
                attributions
                    .iter()
                    .any(|attr| attr.user_id == input.user_id.unwrap())
            } else {
                false
            }
        } else {
            false
        };
        let mut applied_virtual_roles = Vec::with_capacity(4);
        if is_logged_in {
            applied_virtual_roles.push(SystemRole::Registered);
            if is_banned {
                applied_virtual_roles.push(SystemRole::Banned);
            } else {
                if is_member {
                    applied_virtual_roles.push(SystemRole::Member);
                } else {
                    applied_virtual_roles.push(SystemRole::Guest);
                }
                if is_page_author {
                    applied_virtual_roles.push(SystemRole::PageAuthor);
                }
            }
        } else {
            applied_virtual_roles.push(SystemRole::Anonymous);
            applied_virtual_roles.push(SystemRole::Guest);
        }
        applied_virtual_roles.push(SystemRole::Everyone);

        info!(
            "Applying these virtual roles for user ID {:?} in site ID {}: {:?}",
            input.user_id, input.site_id, applied_virtual_roles
        );

        let applicable_virtual_roles = applied_virtual_roles
            .into_iter()
            .filter_map(|role| virtual_role_name_map.get(role.into()).cloned())
            .collect();

        Ok(applicable_virtual_roles)
    }

    pub async fn is_user_staff(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<bool> {
        if user_id == ADMIN_USER_ID || user_id == SYSTEM_USER_ID {
            return Ok(true);
        }
        let roles = Self::get_all_roles_for_user_and_site(
            ctx,
            GetUserRolesInput {
                user_id: Some(user_id),
                site_id,
                page_reference: None,
            },
        )
        .await?;
        let names: Vec<&str> = roles.iter().map(|role| role.name.as_str()).collect();
        Ok(user_has_staff_designation(&names))
    }

    pub async fn ensure_staff_role(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        acting_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<RoleModel> {
        let make_error = || {
            Error::new(
                format!("failed to ensure staff marker role in site ID {site_id}"),
                ErrorType::Role,
            )
        };
        let existing = Role::find()
            .filter(
                Condition::all()
                    .add(role::Column::SiteId.eq(site_id))
                    .add(role::Column::Name.eq("staff"))
                    .add(role::Column::DeletedAt.is_null()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;
        if let Some(role) = existing {
            return Ok(role);
        }
        Self::create_platform_owned(
            ctx,
            InternalCreateRoleInput {
                site_id,
                name: "staff".to_owned(),
                description: Some(
                    "Operational staff designation without moderator or administrator permissions"
                        .to_owned(),
                ),
                is_virtual: false,
                parent_role_id: None,
                creating_user_id: acting_user_id,
                ip_address,
            },
        )
        .await
    }

    pub async fn set_user_staff_designation(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        is_staff: bool,
        acting_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<bool> {
        let staff_role =
            Self::ensure_staff_role(ctx, site_id, acting_user_id, ip_address).await?;
        let assignment = UserRole::find()
            .filter(
                Condition::all()
                    .add(user_role::Column::UserId.eq(user_id))
                    .add(user_role::Column::SiteId.eq(site_id))
                    .add(user_role::Column::RoleId.eq(staff_role.role_id))
                    .add(user_role::Column::DeletedAt.is_null()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to inspect staff designation for user ID {user_id} in site ID {site_id}"
                    ),
                    ErrorType::Role,
                )
            })?;
        let in_force = assignment
            .as_ref()
            .is_some_and(|row| row.expires_at.is_none_or(|expiry| expiry > now()));

        if is_staff && !in_force {
            Self::grant_role_to_user(
                ctx,
                GrantUserRoleInput {
                    user_id,
                    role_id: staff_role.role_id,
                    site_id,
                    assigning_user_id: acting_user_id,
                    expires_at: None,
                    ip_address,
                },
            )
            .await?;
        } else if !is_staff && assignment.is_some() {
            Self::revoke_role_from_user(
                ctx,
                RevokeUserRoleInput {
                    user_id,
                    role_id: staff_role.role_id,
                    site_id,
                    revoking_user_id: acting_user_id,
                    ip_address,
                },
            )
            .await?;
        }
        Ok(is_staff)
    }

    /// Formats non-virtual active site roles into displayable staff position labels.
    pub fn format_staff_positions(roles: &[RoleModel]) -> Vec<String> {
        let mut positions: Vec<String> = Vec::new();
        let mut seen_lower = std::collections::BTreeSet::new();

        for role in roles {
            if role.is_virtual || role.deleted_at.is_some() {
                continue;
            }
            let name = role.name.trim();
            if name.is_empty() {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if seen_lower.insert(lower) {
                positions.push(name.to_owned());
            }
        }

        positions.sort_by(|a, b| {
            let rank = |label: &str| match label.to_ascii_lowercase().as_str() {
                "master admin" | "master administrator" => 0,
                "admin" | "administrator" | "site administrator" => 1,
                "moderator" | "site moderator" => 2,
                _ => 3,
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()))
        });

        positions
    }

    /// Batch-loads displayable staff positions for multiple users on a site.
    pub async fn get_staff_positions_for_users(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_ids: &[i64],
    ) -> Result<std::collections::BTreeMap<i64, Vec<String>>> {
        let mut result = std::collections::BTreeMap::new();
        let unique_ids: Vec<i64> = user_ids
            .iter()
            .copied()
            .filter(|id| *id > 0)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if unique_ids.is_empty() {
            return Ok(result);
        }

        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to load staff positions for site ID {site_id}"),
                ErrorType::Role,
            )
        };

        let assignments = UserRole::find()
            .filter(
                Condition::all()
                    .add(user_role::Column::UserId.is_in(unique_ids.clone()))
                    .add(Self::assignment_in_force(now())),
            )
            .find_also_related(Role)
            .all(txn)
            .await
            .or_raise(make_error)?;

        let mut roles_by_user: std::collections::BTreeMap<i64, Vec<RoleModel>> =
            std::collections::BTreeMap::new();
        for (assignment, role_opt) in assignments {
            let Some(role) = role_opt else {
                continue;
            };
            if role.site_id != site_id || role.is_virtual || role.deleted_at.is_some() {
                continue;
            }
            roles_by_user
                .entry(assignment.user_id)
                .or_default()
                .push(role);
        }

        for (user_id, roles) in roles_by_user {
            let formatted = Self::format_staff_positions(&roles);
            if !formatted.is_empty() {
                result.insert(user_id, formatted);
            }
        }

        Ok(result)
    }

    /// Loads displayable staff positions for a single user on a site.
    pub async fn get_staff_positions_for_user(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<Vec<String>> {
        let mut map =
            Self::get_staff_positions_for_users(ctx, site_id, &[user_id]).await?;
        Ok(map.remove(&user_id).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        has_independent_staff_role, is_staff_role_name, user_has_staff_designation,
    };

    #[test]
    fn staff_role_helpers_distinguish_independent_staff_and_moderator_roles() {
        assert!(is_staff_role_name("staff"));
        assert!(is_staff_role_name(" Staff "));
        assert!(!is_staff_role_name("moderator"));
        assert!(!is_staff_role_name("admin"));

        assert!(has_independent_staff_role(&["member", "staff"]));
        assert!(!has_independent_staff_role(&["member", "moderator"]));

        assert!(user_has_staff_designation(&["staff"]));
        assert!(user_has_staff_designation(&["moderator"]));
        assert!(user_has_staff_designation(&["admin"]));
        assert!(!user_has_staff_designation(&["member", "registered"]));
    }
}

#[cfg(test)]
mod staff_position_tests {
    use super::*;

    fn make_role(name: &str, is_virtual: bool, deleted: bool) -> RoleModel {
        RoleModel {
            role_id: 1,
            site_id: 1,
            parent_role_id: None,
            name: name.to_owned(),
            description: String::new(),
            is_virtual,
            from_wikidot: false,
            require_mfa: false,
            revision: 0,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: deleted.then_some(time::OffsetDateTime::UNIX_EPOCH),
        }
    }

    #[test]
    fn format_staff_positions_filters_virtual_deleted_and_orders_staff() {
        let roles = vec![
            make_role("Member", true, false),
            make_role("Technical Staff", false, false),
            make_role("Moderator", false, false),
            make_role("Administrator", false, false),
            make_role("moderator", false, false),
            make_role("Retired Staff", false, true),
            make_role("   ", false, false),
        ];

        let formatted = RoleService::format_staff_positions(&roles);
        assert_eq!(
            formatted,
            vec!["Administrator", "Moderator", "Technical Staff"]
        );
    }
}

#[cfg(test)]
mod grant_tests {
    use super::*;
    use crate::constants::SYSTEM_IP_ADDRESS;
    use crate::models::relation;
    use crate::services::context::test_state::{inserted_id_row, state_with_database};
    use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait};
    use time::OffsetDateTime;

    fn role(name: &str) -> RoleModel {
        RoleModel {
            role_id: 11,
            site_id: 1,
            parent_role_id: None,
            name: name.to_owned(),
            description: String::new(),
            is_virtual: false,
            from_wikidot: false,
            require_mfa: false,
            revision: 0,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
        }
    }

    fn assignment(expires_at: Option<OffsetDateTime>) -> UserRoleModel {
        UserRoleModel {
            user_id: 7,
            role_id: 11,
            site_id: 1,
            assigned_at: OffsetDateTime::UNIX_EPOCH,
            assigned_by: ADMIN_USER_ID,
            expires_at,
            deleted_at: None,
        }
    }

    #[tokio::test]
    async fn a_grant_replaces_only_a_lapsed_assignment() {
        let granted = assignment(None);
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([[role("archivist")]])
            .append_query_results([[granted.clone()]])
            .append_query_results([[inserted_id_row("event_id", 1)]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let result = RoleService::grant_role_to_user(
            &ctx,
            GrantUserRoleInput {
                user_id: 7,
                role_id: 11,
                site_id: 1,
                assigning_user_id: ADMIN_USER_ID,
                expires_at: None,
                ip_address: SYSTEM_IP_ADDRESS,
            },
        )
        .await
        .unwrap();
        assert_eq!(result, granted);

        drop(ctx);
        transaction.commit().await.unwrap();
        let insert = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .find(|sql| sql.starts_with("INSERT INTO \"user_role\""))
            .unwrap();
        assert!(insert.contains("ON CONFLICT (\"user_id\", \"role_id\") DO UPDATE"));
        assert!(insert.contains("\"deleted_at\" = \"excluded\".\"deleted_at\""));
        assert!(insert.contains(
            "WHERE \"user_role\".\"deleted_at\" IS NOT NULL \
             OR \"user_role\".\"expires_at\" <= "
        ));
    }

    /// The first statement that writes `user_role`, if any.
    async fn staff_designation_write(
        is_staff: bool,
        current: Option<UserRoleModel>,
    ) -> Option<String> {
        let mut db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[role("staff")]])
            .append_query_results([Vec::from_iter(current)]);
        if is_staff {
            db = db.append_query_results([Vec::<relation::Model>::new()]);
        }
        let database = db
            .append_query_results([[role("staff")]])
            .append_query_results([[assignment(None)]])
            .append_query_results([[inserted_id_row("event_id", 1)]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let result = RoleService::set_user_staff_designation(
            &ctx,
            1,
            7,
            is_staff,
            ADMIN_USER_ID,
            SYSTEM_IP_ADDRESS,
        )
        .await
        .unwrap();
        assert_eq!(result, is_staff);

        drop(ctx);
        transaction.commit().await.unwrap();
        database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .find(|sql| {
                sql.starts_with("INSERT INTO \"user_role\"")
                    || sql.starts_with("UPDATE \"user_role\"")
            })
    }

    #[tokio::test]
    async fn a_staff_designation_counts_only_while_it_is_in_force() {
        let expired = Some(assignment(Some(OffsetDateTime::UNIX_EPOCH)));
        let in_force = Some(assignment(None));

        for current in [None, expired.clone()] {
            let write = staff_designation_write(true, current).await.unwrap();
            assert!(write.starts_with("INSERT"), "{write}");
        }
        assert_eq!(staff_designation_write(true, in_force.clone()).await, None);
        for current in [expired, in_force] {
            let write = staff_designation_write(false, current).await.unwrap();
            assert!(write.starts_with("UPDATE"), "{write}");
        }
        assert_eq!(staff_designation_write(false, None).await, None);
    }

    #[tokio::test]
    async fn a_failed_staff_designation_lookup_names_the_step() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[role("staff")]])
            .append_query_errors([DbErr::Custom("offline".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let error = RoleService::set_user_staff_designation(
            &ctx,
            1,
            7,
            true,
            ADMIN_USER_ID,
            SYSTEM_IP_ADDRESS,
        )
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to inspect staff designation")
        );
    }

    #[tokio::test]
    async fn staff_positions_list_the_roles_in_force() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[(assignment(None), role("moderator"))]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let positions = RoleService::get_staff_positions_for_users(&ctx, 1, &[7])
            .await
            .unwrap();
        assert_eq!(positions[&7].len(), 1);

        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = format!("{:?}", database.into_transaction_log());
        assert!(queries.contains(r#"\"expires_at\" > "#), "{queries}");
    }
}
