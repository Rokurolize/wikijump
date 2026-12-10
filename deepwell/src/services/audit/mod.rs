/*
 * services/audit/mod.rs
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

mod read;
mod service;
mod structs;

pub use self::read::{
    AuditEventView, AuditLogListView, AuditLogQuery, AuditMonitorView, AuditQueryScope,
    create_audit_monitor, delete_audit_monitor, get_audit_event, list_audit_events,
    list_audit_monitors, run_audit_monitor, update_audit_monitor,
};
pub use self::service::AuditService;
pub use self::structs::{
    AuditEvent, FilterAuditRule, ObjectScope, PageCategoryFields, PageEditDenialCause,
    PageEditDeniedMetadata, PageThemeFields, SiteFields, SlugRuleAuditRule,
    UpdateMfaOperation, UserFields, format_site_member_activity_label,
};
