/*
 * services/settings_transfer/structs.rs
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

use crate::license::License;
use crate::services::settings::{
    GoogleAnalyticsSettings, PageRatingPermission, PageRatingType, PageRatingVisibility,
    ThemeSetting, ToolbarSettings,
};
use crate::types::{AccessPolicy, Bytes, Reference};
use ftml::layout::Layout;
use std::net::IpAddr;

pub const SITE_SETTINGS_TRANSFER_FORMAT: &str = "wikijump-site-settings";
pub const SITE_SETTINGS_TRANSFER_VERSION: u32 = 1;
pub const CATEGORY_GENERAL: &str = "general";
pub const CATEGORY_PAGE_CATEGORIES: &str = "page_categories";
pub const CATEGORY_BANS: &str = "bans";
pub const CATEGORY_ROLES: &str = "roles";
pub const CATEGORY_FORUM_STRUCTURE: &str = "forum_structure";
pub const CATEGORY_MEMBERSHIP: &str = "membership";

pub const SUPPORTED_CATEGORIES: &[&str] = &[
    CATEGORY_GENERAL,
    CATEGORY_PAGE_CATEGORIES,
    CATEGORY_BANS,
    CATEGORY_ROLES,
    CATEGORY_FORUM_STRUCTURE,
    CATEGORY_MEMBERSHIP,
];

#[derive(Deserialize, Debug, Clone)]
pub struct SiteSettingsExportInput<'a> {
    pub site: Reference<'a>,
    #[serde(default)]
    pub categories: Option<Vec<String>>,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct SiteSettingsExportOutput {
    pub document: Bytes<'static>,
    pub categories: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SiteSettingsImportInput<'a> {
    pub site: Reference<'a>,
    pub document: Bytes<'static>,
    #[serde(default)]
    pub categories: Option<Vec<String>>,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct SiteSettingsImportOutput {
    pub snapshot: Bytes<'static>,
    pub applied_categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SiteSettingsDocument {
    pub format: String,
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exported_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub general: Option<GeneralSettingsDocument>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_categories: Option<Vec<PageCategorySettingsDocument>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bans: Option<Vec<BanSettingsDocument>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<RoleSettingsDocument>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forum_structure: Option<ForumStructureSettingsDocument>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub membership: Option<MembershipCategoryDocument>,
}

impl Default for SiteSettingsDocument {
    fn default() -> Self {
        Self {
            format: String::from(SITE_SETTINGS_TRANSFER_FORMAT),
            version: SITE_SETTINGS_TRANSFER_VERSION,
            exported_at: None,
            general: None,
            page_categories: None,
            bans: None,
            roles: None,
            forum_structure: None,
            membership: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeneralSettingsDocument {
    pub name: String,
    pub tagline: String,
    pub description: String,
    pub default_page: String,
    pub welcome_page: String,
    pub locale: String,
    pub access_policy: AccessPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    pub license: License,
    pub top_bar_page: String,
    pub side_bar_page: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_domain: Option<String>,
    pub forum_max_nest_level: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ios_icon_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_tile_source: Option<String>,
    pub google_analytics: GoogleAnalyticsSettings,
    pub toolbars: ToolbarSettings,
    pub membership: MembershipSettingsDocument,
    pub ban_search_enabled: bool,
    pub forum_enabled: bool,
    pub mailto_enabled: bool,
    pub forum_signatures_enabled: bool,
    #[serde(default)]
    pub forum_allow_self_delete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forum_necropost_threshold_days: Option<i32>,
    #[serde(default)]
    pub forum_necropost_block: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forum_collapsible_word_limit: Option<i32>,
    pub block_cross_site_includes: bool,
    #[serde(default = "default_true")]
    pub enable_legacy_includes: bool,
    #[serde(default = "default_true")]
    pub allow_ad_hoc_tags: bool,
    #[serde(default = "default_true")]
    pub enable_section_editing: bool,
    #[serde(default = "default_true")]
    pub enable_append_editing: bool,
    #[serde(default = "default_true")]
    pub enable_data_forms: bool,
    #[serde(default)]
    pub page_tags_help_copy: Option<String>,
    #[serde(default)]
    pub initial_score: i64,
    #[serde(default)]
    pub require_deletion_message: bool,
    #[serde(default)]
    pub restrict_new_category_creation: bool,
    #[serde(default)]
    pub exclude_deleted_user_votes: bool,
    #[serde(default)]
    pub exclude_banned_user_votes: bool,
    #[serde(default)]
    pub exclude_departed_user_votes: bool,
    #[serde(default)]
    pub nice_score_easter_egg: bool,
    #[serde(default)]
    pub delete_fragments_with_parent: bool,
    #[serde(default)]
    pub hide_individual_votes: bool,
    #[serde(default = "default_true")]
    pub karma_enabled: bool,
    #[serde(default)]
    pub max_image_file_size_bytes: Option<i64>,
    #[serde(default)]
    pub max_image_width: Option<i32>,
    #[serde(default)]
    pub max_image_height: Option<i32>,
    #[serde(default)]
    pub forum_summary_wrap_length: Option<i32>,
    #[serde(default)]
    pub forum_post_wrap_length: Option<i32>,
    #[serde(default)]
    pub hide_score_before_vote: bool,
    #[serde(default)]
    pub self_vote_blocked_values: Vec<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_layout: Option<crate::services::settings::EditorLayoutConfig>,
    #[serde(default)]
    pub deny_empty_pages: bool,
    #[serde(default = "default_true")]
    pub drafts_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_expiry_days: Option<i32>,
    #[serde(default)]
    pub draft_require_discard_confirm: bool,
}

impl Default for GeneralSettingsDocument {
    fn default() -> Self {
        Self {
            name: String::new(),
            tagline: String::new(),
            description: String::new(),
            default_page: String::new(),
            welcome_page: String::from("system:welcome"),
            locale: String::new(),
            access_policy: AccessPolicy::Open,
            layout: None,
            license: License::CcBySa30,
            top_bar_page: String::new(),
            side_bar_page: String::new(),
            preferred_domain: None,
            forum_max_nest_level: 0,
            favicon_source: None,
            ios_icon_source: None,
            windows_tile_source: None,
            google_analytics: GoogleAnalyticsSettings::default(),
            toolbars: ToolbarSettings::default(),
            membership: MembershipSettingsDocument::default(),
            ban_search_enabled: false,
            forum_enabled: true,
            mailto_enabled: true,
            forum_signatures_enabled: true,
            forum_allow_self_delete: false,
            forum_necropost_threshold_days: None,
            forum_necropost_block: false,
            forum_collapsible_word_limit: None,
            block_cross_site_includes: false,
            enable_legacy_includes: true,
            allow_ad_hoc_tags: true,
            enable_section_editing: true,
            enable_append_editing: true,
            enable_data_forms: true,
            page_tags_help_copy: None,
            initial_score: 0,
            require_deletion_message: false,
            restrict_new_category_creation: false,
            exclude_deleted_user_votes: false,
            exclude_banned_user_votes: false,
            exclude_departed_user_votes: false,
            nice_score_easter_egg: false,
            delete_fragments_with_parent: false,
            hide_individual_votes: false,
            karma_enabled: true,
            max_image_file_size_bytes: None,
            max_image_width: None,
            max_image_height: None,
            forum_summary_wrap_length: None,
            forum_post_wrap_length: None,
            hide_score_before_vote: false,
            self_vote_blocked_values: Vec::new(),
            editor_layout: None,
            deny_empty_pages: false,
            drafts_enabled: true,
            draft_expiry_days: None,
            draft_require_discard_confirm: false,
        }
    }
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MembershipSettingsDocument {
    pub application_enabled: bool,
    pub password_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application_decline_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_age: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application_cooldown_days: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application_instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_read_page: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageCategorySettingsDocument {
    pub slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_bar_page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_bar_page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_other: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating_permission: Option<PageRatingPermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating_visibility: Option<PageRatingVisibility>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating_type: Option<PageRatingType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating_hide_duration_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_score_before_vote: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_vote_blocked_values: Option<Vec<i16>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_page_discussion: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemeSetting>,
    #[serde(default)]
    pub autonumber_enabled: bool,
    #[serde(default)]
    pub pull_requests_enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BanSettingsDocument {
    pub user_slug: String,
    #[serde(default)]
    pub public_reason: String,
    #[serde(default)]
    pub private_reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banned_until: Option<time::Date>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MembershipCategoryDocument {
    #[serde(default)]
    pub members: Vec<MembershipRecordDocument>,
    #[serde(default)]
    pub invitations: Vec<MembershipInvitationDocument>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MembershipRecordDocument {
    pub user_slug: String,
    pub accepted_cause: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_user_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MembershipInvitationDocument {
    pub email: String,
    pub sender_user_slug: String,
    #[serde(default)]
    pub recipient_name: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub to_contacts: bool,
    #[serde(default)]
    pub delivered: bool,
    #[serde(default)]
    pub attempts: i16,
    #[serde(default)]
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoleSettingsDocument {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub is_virtual: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_role: Option<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ForumStructureSettingsDocument {
    #[serde(default)]
    pub groups: Vec<ForumGroupSettingsDocument>,
    #[serde(default)]
    pub categories: Vec<ForumCategorySettingsDocument>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ForumGroupSettingsDocument {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub visible: bool,
    pub sort_index: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ForumCategorySettingsDocument {
    pub name: String,
    /// Parent group portable key.
    pub group: String,
    #[serde(default)]
    pub description: String,
    pub sort_index: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_nest_level: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_page_discussion: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
}
