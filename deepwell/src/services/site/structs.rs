/*
 * services/site/structs.rs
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
use crate::models::alias::Model as AliasModel;
use crate::models::site::Model as SiteModel;
use crate::models::site_domain::Model as SiteDomainModel;
use crate::services::settings::{
    EditorLayoutConfig, SiteSettings, ToolbarSettings, UpdateGoogleAnalyticsSettings,
    UpdateMembershipSettings,
};
use crate::types::{AccessPolicy, Bytes, Maybe, Reference};
use ftml::layout::Layout;
use std::net::IpAddr;

#[derive(Deserialize, Debug, Clone)]
pub struct CreateSite {
    pub slug: String,
    pub name: String,
    pub tagline: String,
    pub description: String,
    pub default_page: Option<String>,
    pub layout: Option<Layout>,
    pub license: License,
    pub locale: String,
    pub ip_address: IpAddr,
    #[serde(default)]
    pub access_policy: AccessPolicy,
}

#[derive(Serialize, Debug, Clone)]
pub struct CreateSiteOutput {
    pub site_id: i64,
    pub site_user_id: i64,
    pub slug: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetSite<'a> {
    pub site: Reference<'a>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct DeleteSite<'a> {
    pub site: Reference<'a>,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetSiteBackup<'a> {
    pub site: Reference<'a>,
    #[serde(default)]
    pub version: Option<u32>,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PageCollisionPolicy {
    #[default]
    Skip,
    Overwrite,
    Rename,
    Error,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FileCollisionPolicy {
    #[default]
    Skip,
    Overwrite,
    Rename,
    Error,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DomainCollisionPolicy {
    #[default]
    Skip,
    Error,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AliasCollisionPolicy {
    #[default]
    Skip,
    Error,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ImportSiteBackup<'a> {
    pub site: Reference<'a>,
    pub archive: Bytes<'static>,
    #[serde(default)]
    pub page_collision: PageCollisionPolicy,
    #[serde(default)]
    pub file_collision: FileCollisionPolicy,
    #[serde(default)]
    pub domain_collision: DomainCollisionPolicy,
    #[serde(default)]
    pub alias_collision: AliasCollisionPolicy,
    #[serde(default)]
    pub ip_address: Option<IpAddr>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ImportSiteBackupOutput {
    pub site_id: i64,
    pub format_version: u32,
    pub pages_created: usize,
    pub pages_overwritten: usize,
    pub pages_renamed: usize,
    pub pages_skipped: usize,
    pub files_created: usize,
    pub files_overwritten: usize,
    pub files_renamed: usize,
    pub files_skipped: usize,
    pub aliases_created: usize,
    pub aliases_skipped: usize,
    pub domains_created: usize,
    pub domains_skipped: usize,
    pub warnings: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetSiteIcon<'a> {
    pub site: Reference<'a>,
    pub kind: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct GetSiteIconOutput {
    pub site_id: i64,
    pub kind: String,
    pub mime: String,
    pub sha256_hex: String,
    pub data: Vec<u8>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SetSiteIcon<'a> {
    pub site: Reference<'a>,
    pub kind: String,
    pub ip_address: IpAddr,
    /// Absent leaves the source untouched, null clears it (and any bytes).
    #[serde(default)]
    pub source: Option<Option<String>>,
    /// Required when `data` sets new bytes.
    #[serde(default)]
    pub mime: Option<String>,
    /// Absent leaves bytes untouched, null deletes them.
    #[serde(default)]
    pub data: Option<Option<Vec<u8>>>,
}

#[derive(Serialize, Debug, Clone)]
pub struct SetSiteIconOutput {
    pub site_id: i64,
    pub kind: String,
    pub source: Option<String>,
    pub mime: Option<String>,
    pub sha256_hex: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct GetSiteOutput {
    #[serde(flatten)]
    pub site: SiteModel,
    pub aliases: Vec<AliasModel>,
    pub domains: Vec<SiteDomainModel>,
    pub settings: SiteSettings,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone)]
pub struct SiteForumSettings {
    pub max_nest_level: i16,
    pub per_page_discussion: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct EducationalUpgrade {
    pub organization: String,
    pub purpose: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UpdateSite<'a> {
    pub site: Reference<'a>,
    pub user_id: i64,
    pub expected_settings_revision: i64,

    #[serde(flatten)]
    pub body: UpdateSiteBody,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct UpdateSiteBody {
    pub name: Maybe<String>,
    pub slug: Maybe<String>,
    pub tagline: Maybe<String>,
    pub description: Maybe<String>,
    pub locale: Maybe<String>,
    pub access_policy: Maybe<AccessPolicy>,
    pub default_page: Maybe<String>,
    pub welcome_page: Maybe<String>,
    pub top_bar_page: Maybe<String>,
    pub side_bar_page: Maybe<String>,
    pub preferred_domain: Maybe<Option<String>>,
    pub layout: Maybe<Option<Layout>>,
    pub license: Maybe<License>,
    pub forum_max_nest_level: Maybe<i16>,
    pub favicon_source: Maybe<Option<String>>,
    pub ios_icon_source: Maybe<Option<String>>,
    pub windows_tile_source: Maybe<Option<String>>,
    pub google_analytics: Maybe<UpdateGoogleAnalyticsSettings>,
    pub toolbars: Maybe<ToolbarSettings>,
    pub membership: Maybe<UpdateMembershipSettings>,
    pub ban_search_enabled: Maybe<bool>,
    pub forum_enabled: Maybe<bool>,
    pub mailto_enabled: Maybe<bool>,
    pub forum_signatures_enabled: Maybe<bool>,
    pub forum_allow_self_delete: Maybe<bool>,
    pub forum_necropost_threshold_days: Maybe<Option<i32>>,
    pub forum_necropost_block: Maybe<bool>,
    pub forum_collapsible_word_limit: Maybe<Option<i32>>,
    pub block_cross_site_includes: Maybe<bool>,
    pub enable_legacy_includes: Maybe<bool>,
    pub allow_ad_hoc_tags: Maybe<bool>,
    pub enable_section_editing: Maybe<bool>,
    pub enable_append_editing: Maybe<bool>,
    pub enable_data_forms: Maybe<bool>,
    pub page_tags_help_copy: Maybe<Option<String>>,
    pub initial_score: Maybe<i64>,
    pub require_deletion_message: Maybe<bool>,
    pub restrict_new_category_creation: Maybe<bool>,
    pub exclude_deleted_user_votes: Maybe<bool>,
    pub exclude_banned_user_votes: Maybe<bool>,
    pub exclude_departed_user_votes: Maybe<bool>,
    pub nice_score_easter_egg: Maybe<bool>,
    pub custom_js_enabled: Maybe<bool>,
    pub custom_js: Maybe<Option<String>>,
    pub delete_fragments_with_parent: Maybe<bool>,
    pub hide_individual_votes: Maybe<bool>,
    pub karma_enabled: Maybe<bool>,
    pub max_image_file_size_bytes: Maybe<Option<i64>>,
    pub max_image_width: Maybe<Option<i32>>,
    pub max_image_height: Maybe<Option<i32>>,
    pub forum_summary_wrap_length: Maybe<Option<i32>>,
    pub forum_post_wrap_length: Maybe<Option<i32>>,
    pub hide_score_before_vote: Maybe<bool>,
    pub self_vote_blocked_values: Maybe<Vec<i16>>,
    pub editor_layout: Maybe<Option<EditorLayoutConfig>>,
    pub deny_empty_pages: Maybe<bool>,
    pub drafts_enabled: Maybe<bool>,
    pub draft_expiry_days: Maybe<Option<i32>>,
    pub draft_require_discard_confirm: Maybe<bool>,
    pub educational_upgrade: Maybe<EducationalUpgrade>,
}
