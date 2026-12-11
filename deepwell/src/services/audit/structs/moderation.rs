/*
 * services/audit/structs/moderation.rs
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

use super::ObjectScope;
use super::make_extract_error;
use super::{AuditEvent, RawAuditEvent};
use crate::error::prelude::Result;
use crate::error::prelude::ResultExt;
use crate::models::filter::Model as FilterModel;
use crate::services::filter::FilterSummary;
use std::borrow::Cow;
use std::net::IpAddr;

#[derive(Serialize, Debug, Clone)]
pub struct FilterAuditRule {
    pub filter_id: i64,
    pub site_id: Option<i64>,
    pub affects_user: bool,
    pub affects_email: bool,
    pub affects_page: bool,
    pub affects_file: bool,
    pub affects_forum: bool,
    pub affects_message: bool,
    pub match_kind: crate::types::FilterMatchKind,
    pub severity: crate::types::FilterSeverity,
    pub public_reason: Option<String>,
    pub case_sensitive: bool,
    pub regex: String,
    pub description: String,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub deleted_at: Option<String>,
}

impl From<&FilterModel> for FilterAuditRule {
    fn from(filter: &FilterModel) -> Self {
        FilterAuditRule {
            filter_id: filter.filter_id,
            site_id: filter.site_id,
            affects_user: filter.affects_user,
            affects_email: filter.affects_email,
            affects_page: filter.affects_page,
            affects_file: filter.affects_file,
            affects_forum: filter.affects_forum,
            affects_message: filter.affects_message,
            match_kind: filter.match_kind,
            severity: filter.severity,
            public_reason: filter.public_reason.clone(),
            case_sensitive: !filter.regex.starts_with("(?i)"),
            regex: filter.regex.clone(),
            description: filter.description.clone(),
            created_at: filter.created_at.to_string(),
            updated_at: filter.updated_at.map(|value| value.to_string()),
            deleted_at: filter.deleted_at.map(|value| value.to_string()),
        }
    }
}

#[derive(Serialize, Debug)]
struct FilterManagementMetadata<'a> {
    before: Option<&'a FilterAuditRule>,
    after: Option<&'a FilterAuditRule>,
}

pub(super) fn extract<'a>(
    event: &AuditEvent<'a>,
    ip_address: IpAddr,
) -> Result<RawAuditEvent<'a>> {
    let make_error = || make_extract_error(event);

    let raw_event = match *event {
        AuditEvent::CheckUserGrantCreated {
            site_id,
            grant_id,
            target_user_id,
            actor_user_id,
            reason,
        } => RawAuditEvent {
            event_type: "checkuser.grant_created",
            ip_address,
            user_id: Some(actor_user_id),
            site_id,
            page_id: None,
            extra_id_1: Some(grant_id),
            extra_id_2: Some(target_user_id),
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::CheckUserGrantRevoked {
            site_id,
            grant_id,
            target_user_id,
            actor_user_id,
        } => RawAuditEvent {
            event_type: "checkuser.grant_revoked",
            ip_address,
            user_id: Some(actor_user_id),
            site_id,
            page_id: None,
            extra_id_1: Some(grant_id),
            extra_id_2: Some(target_user_id),
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::CheckUserUnmask {
            site_id,
            log_id,
            target_user_id,
            actor_user_id,
            public_reason,
        } => RawAuditEvent {
            event_type: "checkuser.unmask",
            ip_address,
            user_id: Some(actor_user_id),
            site_id,
            page_id: None,
            extra_id_1: Some(log_id),
            extra_id_2: target_user_id,
            extra_string_1: Some(Cow::Borrowed(public_reason)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::IpBanCreated {
            site_id,
            ip_ban_id,
            actor_user_id,
            ban_mode,
            reason,
        } => RawAuditEvent {
            event_type: "moderation.ip_ban_created",
            ip_address,
            user_id: Some(actor_user_id),
            site_id,
            page_id: None,
            extra_id_1: Some(ip_ban_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(ban_mode)),
            extra_string_2: Some(Cow::Borrowed(reason)),
            extra_number: None,
        },
        AuditEvent::IpBanRevoked {
            site_id,
            ip_ban_id,
            actor_user_id,
        } => RawAuditEvent {
            event_type: "moderation.ip_ban_revoked",
            ip_address,
            user_id: Some(actor_user_id),
            site_id,
            page_id: None,
            extra_id_1: Some(ip_ban_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::RegistrationSpikeFlag {
            user_id,
            review_item_id,
            recent_count,
            baseline_average,
            threshold,
        } => RawAuditEvent {
            event_type: "registration.spike_flag",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(review_item_id),
            extra_id_2: Some(recent_count),
            extra_string_1: Some(Cow::Owned(format!(
                "baseline={baseline_average:.2};threshold={threshold:.2}"
            ))),
            extra_string_2: None,
            extra_number: i32::try_from(recent_count).ok(),
        },
        AuditEvent::VandalismAutoAction {
            user_id,
            site_id,
            page_id,
            action_id,
            review_item_id,
            effective_score,
            actions_summary,
        } => RawAuditEvent {
            event_type: "vandalism.auto_action",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(action_id),
            extra_id_2: Some(review_item_id),
            extra_string_1: Some(Cow::Owned(format!(
                "score={effective_score:.3};{actions_summary}"
            ))),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::VandalismActionReview {
            actor_user_id,
            site_id,
            page_id,
            action_id,
            review_item_id,
            decision,
            note,
        } => RawAuditEvent {
            event_type: "vandalism.action_review",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(action_id),
            extra_id_2: Some(review_item_id),
            extra_string_1: Some(Cow::Borrowed(decision)),
            extra_string_2: note.map(Cow::Borrowed),
            extra_number: None,
        },
        AuditEvent::FilterViolation {
            object,
            info,
            field,
            value,
        } => {
            #[derive(Serialize, Debug)]
            struct Metadata<'a> {
                #[serde(flatten)]
                info: &'a FilterSummary,
                field: &'a str,
                value: &'a str,
            }

            let mut user_id = None;
            let mut site_id = None;
            let mut page_id = None;
            let mut extra_id_1 = None;

            match object {
                ObjectScope::User(id) => user_id = Some(id),
                ObjectScope::Site(id) => site_id = Some(id),
                ObjectScope::Page(id) => page_id = Some(id),
                ObjectScope::File(id) => extra_id_1 = Some(id),
                ObjectScope::Other => (),
            }

            let metadata_json = serde_json::to_string(&Metadata { info, field, value })
                .or_raise(make_error)?;

            RawAuditEvent {
                event_type: "filter.violation",
                ip_address,
                user_id,
                site_id,
                page_id,
                extra_id_1,
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::FilterOverride {
            user_id,
            site_id,
            object,
            ref filters,
            field,
            value,
        } => {
            #[derive(Serialize, Debug)]
            struct Metadata<'a> {
                filters: &'a [FilterSummary],
                field: &'a str,
                value: &'a str,
            }

            let mut object_user_id = None;
            let mut object_site_id = None;
            let mut page_id = None;
            let mut extra_id_1 = None;

            match object {
                ObjectScope::User(id) => object_user_id = Some(id),
                ObjectScope::Site(id) => object_site_id = Some(id),
                ObjectScope::Page(id) => page_id = Some(id),
                ObjectScope::File(id) => extra_id_1 = Some(id),
                ObjectScope::Other => (),
            }

            let metadata_json = serde_json::to_string(&Metadata {
                filters,
                field,
                value,
            })
            .or_raise(make_error)?;

            RawAuditEvent {
                event_type: "filter.override",
                ip_address,
                user_id: Some(user_id),
                site_id: site_id.or(object_site_id),
                page_id,
                extra_id_1,
                extra_id_2: object_user_id,
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::FilterFlag {
            user_id,
            site_id,
            review_item_id,
            incidence_id,
            info,
            object_type,
            object_id,
            field,
            value,
        } => {
            #[derive(Serialize, Debug)]
            struct Metadata<'a> {
                #[serde(flatten)]
                info: &'a FilterSummary,
                object_type: &'a str,
                object_id: &'a str,
                field: &'a str,
                value: &'a str,
            }

            let metadata_json = serde_json::to_string(&Metadata {
                info,
                object_type,
                object_id,
                field,
                value,
            })
            .or_raise(make_error)?;
            RawAuditEvent {
                event_type: "filter.flag",
                ip_address,
                user_id,
                site_id,
                page_id: None,
                extra_id_1: Some(review_item_id),
                extra_id_2: Some(incidence_id),
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::ModerationReviewResolve {
            user_id,
            site_id,
            review_item_id,
            outcome,
            note,
        } => RawAuditEvent {
            event_type: "moderation_review.resolve",
            ip_address,
            user_id: Some(user_id),
            site_id,
            page_id: None,
            extra_id_1: Some(review_item_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(outcome)),
            extra_string_2: note.map(Cow::Borrowed),
            extra_number: None,
        },
        AuditEvent::VandalismFlag {
            user_id,
            site_id,
            review_item_id,
            score_id,
            page_id,
            revision_id,
            score,
            model_version,
            heuristic_version,
        } => {
            #[derive(Serialize, Debug)]
            struct Metadata<'a> {
                revision_id: i64,
                score: f64,
                model_version: &'a str,
                heuristic_version: &'a str,
            }

            let metadata_json = serde_json::to_string(&Metadata {
                revision_id,
                score,
                model_version,
                heuristic_version,
            })
            .or_raise(make_error)?;
            RawAuditEvent {
                event_type: "vandalism.flag",
                ip_address,
                user_id,
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(review_item_id),
                extra_id_2: Some(score_id),
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::ReportCreate {
            user_id,
            review_item_id,
            object_type,
            object_id,
            reason,
        } => {
            #[derive(Serialize, Debug)]
            struct Metadata<'a> {
                object_type: &'a str,
                object_id: &'a str,
                reason: &'a str,
            }

            let metadata_json = serde_json::to_string(&Metadata {
                object_type,
                object_id,
                reason,
            })
            .or_raise(make_error)?;
            RawAuditEvent {
                event_type: "report.create",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(review_item_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::FilterCreate {
            user_id,
            site_id,
            filter_id,
            ref after,
        } => {
            let metadata_json = serde_json::to_string(&FilterManagementMetadata {
                before: None,
                after: Some(after),
            })
            .or_raise(make_error)?;
            RawAuditEvent {
                event_type: "filter.create",
                ip_address,
                user_id: Some(user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(filter_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::FilterUpdate {
            user_id,
            site_id,
            filter_id,
            ref before,
            ref after,
        } => {
            let metadata_json = serde_json::to_string(&FilterManagementMetadata {
                before: Some(before),
                after: Some(after),
            })
            .or_raise(make_error)?;
            RawAuditEvent {
                event_type: "filter.update",
                ip_address,
                user_id: Some(user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(filter_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::FilterDelete {
            user_id,
            site_id,
            filter_id,
            ref before,
            ref after,
        } => {
            let metadata_json = serde_json::to_string(&FilterManagementMetadata {
                before: Some(before),
                after: Some(after),
            })
            .or_raise(make_error)?;
            RawAuditEvent {
                event_type: "filter.delete",
                ip_address,
                user_id: Some(user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(filter_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::FilterRestore {
            user_id,
            site_id,
            filter_id,
            ref before,
            ref after,
        } => {
            let metadata_json = serde_json::to_string(&FilterManagementMetadata {
                before: Some(before),
                after: Some(after),
            })
            .or_raise(make_error)?;
            RawAuditEvent {
                event_type: "filter.restore",
                ip_address,
                user_id: Some(user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(filter_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::MessageWarrantCreate {
            user_id,
            message_warrant_id,
            disciplinary_item_id,
            disciplinary_reference,
        } => RawAuditEvent {
            event_type: "message_warrant.create",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(message_warrant_id),
            extra_id_2: disciplinary_item_id,
            extra_string_1: Some(Cow::Borrowed(disciplinary_reference)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::MessageWarrantExecute {
            user_id,
            message_warrant_id,
            matched_message_count,
        } => RawAuditEvent {
            event_type: "message_warrant.execute",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(message_warrant_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: Some(i32::try_from(matched_message_count).unwrap_or(i32::MAX)),
        },
        AuditEvent::MessageWarrantRevoke {
            user_id,
            message_warrant_id,
        } => RawAuditEvent {
            event_type: "message_warrant.revoke",
            ip_address,
            user_id: Some(user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(message_warrant_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        _ => unreachable!("non-moderation audit event routed to moderation::extract"),
    };

    Ok(raw_event)
}

#[cfg(test)]
mod tests {
    use super::super::test_helpers::{assert_event_type, extract};
    use super::super::*;
    use crate::services::filter::FilterSummary;

    #[test]
    fn extracts_filter_events_for_each_object_scope() {
        let info = FilterSummary {
            filter_id: 30,
            site_id: None,
            match_kind: crate::types::FilterMatchKind::Regex,
            severity: crate::types::FilterSeverity::Block,
            public_reason: None,
            regex: str!("forbidden"),
            description: str!("blocked word"),
        };

        for (object, ids) in [
            (ObjectScope::User(31), (Some(31), None, None, None)),
            (ObjectScope::Site(32), (None, Some(32), None, None)),
            (ObjectScope::Page(33), (None, None, Some(33), None)),
            (ObjectScope::File(34), (None, None, None, Some(34))),
            (ObjectScope::Other, (None, None, None, None)),
        ] {
            let raw = extract(AuditEvent::FilterViolation {
                object,
                info: &info,
                field: "title",
                value: "forbidden text",
            });
            assert_event_type(&raw, "filter.violation");
            assert_eq!(raw.user_id, ids.0);
            assert_eq!(raw.site_id, ids.1);
            assert_eq!(raw.page_id, ids.2);
            assert_eq!(raw.extra_id_1, ids.3);

            let metadata: serde_json::Value =
                serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
            assert_eq!(metadata["filter_id"], 30);
            assert_eq!(metadata["regex"], "forbidden");
            assert_eq!(metadata["description"], "blocked word");
            assert_eq!(metadata["field"], "title");
            assert_eq!(metadata["value"], "forbidden text");
        }
    }
}
