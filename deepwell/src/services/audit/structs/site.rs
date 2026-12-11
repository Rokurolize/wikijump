/*
 * services/audit/structs/site.rs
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
use crate::license::License;
use crate::types::AccessPolicy;
use crate::types::Maybe;
use ftml::layout::Layout;
use std::borrow::Cow;
use std::net::IpAddr;

#[derive(Serialize, Debug, Clone, Default)]
#[serde(default)]
pub struct SiteFields<'a> {
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub name: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub slug: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub tagline: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub description: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub license: Maybe<License>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub locale: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub access_policy: Maybe<AccessPolicy>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub default_page: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub welcome_page: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub top_bar_page: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub side_bar_page: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub preferred_domain: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub favicon_source: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub ios_icon_source: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub windows_tile_source: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub layout: Maybe<Option<Layout>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_max_nest_level: Maybe<i16>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub google_analytics_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub google_analytics_profile: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub show_top_toolbar: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub show_bottom_toolbar: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub promote_on_other_sites: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_by_application: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_by_password: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_password_configured: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_application_passcode_configured: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_application_decline_message: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_minimum_age: Maybe<Option<i16>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_application_cooldown_days: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_application_instructions: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_required_read_page: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub ban_search_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub block_cross_site_includes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub enable_legacy_includes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub allow_ad_hoc_tags: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub require_deletion_message: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub restrict_new_category_creation: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub enable_section_editing: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub enable_append_editing: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub enable_data_forms: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub custom_js_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub custom_js: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub page_tags_help_copy: Maybe<Option<String>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub hide_individual_votes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub karma_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub max_image_file_size_bytes: Maybe<Option<i64>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub max_image_width: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub max_image_height: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_summary_wrap_length: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_post_wrap_length: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub hide_score_before_vote: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub self_vote_blocked_values: Maybe<Vec<i16>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub editor_layout_configured: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub mailto_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_signatures_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_allow_self_delete: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_necropost_threshold_days: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_necropost_block: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_collapsible_word_limit: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub educational: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub initial_score: Maybe<i64>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub exclude_deleted_user_votes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub exclude_banned_user_votes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub exclude_departed_user_votes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub nice_score_easter_egg: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub delete_fragments_with_parent: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub deny_empty_pages: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub drafts_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub draft_expiry_days: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub draft_require_discard_confirm: Maybe<bool>,
}

pub(super) fn extract<'a>(
    event: &AuditEvent<'a>,
    ip_address: IpAddr,
) -> Result<RawAuditEvent<'a>> {
    let make_error = || make_extract_error(event);

    let raw_event = match *event {
        AuditEvent::SiteCreationInviteIssued {
            invite_id,
            intended_for_user_id,
            actor_user_id,
        } => RawAuditEvent {
            event_type: "platform.site_creation_invite_issued",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(invite_id),
            extra_id_2: intended_for_user_id,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteCreationInviteRevoked {
            invite_id,
            actor_user_id,
        } => RawAuditEvent {
            event_type: "platform.site_creation_invite_revoked",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: None,
            page_id: None,
            extra_id_1: Some(invite_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteBanSyncSet {
            target_site_id,
            source_site_id,
            actor_user_id,
        } => RawAuditEvent {
            event_type: "site_ban_sync.set",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(target_site_id),
            page_id: None,
            extra_id_1: Some(source_site_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteBanSyncRemove {
            target_site_id,
            source_site_id,
            actor_user_id,
            keep_mirrored_bans,
        } => RawAuditEvent {
            event_type: "site_ban_sync.remove",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(target_site_id),
            page_id: None,
            extra_id_1: Some(source_site_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(if keep_mirrored_bans {
                "keep"
            } else {
                "remove"
            })),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteStaffSyncSet {
            target_site_id,
            source_site_id,
            actor_user_id,
        } => RawAuditEvent {
            event_type: "site_staff_sync.set",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(target_site_id),
            page_id: None,
            extra_id_1: Some(source_site_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteStaffSyncRemove {
            target_site_id,
            source_site_id,
            actor_user_id,
            keep_synced_roles,
        } => RawAuditEvent {
            event_type: "site_staff_sync.remove",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(target_site_id),
            page_id: None,
            extra_id_1: Some(source_site_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(if keep_synced_roles {
                "keep"
            } else {
                "remove"
            })),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteUsernameRuleCreate {
            user_id,
            site_id,
            rule_id,
            match_kind,
            pattern,
            reason,
        } => RawAuditEvent {
            event_type: "site_username_rule.create",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(rule_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Owned(format!("{match_kind}:{pattern}"))),
            extra_string_2: Some(Cow::Borrowed(reason)),
            extra_number: None,
        },
        AuditEvent::SiteUsernameRuleDelete {
            user_id,
            site_id,
            rule_id,
        } => RawAuditEvent {
            event_type: "site_username_rule.delete",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(rule_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteCreate { site_id, user_id } => RawAuditEvent {
            event_type: "site.create",
            ip_address,
            user_id,
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteDelete {
            site_id,
            deleting_user_id,
        } => RawAuditEvent {
            event_type: "site.delete",
            ip_address,
            user_id: Some(deleting_user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteUpdate {
            user_id,
            site_id,
            ref previous_fields,
            ref changed_fields,
        } => {
            let previous_fields_json =
                serde_json::to_string(previous_fields).or_raise(make_error)?;

            let changed_fields_json =
                serde_json::to_string(changed_fields).or_raise(make_error)?;

            RawAuditEvent {
                event_type: "site.update",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(previous_fields_json)),
                extra_string_2: Some(Cow::Owned(changed_fields_json)),
                extra_number: None,
            }
        }
        AuditEvent::SiteBanCreate {
            site_id,
            user_id,
            banning_user_id,
            banned_until,
            public_reason,
            private_reason_present,
        } => {
            let metadata = serde_json::to_string(&serde_json::json!({
                "public_reason": public_reason,
                "private_reason_present": private_reason_present,
            }))
            .or_raise(make_error)?;
            RawAuditEvent {
                event_type: "site_ban.create",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(banning_user_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(metadata)),
                extra_string_2: banned_until.map(|date| Cow::Owned(date.to_string())),
                extra_number: None,
            }
        }
        AuditEvent::BanSearchLookup {
            site_id,
            actor_user_id,
            subject_user_id,
            outcome,
        } => RawAuditEvent {
            event_type: "ban_search.lookup",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: subject_user_id,
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(outcome)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::SiteBanRemove {
            relation_id,
            site_id,
            user_id,
            unbanning_user_id,
            reason,
        } => RawAuditEvent {
            event_type: "site_ban.remove",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(unbanning_user_id),
            extra_id_2: Some(relation_id),
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::ImportSite {
            site_id,
            site_slug,
            site_name,
        } => RawAuditEvent {
            event_type: "import.site",
            ip_address,
            user_id: None,
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: Some(Cow::Owned(str!(site_slug))),
            extra_string_2: Some(Cow::Owned(str!(site_name))),
            extra_number: None,
        },

        AuditEvent::ImportSiteRoster {
            site_id,
            member_count,
        } => RawAuditEvent {
            event_type: "import.site_roster",
            ip_address,
            user_id: None,
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: Some(i32::try_from(member_count).unwrap_or(i32::MAX)),
        },
        _ => unreachable!("non-site audit event routed to site::extract"),
    };

    Ok(raw_event)
}

#[cfg(test)]
mod tests {
    use super::super::test_helpers::extract;
    use super::super::*;
    use crate::types::Maybe;

    #[test]
    fn site_update_icon_fields_serialize_set_clear_and_unset_states() {
        let raw = extract(AuditEvent::SiteUpdate {
            site_id: 21,
            user_id: 22,
            previous_fields: SiteFields {
                favicon_source: Maybe::Set(Some("/local--files/site/favicon.png")),
                ios_icon_source: Maybe::Set(None),
                ..Default::default()
            },
            changed_fields: SiteFields {
                favicon_source: Maybe::Set(None),
                windows_tile_source: Maybe::Set(Some(
                    "/local--files/site/windows-tile.png",
                )),
                ..Default::default()
            },
        });

        let previous: serde_json::Value =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        let changed: serde_json::Value =
            serde_json::from_str(raw.extra_string_2.as_deref().unwrap()).unwrap();

        assert_eq!(
            previous,
            serde_json::json!({
                "favicon_source": "/local--files/site/favicon.png",
                "ios_icon_source": null,
            }),
        );
        assert_eq!(
            changed,
            serde_json::json!({
                "favicon_source": null,
                "windows_tile_source": "/local--files/site/windows-tile.png",
            }),
        );
    }
}
