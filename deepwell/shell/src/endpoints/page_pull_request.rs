/*
 * endpoints/page_pull_request.rs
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
use crate::services::page_pull_request::{
    ClosePagePullRequest, CreatePagePullRequest, GetPagePullRequest,
    ListPagePullRequests, MergePagePullRequest, PagePullRequestDetail,
    PagePullRequestService, PagePullRequestSummary, RejectPagePullRequest,
};

pub async fn page_pull_request_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PagePullRequestDetail> {
    let input: CreatePagePullRequest = parse!(params, PagePullRequest);
    MutationAuthorization::require_matching_actor(
        ctx,
        input.author_user_id,
        "create a page pull request",
    )?;
    PagePullRequestService::create(ctx, input).await
}

pub async fn page_pull_request_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PagePullRequestDetail> {
    let input: GetPagePullRequest = parse!(params, PagePullRequest);
    PagePullRequestService::get(ctx, input).await
}

pub async fn page_pull_request_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<PagePullRequestSummary>> {
    let input: ListPagePullRequests = parse!(params, PagePullRequest);
    PagePullRequestService::list(ctx, input).await
}

pub async fn page_pull_request_merge(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PagePullRequestSummary> {
    let input: MergePagePullRequest = parse!(params, PagePullRequest);
    MutationAuthorization::require_matching_actor(
        ctx,
        input.reviewer_user_id,
        "merge a page pull request",
    )?;
    PagePullRequestService::merge(ctx, input).await
}

pub async fn page_pull_request_reject(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PagePullRequestSummary> {
    let input: RejectPagePullRequest = parse!(params, PagePullRequest);
    MutationAuthorization::require_matching_actor(
        ctx,
        input.reviewer_user_id,
        "reject a page pull request",
    )?;
    PagePullRequestService::reject(ctx, input).await
}

pub async fn page_pull_request_close(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PagePullRequestSummary> {
    let input: ClosePagePullRequest = parse!(params, PagePullRequest);
    MutationAuthorization::require_matching_actor(
        ctx,
        input.actor_user_id,
        "close a page pull request",
    )?;
    PagePullRequestService::close(ctx, input).await
}
