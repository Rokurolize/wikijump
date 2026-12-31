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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_state::sample_site;
    use crate::services::forum::test_database::{SITE_ID, TestDatabase, USER_ID};
    use crate::types::{Action, Resource};

    #[tokio::test]
    async fn disabled_forums_stay_open_to_site_administrators_only() {
        let enabled = TestDatabase::new();
        let mut site = sample_site();
        site.forum_enabled = false;
        let disabled = enabled.clone().on(r#"FROM "site""#, [site]);
        let editor = disabled.clone().grant(Resource::Site, Action::Edit);
        let require = async |ctx: &ServiceContext<'_>| {
            ForumAccessService::require_enabled(ctx, SITE_ID).await
        };

        assert!(enabled.user(None).run(require).await.0.is_ok());
        for user_id in [None, Some(USER_ID)] {
            let (result, _) = disabled.clone().user(user_id).run(require).await;
            assert_eq!(result.unwrap_err().error_type, ErrorType::ForumDisabled);
        }
        let (result, statements) = disabled
            .clone()
            .user(Some(ADMIN_USER_ID))
            .run(require)
            .await;
        assert!(result.is_ok());
        assert_eq!(statements.len(), 1);
        assert!(editor.run(require).await.0.is_ok());
        assert_eq!(
            editor.failures(require).await,
            ["failed to get site", "failed to check permissions"]
        );
    }
}
