/*
 * services/role/mod.rs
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

use strum_macros::{Display, EnumIter, EnumString, IntoStaticStr};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, EnumIter, EnumString, Display, IntoStaticStr,
)]
#[strum(serialize_all = "kebab_case", ascii_case_insensitive)]
pub enum SystemRole {
    Root,
    Staff,
    Member,
    Guest,
    Registered,
    Anonymous,
    Everyone,
    PageAuthor,
    Banned,
}

pub mod preview;
mod service;
mod structs;
mod sync;
mod validation;

pub use self::preview::{
    RolePreviewTarget, RolePreviewTier, can_preview_permission_set,
    resolve_preview_permissions,
};
pub use self::service::RoleService;
pub use self::service::{
    has_independent_staff_role, is_staff_role_name, user_has_staff_designation,
};
pub use self::structs::{
    CreateRoleInput, DeleteRoleInput, GetRoleInput, GetRolePermissionsInput,
    GetUserRolesInput, GrantUserRoleInput, InternalCreateRoleInput,
    InternalReparentRoleInput, ListSiteRolesInput, RemoveSiteStaffSync,
    RemoveSiteStaffSyncOutput, ReparentRoleInput, RevokeUserRoleInput, SetSiteStaffSync,
    SiteStaffSyncConfig, SiteStaffSyncOutput, SiteStaffSyncSummary, UpdateRoleInput,
    UpdateRolePermissionsInput,
};
pub use self::sync::{has_sync_cycle, validate_staff_sync_link};
pub use self::validation::{is_reserved_role_name, normalize_role_name_for_reservation};
