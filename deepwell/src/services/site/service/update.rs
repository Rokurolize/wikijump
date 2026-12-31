/*
 * services/site/service/update.rs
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

use super::super::structs::UpdateSiteBody;
use super::SiteService;
use super::validation::{
    SiteIconSourceKind, is_reserved_platform_hostname_slug,
    is_reserved_platform_site_slug, normalize_page_tags_help_copy,
    validate_settings_page, validate_site_icon_source, validate_site_slug,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::site::{self, Entity as Site, Model as SiteModel};
use crate::services::ServiceContext;
use crate::services::alias::CreateAlias;
use crate::services::audit::{AuditEvent, AuditService, SiteFields};
use crate::services::domain::{DEFAULT_SITE_SLUG, DomainService, canonicalize_domain};
use crate::services::user::UpdateUserBody;
use crate::services::{
    AliasService, MembershipService, OutdateService, PasswordService, RelationService,
    UserService,
};
use crate::types::AliasType;
use crate::types::{Maybe, Reference, RerenderDepth};
use crate::utils::now;
use crate::utils::validate_wikidot_site_language;
use ftml::layout::Layout;
use sea_orm::{ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, Set};
use std::net::IpAddr;
use std::str::FromStr;
use wikidot_normalize::normalize;

impl SiteService {
    pub async fn update(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
        mut input: UpdateSiteBody,
        expected_settings_revision: Option<i64>,
        updating_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<SiteModel> {
        let txn = ctx.transaction();

        if let Maybe::Set(slug) = &mut input.slug {
            normalize(slug);
        }

        let site = Self::get_for_update(ctx, reference)
            .await
            .or_raise(|| Error::new("failed to update site data", ErrorType::Site))?;

        if let Some(expected) = expected_settings_revision
            && expected != site.settings_revision
        {
            bail!(Error::new(
                format!(
                    "site settings changed since revision {expected}; current revision is {}",
                    site.settings_revision,
                ),
                ErrorType::BadRequest,
            ));
        }

        if let Maybe::Set(upgrade) = &input.educational_upgrade {
            if site.master_admin_user_id != Some(updating_user_id) {
                bail!(Error::new(
                    "only the site's Master Administrator can apply the educational upgrade",
                    ErrorType::PermissionDenied,
                ));
            }
            if site.educational {
                bail!(Error::new(
                    "site already has educational status",
                    ErrorType::BadRequest,
                ));
            }
            if upgrade.organization.trim().is_empty() || upgrade.purpose.trim().is_empty()
            {
                bail!(Error::new(
                    "educational upgrade requires organization and purpose",
                    ErrorType::BadRequest,
                ));
            }
        }

        if let Maybe::Set(analytics) = &input.google_analytics {
            analytics.validate()?;
        }
        let (
            membership_password_hash,
            membership_application_passcode,
            membership_application_decline_message,
            membership_minimum_age,
            membership_application_cooldown_days,
            membership_application_instructions,
            membership_required_read_page,
        ) = match &input.membership {
            Maybe::Set(membership) => {
                if membership.password_enabled
                    && membership.password.is_none()
                    && site.membership_password_hash.is_none()
                {
                    bail!(Error::new(
                        "membership password must be configured before password membership is enabled",
                        ErrorType::BadRequest,
                    ));
                }
                let password_hash = membership
                    .password
                    .as_deref()
                    .map(PasswordService::new_hash)
                    .transpose()?;
                let application_passcode = match &membership.application_passcode {
                    Maybe::Set(passcode) => {
                        Maybe::Set(MembershipService::validate_application_passcode(
                            passcode.as_deref(),
                        )?)
                    }
                    Maybe::Unset => Maybe::Unset,
                };
                let application_decline_message =
                    match &membership.application_decline_message {
                        Maybe::Set(message) => Maybe::Set(
                            MembershipService::validate_application_decline_message(
                                message.as_deref(),
                            )?,
                        ),
                        Maybe::Unset => Maybe::Unset,
                    };
                let minimum_age = match membership.minimum_age {
                    Maybe::Set(age) => {
                        Maybe::Set(MembershipService::validate_minimum_age(age)?)
                    }
                    Maybe::Unset => Maybe::Unset,
                };
                let application_cooldown_days = match membership.application_cooldown_days
                {
                    Maybe::Set(days) => Maybe::Set(
                        MembershipService::validate_application_cooldown_days(days)?,
                    ),
                    Maybe::Unset => Maybe::Unset,
                };
                let application_instructions = match &membership.application_instructions
                {
                    Maybe::Set(instructions) => {
                        Maybe::Set(MembershipService::validate_application_instructions(
                            instructions.as_deref(),
                        )?)
                    }
                    Maybe::Unset => Maybe::Unset,
                };
                let required_read_page = match &membership.required_read_page {
                    Maybe::Set(slug) => Maybe::Set(
                        MembershipService::validate_required_read_page(slug.as_deref())?,
                    ),
                    Maybe::Unset => Maybe::Unset,
                };
                (
                    password_hash,
                    application_passcode,
                    application_decline_message,
                    minimum_age,
                    application_cooldown_days,
                    application_instructions,
                    required_read_page,
                )
            }
            Maybe::Unset => (
                None,
                Maybe::Unset,
                Maybe::Unset,
                Maybe::Unset,
                Maybe::Unset,
                Maybe::Unset,
                Maybe::Unset,
            ),
        };
        if let Maybe::Set(page_slug) = &input.default_page
            && page_slug != &site.default_page
        {
            validate_settings_page(ctx, site.site_id, page_slug, "default page").await?;
        }
        if let Maybe::Set(page_slug) = &input.welcome_page
            && page_slug != &site.welcome_page
        {
            validate_settings_page(ctx, site.site_id, page_slug, "welcome page").await?;
        }

        let icon_site_slug = match &input.slug {
            Maybe::Set(slug) => slug.as_str(),
            Maybe::Unset => site.slug.as_str(),
        };
        if let Maybe::Set(source) = &input.favicon_source {
            validate_site_icon_source(
                icon_site_slug,
                site.from_wikidot,
                source,
                SiteIconSourceKind::Favicon,
            )?;
        }
        if let Maybe::Set(source) = &input.ios_icon_source {
            validate_site_icon_source(
                icon_site_slug,
                site.from_wikidot,
                source,
                SiteIconSourceKind::Ios,
            )?;
        }
        if let Maybe::Set(source) = &input.windows_tile_source {
            validate_site_icon_source(
                icon_site_slug,
                site.from_wikidot,
                source,
                SiteIconSourceKind::Windows,
            )?;
        }

        if let Maybe::Set(max_nest_level) = input.forum_max_nest_level
            && !(0..=10).contains(&max_nest_level)
        {
            bail!(Error::new(
                format!(
                    "forum max_nest_level must be between 0 and 10, got {max_nest_level}"
                ),
                ErrorType::BadRequest,
            ));
        }

        let top_bar_changed = input
            .top_bar_page
            .to_option()
            .is_some_and(|value| value != &site.top_bar_page);
        let side_bar_changed = input
            .side_bar_page
            .to_option()
            .is_some_and(|value| value != &site.side_bar_page);

        let mut model = site::ActiveModel {
            site_id: Set(site.site_id),
            ..Default::default()
        };

        let make_error = || {
            Error::new(
                format!(
                    "failed to update site ID {}, changed by user ID {}",
                    site.site_id, updating_user_id,
                ),
                ErrorType::Site,
            )
        };

        {
            let mut previous_fields = SiteFields::default();
            let mut changed_fields = SiteFields::default();

            macro_rules! add_changed_field {
                ($field:ident) => {{
                    if let Maybe::Set(value) = &input.$field {
                        previous_fields.$field = Maybe::Set(&site.$field);
                        changed_fields.$field = Maybe::Set(value);
                    }
                }};
                (ref $field:ident) => {{
                    if let Maybe::Set(value) = &input.$field {
                        previous_fields.$field = Maybe::Set(site.$field.as_deref());
                        changed_fields.$field = Maybe::Set(value.as_deref());
                    }
                }};
                (move $field:ident) => {{
                    if let Maybe::Set(value) = input.$field {
                        previous_fields.$field = Maybe::Set(site.$field);
                        changed_fields.$field = Maybe::Set(value);
                    }
                }};
            }

            add_changed_field!(name);
            add_changed_field!(slug);
            add_changed_field!(tagline);
            add_changed_field!(description);
            add_changed_field!(move license);
            add_changed_field!(locale);
            add_changed_field!(move access_policy);
            add_changed_field!(default_page);
            add_changed_field!(welcome_page);
            add_changed_field!(top_bar_page);
            add_changed_field!(side_bar_page);
            add_changed_field!(ref preferred_domain);
            add_changed_field!(ref favicon_source);
            add_changed_field!(ref ios_icon_source);
            add_changed_field!(ref windows_tile_source);

            if let Maybe::Set(analytics) = &input.google_analytics {
                previous_fields.google_analytics_enabled =
                    Maybe::Set(site.google_analytics_enabled);
                previous_fields.google_analytics_profile =
                    Maybe::Set(site.google_analytics_profile.as_deref());
                changed_fields.google_analytics_enabled = Maybe::Set(analytics.enabled);
                changed_fields.google_analytics_profile =
                    Maybe::Set(analytics.validated_profile()?);
            }
            if let Maybe::Set(toolbars) = input.toolbars {
                previous_fields.show_top_toolbar = Maybe::Set(site.show_top_toolbar);
                previous_fields.show_bottom_toolbar =
                    Maybe::Set(site.show_bottom_toolbar);
                previous_fields.promote_on_other_sites =
                    Maybe::Set(site.promote_on_other_sites);
                changed_fields.show_top_toolbar = Maybe::Set(toolbars.top);
                changed_fields.show_bottom_toolbar = Maybe::Set(toolbars.bottom);
                changed_fields.promote_on_other_sites = Maybe::Set(toolbars.promote);
            }
            if let Maybe::Set(membership) = &input.membership {
                previous_fields.membership_by_application =
                    Maybe::Set(site.membership_by_application);
                previous_fields.membership_by_password =
                    Maybe::Set(site.membership_by_password);
                previous_fields.membership_password_configured =
                    Maybe::Set(site.membership_password_hash.is_some());
                changed_fields.membership_by_application =
                    Maybe::Set(membership.application_enabled);
                changed_fields.membership_by_password =
                    Maybe::Set(membership.password_enabled);
                changed_fields.membership_password_configured = Maybe::Set(
                    membership.password.is_some()
                        || site.membership_password_hash.is_some(),
                );
                if let Maybe::Set(passcode) = &membership_application_passcode {
                    previous_fields.membership_application_passcode_configured =
                        Maybe::Set(site.membership_application_passcode.is_some());
                    changed_fields.membership_application_passcode_configured =
                        Maybe::Set(passcode.is_some());
                }
                if let Maybe::Set(decline_message) =
                    &membership_application_decline_message
                {
                    previous_fields.membership_application_decline_message = Maybe::Set(
                        site.membership_application_decline_message.as_deref(),
                    );
                    changed_fields.membership_application_decline_message =
                        Maybe::Set(decline_message.as_deref());
                }
                if let Maybe::Set(minimum_age) = membership_minimum_age {
                    previous_fields.membership_minimum_age =
                        Maybe::Set(site.membership_minimum_age);
                    changed_fields.membership_minimum_age = Maybe::Set(minimum_age);
                }
                if let Maybe::Set(cooldown_days) = membership_application_cooldown_days {
                    previous_fields.membership_application_cooldown_days =
                        Maybe::Set(site.membership_application_cooldown_days);
                    changed_fields.membership_application_cooldown_days =
                        Maybe::Set(cooldown_days);
                }
                if let Maybe::Set(instructions) = &membership_application_instructions {
                    previous_fields.membership_application_instructions =
                        Maybe::Set(site.membership_application_instructions.as_deref());
                    changed_fields.membership_application_instructions =
                        Maybe::Set(instructions.as_deref());
                }
                if let Maybe::Set(required_page) = &membership_required_read_page {
                    previous_fields.membership_required_read_page =
                        Maybe::Set(site.membership_required_read_page.as_deref());
                    changed_fields.membership_required_read_page =
                        Maybe::Set(required_page.as_deref());
                }
            }

            if let Maybe::Set(value) = input.ban_search_enabled {
                previous_fields.ban_search_enabled = Maybe::Set(site.ban_search_enabled);
                changed_fields.ban_search_enabled = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.forum_enabled {
                previous_fields.forum_enabled = Maybe::Set(site.forum_enabled);
                changed_fields.forum_enabled = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.block_cross_site_includes {
                previous_fields.block_cross_site_includes =
                    Maybe::Set(site.block_cross_site_includes);
                changed_fields.block_cross_site_includes = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.enable_legacy_includes {
                previous_fields.enable_legacy_includes =
                    Maybe::Set(site.enable_legacy_includes);
                changed_fields.enable_legacy_includes = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.allow_ad_hoc_tags {
                previous_fields.allow_ad_hoc_tags = Maybe::Set(site.allow_ad_hoc_tags);
                changed_fields.allow_ad_hoc_tags = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.require_deletion_message {
                previous_fields.require_deletion_message =
                    Maybe::Set(site.require_deletion_message);
                changed_fields.require_deletion_message = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.restrict_new_category_creation {
                previous_fields.restrict_new_category_creation =
                    Maybe::Set(site.restrict_new_category_creation);
                changed_fields.restrict_new_category_creation = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.enable_section_editing {
                previous_fields.enable_section_editing =
                    Maybe::Set(site.enable_section_editing);
                changed_fields.enable_section_editing = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.enable_append_editing {
                previous_fields.enable_append_editing =
                    Maybe::Set(site.enable_append_editing);
                changed_fields.enable_append_editing = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.enable_data_forms {
                previous_fields.enable_data_forms = Maybe::Set(site.enable_data_forms);
                changed_fields.enable_data_forms = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.custom_js_enabled {
                previous_fields.custom_js_enabled = Maybe::Set(site.custom_js_enabled);
                changed_fields.custom_js_enabled = Maybe::Set(value);
            }
            if let Maybe::Set(ref value) = input.custom_js {
                if let Some(script) = value.as_deref() {
                    crate::services::settings::validate_site_custom_js(script)
                        .or_raise(make_error)?;
                }
                previous_fields.custom_js = Maybe::Set(site.custom_js.as_deref());
                changed_fields.custom_js = Maybe::Set(value.as_deref());
            }
            if let Maybe::Set(ref value) = input.page_tags_help_copy {
                let normalized = normalize_page_tags_help_copy(value.as_deref())?;
                previous_fields.page_tags_help_copy =
                    Maybe::Set(site.page_tags_help_copy.clone());
                changed_fields.page_tags_help_copy = Maybe::Set(normalized);
            }
            if let Maybe::Set(value) = input.hide_individual_votes {
                previous_fields.hide_individual_votes =
                    Maybe::Set(site.hide_individual_votes);
                changed_fields.hide_individual_votes = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.karma_enabled {
                previous_fields.karma_enabled = Maybe::Set(site.karma_enabled);
                changed_fields.karma_enabled = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.max_image_file_size_bytes {
                previous_fields.max_image_file_size_bytes =
                    Maybe::Set(site.max_image_file_size_bytes);
                changed_fields.max_image_file_size_bytes = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.max_image_width {
                previous_fields.max_image_width = Maybe::Set(site.max_image_width);
                changed_fields.max_image_width = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.max_image_height {
                previous_fields.max_image_height = Maybe::Set(site.max_image_height);
                changed_fields.max_image_height = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.forum_summary_wrap_length {
                let validated =
                    crate::services::render::forum_wrapping::validate_forum_wrap_length(
                        "forum_summary_wrap_length",
                        value,
                    )?;
                previous_fields.forum_summary_wrap_length =
                    Maybe::Set(site.forum_summary_wrap_length);
                changed_fields.forum_summary_wrap_length = Maybe::Set(validated);
            }
            if let Maybe::Set(value) = input.forum_post_wrap_length {
                let validated =
                    crate::services::render::forum_wrapping::validate_forum_wrap_length(
                        "forum_post_wrap_length",
                        value,
                    )?;
                previous_fields.forum_post_wrap_length =
                    Maybe::Set(site.forum_post_wrap_length);
                changed_fields.forum_post_wrap_length = Maybe::Set(validated);
            }
            if let Maybe::Set(value) = input.hide_score_before_vote {
                previous_fields.hide_score_before_vote =
                    Maybe::Set(site.hide_score_before_vote);
                changed_fields.hide_score_before_vote = Maybe::Set(value);
            }
            if let Maybe::Set(value) = &input.self_vote_blocked_values {
                let validated =
                    crate::services::vote::validate_self_vote_blocked_values(value)?;
                previous_fields.self_vote_blocked_values =
                    Maybe::Set(site.self_vote_blocked_values.clone());
                changed_fields.self_vote_blocked_values = Maybe::Set(validated);
            }
            if let Maybe::Set(value) = &input.editor_layout {
                if let Some(config) = value {
                    config.validate()?;
                }
                previous_fields.editor_layout_configured =
                    Maybe::Set(site.editor_layout.is_some());
                changed_fields.editor_layout_configured = Maybe::Set(value.is_some());
            }

            if let Maybe::Set(value) = input.mailto_enabled {
                previous_fields.mailto_enabled = Maybe::Set(site.mailto_enabled);
                changed_fields.mailto_enabled = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.forum_signatures_enabled {
                previous_fields.forum_signatures_enabled =
                    Maybe::Set(site.forum_signatures_enabled);
                changed_fields.forum_signatures_enabled = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.initial_score {
                previous_fields.initial_score = Maybe::Set(site.initial_score);
                changed_fields.initial_score = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.exclude_deleted_user_votes {
                previous_fields.exclude_deleted_user_votes =
                    Maybe::Set(site.exclude_deleted_user_votes);
                changed_fields.exclude_deleted_user_votes = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.exclude_banned_user_votes {
                previous_fields.exclude_banned_user_votes =
                    Maybe::Set(site.exclude_banned_user_votes);
                changed_fields.exclude_banned_user_votes = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.exclude_departed_user_votes {
                previous_fields.exclude_departed_user_votes =
                    Maybe::Set(site.exclude_departed_user_votes);
                changed_fields.exclude_departed_user_votes = Maybe::Set(value);
            }
            if let Maybe::Set(value) = input.nice_score_easter_egg {
                previous_fields.nice_score_easter_egg =
                    Maybe::Set(site.nice_score_easter_egg);
                changed_fields.nice_score_easter_egg = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.delete_fragments_with_parent {
                previous_fields.delete_fragments_with_parent =
                    Maybe::Set(site.delete_fragments_with_parent);
                changed_fields.delete_fragments_with_parent = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.forum_allow_self_delete {
                previous_fields.forum_allow_self_delete =
                    Maybe::Set(site.forum_allow_self_delete);
                changed_fields.forum_allow_self_delete = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.forum_necropost_threshold_days {
                previous_fields.forum_necropost_threshold_days =
                    Maybe::Set(site.forum_necropost_threshold_days);
                changed_fields.forum_necropost_threshold_days = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.forum_necropost_block {
                previous_fields.forum_necropost_block =
                    Maybe::Set(site.forum_necropost_block);
                changed_fields.forum_necropost_block = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.forum_collapsible_word_limit {
                previous_fields.forum_collapsible_word_limit =
                    Maybe::Set(site.forum_collapsible_word_limit);
                changed_fields.forum_collapsible_word_limit = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.deny_empty_pages {
                previous_fields.deny_empty_pages = Maybe::Set(site.deny_empty_pages);
                changed_fields.deny_empty_pages = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.drafts_enabled {
                previous_fields.drafts_enabled = Maybe::Set(site.drafts_enabled);
                changed_fields.drafts_enabled = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.draft_expiry_days {
                previous_fields.draft_expiry_days = Maybe::Set(site.draft_expiry_days);
                changed_fields.draft_expiry_days = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.draft_require_discard_confirm {
                previous_fields.draft_require_discard_confirm =
                    Maybe::Set(site.draft_require_discard_confirm);
                changed_fields.draft_require_discard_confirm = Maybe::Set(value);
            }

            if let Maybe::Set(value) = input.forum_max_nest_level {
                previous_fields.forum_max_nest_level =
                    Maybe::Set(site.forum_max_nest_level);
                changed_fields.forum_max_nest_level = Maybe::Set(value);
            }

            if matches!(&input.educational_upgrade, Maybe::Set(_)) {
                previous_fields.educational = Maybe::Set(site.educational);
                changed_fields.educational = Maybe::Set(true);
            }

            if let Maybe::Set(layout) = input.layout {
                let old_layout = site.layout.as_ref().map(|value| {
                    Layout::from_str(value)
                        .expect("Invalid layout value found in database")
                });
                previous_fields.layout = Maybe::Set(old_layout);
                changed_fields.layout = Maybe::Set(layout);
            }

            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::SiteUpdate {
                    site_id: site.site_id,
                    user_id: updating_user_id,
                    previous_fields,
                    changed_fields,
                },
            )
            .await?;
        }

        let mut site_user_body = UpdateUserBody::default();

        if let Maybe::Set(name) = input.name {
            model.name = Set(name);
        }

        if let Maybe::Set(new_slug) = input.slug
            && new_slug != site.slug
        {
            Self::update_slug(ctx, &site, &new_slug, updating_user_id, ip_address)
                .await
                .or_raise(make_error)?;

            site_user_body.name = Maybe::Set(format!("site:{new_slug}"));
            model.slug = Set(new_slug);
        }

        if let Maybe::Set(tagline) = input.tagline {
            model.tagline = Set(tagline);
        }

        if let Maybe::Set(description) = input.description {
            model.description = Set(description.clone());
            site_user_body.biography = Maybe::Set(Some(description))
        }

        if let Maybe::Set(locale) = input.locale {
            validate_wikidot_site_language(&locale)?;
            model.locale = Set(locale.clone());
            site_user_body.locales = Maybe::Set(vec![locale]);
        }

        if let Maybe::Set(access_policy) = input.access_policy {
            model.access_policy = Set(access_policy);
        }

        if let Maybe::Set(default_page) = input.default_page {
            model.default_page = Set(default_page);
        }

        if let Maybe::Set(welcome_page) = input.welcome_page {
            model.welcome_page = Set(welcome_page);
        }

        if let Maybe::Set(top_bar_page) = input.top_bar_page {
            model.top_bar_page = Set(top_bar_page);
        }

        if let Maybe::Set(side_bar_page) = input.side_bar_page {
            model.side_bar_page = Set(side_bar_page);
        }

        if let Maybe::Set(analytics) = input.google_analytics {
            model.google_analytics_enabled = Set(analytics.enabled);
            model.google_analytics_profile =
                Set(analytics.validated_profile()?.map(ToOwned::to_owned));
        }

        if let Maybe::Set(toolbars) = input.toolbars {
            model.show_top_toolbar = Set(toolbars.top);
            model.show_bottom_toolbar = Set(toolbars.bottom);
            model.promote_on_other_sites = Set(toolbars.promote);
        }

        if let Maybe::Set(membership) = input.membership {
            model.membership_by_application = Set(membership.application_enabled);
            model.membership_by_password = Set(membership.password_enabled);
            if let Some(password_hash) = membership_password_hash {
                model.membership_password_hash = Set(Some(password_hash));
            }
            if let Maybe::Set(passcode) = membership_application_passcode {
                model.membership_application_passcode = Set(passcode);
            }
            if let Maybe::Set(decline_message) = membership_application_decline_message {
                model.membership_application_decline_message = Set(decline_message);
            }
            if let Maybe::Set(minimum_age) = membership_minimum_age {
                model.membership_minimum_age = Set(minimum_age);
            }
            if let Maybe::Set(cooldown_days) = membership_application_cooldown_days {
                model.membership_application_cooldown_days = Set(cooldown_days);
            }
            if let Maybe::Set(instructions) = membership_application_instructions {
                model.membership_application_instructions = Set(instructions);
            }
            if let Maybe::Set(required_page) = membership_required_read_page {
                model.membership_required_read_page = Set(required_page);
            }
        }

        let preferred_domain_changed = matches!(&input.preferred_domain, Maybe::Set(_));

        if let Maybe::Set(preferred_domain) = input.preferred_domain {
            let preferred_domain =
                preferred_domain.map(|domain| canonicalize_domain(&domain));

            if site.slug == DEFAULT_SITE_SLUG && preferred_domain.is_some() {
                error!("Cannot set a preferred domain for the default site");
                bail!(Error::new(
                    "cannot set a preferred domain for the default site",
                    ErrorType::BadRequest
                ));
            }

            if let Some(domain) = &preferred_domain {
                match DomainService::site_from_custom_domain_optional(ctx, domain)
                    .await
                    .or_raise(make_error)?
                {
                    Some(found_site) if found_site.site_id == site.site_id => (),
                    Some(found_site) => {
                        error!(
                            "Attempting to set preferred domain for site ID {} '{}' to '{}', but the custom domain belongs to site ID {} '{}'!",
                            site.site_id,
                            site.slug,
                            domain,
                            found_site.site_id,
                            found_site.slug,
                        );
                        bail!(Error::new(
                            format!(
                                "cannot set preferred domain for site '{}' (ID {}) to '{}', because the custom domain belongs to site '{}' (ID {})",
                                site.slug,
                                site.site_id,
                                domain,
                                found_site.slug,
                                found_site.site_id,
                            ),
                            ErrorType::CustomDomainWrongSite,
                        ));
                    }
                    None => {
                        error!(
                            "Attempting to set preferred domain to '{domain}', but this is not a known custom domain!"
                        );
                        bail!(Error::new(
                            format!(
                                "cannot set preferred domain for site '{}' (ID {}) to '{}', because this is not a known custom domain",
                                site.slug, site.site_id, domain,
                            ),
                            ErrorType::CustomDomainNotFound,
                        ));
                    }
                }
            }

            model.preferred_domain = Set(preferred_domain);
        }

        if let Maybe::Set(layout) = input.layout {
            model.layout = Set(layout.map(|l| str!(l.value())));
        }

        if let Maybe::Set(license) = input.license {
            model.license = Set(license);
        }

        if let Maybe::Set(ban_search_enabled) = input.ban_search_enabled {
            model.ban_search_enabled = Set(ban_search_enabled);
        }

        if let Maybe::Set(forum_enabled) = input.forum_enabled {
            model.forum_enabled = Set(forum_enabled);
        }
        if let Maybe::Set(block_cross_site_includes) = input.block_cross_site_includes {
            model.block_cross_site_includes = Set(block_cross_site_includes);
        }
        if let Maybe::Set(enable_legacy_includes) = input.enable_legacy_includes {
            model.enable_legacy_includes = Set(enable_legacy_includes);
        }
        if let Maybe::Set(allow_ad_hoc_tags) = input.allow_ad_hoc_tags {
            model.allow_ad_hoc_tags = Set(allow_ad_hoc_tags);
        }
        if let Maybe::Set(require_deletion_message) = input.require_deletion_message {
            model.require_deletion_message = Set(require_deletion_message);
        }
        if let Maybe::Set(restrict_new_category_creation) =
            input.restrict_new_category_creation
        {
            model.restrict_new_category_creation = Set(restrict_new_category_creation);
        }
        if let Maybe::Set(enable_section_editing) = input.enable_section_editing {
            model.enable_section_editing = Set(enable_section_editing);
        }
        if let Maybe::Set(enable_append_editing) = input.enable_append_editing {
            model.enable_append_editing = Set(enable_append_editing);
        }
        if let Maybe::Set(enable_data_forms) = input.enable_data_forms {
            model.enable_data_forms = Set(enable_data_forms);
        }
        if let Maybe::Set(custom_js_enabled) = input.custom_js_enabled {
            model.custom_js_enabled = Set(custom_js_enabled);
        }
        if let Maybe::Set(custom_js) = input.custom_js {
            model.custom_js = Set(custom_js);
        }
        if let Maybe::Set(page_tags_help_copy) = input.page_tags_help_copy {
            let normalized =
                normalize_page_tags_help_copy(page_tags_help_copy.as_deref())?;
            model.page_tags_help_copy = Set(normalized);
        }
        if let Maybe::Set(hide_individual_votes) = input.hide_individual_votes {
            model.hide_individual_votes = Set(hide_individual_votes);
        }
        if let Maybe::Set(karma_enabled) = input.karma_enabled {
            model.karma_enabled = Set(karma_enabled);
        }
        if let Maybe::Set(max_image_file_size_bytes) = input.max_image_file_size_bytes {
            model.max_image_file_size_bytes = Set(max_image_file_size_bytes);
        }
        if let Maybe::Set(max_image_width) = input.max_image_width {
            model.max_image_width = Set(max_image_width);
        }
        if let Maybe::Set(max_image_height) = input.max_image_height {
            model.max_image_height = Set(max_image_height);
        }
        if let Maybe::Set(forum_summary_wrap_length) = input.forum_summary_wrap_length {
            let validated =
                crate::services::render::forum_wrapping::validate_forum_wrap_length(
                    "forum_summary_wrap_length",
                    forum_summary_wrap_length,
                )?;
            model.forum_summary_wrap_length = Set(validated);
        }
        if let Maybe::Set(forum_post_wrap_length) = input.forum_post_wrap_length {
            let validated =
                crate::services::render::forum_wrapping::validate_forum_wrap_length(
                    "forum_post_wrap_length",
                    forum_post_wrap_length,
                )?;
            model.forum_post_wrap_length = Set(validated);
        }
        if let Maybe::Set(hide_score_before_vote) = input.hide_score_before_vote {
            model.hide_score_before_vote = Set(hide_score_before_vote);
        }
        if let Maybe::Set(self_vote_blocked_values) = input.self_vote_blocked_values {
            let validated = crate::services::vote::validate_self_vote_blocked_values(
                &self_vote_blocked_values,
            )?;
            model.self_vote_blocked_values = Set(validated);
        }
        if let Maybe::Set(editor_layout) = input.editor_layout {
            let stored = match editor_layout {
                Some(config) => Some(config.to_json()?),
                None => None,
            };
            model.editor_layout = Set(stored);
        }

        if let Maybe::Set(mailto_enabled) = input.mailto_enabled {
            model.mailto_enabled = Set(mailto_enabled);
        }

        if let Maybe::Set(forum_signatures_enabled) = input.forum_signatures_enabled {
            model.forum_signatures_enabled = Set(forum_signatures_enabled);
        }

        if let Maybe::Set(initial_score) = input.initial_score {
            model.initial_score = Set(initial_score);
        }
        if let Maybe::Set(exclude_deleted_user_votes) = input.exclude_deleted_user_votes {
            model.exclude_deleted_user_votes = Set(exclude_deleted_user_votes);
        }
        if let Maybe::Set(exclude_banned_user_votes) = input.exclude_banned_user_votes {
            model.exclude_banned_user_votes = Set(exclude_banned_user_votes);
        }
        if let Maybe::Set(exclude_departed_user_votes) = input.exclude_departed_user_votes
        {
            model.exclude_departed_user_votes = Set(exclude_departed_user_votes);
        }
        if let Maybe::Set(nice_score_easter_egg) = input.nice_score_easter_egg {
            model.nice_score_easter_egg = Set(nice_score_easter_egg);
        }

        if let Maybe::Set(delete_fragments_with_parent) =
            input.delete_fragments_with_parent
        {
            model.delete_fragments_with_parent = Set(delete_fragments_with_parent);
        }

        if let Maybe::Set(forum_allow_self_delete) = input.forum_allow_self_delete {
            model.forum_allow_self_delete = Set(forum_allow_self_delete);
        }

        if let Maybe::Set(forum_necropost_threshold_days) =
            input.forum_necropost_threshold_days
        {
            if let Some(days) = forum_necropost_threshold_days
                && days <= 0
            {
                bail!(Error::new(
                    "forum_necropost_threshold_days must be greater than zero",
                    ErrorType::BadRequest,
                ));
            }
            model.forum_necropost_threshold_days = Set(forum_necropost_threshold_days);
        }

        if let Maybe::Set(forum_necropost_block) = input.forum_necropost_block {
            model.forum_necropost_block = Set(forum_necropost_block);
        }

        if let Maybe::Set(forum_collapsible_word_limit) =
            input.forum_collapsible_word_limit
        {
            if let Some(limit) = forum_collapsible_word_limit
                && limit <= 0
            {
                bail!(Error::new(
                    "forum_collapsible_word_limit must be greater than zero",
                    ErrorType::BadRequest,
                ));
            }
            model.forum_collapsible_word_limit = Set(forum_collapsible_word_limit);
        }

        if let Maybe::Set(deny_empty_pages) = input.deny_empty_pages {
            model.deny_empty_pages = Set(deny_empty_pages);
        }

        if let Maybe::Set(drafts_enabled) = input.drafts_enabled {
            model.drafts_enabled = Set(drafts_enabled);
        }

        if let Maybe::Set(draft_expiry_days) = input.draft_expiry_days {
            if let Some(days) = draft_expiry_days
                && days <= 0
            {
                bail!(Error::new(
                    "draft_expiry_days must be greater than zero",
                    ErrorType::BadRequest,
                ));
            }
            model.draft_expiry_days = Set(draft_expiry_days);
        }

        if let Maybe::Set(draft_require_discard_confirm) =
            input.draft_require_discard_confirm
        {
            model.draft_require_discard_confirm = Set(draft_require_discard_confirm);
        }

        if let Maybe::Set(forum_max_nest_level) = input.forum_max_nest_level {
            model.forum_max_nest_level = Set(forum_max_nest_level);
        }

        if let Maybe::Set(favicon_source) = input.favicon_source {
            model.favicon_source = Set(favicon_source);
        }

        if let Maybe::Set(ios_icon_source) = input.ios_icon_source {
            model.ios_icon_source = Set(ios_icon_source);
        }

        if let Maybe::Set(windows_tile_source) = input.windows_tile_source {
            model.windows_tile_source = Set(windows_tile_source);
        }

        if let Maybe::Set(upgrade) = input.educational_upgrade {
            model.educational = Set(true);
            model.educational_organization = Set(Some(upgrade.organization));
            model.educational_purpose = Set(Some(upgrade.purpose));
        }

        ctx.defer_public_content_cache_invalidate_site(site.site_id)
            .or_raise(make_error)?;

        model.updated_at = Set(Some(now()));
        model.settings_revision = Set(site.settings_revision + 1);
        let new_site = model.update(txn).await.or_raise(make_error)?;
        ctx.invalidate_site_read_cache(new_site.site_id);

        if site.membership_minimum_age != new_site.membership_minimum_age {
            MembershipService::reevaluate_age_requirement_bans(
                ctx,
                new_site.site_id,
                new_site.membership_minimum_age,
                updating_user_id,
                ip_address,
            )
            .await
            .or_raise(make_error)?;
        }

        if preferred_domain_changed || site.slug != new_site.slug {
            DomainService::invalidate_site_domain_cache(ctx, site.site_id)
                .await
                .or_raise(make_error)?;
        }

        if site.block_cross_site_includes != new_site.block_cross_site_includes {
            OutdateService::outdate_include_visibility(ctx, site.site_id, None).await?;
        }

        OutdateService::outdate_changed_site_navigation(
            ctx,
            site.site_id,
            top_bar_changed,
            side_bar_changed,
            RerenderDepth::default(),
        )
        .await
        .or_raise(make_error)?;

        if has_site_user_updates(&site_user_body) {
            let site_user_id =
                RelationService::get_site_user_id_for_site(ctx, site.site_id)
                    .await
                    .or_raise(make_error)?;
            UserService::update(
                ctx,
                Reference::Id(site_user_id),
                ip_address,
                site_user_body,
            )
            .await
            .or_raise(make_error)?;
        }

        if site.slug != new_site.slug {
            let (result1, result2) = join!(
                AliasService::verify(ctx, AliasType::Site, &site.slug),
                AliasService::verify(ctx, AliasType::Site, &new_site.slug),
            );
            raise_multiple!(result1, result2; make_error);
        }

        Ok(new_site)
    }

    async fn update_slug(
        ctx: &ServiceContext<'_>,
        site: &SiteModel,
        new_slug: &str,
        user_id: i64,
        ip_address: IpAddr,
    ) -> Result<()> {
        info!("Updating slug for site {}, adding alias", site.site_id);
        let old_slug = &site.slug;

        validate_site_slug(new_slug)?;

        if is_reserved_platform_hostname_slug(new_slug) {
            error!(
                "Cannot update site with reserved platform hostname slug '{new_slug}'"
            );
            bail!(Error::new(
                format!(
                    "cannot update site, site slug '{}' is reserved by the platform",
                    new_slug
                ),
                ErrorType::BadRequest
            ));
        }

        if is_reserved_platform_site_slug(new_slug) {
            error!("Cannot update site with reserved platform slug '{new_slug}'");
            bail!(Error::new(
                format!(
                    "cannot update site, site slug '{}' is reserved by the platform",
                    new_slug
                ),
                ErrorType::BadRequest
            ));
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to update slug from '{}' -> '{}' for site ID {}, done by user ID {}",
                    old_slug, new_slug, site.site_id, user_id,
                ),
                ErrorType::Site,
            )
        };

        let slug_owner = Site::find()
            .filter(
                Condition::all()
                    .add(site::Column::Slug.eq(new_slug))
                    .add(site::Column::DeletedAt.is_null())
                    .add(site::Column::SiteId.ne(site.site_id)),
            )
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;

        if slug_owner.is_some() {
            error!(
                "Site slug '{new_slug}' is held by another site, cannot rename site ID {}",
                site.site_id,
            );
            bail!(Error::new(
                format!(
                    "cannot update site, another site already has the slug '{new_slug}'"
                ),
                ErrorType::SiteExists
            ));
        }

        match AliasService::get_optional(ctx, AliasType::Site, new_slug)
            .await
            .or_raise(make_error)?
        {
            Some(_) if is_reserved_platform_hostname_slug(old_slug) => {
                error!(
                    "Cannot release reserved site slug '{old_slug}' while renaming to existing alias '{new_slug}'"
                );
                bail!(Error::new(
                    format!(
                        "cannot update site, an alias with slug '{}' already exists",
                        new_slug
                    ),
                    ErrorType::SiteExists
                ));
            }

            Some(alias) if alias.target_id != site.site_id => {
                error!(
                    "Site slug '{new_slug}' is an alias of site ID {}, cannot rename site ID {}",
                    alias.target_id, site.site_id,
                );
                bail!(Error::new(
                    format!(
                        "cannot update site, the slug '{new_slug}' is an alias of another site"
                    ),
                    ErrorType::SiteExists
                ));
            }

            Some(alias) => {
                debug!("Swapping slug between site and alias");
                AliasService::swap(ctx, alias, old_slug, user_id)
                    .await
                    .or_raise(make_error)?;
            }

            None if is_reserved_platform_hostname_slug(old_slug) => {
                info!(
                    "Releasing reserved platform hostname slug '{old_slug}' during site rename"
                );
            }

            None => {
                debug!("Creating site alias for {old_slug}");

                AliasService::create_for_pending_target_rename(
                    ctx,
                    CreateAlias {
                        slug: str!(old_slug),
                        alias_type: AliasType::Site,
                        target_id: site.site_id,
                        created_by: user_id,
                        bypass_filter: true,
                        ip_address,
                    },
                )
                .await
                .or_raise(make_error)?;
            }
        }

        Ok(())
    }
}

fn has_site_user_updates(body: &UpdateUserBody) -> bool {
    matches!(&body.name, Maybe::Set(_))
        || matches!(&body.biography, Maybe::Set(_))
        || matches!(&body.locales, Maybe::Set(_))
}

#[cfg(test)]
mod tests;
