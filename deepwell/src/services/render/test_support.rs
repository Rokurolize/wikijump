/*
 * services/render/test_support.rs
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
use super::wikidot_site;
use crate::models::site;
use crate::services::ServiceContext;
use crate::services::context::test_state::state_with_redis_reply;
use crate::types::{Action, Permission, Resource};
use sea_orm::{MockDatabase, TransactionTrait};
use std::collections::HashSet;

pub(super) const SITE_ID: i64 = 1;

/// The permission that lets a viewer read every page of a site.
pub(super) fn page_permission(action: Action) -> Permission<'static> {
    Permission {
        resource_type: Resource::Page,
        resource_category: None,
        action,
    }
}

/// A viewer of site [`SITE_ID`] whose queries a mock database answers in order.
pub(super) struct MockViewer {
    pub(super) site: site::Model,
    pub(super) user_id: Option<i64>,
    pub(super) permissions: Vec<Permission<'static>>,
    pub(super) allows_view: Option<bool>,
}

impl Default for MockViewer {
    fn default() -> Self {
        Self {
            site: wikidot_site("sample-site", None),
            user_id: None,
            permissions: vec![page_permission(Action::View)],
            allows_view: Some(true),
        }
    }
}

impl MockViewer {
    /// Runs `act` in one transaction and returns its value with every statement
    /// it sent, bound values included.
    pub(super) async fn run<T>(
        self,
        database: MockDatabase,
        act: impl AsyncFnOnce(&ServiceContext<'_>) -> T,
    ) -> (T, Vec<String>) {
        let database = database.into_connection();
        let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_by_id(SITE_ID, &self.site);
        ctx.cache_user_permissions_without_page_roles(
            self.user_id,
            SITE_ID,
            &HashSet::from_iter(self.permissions),
        );
        if let Some(allows_view) = self.allows_view {
            ctx.cache_site_allows_view(self.user_id, SITE_ID, allows_view);
        }
        let value = act(&ctx).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| !matches!(sql.as_str(), "BEGIN" | "COMMIT"))
            .collect();
        (value, statements)
    }
}
