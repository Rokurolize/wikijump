/*
 * services/page_pull_request/service.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::structs::{
    ClosePagePullRequest, CreatePagePullRequest, GetPagePullRequest,
    ListPagePullRequests, MergePagePullRequest, PagePullRequestDetail,
    PagePullRequestSummary, RejectPagePullRequest,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_pull_request::{
    self, Entity as PagePullRequest, Model as PagePullRequestModel,
};
use crate::models::page_revision::Entity as PageRevision;
use crate::services::page::{EditPage, EditPageBody};
use crate::services::page_revision::build_revision_diff;
use crate::services::relation::{GetPageAttributions, GetSiteMember};
use crate::services::{
    CategoryService, PageService, PermissionService, RelationService, ServiceContext,
    TextService,
};
use crate::types::{Action, Maybe, PagePullRequestStatus, Reference};
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set,
};

#[derive(Debug)]
pub struct PagePullRequestService;

impl PagePullRequestService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreatePagePullRequest,
    ) -> Result<PagePullRequestDetail> {
        let make_error = || {
            Error::new(
                "failed to create page pull request",
                ErrorType::PagePullRequest,
            )
        };

        if input.title.trim().is_empty() {
            bail!(Error::new(
                "pull request title cannot be empty",
                ErrorType::BadRequest,
            ));
        }

        let is_member = RelationService::site_member_exists(
            ctx,
            GetSiteMember {
                site_id: input.site_id,
                user_id: input.author_user_id,
            },
        )
        .await
        .or_raise(make_error)?;
        if !is_member {
            bail!(Error::new(
                "only site members may submit proposed revisions",
                ErrorType::PermissionDenied,
            ));
        }

        let page = PageService::get(ctx, input.site_id, Reference::Id(input.page_id))
            .await
            .or_raise(make_error)?;

        let category = CategoryService::get(
            ctx,
            input.site_id,
            Reference::Id(page.page_category_id),
        )
        .await
        .or_raise(make_error)?;
        if !category.pull_requests_enabled {
            bail!(Error::new(
                "proposed revisions are not enabled for this category",
                ErrorType::PagePullRequestsDisabled,
            ));
        }

        let can_view_source = PermissionService::check_user_can_view_page_source(
            ctx,
            Some(input.author_user_id),
            &page,
        )
        .await
        .or_raise(make_error)?;
        if !can_view_source {
            bail!(Error::new(
                "user does not have permission to view this page source",
                ErrorType::PermissionDenied,
            ));
        }

        let base_revision_id = page.latest_revision_id.ok_or_else(|| {
            Error::new(
                "target page has no revisions",
                ErrorType::PageRevisionNotFound,
            )
        })?;
        let base_rev = PageRevision::find_by_id(base_revision_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new("base revision not found", ErrorType::PageRevisionNotFound)
            })?;
        let base_wikitext = TextService::get(ctx, &base_rev.wikitext_hash)
            .await
            .or_raise(make_error)?;
        let diff = build_revision_diff(&base_wikitext, &input.proposed_wikitext)?;

        let model = page_pull_request::ActiveModel {
            created_at: Set(now()),
            updated_at: Set(None),
            resolved_at: Set(None),
            site_id: Set(input.site_id),
            page_id: Set(input.page_id),
            author_user_id: Set(input.author_user_id),
            base_revision_id: Set(base_revision_id),
            title: Set(input.title.trim().to_owned()),
            description: Set(input.description),
            proposed_title: Set(input.proposed_title),
            proposed_wikitext: Set(input.proposed_wikitext),
            proposed_comments: Set(input.proposed_comments),
            status: Set(PagePullRequestStatus::Open),
            reviewer_user_id: Set(None),
            review_note: Set(None),
            merged_revision_id: Set(None),
            discussion_thread_id: Set(input.discussion_thread_id),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(make_error)?;

        Ok(PagePullRequestDetail {
            proposed_title: model.proposed_title.clone(),
            proposed_wikitext: model.proposed_wikitext.clone(),
            proposed_comments: model.proposed_comments.clone(),
            summary: PagePullRequestSummary::from(model),
            diff,
        })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        GetPagePullRequest {
            site_id,
            page_pull_request_id,
        }: GetPagePullRequest,
    ) -> Result<PagePullRequestDetail> {
        let make_error = || {
            Error::new(
                "failed to load page pull request",
                ErrorType::PagePullRequest,
            )
        };
        let model = Self::find_in_site(ctx, site_id, page_pull_request_id).await?;
        let base_rev = PageRevision::find_by_id(model.base_revision_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let base_wikitext = match base_rev {
            Some(rev) => TextService::get(ctx, &rev.wikitext_hash)
                .await
                .or_raise(make_error)?,
            None => String::new(),
        };
        let diff = build_revision_diff(&base_wikitext, &model.proposed_wikitext)?;

        Ok(PagePullRequestDetail {
            proposed_title: model.proposed_title.clone(),
            proposed_wikitext: model.proposed_wikitext.clone(),
            proposed_comments: model.proposed_comments.clone(),
            summary: PagePullRequestSummary::from(model),
            diff,
        })
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        ListPagePullRequests {
            site_id,
            page_id,
            author_user_id,
            status,
            limit,
            offset,
        }: ListPagePullRequests,
    ) -> Result<Vec<PagePullRequestSummary>> {
        let make_error = || {
            Error::new(
                "failed to list page pull requests",
                ErrorType::PagePullRequest,
            )
        };
        let mut query = PagePullRequest::find()
            .filter(page_pull_request::Column::SiteId.eq(site_id))
            .order_by_desc(page_pull_request::Column::CreatedAt);
        if let Some(page_id) = page_id {
            query = query.filter(page_pull_request::Column::PageId.eq(page_id));
        }
        if let Some(author_user_id) = author_user_id {
            query =
                query.filter(page_pull_request::Column::AuthorUserId.eq(author_user_id));
        }
        if let Some(status) = status {
            query = query.filter(page_pull_request::Column::Status.eq(status));
        }
        let limit = limit.unwrap_or(50).clamp(1, 200);
        let offset = offset.unwrap_or(0);
        let rows = query
            .offset(offset)
            .limit(limit)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(rows.into_iter().map(PagePullRequestSummary::from).collect())
    }

    pub async fn merge(
        ctx: &ServiceContext<'_>,
        MergePagePullRequest {
            site_id,
            page_pull_request_id,
            reviewer_user_id,
            review_note,
            ip_address,
        }: MergePagePullRequest,
    ) -> Result<PagePullRequestSummary> {
        let make_error = || {
            Error::new(
                "failed to merge page pull request",
                ErrorType::PagePullRequest,
            )
        };
        let model = Self::find_in_site(ctx, site_id, page_pull_request_id).await?;
        ensure_pull_request_open(model.status)?;
        Self::require_reviewer_permission(ctx, site_id, model.page_id, reviewer_user_id)
            .await?;

        let page = PageService::get(ctx, site_id, Reference::Id(model.page_id))
            .await
            .or_raise(make_error)?;
        let latest_revision_id = page.latest_revision_id.ok_or_else(|| {
            Error::new(
                "target page has no revisions",
                ErrorType::PageRevisionNotFound,
            )
        })?;
        let comments = if model.proposed_comments.trim().is_empty() {
            format!(
                "Merged proposed revision #{}: {}",
                model.page_pull_request_id, model.title
            )
        } else {
            model.proposed_comments.clone()
        };

        let edit_output = PageService::edit(
            ctx,
            EditPage {
                site_id,
                page: Reference::Id(model.page_id),
                last_revision_id: latest_revision_id,
                revision_comments: comments,
                user_id: reviewer_user_id,
                body: EditPageBody {
                    wikitext: Maybe::Set(model.proposed_wikitext.clone()),
                    title: Maybe::Set(model.proposed_title.clone()),
                    alt_title: Maybe::Unset,
                    secondary_title: Maybe::Unset,
                    tags: Maybe::Unset,
                },
                ip_address,
                bypass_filter: false,
                confirm_redirect: false,
                lease: None,
                system_writer: true,
            },
        )
        .await
        .or_raise(make_error)?;

        let merged_revision_id = edit_output
            .map(|o| o.revision_id)
            .unwrap_or(latest_revision_id);
        let ts = now();
        let updated = page_pull_request::ActiveModel {
            page_pull_request_id: Set(model.page_pull_request_id),
            status: Set(PagePullRequestStatus::Merged),
            reviewer_user_id: Set(Some(reviewer_user_id)),
            review_note: Set(review_note),
            merged_revision_id: Set(Some(merged_revision_id)),
            updated_at: Set(Some(ts)),
            resolved_at: Set(Some(ts)),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)?;

        Ok(PagePullRequestSummary::from(updated))
    }

    pub async fn reject(
        ctx: &ServiceContext<'_>,
        RejectPagePullRequest {
            site_id,
            page_pull_request_id,
            reviewer_user_id,
            review_note,
        }: RejectPagePullRequest,
    ) -> Result<PagePullRequestSummary> {
        let make_error = || {
            Error::new(
                "failed to reject page pull request",
                ErrorType::PagePullRequest,
            )
        };
        let model = Self::find_in_site(ctx, site_id, page_pull_request_id).await?;
        ensure_pull_request_open(model.status)?;
        Self::require_reviewer_permission(ctx, site_id, model.page_id, reviewer_user_id)
            .await?;

        let ts = now();
        let updated = page_pull_request::ActiveModel {
            page_pull_request_id: Set(model.page_pull_request_id),
            status: Set(PagePullRequestStatus::Rejected),
            reviewer_user_id: Set(Some(reviewer_user_id)),
            review_note: Set(review_note),
            updated_at: Set(Some(ts)),
            resolved_at: Set(Some(ts)),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)?;

        Ok(PagePullRequestSummary::from(updated))
    }

    pub async fn close(
        ctx: &ServiceContext<'_>,
        ClosePagePullRequest {
            site_id,
            page_pull_request_id,
            actor_user_id,
        }: ClosePagePullRequest,
    ) -> Result<PagePullRequestSummary> {
        let make_error = || {
            Error::new(
                "failed to close page pull request",
                ErrorType::PagePullRequest,
            )
        };
        let model = Self::find_in_site(ctx, site_id, page_pull_request_id).await?;
        ensure_pull_request_open(model.status)?;
        if model.author_user_id != actor_user_id {
            Self::require_reviewer_permission(ctx, site_id, model.page_id, actor_user_id)
                .await?;
        }

        let ts = now();
        let updated = page_pull_request::ActiveModel {
            page_pull_request_id: Set(model.page_pull_request_id),
            status: Set(PagePullRequestStatus::Closed),
            updated_at: Set(Some(ts)),
            resolved_at: Set(Some(ts)),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)?;

        Ok(PagePullRequestSummary::from(updated))
    }

    async fn find_in_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_pull_request_id: i64,
    ) -> Result<PagePullRequestModel> {
        let model = PagePullRequest::find()
            .filter(page_pull_request::Column::SiteId.eq(site_id))
            .filter(page_pull_request::Column::PagePullRequestId.eq(page_pull_request_id))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query page pull request",
                    ErrorType::PagePullRequest,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    "page pull request not found",
                    ErrorType::PagePullRequestNotFound,
                )
            })?;
        Ok(model)
    }

    async fn require_reviewer_permission(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        user_id: i64,
    ) -> Result<()> {
        let page = PageService::get(ctx, site_id, Reference::Id(page_id)).await?;
        let attributions = RelationService::get_page_attributions(
            ctx,
            GetPageAttributions {
                site_id,
                page: page_id.into(),
            },
        )
        .await?;
        let is_author = attributions.iter().any(|attr| attr.user_id == user_id);
        let can_bypass = PermissionService::check_user_can_act_on_page(
            ctx,
            Some(user_id),
            &page,
            Action::BypassLock,
        )
        .await?;
        if evaluate_pr_review_permission(is_author, can_bypass) {
            Ok(())
        } else {
            bail!(Error::new(
                "only the page author or authorized staff may review proposed revisions",
                ErrorType::PermissionDenied,
            ));
        }
    }
}

pub(crate) fn ensure_pull_request_open(status: PagePullRequestStatus) -> Result<()> {
    if status == PagePullRequestStatus::Open {
        Ok(())
    } else {
        bail!(Error::new(
            "this proposed revision is no longer open",
            ErrorType::PagePullRequestNotOpen,
        ));
    }
}

pub(crate) fn evaluate_pr_review_permission(
    is_page_author: bool,
    can_bypass_lock: bool,
) -> bool {
    is_page_author || can_bypass_lock
}

#[cfg(test)]
mod review_tests;

#[cfg(test)]
mod tests {
    use super::{ensure_pull_request_open, evaluate_pr_review_permission};
    use crate::error::ErrorType;
    use crate::types::PagePullRequestStatus;

    #[test]
    fn only_open_pull_requests_can_transition() {
        assert!(ensure_pull_request_open(PagePullRequestStatus::Open).is_ok());
        for closed_status in [
            PagePullRequestStatus::Merged,
            PagePullRequestStatus::Rejected,
            PagePullRequestStatus::Closed,
        ] {
            let err = ensure_pull_request_open(closed_status)
                .expect_err("non-open PR must be rejected");
            assert!(crate::error::exn_any_error(&err, |e| {
                matches!(e.error_type, ErrorType::PagePullRequestNotOpen)
            }));
        }
    }

    #[test]
    fn reviewer_permission_requires_page_author_or_staff_bypass() {
        assert!(!evaluate_pr_review_permission(false, false));
        assert!(evaluate_pr_review_permission(true, false));
        assert!(evaluate_pr_review_permission(false, true));
        assert!(evaluate_pr_review_permission(true, true));
    }
}
