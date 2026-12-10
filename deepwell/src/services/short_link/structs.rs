/*
 * services/short_link/structs.rs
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

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShortLinkTargetType {
    Page,
    ForumThread,
    ForumCategory,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum ShortLinkTarget {
    Page(i64),
    ForumThread(i64),
    ForumCategory(i64),
}

impl ShortLinkTarget {
    pub fn target_type(self) -> ShortLinkTargetType {
        match self {
            Self::Page(_) => ShortLinkTargetType::Page,
            Self::ForumThread(_) => ShortLinkTargetType::ForumThread,
            Self::ForumCategory(_) => ShortLinkTargetType::ForumCategory,
        }
    }

    pub fn id(self) -> i64 {
        match self {
            Self::Page(id) | Self::ForumThread(id) | Self::ForumCategory(id) => id,
        }
    }

    pub fn from_parts(target_type: ShortLinkTargetType, id: i64) -> Self {
        match target_type {
            ShortLinkTargetType::Page => Self::Page(id),
            ShortLinkTargetType::ForumThread => Self::ForumThread(id),
            ShortLinkTargetType::ForumCategory => Self::ForumCategory(id),
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct EncodeShortLinkInput {
    pub target_type: ShortLinkTargetType,
    pub id: i64,
    #[serde(default)]
    pub domain: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct EncodeShortLinkOutput {
    pub target_type: ShortLinkTargetType,
    pub id: i64,
    pub code: String,
    pub path: String,
    pub url: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ResolveShortLinkInput {
    pub path: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ResolvedShortLink {
    pub target_type: ShortLinkTargetType,
    pub id: i64,
    pub site_id: i64,
    pub canonical_path: String,
}
