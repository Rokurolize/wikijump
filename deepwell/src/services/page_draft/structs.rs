/*
 * services/page_draft/structs.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::models::page_draft::Model as PageDraftModel;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// The only positive filter established for ListDrafts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageDraftPageType {
    All,
    Exists,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SavePageDraft {
    pub site_id: i64,
    pub user_id: i64,
    pub page_id: Option<i64>,
    pub slug: String,
    pub title: String,
    pub wikitext: String,
    #[serde(default)]
    pub comments: String,
    #[serde(default)]
    pub author_note: String,
    #[serde(default)]
    pub is_suggestion: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct PageDraftIdentity {
    pub site_id: i64,
    pub user_id: i64,
    pub page_id: Option<i64>,
    pub slug: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct DiscardPageDraft {
    #[serde(flatten)]
    pub identity: PageDraftIdentity,
    #[serde(default)]
    pub confirm_discard: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListUserPageDrafts {
    pub site_id: i64,
    pub user_id: i64,
    #[serde(default)]
    pub include_expired: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ConvertDraftToPullRequest {
    #[serde(flatten)]
    pub identity: PageDraftIdentity,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub discussion_thread_id: Option<i64>,
    #[serde(default = "default_remove_draft")]
    pub remove_draft: bool,
}

const fn default_remove_draft() -> bool {
    true
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageDraftContent {
    pub slug: String,
    pub title: String,
    pub wikitext: String,
    pub comments: String,
    pub user_id: i64,
    pub author_note: String,
    pub is_suggestion: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
}

impl From<PageDraftModel> for PageDraftContent {
    fn from(draft: PageDraftModel) -> Self {
        Self {
            slug: draft.slug,
            title: draft.title,
            wikitext: draft.wikitext,
            comments: draft.comments,
            user_id: draft.user_id,
            author_note: draft.author_note,
            is_suggestion: draft.is_suggestion,
            created_at: draft.created_at,
            updated_at: draft.updated_at,
            expires_at: draft.expires_at,
        }
    }
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageDraftDetail {
    pub page_draft_id: i64,
    pub site_id: i64,
    pub page_id: Option<i64>,
    pub user_id: i64,
    pub slug: String,
    pub title: String,
    pub author_note: String,
    pub is_suggestion: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    pub is_expired: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageDraftView {
    pub slug: String,
    pub title: String,
}

impl From<PageDraftModel> for PageDraftView {
    fn from(draft: PageDraftModel) -> Self {
        Self {
            slug: draft.slug,
            title: draft.title,
        }
    }
}
