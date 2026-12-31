/*
 * services/site/service/lookup.rs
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

use super::super::structs::SiteForumSettings;
use super::SiteService;
use super::lifecycle::DEFAULT_FORUM_PER_PAGE_DISCUSSION;
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::site::{self, Entity as Site, Model as SiteModel};
use crate::services::AliasService;
use crate::services::ServiceContext;
use crate::types::AliasType;
use crate::types::Reference;
use pastey::paste;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QuerySelect};

impl SiteService {
    pub async fn exists(
        ctx: &ServiceContext<'_>,
        mut reference: Reference<'_>,
    ) -> Result<bool> {
        let txn = ctx.transaction();
        let make_error = || Error::new("failed to check if site exists", ErrorType::Site);

        if let Reference::Slug(ref slug) = reference
            && let Some(alias) = AliasService::get_optional(ctx, AliasType::Site, slug)
                .await
                .or_raise(make_error)?
        {
            reference = Reference::Id(alias.target_id);
        }

        let condition = match reference {
            Reference::Id(id) => {
                if ctx.cached_site_by_id(id).is_some() {
                    return Ok(true);
                }
                Condition::all().add(site::Column::SiteId.eq(id))
            }
            Reference::Slug(slug) => Condition::all()
                .add(site::Column::Slug.eq(slug))
                .add(site::Column::DeletedAt.is_null()),
        };

        let exists = Site::find()
            .select_only()
            .expr(Expr::value(1))
            .filter(condition)
            .limit(1)
            .into_tuple::<i32>()
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(exists.is_some())
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<Option<SiteModel>> {
        Self::get_optional_inner(ctx, reference, true).await
    }

    pub(crate) async fn get_optional_bypassing_read_cache(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<Option<SiteModel>> {
        Self::get_optional_inner(ctx, reference, false).await
    }

    async fn get_optional_inner(
        ctx: &ServiceContext<'_>,
        mut reference: Reference<'_>,
        use_read_cache: bool,
    ) -> Result<Option<SiteModel>> {
        let txn = ctx.transaction();

        let make_error = || Error::new("failed to get site", ErrorType::Site);

        if let Reference::Slug(ref slug) = reference
            && let Some(alias) = AliasService::get_optional(ctx, AliasType::Site, slug)
                .await
                .or_raise(make_error)?
        {
            reference = Reference::Id(alias.target_id);
        }

        let site = match reference {
            Reference::Id(id) => {
                if use_read_cache && let Some(cached) = ctx.cached_site_by_id(id) {
                    return Ok(Some(cached));
                }

                let site = Site::find_by_id(id).one(txn).await.or_raise(make_error)?;
                if use_read_cache && let Some(site) = &site {
                    ctx.cache_site_by_id(id, site);
                }
                site
            }
            Reference::Slug(slug) => Site::find()
                .filter(
                    Condition::all()
                        .add(site::Column::Slug.eq(slug))
                        .add(site::Column::DeletedAt.is_null()),
                )
                .one(txn)
                .await
                .or_raise(make_error)?,
        };

        Ok(site)
    }

    #[inline]
    pub async fn get(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<SiteModel> {
        find_or_error!(Self::get_optional(ctx, reference), "site", Site)
    }

    pub(crate) async fn get_bypassing_read_cache(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<SiteModel> {
        find_or_error!(
            Self::get_optional_bypassing_read_cache(ctx, reference),
            "site",
            Site,
        )
    }

    pub(in crate::services::site) async fn get_for_update(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<SiteModel> {
        let site_id = match reference {
            Reference::Id(site_id) => site_id,
            Reference::Slug(slug) => Self::get(ctx, Reference::Slug(slug)).await?.site_id,
        };
        Site::find_by_id(site_id)
            .lock_exclusive()
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to lock site settings", ErrorType::Site))?
            .ok_or_raise(|| Error::new("site does not exist", ErrorType::SiteNotFound))
    }

    pub async fn get_id(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<i64> {
        let make_error = || Error::new("failed to get ID for site", ErrorType::File);
        match reference {
            Reference::Id(id) => Ok(id),
            Reference::Slug(slug) => {
                let SiteModel { site_id, .. } = Self::get(ctx, Reference::Slug(slug))
                    .await
                    .or_raise(make_error)?;

                Ok(site_id)
            }
        }
    }

    pub async fn get_forum_settings(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
    ) -> Result<SiteForumSettings> {
        let SiteModel {
            site_id,
            forum_max_nest_level,
            ..
        } = Self::get(ctx, reference).await.or_raise(|| {
            Error::new("failed to get site forum settings", ErrorType::Forum)
        })?;

        debug!("Using stored forum settings for site ID {site_id}");
        Ok(SiteForumSettings {
            max_nest_level: forum_max_nest_level,
            per_page_discussion: DEFAULT_FORUM_PER_PAGE_DISCUSSION,
        })
    }
}

#[cfg(test)]
mod tests;
