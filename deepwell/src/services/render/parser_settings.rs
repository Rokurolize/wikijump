/*
 * services/render/parser_settings.rs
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

use super::embed_settings::{EmbedSourceRule, EmbedSourceSettings};
use super::include_mode::IncludeMode;
use crate::models::site::Model as SiteModel;
use ftml::layout::Layout;
use ftml::settings::{WikitextMode, WikitextSettings};
use serde::{Deserialize, Serialize};

const DEFAULT_ENABLE_LEGACY_INCLUDES: bool = true;
const DEFAULT_REQUIRE_BLOCKQUOTE_SPACE: bool = true;

const fn default_enable_legacy_includes() -> bool {
    DEFAULT_ENABLE_LEGACY_INCLUDES
}

const fn default_require_blockquote_space() -> bool {
    DEFAULT_REQUIRE_BLOCKQUOTE_SPACE
}

/// Wikijump-side FTML parser settings bridge.
///
/// Wraps FTML's `WikitextSettings` with site-scoped parser toggles owned by
/// Deepwell's render bridge, such as whether legacy Wikidot `[[include]]`
/// directives are accepted by the includer.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct ParserBridgeSettings {
    pub wikitext: WikitextSettings,

    /// Whether legacy Wikidot `[[include ...]]` directives are expanded by
    /// Deepwell's include bridge.
    ///
    /// Defaults to `true` for modes with `enable_page_syntax = true` so
    /// existing Wikidot wikitext continues to expand `[[include]]` without
    /// change, while allowing sites or callers to disable legacy includes
    /// independently of other page syntax.
    #[serde(default = "default_enable_legacy_includes")]
    pub enable_legacy_includes: bool,

    /// Configurable `[[embed]]` / `[[embedvideo]]` provider allowlist owned by
    /// Deepwell's parser bridge (WJ-866).
    #[serde(default)]
    pub embed_sources: EmbedSourceSettings,

    /// Tri-state include mode setting (#3221 / WJ-885):
    /// - `IncludeMode::All` (messy + element includes)
    /// - `IncludeMode::ElementsOnly` (standalone element includes only)
    /// - `IncludeMode::None` (no includes)
    #[serde(default)]
    pub include_mode: IncludeMode,

    /// Whether `>text` without a following space is rejected as a blockquote
    /// and rendered literally (#4645 / WJ-1094).
    #[serde(default = "default_require_blockquote_space")]
    pub require_blockquote_space: bool,

    /// Whether typography substitutions run at render time on HTML text nodes
    /// rather than mutating source wikitext in place (#3314 / WJ-1096).
    #[serde(default)]
    pub render_time_substitutions: bool,
    /// Whether token/warning/source-map spans should emit UTF-16 code-unit
    /// indices (WJ-567). Defaults to `false` for native Rust callers and
    /// `true` when constructed via [`ParserBridgeSettings::for_wasm`].
    #[serde(default)]
    pub enable_utf16_indices: bool,

    /// Whether HTML rendering should attach 1-based `data-line` and
    /// `data-column` source-map attributes to block elements (WJ-566).
    #[serde(default)]
    pub enable_source_map: bool,
}

impl Default for ParserBridgeSettings {
    fn default() -> Self {
        Self::from_mode(WikitextMode::Page, Layout::Wikidot)
    }
}

impl ParserBridgeSettings {
    pub fn from_mode(mode: WikitextMode, layout: Layout) -> Self {
        let wikitext = WikitextSettings::from_mode(mode, layout);
        let enable_legacy_includes = wikitext.enable_page_syntax;
        let include_mode = if enable_legacy_includes {
            IncludeMode::All
        } else {
            IncludeMode::None
        };
        Self {
            wikitext,
            enable_legacy_includes,
            embed_sources: EmbedSourceSettings::default(),
            include_mode,
            require_blockquote_space: DEFAULT_REQUIRE_BLOCKQUOTE_SPACE,
            render_time_substitutions: layout == Layout::Wikijump,
            enable_utf16_indices: false,
            enable_source_map: false,
        }
    }

    /// Constructs parser settings with WASM / Sheaf defaults
    /// (`enable_utf16_indices = true`), while still allowing callers to toggle
    /// it off via [`Self::with_utf16_indices`].
    pub fn for_wasm(mode: WikitextMode, layout: Layout) -> Self {
        Self::from_mode(mode, layout).with_utf16_indices(true)
    }

    pub fn for_site(mode: WikitextMode, layout: Layout, site: &SiteModel) -> Self {
        let wikitext = WikitextSettings::from_mode(mode, layout);
        let enable_legacy_includes =
            wikitext.enable_page_syntax && site.enable_legacy_includes;
        let include_mode = if enable_legacy_includes {
            IncludeMode::All
        } else {
            IncludeMode::None
        };
        Self {
            wikitext,
            enable_legacy_includes,
            embed_sources: EmbedSourceSettings::default(),
            include_mode,
            require_blockquote_space: DEFAULT_REQUIRE_BLOCKQUOTE_SPACE,
            render_time_substitutions: layout == Layout::Wikijump,
            enable_utf16_indices: false,
            enable_source_map: false,
        }
    }

    pub fn with_legacy_includes(mut self, enabled: bool) -> Self {
        self.enable_legacy_includes = enabled;
        if !enabled {
            self.include_mode = IncludeMode::None;
        }
        self
    }

    pub fn with_utf16_indices(mut self, enabled: bool) -> Self {
        self.enable_utf16_indices = enabled;
        self
    }

    pub fn with_source_map(mut self, enabled: bool) -> Self {
        self.enable_source_map = enabled;
        self
    }

    pub fn with_embed_sources(mut self, embed_sources: EmbedSourceSettings) -> Self {
        self.embed_sources = embed_sources;
        self
    }

    pub fn with_embed_source(mut self, rule: EmbedSourceRule) -> Self {
        self.embed_sources = self.embed_sources.with_source(rule);
        self
    }

    pub fn disable_embed_source(mut self, name: &str) -> Self {
        self.embed_sources = self.embed_sources.disable_source(name);
        self
    }

    pub fn filter_embed_blocks(&self, wikitext: &str) -> String {
        self.embed_sources.filter_embed_blocks(wikitext)
    }

    pub fn with_include_mode(mut self, mode: IncludeMode) -> Self {
        self.include_mode = mode;
        self.enable_legacy_includes = mode.allows_any();
        self
    }

    pub fn with_render_time_substitutions(mut self, enabled: bool) -> Self {
        self.render_time_substitutions = enabled;
        self
    }

    pub const fn effective_include_mode(&self) -> IncludeMode {
        if !self.wikitext.enable_page_syntax || !self.enable_legacy_includes {
            IncludeMode::None
        } else {
            self.include_mode
        }
    }

    pub const fn should_expand_legacy_includes(&self) -> bool {
        self.wikitext.enable_page_syntax
            && self.enable_legacy_includes
            && !matches!(self.include_mode, IncludeMode::None)
    }
}

impl From<WikitextSettings> for ParserBridgeSettings {
    fn from(wikitext: WikitextSettings) -> Self {
        let enable_legacy_includes = wikitext.enable_page_syntax;
        let include_mode = if enable_legacy_includes {
            IncludeMode::All
        } else {
            IncludeMode::None
        };
        let render_time_substitutions = wikitext.layout == Layout::Wikijump;
        Self {
            wikitext,
            enable_legacy_includes,
            embed_sources: EmbedSourceSettings::default(),
            include_mode,
            require_blockquote_space: DEFAULT_REQUIRE_BLOCKQUOTE_SPACE,
            render_time_substitutions,
            enable_utf16_indices: false,
            enable_source_map: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AccessPolicy, License};
    use time::OffsetDateTime;

    fn sample_site(enable_legacy_includes: bool) -> SiteModel {
        SiteModel {
            site_id: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: true,
            access_policy: AccessPolicy::Open,
            slug: String::from("test-site"),
            name: String::from("Test Site"),
            tagline: String::new(),
            description: String::new(),
            locale: String::from("en"),
            default_page: String::from("start"),
            top_bar_page: String::from("nav:top"),
            side_bar_page: String::from("nav:side"),
            preferred_domain: None,
            layout: None,
            license: License::CcBySa30,
            forum_max_nest_level: 8,
            favicon_source: None,
            ios_icon_source: None,
            windows_tile_source: None,
            settings_revision: 1,
            welcome_page: String::from("system:welcome"),
            google_analytics_enabled: false,
            google_analytics_profile: None,
            show_top_toolbar: true,
            show_bottom_toolbar: true,
            promote_on_other_sites: true,
            membership_by_application: false,
            membership_by_password: false,
            ban_search_enabled: false,
            forum_enabled: true,
            mailto_enabled: true,
            forum_signatures_enabled: true,
            block_cross_site_includes: false,
            enable_legacy_includes,
            allow_ad_hoc_tags: true,
            enable_section_editing: true,
            enable_append_editing: true,
            enable_data_forms: true,
            page_tags_help_copy: None,
            initial_score: 0,
            exclude_deleted_user_votes: false,
            exclude_banned_user_votes: false,
            exclude_departed_user_votes: false,
            nice_score_easter_egg: false,
            delete_fragments_with_parent: false,
            forum_allow_self_delete: false,
            forum_necropost_threshold_days: None,
            forum_necropost_block: false,
            require_deletion_message: false,
            restrict_new_category_creation: false,
            forum_collapsible_word_limit: None,
            custom_js_enabled: false,
            custom_js: None,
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
            membership_password_hash: None,
            membership_application_passcode: None,
            membership_application_decline_message: None,
            membership_minimum_age: None,
            membership_application_cooldown_days: None,
            membership_application_instructions: None,
            membership_required_read_page: None,
            master_admin_user_id: None,
            educational: false,
            educational_organization: None,
            educational_purpose: None,
            watchers_imported_at: None,
        }
    }

    #[test]
    fn mode_defaults_follow_page_syntax() {
        let page = ParserBridgeSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        assert!(page.wikitext.enable_page_syntax);
        assert!(page.enable_legacy_includes);
        assert!(page.should_expand_legacy_includes());

        let forum =
            ParserBridgeSettings::from_mode(WikitextMode::ForumPost, Layout::Wikidot);
        assert!(!forum.wikitext.enable_page_syntax);
        assert!(!forum.enable_legacy_includes);
        assert!(!forum.should_expand_legacy_includes());
    }

    #[test]
    fn site_toggle_disables_legacy_includes_without_disabling_page_syntax() {
        let disabled_site = sample_site(false);
        let settings = ParserBridgeSettings::for_site(
            WikitextMode::Page,
            Layout::Wikidot,
            &disabled_site,
        );
        assert!(settings.wikitext.enable_page_syntax);
        assert!(!settings.enable_legacy_includes);
        assert!(!settings.should_expand_legacy_includes());

        let enabled_site = sample_site(true);
        let settings = ParserBridgeSettings::for_site(
            WikitextMode::Page,
            Layout::Wikidot,
            &enabled_site,
        );
        assert!(settings.should_expand_legacy_includes());
    }

    #[test]
    fn builder_and_serde_default_enable_legacy_includes() {
        let overridden =
            ParserBridgeSettings::from_mode(WikitextMode::Page, Layout::Wikijump)
                .with_legacy_includes(false);
        assert!(!overridden.should_expand_legacy_includes());

        let json = serde_json::json!({
            "wikitext": WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
        });
        let deserialized: ParserBridgeSettings =
            serde_json::from_value(json).expect("deserialize ParserBridgeSettings");
        assert!(deserialized.enable_legacy_includes);
        assert!(deserialized.should_expand_legacy_includes());
        assert!(deserialized.embed_sources.is_provider_enabled("youtube"));
        assert_eq!(deserialized.effective_include_mode(), IncludeMode::All);
        assert!(!deserialized.enable_utf16_indices);
        assert!(!deserialized.enable_source_map);

        let wasm = ParserBridgeSettings::for_wasm(WikitextMode::Page, Layout::Wikijump);
        assert!(wasm.enable_utf16_indices);
        assert!(!wasm.with_utf16_indices(false).enable_utf16_indices);
    }

    #[test]
    fn parser_bridge_embed_sources_can_be_customized_and_filtered() {
        let settings =
            ParserBridgeSettings::from_mode(WikitextMode::Page, Layout::Wikijump)
                .disable_embed_source("youtube")
                .with_embed_source(EmbedSourceRule {
                    name: "peertube".to_owned(),
                    allowed_hosts: vec!["video.example.org".to_owned()],
                    required_path_prefix: Some("/videos/embed/".to_owned()),
                    enabled: true,
                });
        assert!(!settings.embed_sources.is_provider_enabled("youtube"));
        assert!(settings.embed_sources.is_provider_enabled("peertube"));

        let blocked = settings.filter_embed_blocks(
            "[[embed youtube]]<iframe src=\"https://www.youtube.com/embed/abc\"></iframe>[[/embed]]",
        );
        assert!(blocked.contains("error-block"), "{blocked}");
    }

    #[test]
    fn issue_3221_tri_state_include_mode_setting() {
        let all = ParserBridgeSettings::from_mode(WikitextMode::Page, Layout::Wikidot)
            .with_include_mode(IncludeMode::All);
        assert_eq!(all.effective_include_mode(), IncludeMode::All);
        assert!(all.should_expand_legacy_includes());

        let elements =
            ParserBridgeSettings::from_mode(WikitextMode::Page, Layout::Wikidot)
                .with_include_mode(IncludeMode::ElementsOnly);
        assert_eq!(elements.effective_include_mode(), IncludeMode::ElementsOnly);
        assert!(elements.should_expand_legacy_includes());

        let none = ParserBridgeSettings::from_mode(WikitextMode::Page, Layout::Wikidot)
            .with_include_mode(IncludeMode::None);
        assert_eq!(none.effective_include_mode(), IncludeMode::None);
        assert!(!none.should_expand_legacy_includes());
    }

    #[test]
    fn settings_from_the_parser_match_the_defaults_for_its_mode() {
        assert_eq!(
            ParserBridgeSettings::default(),
            ParserBridgeSettings::from_mode(WikitextMode::Page, Layout::Wikidot)
        );
        for (mode, layout, include_mode, late_typography) in [
            (WikitextMode::Page, Layout::Wikidot, IncludeMode::All, false),
            (WikitextMode::Page, Layout::Wikijump, IncludeMode::All, true),
            (
                WikitextMode::ForumPost,
                Layout::Wikijump,
                IncludeMode::None,
                true,
            ),
        ] {
            let settings =
                ParserBridgeSettings::from(WikitextSettings::from_mode(mode, layout));
            assert_eq!(settings, ParserBridgeSettings::from_mode(mode, layout));
            assert_eq!(settings.effective_include_mode(), include_mode);
            assert_eq!(settings.render_time_substitutions, late_typography);
            assert!(settings.require_blockquote_space);
        }
    }

    #[test]
    fn each_builder_changes_only_its_own_setting() {
        let base = ParserBridgeSettings::default;
        let no_sources = EmbedSourceSettings {
            sources: Vec::new(),
        };
        assert_eq!(
            base().with_source_map(true),
            ParserBridgeSettings {
                enable_source_map: true,
                ..base()
            }
        );
        assert_eq!(
            base().with_embed_sources(no_sources.clone()),
            ParserBridgeSettings {
                embed_sources: no_sources,
                ..base()
            }
        );
        assert_eq!(
            base().with_render_time_substitutions(true),
            ParserBridgeSettings {
                render_time_substitutions: true,
                ..base()
            }
        );
    }

    #[test]
    fn a_site_without_legacy_includes_expands_none() {
        let settings = ParserBridgeSettings::for_site(
            WikitextMode::Page,
            Layout::Wikidot,
            &sample_site(true),
        );
        assert_ne!(settings.include_mode, IncludeMode::None);
        assert_eq!(settings.clone().with_legacy_includes(true), settings);
        let disabled = settings.with_legacy_includes(false);
        assert!(!disabled.enable_legacy_includes);
        assert_eq!(disabled.include_mode, IncludeMode::None);
    }
}
