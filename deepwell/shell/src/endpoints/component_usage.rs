/*
 * endpoints/component_usage.rs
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
use crate::services::render::{ComponentUsageInfo, extract_component_usage};
use crate::types::Reference;

#[derive(Deserialize, Debug, Clone)]
struct PageComponentUsageInput<'a> {
    site_id: i64,
    #[serde(borrow)]
    page: Reference<'a>,
}

pub async fn page_component_usage(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ComponentUsageInfo> {
    let PageComponentUsageInput { site_id, page } = parse!(params);
    let page_model = PageService::get(ctx, site_id, page).await?;
    let revision =
        PageRevisionService::get_latest(ctx, site_id, page_model.page_id).await?;
    let wikitext = TextService::get(ctx, &revision.wikitext_hash).await?;

    Ok(extract_component_usage(&page_model.slug, &wikitext))
}
