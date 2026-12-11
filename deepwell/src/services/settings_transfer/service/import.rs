/*
 * services/settings_transfer/service/import.rs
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

use super::SettingsTransferService;
use super::validation::ImportFailure;
use crate::models::page::Entity as Page;
use crate::services::category::UpdateCategoryBody;
use crate::services::relation::{CreateSiteBan, SiteBanData};
use crate::services::settings_transfer::structs::{
    BanSettingsDocument, CATEGORY_BANS, CATEGORY_FORUM_STRUCTURE, CATEGORY_GENERAL,
    CATEGORY_MEMBERSHIP, CATEGORY_PAGE_CATEGORIES, CATEGORY_ROLES,
    GeneralSettingsDocument, PageCategorySettingsDocument, SiteSettingsDocument,
};
use crate::services::site::UpdateSiteBody;
use crate::services::{
    CategoryService, RelationService, ServiceContext, SiteService, UserService,
};
use crate::types::{Maybe, Reference};
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter};
use std::collections::BTreeSet;
use std::net::IpAddr;

impl SettingsTransferService {
    pub(super) async fn apply_document(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        document: &SiteSettingsDocument,
        categories: &[String],
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        for category in categories {
            match category.as_str() {
                CATEGORY_GENERAL => {
                    if let Some(general) = &document.general {
                        Self::apply_general(
                            ctx,
                            site_id,
                            general,
                            actor_user_id,
                            ip_address,
                        )
                        .await?;
                    }
                }
                CATEGORY_PAGE_CATEGORIES => {
                    if let Some(page_categories) = &document.page_categories {
                        Self::apply_page_categories(
                            ctx,
                            site_id,
                            page_categories,
                            actor_user_id,
                            ip_address,
                        )
                        .await?;
                    }
                }
                CATEGORY_BANS => {
                    if let Some(bans) = &document.bans {
                        Self::apply_bans(ctx, site_id, bans, actor_user_id, ip_address)
                            .await?;
                    }
                }
                CATEGORY_ROLES => {
                    if let Some(roles) = &document.roles {
                        Self::apply_roles(ctx, site_id, roles, actor_user_id, ip_address)
                            .await?;
                    }
                }
                CATEGORY_FORUM_STRUCTURE => {
                    if let Some(forum_structure) = &document.forum_structure {
                        Self::apply_forum_structure(
                            ctx,
                            site_id,
                            forum_structure,
                            actor_user_id,
                            ip_address,
                        )
                        .await?;
                    }
                }
                CATEGORY_MEMBERSHIP => {
                    if let Some(membership) = &document.membership {
                        Self::apply_membership(
                            ctx,
                            site_id,
                            membership,
                            actor_user_id,
                            ip_address,
                        )
                        .await?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) async fn apply_general(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        general: &GeneralSettingsDocument,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_GENERAL,
                    None,
                    format!("failed to load site: {err}"),
                )
            })?;

        let body = UpdateSiteBody {
            name: Maybe::Set(general.name.clone()),
            tagline: Maybe::Set(general.tagline.clone()),
            description: Maybe::Set(general.description.clone()),
            locale: Maybe::Set(general.locale.clone()),
            access_policy: Maybe::Set(general.access_policy),
            default_page: Maybe::Set(general.default_page.clone()),
            welcome_page: Maybe::Set(general.welcome_page.clone()),
            top_bar_page: Maybe::Set(general.top_bar_page.clone()),
            side_bar_page: Maybe::Set(general.side_bar_page.clone()),
            preferred_domain: Maybe::Set(general.preferred_domain.clone()),
            layout: Maybe::Set(general.layout),
            license: Maybe::Set(general.license),
            forum_max_nest_level: Maybe::Set(general.forum_max_nest_level),
            favicon_source: Maybe::Set(general.favicon_source.clone()),
            ios_icon_source: Maybe::Set(general.ios_icon_source.clone()),
            windows_tile_source: Maybe::Set(general.windows_tile_source.clone()),
            google_analytics: Maybe::Set(
                crate::services::settings::UpdateGoogleAnalyticsSettings {
                    enabled: general.google_analytics.enabled,
                    profile: general.google_analytics.profile.clone().unwrap_or_default(),
                },
            ),
            toolbars: Maybe::Set(general.toolbars),
            membership: Maybe::Set(crate::services::settings::UpdateMembershipSettings {
                application_enabled: general.membership.application_enabled,
                password_enabled: general.membership.password_enabled,
                password: None,
                application_passcode: Maybe::Unset,
                application_decline_message: match &general
                    .membership
                    .application_decline_message
                {
                    Some(message) => Maybe::Set(Some(message.clone())),
                    None => Maybe::Unset,
                },
                minimum_age: Maybe::Set(general.membership.minimum_age),
                application_cooldown_days: Maybe::Set(
                    general.membership.application_cooldown_days,
                ),
                application_instructions: Maybe::Set(
                    general.membership.application_instructions.clone(),
                ),
                required_read_page: Maybe::Set(
                    general.membership.required_read_page.clone(),
                ),
            }),
            ban_search_enabled: Maybe::Set(general.ban_search_enabled),
            forum_enabled: Maybe::Set(general.forum_enabled),
            mailto_enabled: Maybe::Set(general.mailto_enabled),
            forum_signatures_enabled: Maybe::Set(general.forum_signatures_enabled),
            forum_allow_self_delete: Maybe::Set(general.forum_allow_self_delete),
            forum_necropost_threshold_days: Maybe::Set(
                general.forum_necropost_threshold_days,
            ),
            forum_necropost_block: Maybe::Set(general.forum_necropost_block),
            forum_collapsible_word_limit: Maybe::Set(
                general.forum_collapsible_word_limit,
            ),
            block_cross_site_includes: Maybe::Set(general.block_cross_site_includes),
            enable_legacy_includes: Maybe::Set(general.enable_legacy_includes),
            allow_ad_hoc_tags: Maybe::Set(general.allow_ad_hoc_tags),
            enable_section_editing: Maybe::Set(general.enable_section_editing),
            enable_append_editing: Maybe::Set(general.enable_append_editing),
            enable_data_forms: Maybe::Set(general.enable_data_forms),
            page_tags_help_copy: Maybe::Set(general.page_tags_help_copy.clone()),
            initial_score: Maybe::Set(general.initial_score),
            require_deletion_message: Maybe::Set(general.require_deletion_message),
            restrict_new_category_creation: Maybe::Set(
                general.restrict_new_category_creation,
            ),
            exclude_deleted_user_votes: Maybe::Set(general.exclude_deleted_user_votes),
            exclude_banned_user_votes: Maybe::Set(general.exclude_banned_user_votes),
            exclude_departed_user_votes: Maybe::Set(general.exclude_departed_user_votes),
            nice_score_easter_egg: Maybe::Set(general.nice_score_easter_egg),
            delete_fragments_with_parent: Maybe::Set(
                general.delete_fragments_with_parent,
            ),
            hide_individual_votes: Maybe::Set(general.hide_individual_votes),
            karma_enabled: Maybe::Set(general.karma_enabled),
            max_image_file_size_bytes: Maybe::Set(general.max_image_file_size_bytes),
            max_image_width: Maybe::Set(general.max_image_width),
            max_image_height: Maybe::Set(general.max_image_height),
            forum_summary_wrap_length: Maybe::Set(general.forum_summary_wrap_length),
            forum_post_wrap_length: Maybe::Set(general.forum_post_wrap_length),
            hide_score_before_vote: Maybe::Set(general.hide_score_before_vote),
            self_vote_blocked_values: Maybe::Set(
                general.self_vote_blocked_values.clone(),
            ),
            editor_layout: Maybe::Set(general.editor_layout.clone()),
            deny_empty_pages: Maybe::Set(general.deny_empty_pages),
            drafts_enabled: Maybe::Set(general.drafts_enabled),
            draft_expiry_days: Maybe::Set(general.draft_expiry_days),
            draft_require_discard_confirm: Maybe::Set(
                general.draft_require_discard_confirm,
            ),
            ..Default::default()
        };

        SiteService::update(
            ctx,
            Reference::Id(site_id),
            body,
            Some(site.settings_revision),
            actor_user_id,
            ip_address,
        )
        .await
        .map_err(|err| {
            ImportFailure::new(
                CATEGORY_GENERAL,
                Some("site_settings"),
                format!("failed to apply general settings: {err}"),
            )
        })?;

        Ok(())
    }

    pub(super) async fn apply_page_categories(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        categories: &[PageCategorySettingsDocument],
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        for category_doc in categories {
            let slug = category_doc.slug.trim();
            if slug.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_PAGE_CATEGORIES,
                    Some("slug"),
                    "page category slug cannot be empty",
                ));
            }

            let category = CategoryService::get_or_create(ctx, site_id, slug)
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_PAGE_CATEGORIES,
                        Some("slug"),
                        format!("failed to resolve category '{slug}': {err}"),
                    )
                })?;

            let template_page_id = match &category_doc.template_page {
                Some(template_slug) if !template_slug.is_empty() => {
                    let page = Page::find()
                        .filter(
                            Condition::all()
                                .add(
                                    crate::models::page::Column::SiteId.eq(site_id),
                                )
                                .add(
                                    crate::models::page::Column::Slug.eq(template_slug.as_str()),
                                )
                                .add(crate::models::page::Column::DeletedAt.is_null()),
                        )
                        .one(ctx.transaction())
                        .await
                        .map_err(|err| {
                            ImportFailure::new(
                                CATEGORY_PAGE_CATEGORIES,
                                Some("template_page"),
                                format!(
                                    "failed to resolve template page '{template_slug}' for category '{slug}': {err}"
                                ),
                            )
                        })?;
                    let page = page.ok_or_else(|| {
                        ImportFailure::new(
                            CATEGORY_PAGE_CATEGORIES,
                            Some("template_page"),
                            format!(
                                "template page '{template_slug}' for category '{slug}' was not found"
                            ),
                        )
                    })?;
                    Some(page.page_id)
                }
                _ => None,
            };

            let theme = match &category_doc.theme {
                Some(theme) => {
                    theme.validate().map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_PAGE_CATEGORIES,
                            Some("theme"),
                            format!("invalid theme for category '{slug}': {err}"),
                        )
                    })?;
                    Maybe::Set(theme.clone())
                }
                None => Maybe::Unset,
            };

            let body = UpdateCategoryBody {
                top_bar_page: Maybe::Set(category_doc.top_bar_page.clone()),
                side_bar_page: Maybe::Set(category_doc.side_bar_page.clone()),
                template_page_id: Maybe::Set(template_page_id),
                license: Maybe::Set(category_doc.license.clone()),
                license_other: Maybe::Set(category_doc.license_other.clone()),
                rating_enabled: Maybe::Set(category_doc.rating_enabled),
                rating_permission: Maybe::Set(category_doc.rating_permission),
                rating_visibility: Maybe::Set(category_doc.rating_visibility),
                rating_type: Maybe::Set(category_doc.rating_type),
                rating_hide_duration_seconds: Maybe::Set(
                    category_doc.rating_hide_duration_seconds,
                ),
                hide_score_before_vote: Maybe::Set(category_doc.hide_score_before_vote),
                self_vote_blocked_values: Maybe::Set(
                    category_doc.self_vote_blocked_values.clone(),
                ),
                per_page_discussion: Maybe::Set(category_doc.per_page_discussion),
                theme,
                autonumber_enabled: Maybe::Set(category_doc.autonumber_enabled),
                is_theme_category: Maybe::Unset,
                pull_requests_enabled: Maybe::Set(category_doc.pull_requests_enabled),
            };

            CategoryService::update(
                ctx,
                site_id,
                Reference::Id(category.category_id),
                body,
                Some(category.settings_revision),
                actor_user_id,
                ip_address,
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_PAGE_CATEGORIES,
                    Some("category"),
                    format!("failed to apply category '{slug}': {err}"),
                )
            })?;
        }

        Ok(())
    }

    pub(super) async fn apply_bans(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        bans: &[BanSettingsDocument],
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        let mut seen_slugs = BTreeSet::new();
        for (index, ban) in bans.iter().enumerate() {
            let slug = ban.user_slug.trim();
            if slug.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!("ban record {index}: user_slug cannot be empty"),
                ));
            }
            if !seen_slugs.insert(slug.to_string()) {
                return Err(ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!("ban record {index}: duplicate user_slug '{slug}'"),
                ));
            }

            let user = UserService::get(
                ctx,
                Reference::Slug(std::borrow::Cow::Borrowed(slug)),
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!("ban record {index}: failed to resolve user '{slug}': {err}"),
                )
            })?;

            let user_id = user.user_id();
            if user_id == 0 {
                return Err(ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!(
                        "ban record {index}: user '{slug}' is not a valid ban target"
                    ),
                ));
            }

            let target_is_active = match &user {
                crate::services::user::User::Wikijump(user) => user.deleted_at.is_none(),
                crate::services::user::User::Wikidot(user) => !user.is_deleted,
            };
            if !target_is_active {
                return Err(ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!("ban record {index}: user '{slug}' is not an active user"),
                ));
            }

            let metadata = SiteBanData {
                banned_until: ban.banned_until,
                public_reason: ban.public_reason.clone(),
                private_reason: ban.private_reason.clone(),
                age_requirement_ban: false,
            };

            RelationService::create_site_ban(
                ctx,
                CreateSiteBan {
                    site_id,
                    user_id,
                    metadata,
                    created_by: actor_user_id,
                },
                ip_address,
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!(
                        "ban record {index}: failed to apply ban for user '{slug}': {err}"
                    ),
                )
            })?;
        }

        Ok(())
    }
}
