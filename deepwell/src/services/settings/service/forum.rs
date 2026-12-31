/*
 * services/settings/service/forum.rs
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
use crate::services::forum::GetForumCategory;
use crate::services::settings::structs::ForumStructureSettings;
use crate::services::{ForumService, ServiceContext, SiteService};
use crate::types::Reference;

impl SettingsService {
    pub async fn get_forum_settings(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_category_id: Option<i64>,
    ) -> Result<ForumStructureSettings> {
        let make_error = || {
            Error::new(
                match forum_category_id {
                    Some(forum_category_id) => format!(
                        "failed to get forum settings for site ID {}, category ID {}",
                        site_id, forum_category_id,
                    ),
                    None => format!(
                        "failed to get forum settings for site ID {}, no category",
                        site_id,
                    ),
                },
                ErrorType::Forum,
            )
        };

        let defaults = SiteService::get_forum_settings(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;

        let category = match forum_category_id {
            Some(forum_category_id) => Some(
                ForumService::get_category(
                    ctx,
                    GetForumCategory {
                        site_id,
                        forum_category_id,
                        include_deleted: false,
                    },
                )
                .await
                .or_raise(make_error)?,
            ),
            None => None,
        };

        Ok(ForumStructureSettings {
            max_nest_level: category
                .as_ref()
                .and_then(|category| category.max_nest_level)
                .unwrap_or(defaults.max_nest_level),
            per_page_discussion: category
                .as_ref()
                .and_then(|category| category.per_page_discussion)
                .unwrap_or(defaults.per_page_discussion),
        })
    }

    #[inline]
    pub async fn get_forum_max_nest_level(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_category_id: Option<i64>,
    ) -> Result<i16> {
        let settings = Self::get_forum_settings(ctx, site_id, forum_category_id).await?;
        Ok(settings.max_nest_level)
    }
}

#[cfg(test)]
mod tests;
