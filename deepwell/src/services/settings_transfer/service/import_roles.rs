/*
 * services/settings_transfer/service/import_roles.rs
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

use super::SettingsTransferService;
use super::validation::ImportFailure;
use crate::services::ServiceContext;
use crate::services::permission::PermissionService;
use crate::services::role::{
    InternalCreateRoleInput, RoleService, UpdateRoleInput, UpdateRolePermissionsInput,
    is_reserved_role_name, normalize_role_name_for_reservation,
};
use crate::services::settings_transfer::structs::{CATEGORY_ROLES, RoleSettingsDocument};
use crate::types::{Maybe, Permission, Reference};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

impl SettingsTransferService {
    pub(super) async fn apply_roles(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        roles: &[RoleSettingsDocument],
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        const BASELINE_BUILTIN_ROLE_NAMES: &[&str] = &[
            "root",
            "admin",
            "moderator",
            "member",
            "staff",
            "guest",
            "registered",
            "anonymous",
            "everyone",
            "page-author",
        ];

        let mut seen_names = BTreeSet::new();
        let mut doc_by_name: BTreeMap<String, &RoleSettingsDocument> = BTreeMap::new();
        for (index, role) in roles.iter().enumerate() {
            let name = role.name.trim();
            if name.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_ROLES,
                    Some("name"),
                    format!("role record {index}: name cannot be empty"),
                ));
            }
            if !seen_names.insert(name.to_string()) {
                return Err(ImportFailure::new(
                    CATEGORY_ROLES,
                    Some("name"),
                    format!("role record {index}: duplicate role name '{name}'"),
                ));
            }
            doc_by_name.insert(name.to_string(), role);
        }

        let mut parsed_permissions: BTreeMap<String, Vec<Permission<'static>>> =
            BTreeMap::new();
        for (index, role) in roles.iter().enumerate() {
            let name = role.name.trim();
            let mut perms = Vec::with_capacity(role.permissions.len());
            for (perm_index, perm_str) in role.permissions.iter().enumerate() {
                let perm = perm_str.parse::<Permission<'static>>().map_err(|_| {
                    ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("permissions"),
                        format!(
                            "role record {index} ('{name}'): permission {perm_index} '{perm_str}' is not defined in the current code",
                        ),
                    )
                })?;
                perms.push(perm);
            }
            if normalize_role_name_for_reservation(name) == "staff" && !perms.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_ROLES,
                    Some("permissions"),
                    format!(
                        "role record {index} ('{name}'): staff marker role cannot carry permissions",
                    ),
                ));
            }
            parsed_permissions.insert(name.to_string(), perms);
        }

        let existing_roles = RoleService::get_all_roles_for_site(ctx, site_id)
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_ROLES,
                    None,
                    format!("failed to load existing roles: {err}"),
                )
            })?;
        let mut existing_by_name: BTreeMap<String, crate::models::role::Model> =
            BTreeMap::new();
        for role in existing_roles {
            existing_by_name.insert(role.name.clone(), role);
        }

        for role in roles {
            let name = role.name.trim();
            let is_builtin = BASELINE_BUILTIN_ROLE_NAMES.contains(&name);
            if let Some(existing) = existing_by_name.get(name) {
                if existing.is_virtual != role.is_virtual {
                    return Err(ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("is_virtual"),
                        format!(
                            "role '{name}': cannot change is_virtual (existing {}, import {})",
                            existing.is_virtual, role.is_virtual,
                        ),
                    ));
                }
                if is_builtin
                    && normalize_role_name_for_reservation(name) == "staff"
                    && !role.permissions.is_empty()
                {
                    return Err(ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("permissions"),
                        format!(
                            "role '{name}': staff marker role cannot carry permissions"
                        ),
                    ));
                }
            } else if is_builtin {
                // Built-in role missing on site: restore it. Keep is_virtual as declared.
            }

            if let Some(parent_name) = &role.parent_role {
                let parent_name = parent_name.trim();
                if parent_name.is_empty() {
                    return Err(ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("parent_role"),
                        format!("role '{name}': parent_role cannot be empty"),
                    ));
                }
                if !doc_by_name.contains_key(parent_name)
                    && !existing_by_name.contains_key(parent_name)
                {
                    return Err(ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("parent_role"),
                        format!(
                            "role '{name}': parent_role '{parent_name}' does not exist on site and is not in the import",
                        ),
                    ));
                }
            }
        }

        // Validate internal hierarchy consistency for roles in document.
        for role in roles {
            let name = role.name.trim();
            let Some(parent_name) = role.parent_role.as_deref().map(str::trim) else {
                continue;
            };
            if let Some(parent_perms) = parsed_permissions.get(parent_name) {
                let child_perms = parsed_permissions.get(name).expect("present");
                let parent_set: BTreeSet<String> = parent_perms
                    .iter()
                    .map(Self::permission_to_canonical_string)
                    .collect();
                for child_perm in child_perms {
                    let key = Self::permission_to_canonical_string(child_perm);
                    if !parent_set.contains(&key) {
                        return Err(ImportFailure::new(
                            CATEGORY_ROLES,
                            Some("permissions"),
                            format!(
                                "role '{name}': permission '{key}' is not present in parent role '{parent_name}'",
                            ),
                        ));
                    }
                }
            }
        }

        // Create missing roles (parents first by repeated passes).
        let mut resolved_ids: BTreeMap<String, i64> = BTreeMap::new();
        for (name, role) in &existing_by_name {
            resolved_ids.insert(name.clone(), role.role_id);
        }

        let mut pending: BTreeSet<String> =
            roles.iter().map(|r| r.name.trim().to_string()).collect();
        while !pending.is_empty() {
            let mut progress = false;
            let names: Vec<String> = pending.iter().cloned().collect();
            for name in names {
                let role_doc = *doc_by_name.get(&name).expect("present");
                let parent_name = role_doc.parent_role.as_deref().map(str::trim);
                let parent_id = match parent_name {
                    None => None,
                    Some(pn) => match resolved_ids.get(pn) {
                        Some(id) => Some(*id),
                        None => continue, // parent not created yet
                    },
                };

                if let Some(existing) = existing_by_name.get(&name) {
                    // Update metadata for existing role.
                    let mut body = UpdateRoleInput {
                        site_id,
                        role_id: existing.role_id,
                        expected_role_revision: existing.revision,
                        name: Maybe::Unset,
                        description: Maybe::Unset,
                        require_mfa: Maybe::Unset,
                        updating_user_id: actor_user_id,
                        ip_address,
                    };
                    if role_doc.description != existing.description {
                        body.description = Maybe::Set(role_doc.description.clone());
                    }
                    // Name cannot be renamed (and we match by name). Skip name changes.
                    let updated =
                        RoleService::update(ctx, body).await.map_err(|err| {
                            ImportFailure::new(
                                CATEGORY_ROLES,
                                Some("name"),
                                format!("role '{name}': failed to update role: {err}"),
                            )
                        })?;
                    existing_by_name.insert(name.clone(), updated);
                } else {
                    let is_builtin = BASELINE_BUILTIN_ROLE_NAMES.contains(&name.as_str());
                    let created = if is_builtin || is_reserved_role_name(&name) {
                        RoleService::create_platform_owned(
                            ctx,
                            InternalCreateRoleInput {
                                site_id,
                                name: name.clone(),
                                description: Some(role_doc.description.clone()),
                                is_virtual: role_doc.is_virtual,
                                parent_role_id: parent_id,
                                creating_user_id: actor_user_id,
                                ip_address,
                            },
                        )
                        .await
                    } else {
                        RoleService::create(
                            ctx,
                            InternalCreateRoleInput {
                                site_id,
                                name: name.clone(),
                                description: Some(role_doc.description.clone()),
                                is_virtual: role_doc.is_virtual,
                                parent_role_id: parent_id,
                                creating_user_id: actor_user_id,
                                ip_address,
                            },
                        )
                        .await
                    }
                    .map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_ROLES,
                            Some("name"),
                            format!("role '{name}': failed to create role: {err}"),
                        )
                    })?;
                    resolved_ids.insert(name.clone(), created.role_id);
                    existing_by_name.insert(name.clone(), created);
                }

                resolved_ids.insert(
                    name.clone(),
                    existing_by_name.get(&name).expect("present").role_id,
                );
                pending.remove(&name);
                progress = true;
            }
            if !progress {
                let remaining: Vec<String> = pending.iter().cloned().collect();
                return Err(ImportFailure::new(
                    CATEGORY_ROLES,
                    Some("parent_role"),
                    format!(
                        "could not resolve role creation order; remaining roles: {}",
                        remaining.join(", ")
                    ),
                ));
            }
        }

        // Clear permissions bottom-up so reparent hierarchy checks pass and
        // non-imported child roles are never cascaded into.
        let ordered_names = Self::topological_role_order(roles)?;
        let mut bottom_up = ordered_names.clone();
        bottom_up.reverse();
        for name in &bottom_up {
            let existing = existing_by_name.get(name).expect("present");
            let current_perms = PermissionService::get_permissions_for_role(
                ctx,
                crate::services::role::GetRolePermissionsInput {
                    site_id,
                    role_reference: Reference::Id(existing.role_id),
                    human_readable_categories: false,
                },
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_ROLES,
                    None,
                    format!(
                        "role '{name}': failed to load permissions before reparent: {err}"
                    ),
                )
            })?;
            if !current_perms.is_empty() {
                PermissionService::update_permissions_for_role(
                    ctx,
                    UpdateRolePermissionsInput {
                        site_id,
                        role_reference: Reference::Id(existing.role_id),
                        expected_role_revision: existing.revision,
                        new_permissions: Vec::new(),
                        cascade_removals: false,
                        updating_user_id: actor_user_id,
                        ip_address,
                    },
                )
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("permissions"),
                        format!(
                            "role '{name}': failed to clear permissions before applying import (a child role outside this import may block it): {err}"
                        ),
                    )
                })?;
                let refreshed = RoleService::get(ctx, site_id, Reference::Id(existing.role_id))
                    .await
                    .map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_ROLES,
                            None,
                            format!("role '{name}': failed to reload after clearing permissions: {err}"),
                        )
                    })?;
                existing_by_name.insert(name.clone(), refreshed);
            }
        }

        // Reparent roles to match document.
        for name in &ordered_names {
            let role_doc = *doc_by_name.get(name).expect("present");
            let existing = existing_by_name.get(name).expect("present");
            let desired_parent_id = match role_doc.parent_role.as_deref().map(str::trim) {
                None => None,
                Some(pn) => Some(*resolved_ids.get(pn).ok_or_else(|| {
                    ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("parent_role"),
                        format!("role '{name}': parent '{pn}' could not be resolved"),
                    )
                })?),
            };
            if existing.parent_role_id != desired_parent_id {
                RoleService::reparent_role(
                    ctx,
                    crate::services::role::InternalReparentRoleInput {
                        site_id,
                        role_id: existing.role_id,
                        new_parent_id: desired_parent_id,
                        reparenting_user_id: actor_user_id,
                        ip_address,
                    },
                )
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("parent_role"),
                        format!("role '{name}': failed to reparent role: {err}"),
                    )
                })?;
                let refreshed = RoleService::get(
                    ctx,
                    site_id,
                    Reference::Id(existing.role_id),
                )
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_ROLES,
                        None,
                        format!("role '{name}': failed to reload after reparent: {err}"),
                    )
                })?;
                existing_by_name.insert(name.clone(), refreshed);
            }
        }

        // Apply permissions in topological order (parents before children).
        for name in &ordered_names {
            let existing = existing_by_name.get(name).expect("present");
            let perms = parsed_permissions.get(name).expect("present").clone();
            PermissionService::update_permissions_for_role(
                ctx,
                UpdateRolePermissionsInput {
                    site_id,
                    role_reference: Reference::Id(existing.role_id),
                    expected_role_revision: existing.revision,
                    new_permissions: perms,
                    cascade_removals: false,
                    updating_user_id: actor_user_id,
                    ip_address,
                },
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_ROLES,
                    Some("permissions"),
                    format!("role '{name}': failed to apply permissions: {err}"),
                )
            })?;
            let refreshed = RoleService::get(
                ctx,
                site_id,
                Reference::Id(existing.role_id),
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_ROLES,
                    None,
                    format!(
                        "role '{name}': failed to reload after permission update: {err}"
                    ),
                )
            })?;
            existing_by_name.insert(name.clone(), refreshed);
        }

        Ok(())
    }

    pub(super) fn permission_to_canonical_string(
        permission: &Permission<'static>,
    ) -> String {
        match &permission.resource_category {
            None => format!("{}:{}", permission.resource_type, permission.action),
            Some(Reference::Slug(slug)) => {
                format!(
                    "{}:{}:{}",
                    permission.resource_type, slug, permission.action
                )
            }
            Some(Reference::Id(id)) => {
                format!("{}:{}:{}", permission.resource_type, id, permission.action)
            }
        }
    }

    pub(super) fn topological_role_order(
        roles: &[RoleSettingsDocument],
    ) -> std::result::Result<Vec<String>, ImportFailure> {
        let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut indegree: BTreeMap<String, usize> = BTreeMap::new();
        let mut names: Vec<String> =
            roles.iter().map(|r| r.name.trim().to_string()).collect();
        names.sort();
        for name in &names {
            indegree.entry(name.clone()).or_insert(0);
            children.entry(name.clone()).or_default();
        }
        for role in roles {
            let name = role.name.trim().to_string();
            if let Some(parent) = role.parent_role.as_deref().map(str::trim)
                && indegree.contains_key(parent)
            {
                *indegree.entry(name.clone()).or_insert(0) += 1;
                children
                    .entry(parent.to_string())
                    .or_default()
                    .push(name.clone());
            }
        }
        let mut queue: std::collections::VecDeque<String> = indegree
            .iter()
            .filter(|(_, d)| **d == 0)
            .map(|(n, _)| n.clone())
            .collect();
        let mut out = Vec::with_capacity(names.len());
        while let Some(n) = queue.pop_front() {
            out.push(n.clone());
            if let Some(kids) = children.get(&n) {
                let mut kids = kids.clone();
                kids.sort();
                for k in kids {
                    if let Some(d) = indegree.get_mut(&k) {
                        *d -= 1;
                        if *d == 0 {
                            queue.push_back(k);
                        }
                    }
                }
            }
        }
        // Include any roles not in doc graph (shouldn't happen) and detect cycles.
        if out.len() != names.len() {
            return Err(ImportFailure::new(
                CATEGORY_ROLES,
                Some("parent_role"),
                "cycle detected in role parent relationships",
            ));
        }
        Ok(out)
    }
}
