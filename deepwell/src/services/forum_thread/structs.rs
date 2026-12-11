/*
 * services/forum_thread/structs.rs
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

use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone)]
pub struct CreateForumThread {
    pub forum_category_id: i64,
    pub user_id: i64,
    pub associated_page_id: Option<i64>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub sticky: bool,
    #[serde(default)]
    pub from_wikidot: bool,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct GetForumThread {
    pub forum_thread_id: i64,
    #[serde(default)]
    pub include_deleted: bool,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct TouchForumThread {
    pub forum_thread_id: i64,
    pub user_id: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForumThreadOrder {
    #[default]
    UpdatedAtDesc,
    UpdatedAtAsc,
    CreatedAtDesc,
    CreatedAtAsc,
    TitleAsc,
    TitleDesc,
    PostCountDesc,
    PostCountAsc,
    StickyUpdatedAtDesc,
}

impl ForumThreadOrder {
    pub fn parse_module_order(raw: &str) -> Option<Self> {
        let normalized = raw.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "updated_at" | "updated_at desc" | "updated desc" | "activity desc" => {
                Some(Self::UpdatedAtDesc)
            }
            "updated_at asc" | "updated asc" | "activity asc" => Some(Self::UpdatedAtAsc),
            "created_at" | "created_at desc" | "created desc" => {
                Some(Self::CreatedAtDesc)
            }
            "created_at asc" | "created asc" => Some(Self::CreatedAtAsc),
            "title" | "title asc" => Some(Self::TitleAsc),
            "title desc" => Some(Self::TitleDesc),
            "posts" | "posts desc" | "post_count desc" => Some(Self::PostCountDesc),
            "posts asc" | "post_count asc" => Some(Self::PostCountAsc),
            "sticky" | "sticky desc" => Some(Self::StickyUpdatedAtDesc),
            _ => None,
        }
    }

    pub fn order_by_sql(self) -> &'static str {
        match self {
            Self::UpdatedAtDesc => {
                "COALESCE(ft.updated_at, ft.created_at) DESC, ft.forum_thread_id DESC"
            }
            Self::UpdatedAtAsc => {
                "COALESCE(ft.updated_at, ft.created_at) ASC, ft.forum_thread_id ASC"
            }
            Self::CreatedAtDesc => "ft.created_at DESC, ft.forum_thread_id DESC",
            Self::CreatedAtAsc => "ft.created_at ASC, ft.forum_thread_id ASC",
            Self::TitleAsc => "LOWER(ft.title) ASC, ft.forum_thread_id ASC",
            Self::TitleDesc => "LOWER(ft.title) DESC, ft.forum_thread_id DESC",
            Self::PostCountDesc => "post_count DESC, ft.forum_thread_id DESC",
            Self::PostCountAsc => "post_count ASC, ft.forum_thread_id ASC",
            Self::StickyUpdatedAtDesc => {
                "ft.sticky DESC, COALESCE(ft.updated_at, ft.created_at) DESC, ft.forum_thread_id DESC"
            }
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ListSiteForumThreads {
    pub site_id: i64,
    #[serde(default)]
    pub category_ids: Option<Vec<i64>>,
    #[serde(default)]
    pub exclude_category_ids: Option<Vec<i64>>,
    #[serde(default)]
    pub created_by: Option<i64>,
    #[serde(default)]
    pub sticky: Option<bool>,
    #[serde(default)]
    pub has_page: Option<bool>,
    #[serde(default)]
    pub order: ForumThreadOrder,
    #[serde(default)]
    pub limit: Option<u64>,
    #[serde(default)]
    pub offset: Option<u64>,
    #[serde(default)]
    pub include_hidden_groups: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForumThreadSummary {
    pub forum_thread_id: i64,
    pub forum_category_id: i64,
    pub forum_group_id: i64,
    pub site_id: i64,
    pub category_name: String,
    pub group_name: String,
    pub page_id: Option<i64>,
    pub created_by: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
    pub title: String,
    pub description: String,
    pub sticky: bool,
    pub post_count: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSiteForumThreadsOutput {
    pub threads: Vec<ForumThreadSummary>,
    pub total_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForumThreadSoftDeleteInput {
    pub forum_thread_id: i64,
    #[serde(default)]
    pub actor_user_id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForumThreadHardDeleteInput {
    pub forum_thread_id: i64,
    /// Explicit molly-guard boolean confirming permanent, irreversible deletion.
    pub confirm_hard_delete: bool,
    /// Must match the thread's title (case-insensitive trimmed) or `DELETE <thread_id>`.
    pub confirmation_phrase: String,
    pub reason: String,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: std::net::IpAddr,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForumThreadHardDeleteOutput {
    pub forum_thread_id: i64,
    pub site_id: i64,
    pub title: String,
    pub deleted_post_count: i64,
}

fn default_loopback() -> std::net::IpAddr {
    std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
}
