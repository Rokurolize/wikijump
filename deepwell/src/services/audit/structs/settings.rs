/*
 * services/audit/structs/settings.rs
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

use super::make_extract_error;
use super::{AuditEvent, RawAuditEvent};
use crate::error::prelude::Result;
use crate::error::prelude::ResultExt;
use std::borrow::Cow;
use std::net::IpAddr;

pub(super) fn extract<'a>(
    event: &AuditEvent<'a>,
    ip_address: IpAddr,
) -> Result<RawAuditEvent<'a>> {
    let make_error = || make_extract_error(event);

    let raw_event = match *event {
        AuditEvent::SiteSettingsExport {
            site_id,
            user_id,
            ref categories,
        } => {
            let categories_json =
                serde_json::to_string(categories).or_raise(make_error)?;
            RawAuditEvent {
                event_type: "site_settings.export",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(categories_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::SiteSettingsImport {
            site_id,
            user_id,
            ref categories,
        } => {
            let categories_json =
                serde_json::to_string(categories).or_raise(make_error)?;
            RawAuditEvent {
                event_type: "site_settings.import",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(categories_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::PlatformSettingUpdate {
            user_id,
            key,
            previous_value,
            new_value,
        } => RawAuditEvent {
            event_type: "platform-setting.update",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: Some(Cow::Owned(format!(
                "{key}:{}",
                previous_value.unwrap_or("default")
            ))),
            extra_string_2: Some(Cow::Owned(str!(new_value.unwrap_or("default")))),
            extra_number: None,
        },
        AuditEvent::RegistrationPasscodeIssue {
            user_id,
            passcode_id,
            label,
        } => RawAuditEvent {
            event_type: "registration-passcode.issue",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(passcode_id),
            extra_id_2: None,
            extra_string_1: label.map(|s| Cow::Owned(str!(s))),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::RegistrationPasscodeRevoke {
            user_id,
            passcode_id,
        } => RawAuditEvent {
            event_type: "registration-passcode.revoke",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(passcode_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::AuditMonitorCreate {
            user_id,
            monitor_id,
            site_id,
            name,
        }
        | AuditEvent::AuditMonitorUpdate {
            user_id,
            monitor_id,
            site_id,
            name,
        }
        | AuditEvent::AuditMonitorDelete {
            user_id,
            monitor_id,
            site_id,
            name,
        } => {
            let event_type = match event {
                AuditEvent::AuditMonitorCreate { .. } => "audit_monitor.create",
                AuditEvent::AuditMonitorUpdate { .. } => "audit_monitor.update",
                AuditEvent::AuditMonitorDelete { .. } => "audit_monitor.delete",
                _ => unreachable!(),
            };

            RawAuditEvent {
                event_type,
                ip_address,
                user_id: Some(user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(monitor_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(name)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        _ => unreachable!("non-settings audit event routed to settings::extract"),
    };

    Ok(raw_event)
}

#[cfg(test)]
mod tests {
    use super::super::test_helpers::{assert_event_type, extract};
    use super::super::*;

    #[test]
    fn extracts_site_settings_transfer_events() {
        let raw = extract(AuditEvent::SiteSettingsExport {
            site_id: 21,
            user_id: 22,
            categories: vec![String::from("general"), String::from("page_categories")],
        });
        assert_event_type(&raw, "site_settings.export");
        assert_eq!(raw.site_id, Some(21));
        assert_eq!(raw.user_id, Some(22));
        let categories: serde_json::Value =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        assert_eq!(
            categories,
            serde_json::json!(["general", "page_categories"])
        );

        let raw = extract(AuditEvent::SiteSettingsImport {
            site_id: 21,
            user_id: 22,
            categories: vec![String::from("general")],
        });
        assert_event_type(&raw, "site_settings.import");
        assert_eq!(raw.site_id, Some(21));
        assert_eq!(raw.user_id, Some(22));
        let categories: serde_json::Value =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        assert_eq!(categories, serde_json::json!(["general"]));
    }
}
