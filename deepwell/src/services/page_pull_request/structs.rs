/*
 * services/page_pull_request/structs.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::models::page_pull_request::Model as PagePullRequestModel;
use crate::services::page_revision::PageRevisionDiffLine;
use crate::types::PagePullRequestStatus;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone)]
pub struct CreatePagePullRequest {
    pub site_id: i64,
    pub page_id: i64,
    pub author_user_id: i64,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub proposed_title: String,
    pub proposed_wikitext: String,
    #[serde(default)]
    pub proposed_comments: String,
    #[serde(default)]
    pub discussion_thread_id: Option<i64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPagePullRequest {
    pub site_id: i64,
    pub page_pull_request_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListPagePullRequests {
    pub site_id: i64,
    #[serde(default)]
    pub page_id: Option<i64>,
    #[serde(default)]
    pub author_user_id: Option<i64>,
    #[serde(default)]
    pub status: Option<PagePullRequestStatus>,
    #[serde(default)]
    pub limit: Option<u64>,
    #[serde(default)]
    pub offset: Option<u64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct MergePagePullRequest {
    pub site_id: i64,
    pub page_pull_request_id: i64,
    pub reviewer_user_id: i64,
    #[serde(default)]
    pub review_note: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RejectPagePullRequest {
    pub site_id: i64,
    pub page_pull_request_id: i64,
    pub reviewer_user_id: i64,
    #[serde(default)]
    pub review_note: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ClosePagePullRequest {
    pub site_id: i64,
    pub page_pull_request_id: i64,
    pub actor_user_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PagePullRequestSummary {
    pub page_pull_request_id: i64,
    pub site_id: i64,
    pub page_id: i64,
    pub author_user_id: i64,
    pub base_revision_id: i64,
    pub title: String,
    pub description: String,
    pub status: PagePullRequestStatus,
    pub reviewer_user_id: Option<i64>,
    pub review_note: Option<String>,
    pub merged_revision_id: Option<i64>,
    pub discussion_thread_id: Option<i64>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub resolved_at: Option<OffsetDateTime>,
}

impl From<PagePullRequestModel> for PagePullRequestSummary {
    fn from(model: PagePullRequestModel) -> Self {
        Self {
            page_pull_request_id: model.page_pull_request_id,
            site_id: model.site_id,
            page_id: model.page_id,
            author_user_id: model.author_user_id,
            base_revision_id: model.base_revision_id,
            title: model.title,
            description: model.description,
            status: model.status,
            reviewer_user_id: model.reviewer_user_id,
            review_note: model.review_note,
            merged_revision_id: model.merged_revision_id,
            discussion_thread_id: model.discussion_thread_id,
            created_at: model.created_at,
            updated_at: model.updated_at,
            resolved_at: model.resolved_at,
        }
    }
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PagePullRequestDetail {
    #[serde(flatten)]
    pub summary: PagePullRequestSummary,
    pub proposed_title: String,
    pub proposed_wikitext: String,
    pub proposed_comments: String,
    pub diff: Vec<PageRevisionDiffLine>,
}
