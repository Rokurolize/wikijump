/*
 * services/audit/structs/user.rs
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
use crate::types::Maybe;
use std::borrow::Cow;
use std::net::IpAddr;
use time::Date;

#[derive(Serialize, Debug, Clone, Default)]
#[serde(default)]
pub struct UserFields<'a> {
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub name: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub slug: Maybe<Cow<'a, str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub email: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub password: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub locales: Maybe<&'a [String]>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub color_scheme: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub font_preference: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub no_redirect: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub desktop_notifications_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub notify_forum_replies: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub message_email_forwarding: Maybe<String>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub notification_display_mode: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub avatar: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_signature: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub real_name: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub pronouns: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub birthday: Maybe<Option<Date>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub location: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub biography: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub website: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub user_page: Maybe<Option<&'a str>>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum UpdateMfaOperation {
    Setup,
    ResetRecoveryCodes,
    Disable,
}

impl UpdateMfaOperation {
    pub fn value(self) -> &'static str {
        match self {
            UpdateMfaOperation::Setup => "setup",
            UpdateMfaOperation::ResetRecoveryCodes => "reset_recovery_codes",
            UpdateMfaOperation::Disable => "disable",
        }
    }
}

pub(super) fn extract<'a>(
    event: &AuditEvent<'a>,
    ip_address: IpAddr,
) -> Result<RawAuditEvent<'a>> {
    let make_error = || make_extract_error(event);

    let raw_event = match *event {
        AuditEvent::UserCreate { user_id } => RawAuditEvent {
            event_type: "user.create",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::UserActivateWikidot { user_id } => RawAuditEvent {
            event_type: "user.activate-wikidot",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::UserUpdate {
            user_id,
            ref previous_fields,
            ref changed_fields,
        } => {
            let previous_fields_json =
                serde_json::to_string(previous_fields).or_raise(make_error)?;

            let changed_fields_json =
                serde_json::to_string(changed_fields).or_raise(make_error)?;

            RawAuditEvent {
                event_type: "user.update",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(previous_fields_json)),
                extra_string_2: Some(Cow::Owned(changed_fields_json)),
                extra_number: None,
            }
        }
        AuditEvent::UserUpdateMfa { user_id, operation } => RawAuditEvent {
            event_type: "user.update_mfa",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: Some(cow!(operation.value())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::UserDelete {
            user_id,
            deleting_user_id,
        } => RawAuditEvent {
            event_type: "user.delete",
            ip_address,
            user_id: Some(deleting_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(user_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::UserPlatformBanUpdate {
            user_id,
            actor_user_id,
            banned,
            reason,
        } => RawAuditEvent {
            event_type: if banned {
                "user.platform_ban"
            } else {
                "user.platform_unban"
            },
            ip_address,
            user_id: Some(actor_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(user_id),
            extra_id_2: None,
            extra_string_1: reason.map(Cow::Borrowed),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::UserAnonymize {
            user_id,
            actor_user_id,
            account_deleted,
            reason,
        } => RawAuditEvent {
            event_type: "user.anonymize",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(user_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: Some(Cow::Borrowed(if account_deleted {
                "deleted"
            } else {
                "retained"
            })),
            extra_number: None,
        },
        AuditEvent::UserConvertMemorial {
            user_id,
            actor_user_id,
        } => RawAuditEvent {
            event_type: "user.convert_memorial",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(user_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::UserMerge {
            source_user_id,
            target_user_id,
            actor_user_id,
            reason,
        } => RawAuditEvent {
            event_type: "user.merge",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(source_user_id),
            extra_id_2: Some(target_user_id),
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::GdprExport {
            user_id,
            actor_user_id,
        } => RawAuditEvent {
            event_type: "user.gdpr_export",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(user_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::GdprErasure {
            user_id,
            actor_user_id,
            anonymize_revisions,
            reason,
        } => RawAuditEvent {
            event_type: "user.gdpr_erasure",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(user_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: Some(Cow::Borrowed(if anonymize_revisions {
                "anonymize-revisions"
            } else {
                "retain-revisions"
            })),
            extra_number: None,
        },
        AuditEvent::PseudonymRevealed {
            site_id,
            pseudonym_id,
            target_user_id,
            actor_user_id,
            reason,
        } => RawAuditEvent {
            event_type: "moderation.pseudonym_revealed",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(pseudonym_id),
            extra_id_2: Some(target_user_id),
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::UserBlockCreated {
            blocking_user_id,
            blocked_user_id,
            reason,
        } => RawAuditEvent {
            event_type: "user.block_created",
            ip_address,
            user_id: Some(blocking_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(blocked_user_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::UserBlockRemoved {
            blocking_user_id,
            blocked_user_id,
        } => RawAuditEvent {
            event_type: "user.block_removed",
            ip_address,
            user_id: Some(blocking_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(blocked_user_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::UserCreateSharedIp {
            user_id,
            review_item_id,
            ref other_user_ids,
            total_account_count,
        } => {
            let other_ids_json =
                serde_json::to_string(other_user_ids).or_raise(make_error)?;
            RawAuditEvent {
                event_type: "user.create_shared_ip",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(review_item_id),
                extra_id_2: Some(total_account_count),
                extra_string_1: Some(Cow::Owned(other_ids_json)),
                extra_string_2: None,
                extra_number: i32::try_from(total_account_count).ok(),
            }
        }
        AuditEvent::WikidotUsernameCapture {
            actor_user_id,
            beneficiary_user_id,
            captured_wikidot_slug,
        } => RawAuditEvent {
            event_type: "wikidot_username_capture.create",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(beneficiary_user_id),
            extra_id_2: None,
            extra_string_1: Some(cow!(captured_wikidot_slug)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::WikidotUsernameCaptureRelease {
            actor_user_id,
            beneficiary_user_id,
            captured_wikidot_slug,
        } => RawAuditEvent {
            event_type: "wikidot_username_capture.release",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(beneficiary_user_id),
            extra_id_2: None,
            extra_string_1: Some(cow!(captured_wikidot_slug)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::AuthorizationTokenCreate {
            user_id,
            object_type,
            description,
        } => {
            #[derive(Serialize, Debug)]
            struct Metadata<'a> {
                description: &'a str,
            }

            let metadata_json =
                serde_json::to_string(&Metadata { description }).or_raise(make_error)?;

            RawAuditEvent {
                event_type: "authorization_token.create",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(object_type.name())),
                extra_string_2: Some(Cow::Owned(metadata_json)),
                extra_number: None,
            }
        }
        AuditEvent::AuthorizationTokenVerify {
            token_id,
            object_type,
        } => RawAuditEvent {
            event_type: "authorization_token.verify",
            ip_address,
            user_id: None,
            site_id: None,
            page_id: None,
            extra_id_1: Some(i64::from(token_id)),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(object_type.name())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::AuthorizationTokenRevoke {
            user_id,
            token_id,
            object_type,
        } => RawAuditEvent {
            event_type: "authorization_token.revoke",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(i64::from(token_id)),
            extra_id_2: None,
            extra_string_1: object_type.map(|obj| Cow::Borrowed(obj.name())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::ImportUser {
            user_id,
            user_slug,
            user_name,
        } => RawAuditEvent {
            event_type: "import.user",
            ip_address,
            user_id: Some(i64::from(user_id)),
            site_id: None,
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: user_slug.map(|s| Cow::Owned(str!(s))),
            extra_string_2: user_name.map(|s| Cow::Owned(str!(s))),
            extra_number: None,
        },
        _ => unreachable!("non-user audit event routed to user::extract"),
    };

    Ok(raw_event)
}

#[cfg(test)]
mod tests {
    use super::super::test_helpers::{assert_event_type, extract};
    use super::super::*;
    use crate::services::authorization_token::AuthorizedObject;

    #[test]
    fn extracts_authorization_token_events() {
        let raw = extract(AuditEvent::AuthorizationTokenCreate {
            user_id: 70,
            object_type: AuthorizedObject::BotUser,
            description: "automation",
        });
        assert_event_type(&raw, "authorization_token.create");
        assert_eq!(raw.user_id, Some(70));
        assert_eq!(raw.extra_string_1.as_deref(), Some("bot-user"));
        let metadata: serde_json::Value =
            serde_json::from_str(raw.extra_string_2.as_deref().unwrap()).unwrap();
        assert_eq!(metadata["description"], "automation");

        let raw = extract(AuditEvent::AuthorizationTokenVerify {
            token_id: 71,
            object_type: AuthorizedObject::Site,
        });
        assert_event_type(&raw, "authorization_token.verify");
        assert_eq!(raw.extra_id_1, Some(71));
        assert_eq!(raw.extra_string_1.as_deref(), Some("site"));
        assert_eq!(raw.extra_string_2, None);
    }
}
