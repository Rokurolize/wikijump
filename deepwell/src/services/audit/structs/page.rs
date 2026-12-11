/*
 * services/audit/structs/page.rs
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
use crate::models::slug_rule::Model as SlugRuleModel;
use crate::types::Maybe;
use sea_orm::prelude::TimeDateTimeWithTimeZone;
use std::borrow::Cow;
use std::net::IpAddr;

#[derive(Serialize, Debug, Clone)]
pub struct SlugRuleAuditRule {
    pub slug_rule_id: i64,
    pub site_id: i64,
    pub kind: crate::types::SlugRuleKind,
    pub pattern: String,
    pub note: Option<String>,
    pub created_by: i64,
    pub created_at: String,
    pub deleted_at: Option<String>,
}

impl From<&SlugRuleModel> for SlugRuleAuditRule {
    fn from(rule: &SlugRuleModel) -> Self {
        SlugRuleAuditRule {
            slug_rule_id: rule.slug_rule_id,
            site_id: rule.site_id,
            kind: rule.kind,
            pattern: rule.pattern.clone(),
            note: rule.note.clone(),
            created_by: rule.created_by,
            created_at: rule.created_at.to_string(),
            deleted_at: rule.deleted_at.map(|value| value.to_string()),
        }
    }
}

#[derive(Serialize, Debug)]
struct SlugRuleManagementMetadata<'a> {
    before: Option<&'a SlugRuleAuditRule>,
    after: Option<&'a SlugRuleAuditRule>,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum PageEditDenialCause {
    Permission,
    PageLock,
    EditLease,
    ReservedAdmin,
}

impl PageEditDenialCause {
    pub fn value(self) -> &'static str {
        match self {
            PageEditDenialCause::Permission => "permission",
            PageEditDenialCause::PageLock => "page-lock",
            PageEditDenialCause::EditLease => "edit-lease",
            PageEditDenialCause::ReservedAdmin => "reserved-admin",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PageEditDeniedMetadata {
    pub action: String,
    pub cause: PageEditDenialCause,
    #[serde(with = "time::serde::rfc3339")]
    pub first_occurred_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339")]
    pub last_occurred_at: TimeDateTimeWithTimeZone,
}

#[derive(Serialize, Debug, Clone, Default)]
#[serde(default)]
pub struct PageCategoryFields<'a> {
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub top_bar_page: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub side_bar_page: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub template_page_id: Maybe<Option<i64>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub license: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub license_other: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub rating_enabled: Maybe<Option<bool>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub rating_permission: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub rating_visibility: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub rating_type: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub rating_hide_duration_seconds: Maybe<Option<i64>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub hide_score_before_vote: Maybe<Option<bool>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub self_vote_blocked_values: Maybe<Option<Vec<i16>>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub per_page_discussion: Maybe<Option<bool>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub theme_kind: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub theme_builtin_id: Maybe<Option<i64>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub theme_external_url: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub theme_custom_css: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub autonumber_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub is_theme_category: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub pull_requests_enabled: Maybe<bool>,
}

#[derive(Serialize, Debug, Clone)]
pub struct PageThemeFields<'a> {
    pub theme_kind: &'a str,
    pub theme_builtin_id: Option<i64>,
    pub theme_external_url: Option<&'a str>,
    pub theme_custom_css: Option<&'a str>,
}

pub(super) fn extract<'a>(
    event: &AuditEvent<'a>,
    ip_address: IpAddr,
) -> Result<RawAuditEvent<'a>> {
    let make_error = || make_extract_error(event);

    let raw_event = match *event {
        AuditEvent::PagesAnonymize {
            site_id,
            actor_user_id,
            target_user_id,
            page_count,
            reason,
        } => RawAuditEvent {
            event_type: "page.anonymize_batch",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: target_user_id,
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: i32::try_from(page_count).ok(),
        },
        AuditEvent::MassRollbackExecuted {
            site_id,
            batch_id,
            target_user_id,
            actor_user_id,
            reason,
        } => RawAuditEvent {
            event_type: "moderation.mass_rollback_executed",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(batch_id),
            extra_id_2: Some(target_user_id),
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::MassRollbackUndone {
            site_id,
            batch_id,
            target_user_id,
            actor_user_id,
        } => RawAuditEvent {
            event_type: "moderation.mass_rollback_undone",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(batch_id),
            extra_id_2: Some(target_user_id),
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::RepeatedReversionDetected {
            user_id,
            site_id,
            page_id,
            revision_id,
            review_item_id,
            revert_count,
            reverted_staff_edit,
            summary,
        } => RawAuditEvent {
            event_type: "page.repeated_reversion_detected",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(review_item_id),
            extra_id_2: Some(revision_id),
            extra_string_1: Some(Cow::Owned(format!(
                "reverted_staff_edit={reverted_staff_edit};{summary}"
            ))),
            extra_string_2: None,
            extra_number: i32::try_from(revert_count).ok(),
        },
        AuditEvent::RepeatedTagChangeDetected {
            user_id,
            site_id,
            page_id,
            revision_id,
            review_item_id,
            tag_churn_count,
            ref reapplied_removed_tags,
        } => {
            let tags_json =
                serde_json::to_string(reapplied_removed_tags).or_raise(make_error)?;
            RawAuditEvent {
                event_type: "page.repeated_tag_change_detected",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(review_item_id),
                extra_id_2: Some(revision_id),
                extra_string_1: Some(Cow::Owned(tags_json)),
                extra_string_2: None,
                extra_number: i32::try_from(tag_churn_count).ok(),
            }
        }
        AuditEvent::PageCategoryUpdate {
            site_id,
            category_id,
            user_id,
            ref previous_fields,
            ref changed_fields,
        } => {
            let previous_fields_json =
                serde_json::to_string(previous_fields).or_raise(make_error)?;
            let changed_fields_json =
                serde_json::to_string(changed_fields).or_raise(make_error)?;

            RawAuditEvent {
                event_type: "page_category.update",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(category_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(previous_fields_json)),
                extra_string_2: Some(Cow::Owned(changed_fields_json)),
                extra_number: None,
            }
        }
        AuditEvent::PageCreate {
            user_id,
            site_id,
            page_id,
            revision_id,
            category_id,
        } => RawAuditEvent {
            event_type: "page.create",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(revision_id),
            extra_id_2: Some(category_id),
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageEdit {
            user_id,
            site_id,
            page_id,
            revision_id,
        } => RawAuditEvent {
            event_type: "page.edit",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: revision_id,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageEditDenied {
            user_id,
            site_id,
            page_id,
            occurrence_count,
            ref metadata,
        } => {
            let metadata_json = serde_json::to_string(metadata).or_raise(make_error)?;
            RawAuditEvent {
                event_type: "page.edit_denied",
                ip_address,
                user_id,
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: Some(occurrence_count),
            }
        }
        AuditEvent::PageRevisionVisibilityUpdate {
            user_id,
            site_id,
            page_id,
            revision_id,
        } => RawAuditEvent {
            event_type: "page_revision.update_visibility",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(revision_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageRevisionCommentUpdate {
            user_id,
            site_id,
            page_id,
            revision_id,
        } => RawAuditEvent {
            event_type: "page_revision.update_comments",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(revision_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageMove {
            user_id,
            site_id,
            page_id,
            revision_id,
            old_slug,
            new_slug,
        } => RawAuditEvent {
            event_type: "page.move",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(revision_id),
            extra_id_2: None,
            extra_string_1: Some(cow!(old_slug)),
            extra_string_2: Some(cow!(new_slug)),
            extra_number: None,
        },
        AuditEvent::PageDelete {
            user_id,
            site_id,
            page_id,
            revision_id,
            page_slug,
        } => RawAuditEvent {
            event_type: "page.delete",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(revision_id),
            extra_id_2: None,
            extra_string_1: Some(cow!(page_slug)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageUndelete {
            user_id,
            site_id,
            page_id,
            revision_id,
            category_id,
            page_slug,
        } => RawAuditEvent {
            event_type: "page.undelete",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(revision_id),
            extra_id_2: Some(category_id),
            extra_string_1: Some(cow!(page_slug)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageRollback {
            user_id,
            site_id,
            page_id,
            revision_id,
            revision_number,
        } => RawAuditEvent {
            event_type: "page.rollback",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: revision_id,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: Some(revision_number),
        },
        AuditEvent::PageUndo {
            user_id,
            site_id,
            page_id,
            revision_id,
            revision_number,
        } => RawAuditEvent {
            event_type: "page.undo",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: revision_id,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: Some(revision_number),
        },
        AuditEvent::PageLayoutUpdate {
            user_id,
            site_id,
            page_id,
            layout,
        } => RawAuditEvent {
            event_type: "page_layout.update",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: layout.map(|l| cow!(l.value())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageRatingUpdate {
            user_id,
            site_id,
            page_id,
            disabled,
        } => RawAuditEvent {
            event_type: "page_rating.update",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: Some(cow!(if disabled { "disabled" } else { "enabled" })),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageRestrictionUpdate {
            user_id,
            site_id,
            page_id,
            source_restricted,
            history_restricted,
        } => RawAuditEvent {
            event_type: "page_restriction.update",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: Some(cow!(if source_restricted {
                "restricted"
            } else {
                "visible"
            })),
            extra_string_2: Some(cow!(if history_restricted {
                "restricted"
            } else {
                "visible"
            })),
            extra_number: None,
        },
        AuditEvent::PageLicenseUpdate {
            user_id,
            site_id,
            page_id,
            license,
            license_other,
        } => RawAuditEvent {
            event_type: "page_license.update",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: license.map(|s| cow!(s)),
            extra_string_2: license_other.map(|s| cow!(s)),
            extra_number: None,
        },
        AuditEvent::PageBotAccessUpdate {
            user_id,
            site_id,
            page_id,
            bot_access,
        } => RawAuditEvent {
            event_type: "page_bot_access.update",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: bot_access.map(|s| cow!(s)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageLengthExtensionUpdate {
            user_id,
            site_id,
            page_id,
            max_source_length_override,
        } => RawAuditEvent {
            event_type: "page_length_extension.update",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: max_source_length_override,
        },
        AuditEvent::PageThemeUpdate {
            user_id,
            site_id,
            page_id,
            ref previous_fields,
            ref changed_fields,
        } => {
            let previous_fields_json =
                serde_json::to_string(previous_fields).or_raise(make_error)?;
            let changed_fields_json =
                serde_json::to_string(changed_fields).or_raise(make_error)?;

            RawAuditEvent {
                event_type: "page_theme.update",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(previous_fields_json)),
                extra_string_2: Some(Cow::Owned(changed_fields_json)),
                extra_number: None,
            }
        }
        AuditEvent::PageVoteAction {
            acting_user_id,
            target_user_id,
            site_id,
            page_id,
            enable,
            reason,
        } => RawAuditEvent {
            event_type: if enable {
                "page.vote_enable"
            } else {
                "page.vote_disable"
            },
            ip_address,
            user_id: Some(acting_user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(target_user_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageVoteBatchAction {
            acting_user_id,
            target_user_id,
            site_id,
            enable,
            affected_votes,
            reason,
        } => RawAuditEvent {
            event_type: if enable {
                "page.vote_batch_enable"
            } else {
                "page.vote_batch_disable"
            },
            ip_address,
            user_id: Some(acting_user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(target_user_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: Some(affected_votes),
        },
        AuditEvent::SlugRuleCreate {
            user_id,
            site_id,
            slug_rule_id,
            ref after,
        } => {
            let metadata_json = serde_json::to_string(&SlugRuleManagementMetadata {
                before: None,
                after: Some(after),
            })
            .or_raise(make_error)?;
            RawAuditEvent {
                event_type: "slug_rule.create",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(slug_rule_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::SlugRuleDelete {
            user_id,
            site_id,
            slug_rule_id,
            ref before,
            ref after,
        } => {
            let metadata_json = serde_json::to_string(&SlugRuleManagementMetadata {
                before: Some(before),
                after: Some(after),
            })
            .or_raise(make_error)?;
            RawAuditEvent {
                event_type: "slug_rule.delete",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(slug_rule_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(metadata_json)),
                extra_string_2: None,
                extra_number: None,
            }
        }
        AuditEvent::PageLockCreate {
            user_id,
            site_id,
            page_id,
            page_lock_id,
            lock_type,
        } => RawAuditEvent {
            event_type: "page_lock.create",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(page_lock_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Owned(str!(lock_type))),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageLockRemove {
            user_id,
            site_id,
            page_id,
            page_lock_id,
            lock_type,
        } => RawAuditEvent {
            event_type: "page_lock.remove",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(page_lock_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Owned(str!(lock_type))),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageLockWhitelistUpdate {
            user_id,
            site_id,
            page_id,
            page_lock_id,
            ref added,
            ref removed,
        } => RawAuditEvent {
            event_type: "page_lock.whitelist_update",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(page_lock_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Owned(
                serde_json::to_string(added).or_raise(make_error)?,
            )),
            extra_string_2: Some(Cow::Owned(
                serde_json::to_string(removed).or_raise(make_error)?,
            )),
            extra_number: None,
        },
        AuditEvent::PageLockReleaseGrant {
            user_id,
            site_id,
            page_id,
            page_lock_id,
            page_lock_release_id,
            target_user_id,
            expires_at,
        } => RawAuditEvent {
            event_type: "page_lock.release_grant",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(page_lock_id),
            extra_id_2: Some(page_lock_release_id),
            extra_string_1: Some(Cow::Owned(expires_at.to_string())),
            extra_string_2: Some(Cow::Owned(target_user_id.to_string())),
            extra_number: None,
        },
        AuditEvent::PageLockReleaseRevoke {
            user_id,
            site_id,
            page_id,
            page_lock_id,
            page_lock_release_id,
            target_user_id,
        } => RawAuditEvent {
            event_type: "page_lock.release_revoke",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(page_lock_id),
            extra_id_2: Some(page_lock_release_id),
            extra_string_1: Some(Cow::Owned(target_user_id.to_string())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageLockReleaseExpire {
            user_id,
            site_id,
            page_id,
            page_lock_id,
            page_lock_release_id,
            target_user_id,
        } => RawAuditEvent {
            event_type: "page_lock.release_expire",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(page_lock_id),
            extra_id_2: Some(page_lock_release_id),
            extra_string_1: Some(Cow::Owned(target_user_id.to_string())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageLockReleaseConsume {
            user_id,
            site_id,
            page_id,
            page_lock_id,
            page_lock_release_id,
            revision_id,
        } => RawAuditEvent {
            event_type: "page_lock.release_consume",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(page_lock_id),
            extra_id_2: Some(page_lock_release_id),
            extra_string_1: Some(Cow::Owned(revision_id.to_string())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageHoldCreate {
            user_id,
            site_id,
            page_id,
            page_hold_id,
        } => RawAuditEvent {
            event_type: "page_hold.create",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(page_hold_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::PageHoldLift {
            user_id,
            site_id,
            page_id,
            page_hold_id,
        } => RawAuditEvent {
            event_type: "page_hold.lift",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(page_hold_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::TranslationSourceChanged {
            user_id,
            source_site_id,
            source_page_id,
            target_site_id,
            target_page_id,
            source_revision_id,
            change_kind,
        } => RawAuditEvent {
            event_type: "translation.source_changed",
            ip_address,
            user_id,
            site_id: Some(target_site_id),
            page_id: Some(target_page_id),
            extra_id_1: Some(source_site_id),
            extra_id_2: Some(source_page_id),
            extra_string_1: Some(Cow::Borrowed(change_kind)),
            extra_string_2: None,
            extra_number: source_revision_id
                .map(|rev| i32::try_from(rev).unwrap_or(i32::MAX)),
        },
        AuditEvent::ImportPage {
            site_id,
            page_id,
            page_slug,
        } => RawAuditEvent {
            event_type: "import.page",
            ip_address,
            user_id: None,
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: Some(Cow::Owned(str!(page_slug))),
            extra_string_2: None,
            extra_number: None,
        },
        _ => unreachable!("non-page audit event routed to page::extract"),
    };

    Ok(raw_event)
}

#[cfg(test)]
mod tests {
    use super::super::test_helpers::{assert_event_type, extract};
    use super::super::*;
    use time::OffsetDateTime;

    #[test]
    fn extracts_page_events() {
        let raw = extract(AuditEvent::PageCreate {
            user_id: 1,
            site_id: 2,
            page_id: 3,
            revision_id: 4,
            category_id: 5,
        });
        assert_event_type(&raw, "page.create");
        assert_eq!(raw.user_id, Some(1));
        assert_eq!(raw.site_id, Some(2));
        assert_eq!(raw.page_id, Some(3));
        assert_eq!(raw.extra_id_1, Some(4));
        assert_eq!(raw.extra_id_2, Some(5));

        let raw = extract(AuditEvent::PageEdit {
            user_id: 6,
            site_id: 7,
            page_id: 8,
            revision_id: None,
        });
        assert_event_type(&raw, "page.edit");
        assert_eq!(raw.extra_id_1, None);

        let occurred_at = time::OffsetDateTime::UNIX_EPOCH;
        let metadata = PageEditDeniedMetadata {
            action: "edit".into(),
            cause: PageEditDenialCause::PageLock,
            first_occurred_at: occurred_at,
            last_occurred_at: occurred_at,
        };
        let raw = extract(AuditEvent::PageEditDenied {
            user_id: Some(60),
            site_id: 70,
            page_id: 80,
            occurrence_count: 3,
            metadata: metadata.clone(),
        });
        assert_event_type(&raw, "page.edit_denied");
        assert_eq!(raw.user_id, Some(60));
        assert_eq!(raw.site_id, Some(70));
        assert_eq!(raw.page_id, Some(80));
        assert_eq!(raw.extra_number, Some(3));
        assert_eq!(raw.extra_id_1, None);
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_2, None);
        let stored: PageEditDeniedMetadata =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        assert_eq!(stored, metadata);

        let raw = extract(AuditEvent::PageRevisionVisibilityUpdate {
            user_id: 31,
            site_id: 32,
            page_id: 33,
            revision_id: 34,
        });
        assert_event_type(&raw, "page_revision.update_visibility");
        assert_eq!(raw.user_id, Some(31));
        assert_eq!(raw.site_id, Some(32));
        assert_eq!(raw.page_id, Some(33));
        assert_eq!(raw.extra_id_1, Some(34));

        let raw = extract(AuditEvent::PageRevisionCommentUpdate {
            user_id: 41,
            site_id: 42,
            page_id: 43,
            revision_id: 44,
        });
        assert_event_type(&raw, "page_revision.update_comments");
        assert_eq!(raw.user_id, Some(41));
        assert_eq!(raw.site_id, Some(42));
        assert_eq!(raw.page_id, Some(43));
        assert_eq!(raw.extra_id_1, Some(44));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);

        let raw = extract(AuditEvent::PageMove {
            user_id: 9,
            site_id: 10,
            page_id: 11,
            revision_id: 12,
            old_slug: "old",
            new_slug: "new",
        });
        assert_event_type(&raw, "page.move");
        assert_eq!(raw.extra_id_1, Some(12));
        assert_eq!(raw.extra_string_1.as_deref(), Some("old"));
        assert_eq!(raw.extra_string_2.as_deref(), Some("new"));

        let raw = extract(AuditEvent::PageDelete {
            user_id: 13,
            site_id: 14,
            page_id: 15,
            revision_id: 16,
            page_slug: "deleted",
        });
        assert_event_type(&raw, "page.delete");
        assert_eq!(raw.extra_id_1, Some(16));
        assert_eq!(raw.extra_string_1.as_deref(), Some("deleted"));

        let raw = extract(AuditEvent::PageUndelete {
            user_id: 17,
            site_id: 18,
            page_id: 19,
            revision_id: 20,
            category_id: 21,
            page_slug: "restored",
        });
        assert_event_type(&raw, "page.undelete");
        assert_eq!(raw.extra_id_1, Some(20));
        assert_eq!(raw.extra_id_2, Some(21));
        assert_eq!(raw.extra_string_1.as_deref(), Some("restored"));

        let raw = extract(AuditEvent::PageRollback {
            user_id: 22,
            site_id: 23,
            page_id: 24,
            revision_id: Some(25),
            revision_number: 26,
        });
        assert_event_type(&raw, "page.rollback");
        assert_eq!(raw.extra_id_1, Some(25));
        assert_eq!(raw.extra_number, Some(26));

        let raw = extract(AuditEvent::PageLayoutUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            layout: Some(Layout::Wikidot),
        });
        assert_event_type(&raw, "page_layout.update");
        assert_eq!(raw.extra_string_1.as_deref(), Some("wikidot"));

        let raw = extract(AuditEvent::PageRatingUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            disabled: true,
        });
        assert_event_type(&raw, "page_rating.update");
        assert_eq!(raw.extra_string_1.as_deref(), Some("disabled"));

        let raw = extract(AuditEvent::PageRatingUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            disabled: false,
        });
        assert_event_type(&raw, "page_rating.update");
        assert_eq!(raw.extra_string_1.as_deref(), Some("enabled"));

        let raw = extract(AuditEvent::PageLicenseUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            license: Some("cc-by-sa-4.0"),
            license_other: None,
        });
        assert_event_type(&raw, "page_license.update");
        assert_eq!(raw.extra_string_1.as_deref(), Some("cc-by-sa-4.0"));
        assert_eq!(raw.extra_string_2, None);

        let raw = extract(AuditEvent::PageLicenseUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            license: Some("other"),
            license_other: Some("<strong>Custom</strong>"),
        });
        assert_event_type(&raw, "page_license.update");
        assert_eq!(raw.extra_string_1.as_deref(), Some("other"));
        assert_eq!(
            raw.extra_string_2.as_deref(),
            Some("<strong>Custom</strong>")
        );

        let raw = extract(AuditEvent::PageLicenseUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            license: None,
            license_other: None,
        });
        assert_event_type(&raw, "page_license.update");
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
    }

    #[test]
    fn extracts_page_lock_release_events() {
        let expires_at = OffsetDateTime::UNIX_EPOCH + time::Duration::hours(1);
        let raw = extract(AuditEvent::PageLockReleaseGrant {
            user_id: 70,
            site_id: 59,
            page_id: 66,
            page_lock_id: 67,
            page_lock_release_id: 68,
            target_user_id: 71,
            expires_at,
        });
        assert_event_type(&raw, "page_lock.release_grant");
        assert_eq!(raw.user_id, Some(70));
        assert_eq!(raw.site_id, Some(59));
        assert_eq!(raw.page_id, Some(66));
        assert_eq!(raw.extra_id_1, Some(67));
        assert_eq!(raw.extra_id_2, Some(68));
        assert_eq!(raw.extra_string_2.as_deref(), Some("71"));
        assert!(raw.extra_string_1.is_some());
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::PageLockReleaseRevoke {
            user_id: 70,
            site_id: 59,
            page_id: 66,
            page_lock_id: 67,
            page_lock_release_id: 68,
            target_user_id: 71,
        });
        assert_event_type(&raw, "page_lock.release_revoke");
        assert_eq!(raw.extra_id_2, Some(68));
        assert_eq!(raw.extra_string_1.as_deref(), Some("71"));
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::PageLockReleaseExpire {
            user_id: 70,
            site_id: 59,
            page_id: 66,
            page_lock_id: 67,
            page_lock_release_id: 68,
            target_user_id: 71,
        });
        assert_event_type(&raw, "page_lock.release_expire");
        assert_eq!(raw.extra_id_2, Some(68));
        assert_eq!(raw.extra_string_1.as_deref(), Some("71"));
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::PageLockReleaseConsume {
            user_id: 71,
            site_id: 59,
            page_id: 66,
            page_lock_id: 67,
            page_lock_release_id: 68,
            revision_id: 99,
        });
        assert_event_type(&raw, "page_lock.release_consume");
        assert_eq!(raw.user_id, Some(71));
        assert_eq!(raw.extra_id_2, Some(68));
        assert_eq!(raw.extra_string_1.as_deref(), Some("99"));
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::PageHoldCreate {
            user_id: 71,
            site_id: 59,
            page_id: 66,
            page_hold_id: 77,
        });
        assert_event_type(&raw, "page_hold.create");
        assert_eq!(raw.user_id, Some(71));
        assert_eq!(raw.site_id, Some(59));
        assert_eq!(raw.page_id, Some(66));
        assert_eq!(raw.extra_id_1, Some(77));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);

        let raw = extract(AuditEvent::PageHoldLift {
            user_id: 72,
            site_id: 59,
            page_id: 66,
            page_hold_id: 77,
        });
        assert_event_type(&raw, "page_hold.lift");
        assert_eq!(raw.user_id, Some(72));
        assert_eq!(raw.site_id, Some(59));
        assert_eq!(raw.page_id, Some(66));
        assert_eq!(raw.extra_id_1, Some(77));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
    }
}
