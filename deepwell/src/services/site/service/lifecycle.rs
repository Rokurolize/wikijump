/*
 * services/site/service/lifecycle.rs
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

use super::super::structs::{CreateSite, CreateSiteOutput};
use super::SiteService;
use super::validation::{
    is_reserved_platform_hostname_slug, is_reserved_platform_site_slug,
    validate_site_slug,
};
use crate::constants::SYSTEM_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::site::{self, Entity as Site, Model as SiteModel};
use crate::models::{file, page};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::domain::{DEFAULT_SITE_SLUG, DomainService};
use crate::services::relation::{CreateSiteUser, RelationDirection, RelationObject};
use crate::services::user::{CreateUser, UpdateUserBody};
use crate::services::{AliasService, RelationService, UserService};
use crate::types::{AccessPolicy, AliasType, RelationType, UserType};
use crate::types::{Maybe, Reference};
use crate::utils::now;
use crate::utils::validate_locale;
use sea_orm::NotSet;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    Set,
};
use std::net::IpAddr;
use wikidot_normalize::normalize;

const SITE_CREATION_DAILY_LIMIT: u64 = 5;
const SITE_CREATION_TOTAL_LIMIT: u64 = 100;
const SITE_CREATION_WINDOW: time::Duration = time::Duration::hours(24);

pub(super) const DEFAULT_FORUM_PER_PAGE_DISCUSSION: bool = false;

impl SiteService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        CreateSite {
            mut slug,
            name,
            tagline,
            description,
            default_page,
            layout,
            license,
            locale,
            ip_address,
            access_policy,
        }: CreateSite,
        actor_user_id: Option<i64>,
    ) -> Result<CreateSiteOutput> {
        let txn = ctx.transaction();

        normalize(&mut slug);

        let make_error =
            || Error::new(format!("failed to create site '{}'", slug), ErrorType::Site);

        Self::check_conflicts(ctx, &slug, "create")
            .await
            .or_raise(make_error)?;

        if let Some(actor_user_id) = actor_user_id {
            Self::check_creation_limits(ctx, &slug, actor_user_id)
                .await
                .or_raise(make_error)?;
        }

        validate_locale(&locale)?;

        let model = site::ActiveModel {
            slug: Set(slug.clone()),
            name: Set(name),
            tagline: Set(tagline),
            description: Set(description.clone()),
            default_page: match default_page {
                Some(slug) => Set(slug),
                None => NotSet,
            },
            layout: Set(layout.map(|l| str!(l.value()))),
            license: Set(license),
            locale: Set(locale.clone()),
            access_policy: Set(access_policy),
            membership_by_application: Set(access_policy != AccessPolicy::Open),
            ban_search_enabled: Set(false),
            forum_enabled: Set(true),
            mailto_enabled: Set(true),
            forum_signatures_enabled: Set(true),
            forum_allow_self_delete: Set(false),
            forum_necropost_threshold_days: Set(None),
            forum_necropost_block: Set(false),
            forum_collapsible_word_limit: Set(None),
            block_cross_site_includes: Set(false),
            enable_legacy_includes: Set(true),
            allow_ad_hoc_tags: Set(true),
            enable_section_editing: Set(true),
            enable_append_editing: Set(true),
            enable_data_forms: Set(true),
            page_tags_help_copy: Set(None),
            initial_score: Set(0),
            require_deletion_message: Set(false),
            restrict_new_category_creation: Set(false),
            exclude_deleted_user_votes: Set(false),
            exclude_banned_user_votes: Set(false),
            exclude_departed_user_votes: Set(false),
            nice_score_easter_egg: Set(false),
            custom_js_enabled: Set(false),
            custom_js: Set(None),
            delete_fragments_with_parent: Set(false),
            hide_individual_votes: Set(false),
            karma_enabled: Set(true),
            max_image_file_size_bytes: Set(None),
            max_image_width: Set(None),
            max_image_height: Set(None),
            forum_summary_wrap_length: Set(None),
            forum_post_wrap_length: Set(None),
            hide_score_before_vote: Set(false),
            self_vote_blocked_values: Set(Vec::new()),
            editor_layout: Set(None),
            deny_empty_pages: Set(false),
            drafts_enabled: Set(true),
            draft_expiry_days: Set(None),
            draft_require_discard_confirm: Set(false),
            master_admin_user_id: Set(actor_user_id),
            ..Default::default()
        };
        let site = model.insert(txn).await.or_raise(make_error)?;
        ctx.invalidate_site_read_cache(site.site_id);

        let site_user_id = Self::ensure_site_user(
            ctx,
            site.site_id,
            &slug,
            &description,
            &locale,
            ip_address,
        )
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteCreate {
                site_id: site.site_id,
                user_id: actor_user_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(CreateSiteOutput {
            site_id: site.site_id,
            site_user_id,
            slug,
        })
    }

    pub(crate) async fn ensure_site_user(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        slug: &str,
        description: &str,
        locale: &str,
        ip_address: IpAddr,
    ) -> Result<i64> {
        let make_error = || {
            Error::new(
                format!("failed to provision site user for site ID {site_id}"),
                ErrorType::Site,
            )
        };

        let existing = RelationService::get_entries(
            ctx,
            RelationType::SiteUser,
            RelationObject::Site(site_id),
            RelationDirection::Dest,
        )
        .await
        .or_raise(make_error)?;
        if let Some(relation) = existing.first() {
            return Ok(relation.from_id);
        }

        let user = UserService::create(
            ctx,
            CreateUser {
                user_type: UserType::Site,
                name: format!("site:{slug}"),
                email: String::new(),
                locales: vec![locale.to_owned()],
                password: String::new(),
                bypass_filter: false,
                bypass_email_verification: true,
                override_user_id: None,
                passcode: None,
                ip_address,
            },
        )
        .await
        .or_raise(make_error)?;

        UserService::update(
            ctx,
            Reference::Id(user.user_id),
            ip_address,
            UpdateUserBody {
                biography: Maybe::Set(
                    (!description.is_empty()).then_some(description.to_owned()),
                ),
                ..Default::default()
            },
        )
        .await
        .or_raise(make_error)?;

        RelationService::create_site_user(
            ctx,
            CreateSiteUser {
                site_id,
                user_id: user.user_id,
                created_by: SYSTEM_USER_ID,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(user.user_id)
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
        deleting_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<SiteModel> {
        let txn = ctx.transaction();
        let site = Self::get_for_update(ctx, reference)
            .await
            .or_raise(|| Error::new("failed to delete site", ErrorType::Site))?;
        let site_id = site.site_id;

        let make_error = || {
            Error::new(
                format!("failed to delete site '{}' (ID {})", site.slug, site_id,),
                ErrorType::Site,
            )
        };

        if site.deleted_at.is_some() {
            bail!(Error::new(
                format!("site ID {site_id} is already deleted"),
                ErrorType::Site,
            ));
        }

        if site.slug == DEFAULT_SITE_SLUG {
            bail!(Error::new(
                "cannot delete the default site",
                ErrorType::BadRequest,
            ));
        }

        let deleted_at = now();

        page::Entity::update_many()
            .col_expr(page::Column::DeletedAt, Expr::value(Some(deleted_at)))
            .filter(
                Condition::all()
                    .add(page::Column::SiteId.eq(site_id))
                    .add(page::Column::DeletedAt.is_null()),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?;

        file::Entity::update_many()
            .col_expr(file::Column::DeletedAt, Expr::value(Some(deleted_at)))
            .filter(
                Condition::all()
                    .add(file::Column::SiteId.eq(site_id))
                    .add(file::Column::DeletedAt.is_null()),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?;

        AliasService::remove_all(ctx, AliasType::Site, site_id)
            .await
            .or_raise(make_error)?;

        let site_user_id = RelationService::get_site_user_id_for_site(ctx, site_id)
            .await
            .or_raise(make_error)?;
        UserService::delete(
            ctx,
            Reference::Id(site_user_id),
            deleting_user_id,
            ip_address,
        )
        .await
        .or_raise(make_error)?;

        DomainService::remove_all_custom(ctx, site_id)
            .await
            .or_raise(make_error)?;

        let deletion = Site::update_many()
            .col_expr(site::Column::DeletedAt, Expr::value(Some(deleted_at)))
            .filter(
                Condition::all()
                    .add(site::Column::SiteId.eq(site_id))
                    .add(site::Column::DeletedAt.is_null()),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?;
        ctx.invalidate_site_read_cache(site_id);

        if deletion.rows_affected != 1 {
            return Err(Error::new(
                format!(
                    "site deletion updated {} rows for site ID {site_id}",
                    deletion.rows_affected,
                ),
                ErrorType::Site,
            )
            .into());
        }

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteDelete {
                site_id,
                deleting_user_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Self::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)
    }

    async fn check_creation_limits(
        ctx: &ServiceContext<'_>,
        slug: &str,
        actor_user_id: i64,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to check site creation limits for user ID {actor_user_id}",
                ),
                ErrorType::Site,
            )
        };

        if is_reserved_platform_site_slug(slug) {
            error!("Cannot create site with reserved platform slug '{slug}'");
            bail!(Error::new(
                format!(
                    "cannot create site, site slug '{slug}' is reserved by the platform",
                ),
                ErrorType::BadRequest,
            ));
        }

        let live_sites = Site::find().filter(
            Condition::all()
                .add(site::Column::MasterAdminUserId.eq(actor_user_id))
                .add(site::Column::DeletedAt.is_null()),
        );

        let recent_creations = live_sites
            .clone()
            .filter(site::Column::CreatedAt.gte(now() - SITE_CREATION_WINDOW))
            .count(txn)
            .await
            .or_raise(make_error)?;

        if recent_creations >= SITE_CREATION_DAILY_LIMIT {
            error!(
                "User ID {actor_user_id} cannot create site '{slug}', daily creation limit reached",
            );
            bail!(Error::new(
                format!(
                    "cannot create site, account has reached the limit of {SITE_CREATION_DAILY_LIMIT} new sites per 24 hours",
                ),
                ErrorType::RateLimited,
            ));
        }

        let total_creations = live_sites.count(txn).await.or_raise(make_error)?;

        if total_creations >= SITE_CREATION_TOTAL_LIMIT {
            error!(
                "User ID {actor_user_id} cannot create site '{slug}', total creation limit reached",
            );
            bail!(Error::new(
                format!(
                    "cannot create site, account has reached the limit of {SITE_CREATION_TOTAL_LIMIT} live sites",
                ),
                ErrorType::RateLimited,
            ));
        }

        Ok(())
    }

    async fn check_conflicts(
        ctx: &ServiceContext<'_>,
        slug: &str,
        action: &str,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "cannot {}, failed to conflict checks for '{}'",
                    action, slug,
                ),
                ErrorType::Site,
            )
        };

        validate_site_slug(slug)?;

        if is_reserved_platform_hostname_slug(slug) {
            error!("Cannot {action} site with reserved platform hostname slug '{slug}'");
            bail!(Error::new(
                format!(
                    "cannot {}, site slug '{}' is reserved by the platform",
                    action, slug
                ),
                ErrorType::BadRequest
            ));
        }

        let result = Site::find()
            .filter(
                Condition::all()
                    .add(site::Column::Slug.eq(slug))
                    .add(site::Column::DeletedAt.is_null()),
            )
            .one(txn)
            .await
            .or_raise(make_error)?;

        match result {
            None => Ok(()),
            Some(_) => {
                error!("Site with slug '{slug}' already exists, cannot {action}");
                bail!(Error::new(
                    format!(
                        "cannot {}, a site with slug '{}' already exists",
                        action, slug
                    ),
                    ErrorType::SiteExists
                ));
            }
        }
    }
}
