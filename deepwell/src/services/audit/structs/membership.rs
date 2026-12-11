/*
 * services/audit/structs/membership.rs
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

pub fn format_site_member_activity_label(event_type: &str) -> Option<&'static str> {
    match event_type {
        "site_member.join" => Some("A new member joined your site"),
        "site_member.leave" => Some("A member left your site"),
        "site_member.remove" => Some("A member was removed from your site"),
        _ => None,
    }
}

pub(super) fn extract<'a>(
    event: &AuditEvent<'a>,
    ip_address: IpAddr,
) -> Result<RawAuditEvent<'a>> {
    let make_error = || make_extract_error(event);

    let raw_event = match *event {
        AuditEvent::RoleCreate {
            site_id,
            role_id,
            creating_user_id,
        } => RawAuditEvent {
            event_type: "role.create",
            ip_address,
            user_id: Some(creating_user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(role_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::RoleUpdate {
            role_id,
            name,
            description,
            updating_user_id,
        } => RawAuditEvent {
            event_type: "role.update",
            ip_address,
            user_id: Some(updating_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(role_id),
            extra_id_2: None,
            extra_string_1: name.map(Cow::Borrowed),
            extra_string_2: description.map(Cow::Borrowed),
            extra_number: None,
        },
        AuditEvent::RoleDelete {
            role_id,
            deleting_user_id,
        } => RawAuditEvent {
            event_type: "role.delete",
            ip_address,
            user_id: Some(deleting_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(role_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::RoleReparent {
            role_id,
            new_parent_id,
            reparenting_user_id,
        } => RawAuditEvent {
            event_type: "role.reparent",
            ip_address,
            user_id: Some(reparenting_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(role_id),
            extra_id_2: new_parent_id,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::GrantUserRole {
            user_id,
            role_id,
            assigning_user_id,
            expires_at,
        } => RawAuditEvent {
            event_type: "user_role.grant",
            ip_address,
            user_id: Some(assigning_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(user_id),
            extra_id_2: Some(role_id),
            extra_string_1: expires_at.map(|dt| Cow::Owned(dt.to_string())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::RevokeUserRole {
            user_id,
            role_id,
            revoking_user_id,
        } => RawAuditEvent {
            event_type: "user_role.revoke",
            ip_address,
            user_id: Some(revoking_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(user_id),
            extra_id_2: Some(role_id),
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::JoinSiteMember {
            user_id,
            site_id,
            joining_user_id,
        } => RawAuditEvent {
            event_type: "site_member.join",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(joining_user_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::LeaveSiteMember { user_id, site_id } => RawAuditEvent {
            event_type: "site_member.leave",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(user_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::RemoveSiteMember {
            user_id,
            site_id,
            removing_user_id,
            reason,
        } => RawAuditEvent {
            event_type: "site_member.remove",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(removing_user_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteApplicationSubmit {
            site_id,
            user_id,
            outcome,
        } => RawAuditEvent {
            event_type: "site_application.submit",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(outcome)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteApplicationPreviouslyBanned {
            site_id,
            user_id,
            prior_ban_count,
            outcome,
        } => RawAuditEvent {
            event_type: "site_application.previously_banned",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(outcome)),
            extra_string_2: None,
            extra_number: Some(i32::try_from(prior_ban_count).unwrap_or(i32::MAX)),
        },
        AuditEvent::SiteApplicationReview {
            site_id,
            user_id,
            reviewer_user_id,
            decision,
        } => RawAuditEvent {
            event_type: "site_application.review",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(reviewer_user_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(decision)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteApplicationWithdraw { site_id, user_id } => RawAuditEvent {
            event_type: "site_application.withdraw",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::UpdatePermissions {
            role_id,
            updating_user_id,
            ref old_permissions,
            ref new_permissions,
        } => {
            let old_perms_json =
                serde_json::to_string(old_permissions).or_raise(make_error)?;
            let new_perms_json =
                serde_json::to_string(new_permissions).or_raise(make_error)?;

            RawAuditEvent {
                event_type: "role.update_permissions",
                ip_address,
                user_id: Some(updating_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(role_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(old_perms_json)),
                extra_string_2: Some(Cow::Owned(new_perms_json)),
                extra_number: None,
            }
        }
        _ => unreachable!("non-membership audit event routed to membership::extract"),
    };

    Ok(raw_event)
}

#[cfg(test)]
mod tests {
    use super::super::test_helpers::{assert_event_type, extract};
    use super::super::*;

    #[test]
    fn site_member_join_leave_and_remove_have_distinct_event_types_and_copy() {
        let join = extract(AuditEvent::JoinSiteMember {
            user_id: 10,
            site_id: 20,
            joining_user_id: 10,
        });
        let leave = extract(AuditEvent::LeaveSiteMember {
            user_id: 10,
            site_id: 20,
        });
        let remove = extract(AuditEvent::RemoveSiteMember {
            user_id: 10,
            site_id: 20,
            removing_user_id: 1,
            reason: "inactive",
        });
        assert_event_type(&join, "site_member.join");
        assert_event_type(&leave, "site_member.leave");
        assert_event_type(&remove, "site_member.remove");

        assert_eq!(
            format_site_member_activity_label(join.event_type),
            Some("A new member joined your site")
        );
        assert_eq!(
            format_site_member_activity_label(leave.event_type),
            Some("A member left your site")
        );
        assert_eq!(
            format_site_member_activity_label(remove.event_type),
            Some("A member was removed from your site")
        );
        assert_eq!(format_site_member_activity_label("page.edit"), None);
    }
}
