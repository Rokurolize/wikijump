/*
 * services/forum_post/structs.rs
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

use crate::services::moderation_review::ContentFlagWarning;
use crate::types::Maybe;
use ftml::parsing::ParseError;
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone)]
pub struct CreateForumPost {
    pub forum_thread_id: i64,
    pub parent_post_id: Option<i64>,
    pub user_id: i64,
    pub title: String,
    pub wikitext: String,
    pub comments: String,
    #[serde(default)]
    pub from_wikidot: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct CreateForumPostOutput {
    pub forum_post_id: i64,
    pub forum_post_revision_id: i64,
    pub revision_number: i32,
    pub parser_errors: Vec<ParseError>,
    pub content_flags: Vec<ContentFlagWarning>,
    pub collapsible_recommendation: CollapsibleRecommendation,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UpdateForumPost {
    pub forum_post_id: i64,
    pub user_id: i64,
    pub comments: String,
    pub ip_address: IpAddr,
    #[serde(default)]
    pub bypass_filter: bool,

    #[serde(flatten)]
    pub body: UpdateForumPostBody,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct UpdateForumPostBody {
    pub title: Maybe<String>,
    pub wikitext: Maybe<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct UpdateForumPostOutput {
    pub forum_post_revision_id: i64,
    pub revision_number: i32,
    pub parser_errors: Option<Vec<ParseError>>,
    pub content_flags: Vec<ContentFlagWarning>,
    pub collapsible_recommendation: Option<CollapsibleRecommendation>,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct GetForumPost {
    pub forum_post_id: i64,
    #[serde(default)]
    pub include_deleted: bool,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct DeleteForumPost {
    pub forum_post_id: i64,
    pub user_id: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NecropostStatus {
    None,
    Warn,
    WarnOverride,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NecropostCheckOutput {
    pub status: NecropostStatus,
    pub threshold_days: Option<i32>,
    pub days_since_last_post: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_post_at: Option<OffsetDateTime>,
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct SetPinnedAuthorPost {
    pub site_id: i64,
    pub forum_thread_id: i64,
    pub forum_post_id: Option<i64>,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetPinnedAuthorPostOutput {
    pub forum_thread_id: i64,
    pub pinned_author_post_id: Option<i64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollapsibleRecommendation {
    pub word_count: usize,
    pub word_limit: Option<i32>,
    pub has_collapsible: bool,
    pub recommend_collapsible: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StaffPostReplyStatus {
    #[default]
    Open,
    Protected,
    Closed,
}

impl StaffPostReplyStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Protected => "protected",
            Self::Closed => "closed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "open" => Some(Self::Open),
            "protected" => Some(Self::Protected),
            "closed" => Some(Self::Closed),
            _ => None,
        }
    }
}
