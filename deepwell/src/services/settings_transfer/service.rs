/*
 * services/settings_transfer/service.rs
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

use super::structs::{
    BanSettingsDocument, CATEGORY_BANS, CATEGORY_GENERAL, CATEGORY_PAGE_CATEGORIES,
    GeneralSettingsDocument, MembershipSettingsDocument, PageCategorySettingsDocument,
    SITE_SETTINGS_TRANSFER_FORMAT, SITE_SETTINGS_TRANSFER_VERSION, SUPPORTED_CATEGORIES,
    SiteSettingsDocument, SiteSettingsImportOutput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::Entity as Page;
use crate::models::page_category::Model as PageCategoryModel;
use crate::models::site::Model as SiteModel;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::category::UpdateCategoryBody;
use crate::services::relation::{
    CreateSiteBan, RelationDirection, RelationObject, SiteBanData,
};
use crate::services::site::UpdateSiteBody;
use crate::services::{
    CategoryService, PageService, RelationService, ServiceContext, SiteService,
    UserService,
};
use crate::types::{Bytes, Maybe, Reference};
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, TransactionTrait};
use std::collections::BTreeSet;
use std::net::IpAddr;
use time::format_description::well_known::Rfc3339;

#[derive(Debug)]
pub struct SettingsTransferService;

struct ImportFailure {
    category: String,
    field: Option<String>,
    message: String,
}

impl ImportFailure {
    fn new(
        category: impl Into<String>,
        field: Option<&str>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            category: category.into(),
            field: field.map(str::to_owned),
            message: message.into(),
        }
    }
}

impl SettingsTransferService {
    pub async fn export(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        requested_categories: Option<Vec<String>>,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<(Bytes<'static>, Vec<String>)> {
        let make_error = || {
            Error::new(
                format!("failed to export site settings for site ID {site_id}"),
                ErrorType::Site,
            )
        };

        let categories =
            Self::resolve_categories(requested_categories).or_raise(make_error)?;
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let document = Self::build_document(ctx, &site, &categories)
            .await
            .or_raise(make_error)?;
        let toml = Self::serialize_document(&document).or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteSettingsExport {
                site_id,
                user_id: actor_user_id,
                categories: categories.clone(),
            },
        )
        .await
        .or_raise(make_error)?;

        Ok((Bytes::from(toml.into_bytes()), categories))
    }

    pub async fn import(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        document_bytes: Bytes<'static>,
        requested_categories: Option<Vec<String>>,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<SiteSettingsImportOutput> {
        let make_error = || {
            Error::new(
                format!("failed to import site settings for site ID {site_id}"),
                ErrorType::Site,
            )
        };

        let document_text =
            std::str::from_utf8(document_bytes.as_ref()).map_err(|_| {
                Error::new(
                    "settings transfer document must be valid UTF-8 TOML",
                    ErrorType::BadRequest,
                )
            })?;
        let document = Self::parse_document(document_text)?;

        let categories =
            Self::resolve_import_categories(requested_categories, &document)?;
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let snapshot_document = Self::build_document(ctx, &site, &categories)
            .await
            .or_raise(make_error)?;
        let snapshot =
            Self::serialize_document(&snapshot_document).or_raise(make_error)?;

        let nested = ctx.transaction().begin().await.or_raise(make_error)?;
        let nested_ctx = ctx.with_transaction(&nested);
        let apply_result = Self::apply_document(
            &nested_ctx,
            site_id,
            &document,
            &categories,
            actor_user_id,
            ip_address,
        )
        .await;

        match apply_result {
            Ok(()) => {
                let post_commit_actions = nested_ctx
                    .drain_post_commit_actions()
                    .or_raise(make_error)?;
                nested.commit().await.or_raise(make_error)?;
                ctx.absorb_post_commit_actions(post_commit_actions)
                    .or_raise(make_error)?;
                if categories.iter().any(|c| c == CATEGORY_GENERAL) {
                    ctx.invalidate_site_read_cache(site_id);
                }
                if categories.iter().any(|c| c == CATEGORY_PAGE_CATEGORIES) {
                    ctx.invalidate_category_read_cache(site_id);
                }
                AuditService::log(
                    ctx,
                    ip_address,
                    AuditEvent::SiteSettingsImport {
                        site_id,
                        user_id: actor_user_id,
                        categories: categories.clone(),
                    },
                )
                .await
                .or_raise(make_error)?;
                Ok(SiteSettingsImportOutput {
                    snapshot: Bytes::from(snapshot.into_bytes()),
                    applied_categories: categories,
                    failed_category: None,
                    failed_field: None,
                    error: None,
                })
            }
            Err(failure) => {
                nested.rollback().await.or_raise(make_error)?;
                Ok(SiteSettingsImportOutput {
                    snapshot: Bytes::from(snapshot.into_bytes()),
                    applied_categories: Vec::new(),
                    failed_category: Some(failure.category),
                    failed_field: failure.field,
                    error: Some(failure.message),
                })
            }
        }
    }

    fn resolve_categories(requested: Option<Vec<String>>) -> Result<Vec<String>> {
        let Some(requested) = requested else {
            return Ok(SUPPORTED_CATEGORIES
                .iter()
                .map(|value| (*value).to_string())
                .collect());
        };
        if requested.is_empty() {
            return Err(Error::new(
                "at least one settings category must be selected",
                ErrorType::BadRequest,
            )
            .into());
        }
        let mut seen = BTreeSet::new();
        let mut categories = Vec::new();
        for category in requested {
            let key = category.trim();
            if key.is_empty() {
                return Err(Error::new(
                    "settings category name cannot be empty",
                    ErrorType::BadRequest,
                )
                .into());
            }
            if !SUPPORTED_CATEGORIES.contains(&key) {
                return Err(Error::new(
                    format!("unsupported settings category '{key}'"),
                    ErrorType::BadRequest,
                )
                .into());
            }
            if seen.insert(key.to_string()) {
                categories.push(key.to_string());
            }
        }
        Ok(categories)
    }

    fn resolve_import_categories(
        requested: Option<Vec<String>>,
        document: &SiteSettingsDocument,
    ) -> Result<Vec<String>> {
        let requested = Self::resolve_categories(requested)?;
        let mut categories = Vec::new();
        for category in requested {
            let present = match category.as_str() {
                CATEGORY_GENERAL => document.general.is_some(),
                CATEGORY_PAGE_CATEGORIES => document.page_categories.is_some(),
                CATEGORY_BANS => document.bans.is_some(),
                _ => false,
            };
            if present {
                categories.push(category);
            }
        }
        if categories.is_empty() {
            return Err(Error::new(
                "settings transfer document does not contain any selected category",
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(categories)
    }

    fn parse_document(text: &str) -> Result<SiteSettingsDocument> {
        let document: SiteSettingsDocument = toml::from_str(text).map_err(|err| {
            Error::new(
                format!("invalid settings transfer TOML: {err}"),
                ErrorType::BadRequest,
            )
        })?;
        if document.format != SITE_SETTINGS_TRANSFER_FORMAT {
            return Err(Error::new(
                format!("unsupported settings transfer format '{}'", document.format),
                ErrorType::BadRequest,
            )
            .into());
        }
        if document.version != SITE_SETTINGS_TRANSFER_VERSION {
            return Err(Error::new(
                format!("unsupported settings transfer version {}", document.version),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(document)
    }

    fn serialize_document(document: &SiteSettingsDocument) -> Result<String> {
        toml::to_string_pretty(document).map_err(|err| {
            Error::new(
                format!("failed to serialize settings transfer document: {err}"),
                ErrorType::Site,
            )
            .into()
        })
    }

    async fn build_document(
        ctx: &ServiceContext<'_>,
        site: &SiteModel,
        categories: &[String],
    ) -> Result<SiteSettingsDocument> {
        let exported_at = time::OffsetDateTime::now_utc().format(&Rfc3339).ok();
        let mut document = SiteSettingsDocument {
            format: SITE_SETTINGS_TRANSFER_FORMAT.to_string(),
            version: SITE_SETTINGS_TRANSFER_VERSION,
            exported_at,
            general: None,
            page_categories: None,
            bans: None,
        };

        for category in categories {
            match category.as_str() {
                CATEGORY_GENERAL => {
                    document.general = Some(Self::export_general(site));
                }
                CATEGORY_PAGE_CATEGORIES => {
                    let page_categories =
                        CategoryService::get_all(ctx, site.site_id).await?;
                    document.page_categories = Some(
                        Self::export_page_categories(ctx, site.site_id, page_categories)
                            .await?,
                    );
                }
                CATEGORY_BANS => {
                    document.bans = Some(Self::export_bans(ctx, site.site_id).await?);
                }
                _ => {}
            }
        }

        Ok(document)
    }

    fn export_general(site: &SiteModel) -> GeneralSettingsDocument {
        GeneralSettingsDocument {
            name: site.name.clone(),
            tagline: site.tagline.clone(),
            description: site.description.clone(),
            default_page: site.default_page.clone(),
            welcome_page: site.welcome_page.clone(),
            locale: site.locale.clone(),
            access_policy: site.access_policy,
            layout: site
                .layout
                .as_deref()
                .and_then(|value| crate::types::parse_layout(value).ok()),
            license: site.license,
            top_bar_page: site.top_bar_page.clone(),
            side_bar_page: site.side_bar_page.clone(),
            preferred_domain: site.preferred_domain.clone(),
            forum_max_nest_level: site.forum_max_nest_level,
            favicon_source: site.favicon_source.clone(),
            ios_icon_source: site.ios_icon_source.clone(),
            windows_tile_source: site.windows_tile_source.clone(),
            google_analytics: crate::services::settings::GoogleAnalyticsSettings {
                enabled: site.google_analytics_enabled,
                profile: site.google_analytics_profile.clone(),
            },
            toolbars: crate::services::settings::ToolbarSettings {
                top: site.show_top_toolbar,
                bottom: site.show_bottom_toolbar,
                promote: site.promote_on_other_sites,
            },
            membership: MembershipSettingsDocument {
                application_enabled: site.membership_by_application,
                password_enabled: site.membership_by_password,
            },
            ban_search_enabled: site.ban_search_enabled,
            forum_enabled: site.forum_enabled,
            mailto_enabled: site.mailto_enabled,
            forum_signatures_enabled: site.forum_signatures_enabled,
            block_cross_site_includes: site.block_cross_site_includes,
        }
    }

    async fn export_page_categories(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        categories: Vec<PageCategoryModel>,
    ) -> Result<Vec<PageCategorySettingsDocument>> {
        let mut exported = Vec::with_capacity(categories.len());
        for category in categories {
            let template_page = match category.template_page_id {
                Some(page_id) => {
                    let page =
                        PageService::get_optional(ctx, site_id, Reference::Id(page_id))
                            .await?;
                    page.map(|p| p.slug)
                }
                None => None,
            };
            let theme = Self::theme_from_storage(
                &category.theme_kind,
                category.theme_builtin_id,
                category.theme_external_url.as_deref(),
                category.theme_custom_css.as_deref(),
            );
            exported.push(PageCategorySettingsDocument {
                slug: category.slug.clone(),
                top_bar_page: category.top_bar_page.clone(),
                side_bar_page: category.side_bar_page.clone(),
                template_page,
                license: category.license.clone(),
                license_other: category.license_other.clone(),
                rating_enabled: category.rating_enabled,
                rating_permission: category.rating_permission.as_deref().and_then(
                    crate::services::settings::PageRatingPermission::from_storage,
                ),
                rating_visibility: category.rating_visibility.as_deref().and_then(
                    crate::services::settings::PageRatingVisibility::from_storage,
                ),
                rating_type: category
                    .rating_type
                    .as_deref()
                    .and_then(crate::services::settings::PageRatingType::from_storage),
                per_page_discussion: category.per_page_discussion,
                theme,
                autonumber_enabled: category.autonumber_enabled,
            });
        }
        Ok(exported)
    }

    async fn export_bans(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<BanSettingsDocument>> {
        let relations = RelationService::get_site_ban_entries(
            ctx,
            RelationObject::Site(site_id),
            RelationDirection::Dest,
        )
        .await?;

        let mut bans = Vec::with_capacity(relations.len());
        for relation in relations {
            let metadata: SiteBanData =
                serde_json::from_value(relation.metadata.clone()).map_err(|err| {
                    Error::new(
                        format!(
                            "failed to deserialize ban metadata for relation ID {}: {err}",
                            relation.relation_id,
                        ),
                        ErrorType::Site,
                    )
                })?;

            let user = UserService::get(ctx, Reference::Id(relation.from_id)).await?;
            let user_slug = user.slug().ok_or_else(|| {
                Error::new(
                    format!(
                        "cannot export ban for user ID {}: user has no portable slug",
                        relation.from_id,
                    ),
                    ErrorType::BadRequest,
                )
            })?;

            let created_at = relation.created_at.format(&Rfc3339).ok();
            bans.push(BanSettingsDocument {
                user_slug: user_slug.to_string(),
                public_reason: metadata.public_reason,
                private_reason: metadata.private_reason,
                banned_until: metadata.banned_until,
                created_at,
            });
        }

        bans.sort_by(|a, b| a.user_slug.cmp(&b.user_slug));
        Ok(bans)
    }

    async fn apply_bans(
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

    async fn apply_document(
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
                _ => {}
            }
        }
        Ok(())
    }

    async fn apply_general(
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
            }),
            ban_search_enabled: Maybe::Set(general.ban_search_enabled),
            forum_enabled: Maybe::Set(general.forum_enabled),
            mailto_enabled: Maybe::Set(general.mailto_enabled),
            forum_signatures_enabled: Maybe::Set(general.forum_signatures_enabled),
            block_cross_site_includes: Maybe::Set(general.block_cross_site_includes),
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

    async fn apply_page_categories(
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
                per_page_discussion: Maybe::Set(category_doc.per_page_discussion),
                theme,
                autonumber_enabled: Maybe::Set(category_doc.autonumber_enabled),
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

    fn theme_from_storage(
        kind: &str,
        builtin_id: Option<i64>,
        external_url: Option<&str>,
        custom_css: Option<&str>,
    ) -> Option<crate::services::settings::ThemeSetting> {
        let theme = match kind {
            "inherit" => crate::services::settings::ThemeSetting::Inherit,
            "built_in" => {
                crate::services::settings::ThemeSetting::BuiltIn { id: builtin_id? }
            }
            "external" => crate::services::settings::ThemeSetting::External {
                url: external_url?.to_owned(),
            },
            "custom" => crate::services::settings::ThemeSetting::Custom {
                css: custom_css?.to_owned(),
            },
            _ => return None,
        };
        if theme.validate().is_ok() {
            Some(theme)
        } else {
            None
        }
    }
}
