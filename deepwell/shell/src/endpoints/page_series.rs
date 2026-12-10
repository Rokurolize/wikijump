/*
 * endpoints/page_series.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::page_series::{
    AppendPageToSeries, CreatePageSeries, DeletePageSeries, GetPageSeries,
    GetPageSeriesNavigation, ListPageSeries, PageSeriesDetail, PageSeriesNavigation,
    PageSeriesService, PageSeriesSummary, RemovePageFromSeries, ReorderPageSeries,
};

pub async fn page_series_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageSeriesSummary> {
    let input: CreatePageSeries = parse!(params, PageSeries);
    MutationAuthorization::require_matching_actor(
        ctx,
        input.created_by_user_id,
        "create a page series",
    )?;
    PageSeriesService::create(ctx, input).await
}

pub async fn page_series_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageSeriesDetail> {
    let input: GetPageSeries = parse!(params, PageSeries);
    PageSeriesService::get(ctx, input).await
}

pub async fn page_series_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<PageSeriesSummary>> {
    let input: ListPageSeries = parse!(params, PageSeries);
    PageSeriesService::list(ctx, input).await
}

pub async fn page_series_append_page(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageSeriesDetail> {
    let input: AppendPageToSeries = parse!(params, PageSeries);
    MutationAuthorization::require_matching_actor(
        ctx,
        input.user_id,
        "append a page to a series",
    )?;
    PageSeriesService::append_page(ctx, input).await
}

pub async fn page_series_reorder(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageSeriesDetail> {
    let input: ReorderPageSeries = parse!(params, PageSeries);
    MutationAuthorization::require_authenticated(ctx, "reorder a page series")?;
    PageSeriesService::reorder(ctx, input).await
}

pub async fn page_series_remove_page(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageSeriesDetail> {
    let input: RemovePageFromSeries = parse!(params, PageSeries);
    MutationAuthorization::require_authenticated(ctx, "remove a page from a series")?;
    PageSeriesService::remove_page(ctx, input).await
}

pub async fn page_series_navigation(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<PageSeriesNavigation>> {
    let input: GetPageSeriesNavigation = parse!(params, PageSeries);
    PageSeriesService::get_navigation(ctx, input).await
}

pub async fn page_series_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: DeletePageSeries = parse!(params, PageSeries);
    MutationAuthorization::require_authenticated(ctx, "delete a page series")?;
    PageSeriesService::delete(ctx, input).await
}
