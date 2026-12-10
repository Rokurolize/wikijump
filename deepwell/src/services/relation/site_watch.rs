/*
 * services/relation/site_watch.rs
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

use super::RelationService;
use super::structs::{
    RelationDirection, RelationObject, RelationReference, relation_type_condition,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::relation::{self, Entity as Relation, Model as RelationModel};
use crate::services::ServiceContext;
use crate::types::{RelationObjectType, RelationType};
use deepwell_relation_impl_derive::impl_relation;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use std::collections::BTreeSet;

const MAX_SITE_WATCHER_ROWS: usize = 5000;
const SITE_WATCHER_QUERY_LIMIT: u64 = MAX_SITE_WATCHER_ROWS as u64 + 1;

impl_relation! {
    name => SiteWatch,
    dest => site_id: Site,
    from => user_id: User,
}

impl RelationService {
    pub async fn get_active_site_watcher_ids(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<i64>> {
        let rows = load_active_site_watcher_relations(
            ctx,
            site_id,
            Some(SITE_WATCHER_QUERY_LIMIT),
        )
        .await?;
        let ids = rows
            .into_iter()
            .take(MAX_SITE_WATCHER_ROWS)
            .map(|relation| relation.from_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Ok(ids)
    }

    pub async fn get_all_active_site_watcher_ids(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<i64>> {
        let rows = load_active_site_watcher_relations(ctx, site_id, None).await?;
        Ok(rows
            .into_iter()
            .map(|relation| relation.from_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect())
    }

    pub async fn get_effective_page_watcher_ids(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
    ) -> Result<Vec<i64>> {
        let page_ids = Self::get_all_active_page_watcher_ids(ctx, page_id).await?;
        let site_ids = Self::get_active_site_watcher_ids(ctx, site_id).await?;
        let mut merged = BTreeSet::new();
        merged.extend(page_ids);
        merged.extend(site_ids);
        Ok(merged.into_iter().collect())
    }
}

async fn load_active_site_watcher_relations(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    limit: Option<u64>,
) -> Result<Vec<RelationModel>> {
    let make_error = || {
        Error::new(
            format!("failed to list active watchers for site ID {site_id}"),
            ErrorType::SiteWatchRelation,
        )
    };
    Relation::find()
        .filter(relation_type_condition(RelationType::SiteWatch))
        .filter(relation::Column::DestType.eq(RelationObjectType::Site))
        .filter(relation::Column::DestId.eq(site_id))
        .filter(relation::Column::FromType.eq(RelationObjectType::User))
        .filter(relation::Column::OverwrittenAt.is_null())
        .filter(relation::Column::DeletedAt.is_null())
        .order_by_asc(relation::Column::FromId)
        .order_by_asc(relation::Column::RelationId)
        .limit(limit)
        .all(ctx.transaction())
        .await
        .or_raise(make_error)
}
