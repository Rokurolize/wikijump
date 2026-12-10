/*
 * endpoints/theme_page.rs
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
use crate::services::theme_page::{
    ExportThemePageIftags, SetPageBaseTheme, ThemePageRecord, ThemePageService,
    UpsertThemePage, export_iftags_wikitext,
};

#[derive(Deserialize, Debug)]
struct PageIdParams {
    page_id: i64,
}

#[derive(Deserialize, Debug)]
struct SiteIdParams {
    site_id: i64,
}

pub async fn theme_page_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<ThemePageRecord>> {
    let PageIdParams { page_id } = parse!(params, Page);
    ThemePageService::get(ctx, page_id).await
}

pub async fn theme_page_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<ThemePageRecord>> {
    let SiteIdParams { site_id } = parse!(params, Site);
    ThemePageService::list_for_site(ctx, site_id).await
}

pub async fn theme_page_upsert(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ThemePageRecord> {
    let input: UpsertThemePage = parse!(params, Page);
    ThemePageService::upsert(ctx, input).await
}

pub async fn theme_page_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let PageIdParams { page_id } = parse!(params, Page);
    ThemePageService::delete(ctx, page_id).await
}

pub async fn page_set_base_theme(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: SetPageBaseTheme = parse!(params, Page);
    ThemePageService::set_page_base_theme(ctx, input).await
}

pub async fn theme_page_export_iftags(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<String> {
    let input: ExportThemePageIftags = parse!(params, Page);
    Ok(export_iftags_wikitext(
        &input.theme_css,
        &input.demo_wikitext,
    ))
}
