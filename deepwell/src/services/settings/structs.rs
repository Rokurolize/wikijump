/*
 * services/settings/structs.rs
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

use super::editor_layout::EditorLayoutConfig;
use crate::error::prelude::{Error, ErrorType, Result};
use crate::types::{AccessPolicy, Maybe};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub const MAX_SITE_CUSTOM_JS_BYTES: usize = 64 * 1024;

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteEmbeddedJsSettings {
    pub enabled: bool,
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csp_sha256: Option<String>,
}

pub fn validate_site_custom_js(script: &str) -> Result<()> {
    if script.len() > MAX_SITE_CUSTOM_JS_BYTES {
        bail!(Error::new(
            format!(
                "site custom JavaScript exceeds maximum allowed size of {} bytes",
                MAX_SITE_CUSTOM_JS_BYTES
            ),
            ErrorType::BadRequest,
        ));
    }
    if script.to_ascii_lowercase().contains("</script") {
        bail!(Error::new(
            "site custom JavaScript must not contain closing </script tags",
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

pub fn compute_script_csp_sha256(script: &str) -> String {
    let digest = Sha256::digest(script.as_bytes());
    format!("'sha256-{}'", data_encoding::BASE64.encode(&digest))
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct GoogleAnalyticsSettings {
    pub enabled: bool,
    pub profile: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateGoogleAnalyticsSettings {
    pub enabled: bool,
    pub profile: String,
}

impl UpdateGoogleAnalyticsSettings {
    pub fn validated_profile(&self) -> Result<Option<&str>> {
        if !self.enabled && self.profile.is_empty() {
            return Ok(None);
        }

        let valid = self
            .profile
            .strip_prefix("UA-")
            .and_then(|profile| profile.split_once('-'))
            .is_some_and(|(account, property)| {
                !account.is_empty()
                    && account.bytes().all(|byte| byte.is_ascii_digit())
                    && !property.is_empty()
                    && property.bytes().all(|byte| byte.is_ascii_digit())
            });
        if valid {
            Ok(Some(&self.profile))
        } else {
            Err(Error::new(
                "Google Analytics profile must use the UA-<account>-<property> format",
                ErrorType::BadRequest,
            )
            .into())
        }
    }

    pub fn validate(&self) -> Result<()> {
        self.validated_profile()?;
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub struct ToolbarSettings {
    pub top: bool,
    pub bottom: bool,
    pub promote: bool,
}

impl Default for ToolbarSettings {
    fn default() -> Self {
        Self {
            top: false,
            bottom: false,
            promote: true,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct MembershipSettings {
    pub application_enabled: bool,
    pub password_enabled: bool,
    pub password_configured: bool,
    #[serde(default)]
    pub application_passcode_configured: bool,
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

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateMembershipSettings {
    pub application_enabled: bool,
    pub password_enabled: bool,
    pub password: Option<String>,
    #[serde(default)]
    pub application_passcode: Maybe<Option<String>>,
    #[serde(default)]
    pub application_decline_message: Maybe<Option<String>>,
    #[serde(default)]
    pub minimum_age: Maybe<Option<i16>>,
    #[serde(default)]
    pub application_cooldown_days: Maybe<Option<i32>>,
    #[serde(default)]
    pub application_instructions: Maybe<Option<String>>,
    #[serde(default)]
    pub required_read_page: Maybe<Option<String>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteSettings {
    pub revision: i64,
    pub access_policy: AccessPolicy,
    pub welcome_page: String,
    pub google_analytics: GoogleAnalyticsSettings,
    pub toolbars: ToolbarSettings,
    pub membership: MembershipSettings,
    pub ban_search_enabled: bool,
    pub forum_enabled: bool,
    pub mailto_enabled: bool,
    pub forum_signatures_enabled: bool,
    pub forum_allow_self_delete: bool,
    pub forum_necropost_threshold_days: Option<i32>,
    pub forum_necropost_block: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forum_collapsible_word_limit: Option<i32>,
    pub block_cross_site_includes: bool,
    pub enable_legacy_includes: bool,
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
    pub require_deletion_message: bool,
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
    pub custom_js: SiteEmbeddedJsSettings,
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
    pub forum_summary_wrap_length: Option<i32>,
    pub forum_post_wrap_length: Option<i32>,
    #[serde(default)]
    pub hide_score_before_vote: bool,
    #[serde(default)]
    pub self_vote_blocked_values: Vec<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_layout: Option<EditorLayoutConfig>,
    #[serde(default)]
    pub deny_empty_pages: bool,
    #[serde(default = "default_true")]
    pub drafts_enabled: bool,
    #[serde(default)]
    pub draft_expiry_days: Option<i32>,
    #[serde(default)]
    pub draft_require_discard_confirm: bool,
}

const fn default_true() -> bool {
    true
}

impl Default for SiteSettings {
    fn default() -> Self {
        Self {
            revision: 0,
            access_policy: AccessPolicy::Open,
            welcome_page: String::from("system:welcome"),
            google_analytics: GoogleAnalyticsSettings::default(),
            toolbars: ToolbarSettings::default(),
            membership: MembershipSettings::default(),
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
            custom_js: SiteEmbeddedJsSettings::default(),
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

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum ThemeSetting {
    Inherit,
    BuiltIn { id: i64 },
    External { url: String },
    Custom { css: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeStorage<'a> {
    pub kind: &'static str,
    pub builtin_id: Option<i64>,
    pub external_url: Option<&'a str>,
    pub custom_css: Option<&'a str>,
}

impl Default for ThemeSetting {
    fn default() -> Self {
        Self::BuiltIn { id: 1 }
    }
}

impl ThemeSetting {
    pub fn validate(&self) -> Result<()> {
        let valid = match self {
            Self::Inherit => true,
            Self::BuiltIn { id } => *id > 0,
            Self::External { url } => reqwest::Url::parse(url).is_ok_and(|url| {
                url.scheme() == "https"
                    && url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
            }),
            Self::Custom { css } => {
                css.len() <= 65_535 && !css.to_ascii_lowercase().contains("</style")
            }
        };
        if valid {
            Ok(())
        } else {
            Err(Error::new("invalid theme setting", ErrorType::BadRequest).into())
        }
    }

    pub fn to_storage(&self) -> ThemeStorage<'_> {
        match self {
            Self::Inherit => ThemeStorage {
                kind: "inherit",
                builtin_id: None,
                external_url: None,
                custom_css: None,
            },
            Self::BuiltIn { id } => ThemeStorage {
                kind: "built_in",
                builtin_id: Some(*id),
                external_url: None,
                custom_css: None,
            },
            Self::External { url } => ThemeStorage {
                kind: "external",
                builtin_id: None,
                external_url: Some(url),
                custom_css: None,
            },
            Self::Custom { css } => ThemeStorage {
                kind: "custom",
                builtin_id: None,
                external_url: None,
                custom_css: Some(css),
            },
        }
    }
}

#[derive(Debug, Default)]
pub enum NavigationPage {
    Enabled(String),
    #[default]
    Disabled,
}

impl From<String> for NavigationPage {
    fn from(page_slug: String) -> NavigationPage {
        if page_slug.is_empty() {
            NavigationPage::Disabled
        } else {
            NavigationPage::Enabled(page_slug)
        }
    }
}

#[derive(Debug, Default)]
pub struct NavigationPageSlugs {
    pub top_bar_page: NavigationPage,
    pub side_bar_page: NavigationPage,
}

#[derive(Debug, Default)]
pub struct NavigationPageWikitext {
    pub top_bar_page: NavigationPage,
    pub side_bar_page: NavigationPage,
    pub top_bar_page_wikitext: Option<Arc<str>>,
    pub side_bar_page_wikitext: Option<Arc<str>>,
}

#[derive(Debug, Default)]
pub struct NavigationPageHtml {
    pub compiled_top_bar_html: Option<String>,
    pub compiled_side_bar_html: Option<String>,
}

#[derive(Debug, Copy, Clone, Default)]
pub struct ForumStructureSettings {
    pub max_nest_level: i16,
    pub per_page_discussion: bool,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct PageDiscussionSettings {
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PageRatingPermission {
    #[default]
    Registered,
    Members,
}

impl PageRatingPermission {
    pub const fn as_storage(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::Members => "members",
        }
    }

    pub fn from_storage(value: &str) -> Option<Self> {
        match value {
            "registered" => Some(Self::Registered),
            "members" => Some(Self::Members),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PageRatingVisibility {
    #[default]
    Visible,
    Anonymous,
}

impl PageRatingVisibility {
    pub const fn as_storage(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Anonymous => "anonymous",
        }
    }

    pub fn from_storage(value: &str) -> Option<Self> {
        match value {
            "visible" => Some(Self::Visible),
            "anonymous" => Some(Self::Anonymous),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PageRatingType {
    Plus,
    #[default]
    PlusMinus,
    Stars,
}

impl PageRatingType {
    pub const fn as_storage(self) -> &'static str {
        match self {
            Self::Plus => "plus",
            Self::PlusMinus => "plus_minus",
            Self::Stars => "stars",
        }
    }

    pub const fn vote_store_key(self) -> &'static str {
        match self {
            Self::Plus | Self::PlusMinus => "points",
            Self::Stars => "stars",
        }
    }

    pub fn from_storage(value: &str) -> Option<Self> {
        match value {
            "plus" => Some(Self::Plus),
            "plus_minus" => Some(Self::PlusMinus),
            "stars" => Some(Self::Stars),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageRatingSettings {
    pub enabled: bool,
    pub permission: PageRatingPermission,
    pub visibility: PageRatingVisibility,
    pub rating_type: PageRatingType,
    #[serde(default)]
    pub initial_score: i64,
    #[serde(default)]
    pub exclude_deleted_user_votes: bool,
    #[serde(default)]
    pub exclude_banned_user_votes: bool,
    #[serde(default)]
    pub exclude_departed_user_votes: bool,
    #[serde(default)]
    pub nice_score_easter_egg: bool,
    #[serde(default)]
    pub rating_hide_duration_seconds: Option<i64>,
    #[serde(default)]
    pub hide_score_before_vote: bool,
    #[serde(default)]
    pub self_vote_blocked_values: Vec<i16>,
}

impl Default for PageRatingSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            permission: PageRatingPermission::Registered,
            visibility: PageRatingVisibility::Visible,
            rating_type: PageRatingType::PlusMinus,
            initial_score: 0,
            exclude_deleted_user_votes: false,
            exclude_banned_user_votes: false,
            exclude_departed_user_votes: false,
            nice_score_easter_egg: false,
            rating_hide_duration_seconds: None,
            hide_score_before_vote: false,
            self_vote_blocked_values: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_page_from_string_distinguishes_disabled_from_enabled() {
        assert!(matches!(
            NavigationPage::from(String::new()),
            NavigationPage::Disabled,
        ));
        assert!(matches!(
            NavigationPage::from(String::from("_default")),
            NavigationPage::Enabled(slug) if slug == "_default"
        ));
    }

    #[test]
    fn page_rating_storage_values_and_defaults_match_wikidot_contract() {
        let defaults = PageRatingSettings::default();
        assert!(defaults.enabled);
        assert_eq!(defaults.permission, PageRatingPermission::Registered);
        assert_eq!(defaults.visibility, PageRatingVisibility::Visible);
        assert_eq!(defaults.rating_type, PageRatingType::PlusMinus);
        assert_eq!(defaults.initial_score, 0);
        assert_eq!(defaults.rating_hide_duration_seconds, None);

        for (stored, value) in [
            ("registered", PageRatingPermission::Registered),
            ("members", PageRatingPermission::Members),
        ] {
            assert_eq!(PageRatingPermission::from_storage(stored), Some(value));
            assert_eq!(value.as_storage(), stored);
        }
        for (stored, value) in [
            ("visible", PageRatingVisibility::Visible),
            ("anonymous", PageRatingVisibility::Anonymous),
        ] {
            assert_eq!(PageRatingVisibility::from_storage(stored), Some(value));
            assert_eq!(value.as_storage(), stored);
        }
        for (stored, value) in [
            ("plus", PageRatingType::Plus),
            ("plus_minus", PageRatingType::PlusMinus),
            ("stars", PageRatingType::Stars),
        ] {
            assert_eq!(PageRatingType::from_storage(stored), Some(value));
            assert_eq!(value.as_storage(), stored);
        }
        assert_eq!(PageRatingPermission::from_storage("everyone"), None);
        assert_eq!(PageRatingVisibility::from_storage("hidden"), None);
        assert_eq!(PageRatingType::from_storage("hearts"), None);
    }

    #[test]
    fn star_votes_are_kept_apart_from_point_votes() {
        assert_eq!(PageRatingType::Plus.vote_store_key(), "points");
        assert_eq!(PageRatingType::PlusMinus.vote_store_key(), "points");
        assert_eq!(PageRatingType::Stars.vote_store_key(), "stars");
    }

    #[test]
    fn analytics_profile_must_be_a_universal_analytics_id() {
        for (enabled, profile, expected) in [
            (true, "UA-1234-5", Some(Some("UA-1234-5"))),
            (false, "UA-1234-5", Some(Some("UA-1234-5"))),
            (false, "", Some(None)),
            (true, "", None),
            (true, "G-1234", None),
            (true, "UA-1234", None),
            (true, "UA--5", None),
            (true, "UA-12a4-5", None),
            (true, "UA-1234-", None),
            (true, "UA-1234-5'", None),
            (false, "nonsense", None),
        ] {
            let settings = UpdateGoogleAnalyticsSettings {
                enabled,
                profile: profile.to_owned(),
            };
            let validated = settings.validated_profile();
            assert_eq!(
                validated.as_ref().err().map(|error| &error.error_type),
                expected.is_none().then_some(&ErrorType::BadRequest),
                "{profile}",
            );
            assert_eq!(validated.ok(), expected, "{profile}");
            assert_eq!(settings.validate().is_ok(), expected.is_some());
        }
    }

    #[test]
    fn settings_stored_before_a_switch_existed_leave_it_on() {
        let mut stored = serde_json::to_value(SiteSettings::default()).unwrap();
        let fields = stored.as_object_mut().unwrap();
        for switch in [
            "enable_section_editing",
            "enable_append_editing",
            "enable_data_forms",
            "karma_enabled",
            "drafts_enabled",
        ] {
            assert_eq!(fields.remove(switch), Some(true.into()), "{switch}");
        }
        let settings: SiteSettings = serde_json::from_value(stored).unwrap();
        assert_eq!(settings, SiteSettings::default());
    }

    #[test]
    fn site_settings_defaults_disable_analytics_and_toolbar_chrome() {
        assert_eq!(
            SiteSettings::default(),
            SiteSettings {
                revision: 0,
                access_policy: AccessPolicy::Open,
                welcome_page: String::from("system:welcome"),
                google_analytics: GoogleAnalyticsSettings::default(),
                toolbars: ToolbarSettings::default(),
                membership: MembershipSettings::default(),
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
                custom_js: SiteEmbeddedJsSettings::default(),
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
        );
    }

    #[test]
    fn site_custom_js_validation_and_csp_hash() {
        assert!(validate_site_custom_js("console.log('staff badge');").is_ok());
        assert!(validate_site_custom_js("alert(1)</script><script>").is_err());
        assert!(
            validate_site_custom_js(&"x".repeat(MAX_SITE_CUSTOM_JS_BYTES + 1)).is_err()
        );

        let hash = compute_script_csp_sha256("console.log('hi');");
        assert!(hash.starts_with("'sha256-"));
        assert!(hash.ends_with('\''));
    }

    #[test]
    fn theme_storage_keeps_each_variant_separate_and_rejects_unsafe_urls() {
        let built_in = ThemeSetting::BuiltIn { id: 1 };
        assert_eq!(
            built_in.to_storage(),
            ThemeStorage {
                kind: "built_in",
                builtin_id: Some(1),
                external_url: None,
                custom_css: None,
            }
        );
        assert!(
            ThemeSetting::External {
                url: String::from("https://themes.example/theme.css"),
            }
            .validate()
            .is_ok()
        );
        assert!(
            ThemeSetting::External {
                url: String::from("http://themes.example/theme.css"),
            }
            .validate()
            .is_err()
        );
        assert!(
            ThemeSetting::Custom {
                css: String::from("</style><script>alert(1)</script>"),
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn each_theme_kind_stores_only_its_own_value() {
        let empty = ThemeStorage {
            kind: "inherit",
            builtin_id: None,
            external_url: None,
            custom_css: None,
        };
        assert_eq!(ThemeSetting::Inherit.to_storage(), empty);

        let external = ThemeSetting::External {
            url: String::from("https://themes.example/theme.css"),
        };
        assert_eq!(
            external.to_storage(),
            ThemeStorage {
                kind: "external",
                external_url: Some("https://themes.example/theme.css"),
                ..empty.clone()
            },
        );

        let custom = ThemeSetting::Custom {
            css: String::from("body { color: red; }"),
        };
        assert_eq!(
            custom.to_storage(),
            ThemeStorage {
                kind: "custom",
                custom_css: Some("body { color: red; }"),
                ..empty
            },
        );
    }

    #[test]
    fn update_membership_settings_deserializes_passcode_and_decline_message_tri_state() {
        let omitted: UpdateMembershipSettings =
            serde_json::from_value(serde_json::json!({
                "application_enabled": true,
                "password_enabled": false,
                "password": null
            }))
            .expect("omitted passcode fields should deserialize");
        assert_eq!(omitted.application_passcode, Maybe::Unset);
        assert_eq!(omitted.application_decline_message, Maybe::Unset);

        let cleared: UpdateMembershipSettings =
            serde_json::from_value(serde_json::json!({
                "application_enabled": true,
                "password_enabled": false,
                "password": null,
                "application_passcode": null,
                "application_decline_message": null
            }))
            .expect("null passcode fields should deserialize as explicit clear");
        assert_eq!(cleared.application_passcode, Maybe::Set(None));
        assert_eq!(cleared.application_decline_message, Maybe::Set(None));

        let configured: UpdateMembershipSettings =
            serde_json::from_value(serde_json::json!({
                "application_enabled": true,
                "password_enabled": false,
                "password": null,
                "application_passcode": "amber fox",
                "application_decline_message": "Include the passcode from the guide."
            }))
            .expect("configured passcode fields should deserialize");
        assert_eq!(
            configured.application_passcode,
            Maybe::Set(Some("amber fox".to_owned()))
        );
        assert_eq!(
            configured.application_decline_message,
            Maybe::Set(Some("Include the passcode from the guide.".to_owned()))
        );
    }
}
