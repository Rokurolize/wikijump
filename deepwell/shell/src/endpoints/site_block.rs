/*
 * endpoints/site_block.rs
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

use super::prelude::*;
use crate::services::relation::{SiteBlockListView, SiteBlockView};
use crate::services::site::GetSite;
use crate::services::{MutationAuthorization, RelationService, SiteService};

#[derive(Deserialize, Debug)]
pub struct SiteBlockRemoveInput {
    pub relation_id: i64,
}

pub async fn site_block_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteBlockView> {
    let input: GetSite = parse!(params, Relation);
    let user = MutationAuthorization::require_authenticated(ctx, "manage site blocks")?;
    let site = SiteService::get(ctx, input.site).await?;
    RelationService::create_owned_site_block(ctx, site.site_id, user).await
}

pub async fn site_block_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: SiteBlockRemoveInput = parse!(params, Relation);
    let user = MutationAuthorization::require_authenticated(ctx, "manage site blocks")?;
    RelationService::remove_owned_site_block(ctx, input.relation_id, user).await
}

pub async fn site_block_list(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<SiteBlockListView> {
    let user = MutationAuthorization::require_authenticated(ctx, "manage site blocks")?;
    RelationService::list_owned_site_blocks(ctx, user).await
}
