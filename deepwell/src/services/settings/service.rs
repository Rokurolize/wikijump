/*
 * services/settings/service.rs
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

mod forum;
mod navigation;
mod page;
mod theme;

use super::editor_layout::EditorLayoutConfig;
use super::structs::{
    GoogleAnalyticsSettings, MembershipSettings, SiteEmbeddedJsSettings, SiteSettings,
    ToolbarSettings, compute_script_csp_sha256,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::license::WikidotLicense;
use crate::models::site::Model as SiteModel;
use crate::services::{CategoryService, PageService, ServiceContext, SiteService};
use crate::types::Reference;
use crate::types::parse_layout;
use ftml::layout::Layout;
use std::borrow::Cow;

#[derive(Debug)]
pub struct SettingsService;

impl SettingsService {
    pub fn site_settings(site: &SiteModel) -> SiteSettings {
        SiteSettings {
            revision: site.settings_revision,
            access_policy: site.access_policy,
            welcome_page: site.welcome_page.clone(),
            google_analytics: GoogleAnalyticsSettings {
                enabled: site.google_analytics_enabled,
                profile: site.google_analytics_profile.clone(),
            },
            toolbars: ToolbarSettings {
                top: site.show_top_toolbar,
                bottom: site.show_bottom_toolbar,
                promote: site.promote_on_other_sites,
            },
            membership: MembershipSettings {
                application_enabled: site.membership_by_application,
                password_enabled: site.membership_by_password,
                password_configured: site.membership_password_hash.is_some(),
                application_passcode_configured: site
                    .membership_application_passcode
                    .is_some(),
                application_decline_message: site
                    .membership_application_decline_message
                    .clone(),
                minimum_age: site.membership_minimum_age,
                application_cooldown_days: site.membership_application_cooldown_days,
                application_instructions: site
                    .membership_application_instructions
                    .clone(),
                required_read_page: site.membership_required_read_page.clone(),
            },
            ban_search_enabled: site.ban_search_enabled,
            forum_enabled: site.forum_enabled,
            mailto_enabled: site.mailto_enabled,
            forum_signatures_enabled: site.forum_signatures_enabled,
            forum_allow_self_delete: site.forum_allow_self_delete,
            forum_necropost_threshold_days: site.forum_necropost_threshold_days,
            forum_necropost_block: site.forum_necropost_block,
            forum_collapsible_word_limit: site.forum_collapsible_word_limit,
            block_cross_site_includes: site.block_cross_site_includes,
            enable_legacy_includes: site.enable_legacy_includes,
            allow_ad_hoc_tags: site.allow_ad_hoc_tags,
            enable_section_editing: site.enable_section_editing,
            enable_append_editing: site.enable_append_editing,
            enable_data_forms: site.enable_data_forms,
            page_tags_help_copy: site.page_tags_help_copy.clone(),
            initial_score: site.initial_score,
            require_deletion_message: site.require_deletion_message,
            restrict_new_category_creation: site.restrict_new_category_creation,
            exclude_deleted_user_votes: site.exclude_deleted_user_votes,
            exclude_banned_user_votes: site.exclude_banned_user_votes,
            exclude_departed_user_votes: site.exclude_departed_user_votes,
            nice_score_easter_egg: site.nice_score_easter_egg,
            custom_js: SiteEmbeddedJsSettings {
                enabled: site.custom_js_enabled,
                csp_sha256: if site.custom_js_enabled {
                    site.custom_js
                        .as_deref()
                        .filter(|script| !script.trim().is_empty())
                        .map(compute_script_csp_sha256)
                } else {
                    None
                },
                script: site.custom_js.clone(),
            },
            delete_fragments_with_parent: site.delete_fragments_with_parent,
            hide_individual_votes: site.hide_individual_votes,
            karma_enabled: site.karma_enabled,
            max_image_file_size_bytes: site.max_image_file_size_bytes,
            max_image_width: site.max_image_width,
            max_image_height: site.max_image_height,
            forum_summary_wrap_length: site.forum_summary_wrap_length,
            forum_post_wrap_length: site.forum_post_wrap_length,
            hide_score_before_vote: site.hide_score_before_vote,
            self_vote_blocked_values: site.self_vote_blocked_values.clone(),
            editor_layout: site
                .editor_layout
                .as_ref()
                .and_then(EditorLayoutConfig::from_json),
            deny_empty_pages: site.deny_empty_pages,
            drafts_enabled: site.drafts_enabled,
            draft_expiry_days: site.draft_expiry_days,
            draft_require_discard_confirm: site.draft_require_discard_confirm,
        }
    }

    pub async fn get_site_settings(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<SiteSettings> {
        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        Ok(Self::site_settings(&site))
    }

    pub async fn get_license(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_id: Option<i64>,
        page_license: Option<&str>,
        page_license_other: Option<&str>,
    ) -> Result<WikidotLicense> {
        let make_error = || {
            Error::new(
                match category_id {
                    Some(category_id) => format!(
                        "failed to get license for site ID {}, category ID {}",
                        site_id, category_id,
                    ),
                    None => format!(
                        "failed to get license for site ID {}, no category",
                        site_id,
                    ),
                },
                ErrorType::SiteSettings,
            )
        };

        if let Some(license) = page_license {
            return WikidotLicense::from_storage(license, page_license_other)
                .or_raise(make_error);
        }

        if let Some(category_id) = category_id {
            let category = CategoryService::get(ctx, site_id, Reference::Id(category_id))
                .await
                .or_raise(make_error)?;
            if let Some(license) = category.license.as_deref() {
                return WikidotLicense::from_storage(
                    license,
                    category.license_other.as_deref(),
                )
                .or_raise(make_error);
            }
        }

        let default_category = CategoryService::get_optional(
            ctx,
            site_id,
            Reference::Slug(Cow::Borrowed("_default")),
        )
        .await
        .or_raise(make_error)?;
        if let Some(category) = default_category
            && let Some(license) = category.license.as_deref()
        {
            return WikidotLicense::from_storage(
                license,
                category.license_other.as_deref(),
            )
            .or_raise(make_error);
        }

        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        Ok(WikidotLicense::Standard(site.license))
    }

    pub async fn get_layout(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: Option<i64>,
    ) -> Result<Layout> {
        let make_error = || {
            Error::new(
                match page_id {
                    Some(page_id) => format!(
                        "failed to get layout for site ID {}, page ID {}",
                        site_id, page_id,
                    ),
                    None => {
                        format!("failed to get layout for site ID {}, no page", site_id)
                    }
                },
                ErrorType::SiteSettings,
            )
        };

        let mut page_from_wikidot = false;
        if let Some(page_id) = page_id {
            debug!("Getting layout for site ID {site_id} page ID {page_id}");
            let page = PageService::get_for_render(ctx, page_id, true)
                .await
                .or_raise(make_error)?;

            if let Some(layout) = page.layout {
                debug!("Found page-level layout override: {layout}");
                return parse_layout(&layout).or_raise(make_error);
            }

            page_from_wikidot = page.from_wikidot;

            let category_id = page.page_category_id;
            debug!("Getting layout for page category ID {category_id}");
            let category = CategoryService::get(ctx, site_id, Reference::Id(category_id))
                .await
                .or_raise(make_error)?;

            if let Some(layout) = category.layout {
                debug!("Found category-level layout override: {layout}");
                return parse_layout(&layout).or_raise(make_error);
            }
        }

        debug!("Getting layout for site ID {site_id}");
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;

        if let Some(layout) = site.layout {
            debug!("Found site-level layout override: {layout}");
            return parse_layout(&layout).or_raise(make_error);
        }

        if page_from_wikidot {
            debug!("Using Wikidot layout for imported page provenance");
        } else {
            debug!("Using platform-level layout");
        }
        Ok(default_page_layout_for_provenance(
            page_from_wikidot,
            ctx.config().default_page_layout,
        ))
    }
}

fn default_page_layout_for_provenance(
    from_wikidot: bool,
    platform_default: Layout,
) -> Layout {
    if from_wikidot {
        Layout::Wikidot
    } else {
        platform_default
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::license::License;
    use crate::models::page::Model as PageModel;
    use crate::models::page_category::Model as PageCategoryModel;
    use crate::services::context::test_state::{
        sample_category, sample_page, sample_site,
    };
    use crate::services::user::test_support::Script;

    #[test]
    fn imported_page_provenance_selects_wikidot_layout_over_platform_default() {
        assert_eq!(
            default_page_layout_for_provenance(true, Layout::Wikijump),
            Layout::Wikidot,
        );
    }

    #[test]
    fn local_page_provenance_keeps_platform_default() {
        assert_eq!(
            default_page_layout_for_provenance(false, Layout::Wikijump),
            Layout::Wikijump,
        );
    }
    #[test]
    fn script_hash_is_published_only_for_an_enabled_script() {
        let script = "console.log('hi');";
        for (enabled, custom_js, hash) in [
            (
                true,
                Some(str!(script)),
                Some(compute_script_csp_sha256(script)),
            ),
            (true, Some(str!("  ")), None),
            (true, None, None),
            (false, Some(str!(script)), None),
        ] {
            let settings = SettingsService::site_settings(&SiteModel {
                custom_js_enabled: enabled,
                custom_js: custom_js.clone(),
                ..sample_site()
            });
            assert_eq!(settings.custom_js.enabled, enabled);
            assert_eq!(settings.custom_js.script, custom_js);
            assert_eq!(settings.custom_js.csp_sha256, hash);
        }
    }

    #[tokio::test]
    async fn site_settings_never_carry_the_membership_secrets() {
        let site = SiteModel {
            membership_password_hash: Some(str!("hash-secret")),
            membership_application_passcode: Some(str!("passcode-secret")),
            ..sample_site()
        };
        let (settings, sql) = Script::default()
            .rows([site])
            .run(async |ctx| SettingsService::get_site_settings(ctx, 1).await)
            .await;
        let settings = settings.unwrap();
        assert!(settings.membership.password_configured);
        assert!(settings.membership.application_passcode_configured);
        assert!(!serde_json::to_string(&settings).unwrap().contains("secret"));
        assert!(sql[0].contains(r#""site"."site_id" = 1"#));

        let (missing, _) = Script::default()
            .no_rows()
            .run(async |ctx| SettingsService::get_site_settings(ctx, 1).await)
            .await;
        assert_eq!(missing.unwrap_err().error_type, ErrorType::SiteNotFound);
    }

    fn licensed_category(slug: &str, license: Option<&str>) -> PageCategoryModel {
        PageCategoryModel {
            license: license.map(ToOwned::to_owned),
            license_other: Some(str!("All rights reserved")),
            ..sample_category(slug)
        }
    }

    #[tokio::test]
    async fn license_comes_from_the_page_then_category_then_default_then_site() {
        let other = || WikidotLicense::Other(str!("All rights reserved"));
        for (script, category_id, page_license, expected) in [
            (
                Script::default(),
                Some(5),
                Some("cc-by-4.0"),
                WikidotLicense::Standard(License::CcBy40),
            ),
            (
                Script::default().rows([licensed_category("news", Some("other"))]),
                Some(5),
                None,
                other(),
            ),
            (
                Script::default()
                    .rows([licensed_category("news", None)])
                    .rows([licensed_category("_default", Some("copyright"))]),
                Some(5),
                None,
                WikidotLicense::Copyright,
            ),
            (
                Script::default()
                    .rows([licensed_category("news", None)])
                    .rows([licensed_category("_default", None)])
                    .rows([sample_site()]),
                Some(5),
                None,
                WikidotLicense::Standard(License::CcBySa40),
            ),
            (
                Script::default().rows([licensed_category("_default", Some("other"))]),
                None,
                None,
                other(),
            ),
            (
                Script::default().no_rows().rows([sample_site()]),
                None,
                None,
                WikidotLicense::Standard(License::CcBySa40),
            ),
        ] {
            let (license, _) = script
                .run(async |ctx| {
                    SettingsService::get_license(ctx, 1, category_id, page_license, None)
                        .await
                })
                .await;
            assert_eq!(license.unwrap(), expected);
            script
                .assert_failures_surface(ErrorType::SiteSettings, async |ctx| {
                    SettingsService::get_license(ctx, 1, category_id, page_license, None)
                        .await
                })
                .await;
        }
    }

    #[tokio::test]
    async fn unknown_stored_license_is_an_error_at_every_level() {
        for (script, page_license) in [
            (Script::default(), Some("unknown")),
            (
                Script::default().rows([licensed_category("news", Some("unknown"))]),
                None,
            ),
            (
                Script::default()
                    .rows([licensed_category("news", None)])
                    .rows([licensed_category("_default", Some("unknown"))]),
                None,
            ),
        ] {
            let (license, _) = script
                .run(async |ctx| {
                    SettingsService::get_license(ctx, 1, Some(5), page_license, None)
                        .await
                })
                .await;
            assert_eq!(license.unwrap_err().error_type, ErrorType::SiteSettings);
        }
    }

    fn page_with_layout(layout: Option<&str>) -> PageModel {
        PageModel {
            layout: layout.map(ToOwned::to_owned),
            ..sample_page()
        }
    }

    fn category_with_layout(layout: Option<&str>) -> PageCategoryModel {
        PageCategoryModel {
            layout: layout.map(ToOwned::to_owned),
            ..sample_category("news")
        }
    }

    fn site_with_layout(layout: Option<&str>) -> SiteModel {
        SiteModel {
            layout: layout.map(ToOwned::to_owned),
            ..sample_site()
        }
    }

    fn wikijump_by_default() -> Script {
        Script::default()
            .configure(|server| server.config.default_page_layout = Layout::Wikijump)
    }

    #[tokio::test]
    async fn layout_comes_from_the_page_then_category_then_site_then_platform() {
        let imported = PageModel {
            from_wikidot: true,
            ..sample_page()
        };
        for (script, page_id, expected) in [
            (
                wikijump_by_default().rows([page_with_layout(Some("wikidot"))]),
                Some(10),
                Layout::Wikidot,
            ),
            (
                wikijump_by_default()
                    .rows([page_with_layout(None)])
                    .rows([category_with_layout(Some("wikidot"))]),
                Some(10),
                Layout::Wikidot,
            ),
            (
                wikijump_by_default()
                    .rows([page_with_layout(None)])
                    .rows([category_with_layout(None)])
                    .rows([site_with_layout(Some("wikidot"))]),
                Some(10),
                Layout::Wikidot,
            ),
            (
                wikijump_by_default()
                    .rows([page_with_layout(None)])
                    .rows([category_with_layout(None)])
                    .rows([site_with_layout(None)]),
                Some(10),
                Layout::Wikijump,
            ),
            (
                wikijump_by_default()
                    .rows([imported])
                    .rows([category_with_layout(None)])
                    .rows([site_with_layout(None)]),
                Some(10),
                Layout::Wikidot,
            ),
            (
                wikijump_by_default().rows([site_with_layout(None)]),
                None,
                Layout::Wikijump,
            ),
        ] {
            let (layout, _) = script
                .run(async |ctx| SettingsService::get_layout(ctx, 1, page_id).await)
                .await;
            assert_eq!(layout.unwrap(), expected);
            script
                .assert_failures_surface(ErrorType::SiteSettings, async |ctx| {
                    SettingsService::get_layout(ctx, 1, page_id).await
                })
                .await;
        }
    }

    #[tokio::test]
    async fn unknown_stored_layout_is_an_error_at_every_level() {
        for script in [
            Script::default().rows([page_with_layout(Some("unknown"))]),
            Script::default()
                .rows([page_with_layout(None)])
                .rows([category_with_layout(Some("unknown"))]),
            Script::default()
                .rows([page_with_layout(None)])
                .rows([category_with_layout(None)])
                .rows([site_with_layout(Some("unknown"))]),
        ] {
            let (layout, _) = script
                .run(async |ctx| SettingsService::get_layout(ctx, 1, Some(10)).await)
                .await;
            assert_eq!(layout.unwrap_err().error_type, ErrorType::SiteSettings);
        }
    }
}
