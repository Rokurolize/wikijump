/*
 * services/settings/service/page.rs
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

use super::SettingsService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::settings::{
    PageDiscussionSettings, PageRatingPermission, PageRatingSettings, PageRatingType,
    PageRatingVisibility,
};
use crate::services::{CategoryService, ServiceContext, SiteService};
use crate::types::Reference;
use std::borrow::Cow;

impl SettingsService {
    pub async fn get_page_discussion_settings(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_id: i64,
    ) -> Result<PageDiscussionSettings> {
        Self::get_page_discussion_settings_inner(ctx, site_id, category_id, false).await
    }

    pub async fn get_page_discussion_settings_for_update(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_id: i64,
    ) -> Result<PageDiscussionSettings> {
        Self::get_page_discussion_settings_inner(ctx, site_id, category_id, true).await
    }

    async fn get_page_discussion_settings_inner(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_id: i64,
        for_update: bool,
    ) -> Result<PageDiscussionSettings> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get page discussion settings for site ID {site_id}, category ID {category_id}"
                ),
                ErrorType::SiteSettings,
            )
        };
        let category = if for_update {
            CategoryService::get_for_update(ctx, site_id, Reference::Id(category_id))
                .await
        } else {
            CategoryService::get(ctx, site_id, Reference::Id(category_id)).await
        }
        .or_raise(make_error)?;
        let default_category = if category.slug == "_default" {
            None
        } else if for_update {
            CategoryService::get_optional_for_update(
                ctx,
                site_id,
                Reference::Slug(Cow::Borrowed("_default")),
            )
            .await
            .or_raise(make_error)?
        } else {
            CategoryService::get_optional(
                ctx,
                site_id,
                Reference::Slug(Cow::Borrowed("_default")),
            )
            .await
            .or_raise(make_error)?
        };

        Ok(PageDiscussionSettings {
            enabled: category
                .per_page_discussion
                .or_else(|| {
                    default_category
                        .as_ref()
                        .and_then(|value| value.per_page_discussion)
                })
                .unwrap_or(false),
        })
    }

    pub async fn get_page_rating_settings(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_id: i64,
    ) -> Result<PageRatingSettings> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get page rating settings for site ID {site_id}, category ID {category_id}"
                ),
                ErrorType::SiteSettings,
            )
        };
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let category = if category_id == 0 {
            CategoryService::get(ctx, site_id, Reference::Slug(Cow::Borrowed("_default")))
                .await
        } else {
            CategoryService::get(ctx, site_id, Reference::Id(category_id)).await
        }
        .or_raise(make_error)?;
        let default_category = if category.slug == "_default" {
            None
        } else {
            CategoryService::get_optional(
                ctx,
                site_id,
                Reference::Slug(Cow::Borrowed("_default")),
            )
            .await
            .or_raise(make_error)?
        };
        let fallback = PageRatingSettings::default();
        let permission = category
            .rating_permission
            .as_deref()
            .or_else(|| {
                default_category
                    .as_ref()
                    .and_then(|value| value.rating_permission.as_deref())
            })
            .and_then(PageRatingPermission::from_storage)
            .unwrap_or(fallback.permission);
        let visibility = category
            .rating_visibility
            .as_deref()
            .or_else(|| {
                default_category
                    .as_ref()
                    .and_then(|value| value.rating_visibility.as_deref())
            })
            .and_then(PageRatingVisibility::from_storage)
            .unwrap_or(fallback.visibility);
        let rating_type = category
            .rating_type
            .as_deref()
            .or_else(|| {
                default_category
                    .as_ref()
                    .and_then(|value| value.rating_type.as_deref())
            })
            .and_then(PageRatingType::from_storage)
            .unwrap_or(fallback.rating_type);
        let rating_hide_duration_seconds = category
            .rating_hide_duration_seconds
            .or_else(|| {
                default_category
                    .as_ref()
                    .and_then(|value| value.rating_hide_duration_seconds)
            })
            .filter(|seconds| *seconds > 0);
        let hide_score_before_vote = category
            .hide_score_before_vote
            .or_else(|| {
                default_category
                    .as_ref()
                    .and_then(|value| value.hide_score_before_vote)
            })
            .unwrap_or(site.hide_score_before_vote);
        let self_vote_blocked_values = category
            .self_vote_blocked_values
            .clone()
            .or_else(|| {
                default_category
                    .as_ref()
                    .and_then(|value| value.self_vote_blocked_values.clone())
            })
            .unwrap_or_else(|| site.self_vote_blocked_values.clone());

        Ok(PageRatingSettings {
            enabled: category
                .rating_enabled
                .or_else(|| {
                    default_category
                        .as_ref()
                        .and_then(|value| value.rating_enabled)
                })
                .unwrap_or(fallback.enabled),
            permission,
            visibility,
            rating_type,
            initial_score: site.initial_score,
            exclude_deleted_user_votes: site.exclude_deleted_user_votes,
            exclude_banned_user_votes: site.exclude_banned_user_votes,
            exclude_departed_user_votes: site.exclude_departed_user_votes,
            nice_score_easter_egg: site.nice_score_easter_egg,
            rating_hide_duration_seconds,
            hide_score_before_vote,
            self_vote_blocked_values,
        })
    }
}

#[cfg(test)]
mod tests;
