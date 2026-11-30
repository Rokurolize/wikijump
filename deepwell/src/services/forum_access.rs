/*
 * services/forum_access.rs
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

use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result};
use crate::models::site::Model as SiteModel;
use crate::services::{PermissionService, ServiceContext, SiteService};
use crate::types::Reference;

#[derive(Debug)]
pub struct ForumAccessService;

impl ForumAccessService {
    pub async fn site_allows_forum(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<bool> {
        Self::site_allows_forum_for(ctx, site_id, ctx.request().user_id).await
    }

    pub async fn site_allows_forum_for(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        viewer_user_id: Option<i64>,
    ) -> Result<bool> {
        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        if site.forum_enabled {
            return Ok(true);
        }
        Self::actor_is_site_admin(ctx, &site, viewer_user_id).await
    }

    pub async fn actor_is_site_admin(
        ctx: &ServiceContext<'_>,
        site: &SiteModel,
        viewer_user_id: Option<i64>,
    ) -> Result<bool> {
        let Some(user_id) = viewer_user_id else {
            return Ok(false);
        };
        if user_id == ADMIN_USER_ID {
            return Ok(true);
        }
        PermissionService::check_user_can_access_admin(ctx, Some(user_id), site.site_id)
            .await
    }

    pub async fn require_enabled(ctx: &ServiceContext<'_>, site_id: i64) -> Result<()> {
        if !Self::site_allows_forum(ctx, site_id).await? {
            bail!(Error::new(
                "this site's forums are disabled",
                ErrorType::ForumDisabled,
            ));
        }
        Ok(())
    }
}
