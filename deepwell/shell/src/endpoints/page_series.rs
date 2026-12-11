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
use crate::types::{Action, Permission, Reference, Resource};

fn ensure_request_site_matches(
    request_site_id: Option<i64>,
    target_site_id: i64,
    action: &str,
) -> Result<()> {
    if request_site_id.is_some_and(|site_id| site_id != target_site_id) {
        bail!(Error::new(
            format!("{action} target site does not match request site"),
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

async fn require_page_series_edit_permission<'a>(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_reference: Option<Reference<'a>>,
    action: &str,
) -> Result<i64> {
    ensure_request_site_matches(ctx.request().site_id, site_id, action)?;
    MutationAuthorization::require_permission(
        ctx,
        site_id,
        page_reference,
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::Edit,
        },
        action,
    )
    .await
}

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
    require_page_series_edit_permission(ctx, input.site_id, None, "create a page series")
        .await?;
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
    require_page_series_edit_permission(
        ctx,
        input.site_id,
        Some(Reference::Id(input.page_id)),
        "append a page to a series",
    )
    .await?;
    PageSeriesService::append_page(ctx, input).await
}

pub async fn page_series_reorder(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageSeriesDetail> {
    let input: ReorderPageSeries = parse!(params, PageSeries);
    require_page_series_edit_permission(
        ctx,
        input.site_id,
        None,
        "reorder a page series",
    )
    .await?;
    PageSeriesService::reorder(ctx, input).await
}

pub async fn page_series_remove_page(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageSeriesDetail> {
    let input: RemovePageFromSeries = parse!(params, PageSeries);
    require_page_series_edit_permission(
        ctx,
        input.site_id,
        Some(Reference::Id(input.page_id)),
        "remove a page from a series",
    )
    .await?;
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
    require_page_series_edit_permission(ctx, input.site_id, None, "delete a page series")
        .await?;
    PageSeriesService::delete(ctx, input).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_site_guard_rejects_cross_site_page_series_mutations() {
        assert!(ensure_request_site_matches(None, 12, "delete a page series").is_ok());
        assert!(
            ensure_request_site_matches(Some(12), 12, "delete a page series").is_ok()
        );
        let err = ensure_request_site_matches(Some(13), 12, "delete a page series")
            .expect_err("mismatched request site_id must fail");
        assert_eq!(err.error_type, ErrorType::BadRequest);
    }
}
