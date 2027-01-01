/*
 * services/forum_lock/structs.rs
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

use crate::types::PageLockType;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;
use time::OffsetDateTime;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForumPostLockType {
    /// Only site staff (or moderators/admins) may reply or unlock.
    StaffOnly,
    /// Only site moderators/admins may reply or unlock; staff-only members cannot bypass.
    ModeratorOnly,
}

impl ForumPostLockType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StaffOnly => "staff_only",
            Self::ModeratorOnly => "moderator_only",
        }
    }
}

impl fmt::Display for ForumPostLockType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ForumPostLockType {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "staff_only" | "staff-only" | "staff" => Ok(Self::StaffOnly),
            "moderator_only" | "moderator-only" | "moderator" | "moderators_only" => {
                Ok(Self::ModeratorOnly)
            }
            _ => Err("invalid forum post lock type"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CreateForumPostLockInput {
    pub reason: String,
    pub expires_at: Option<OffsetDateTime>,
    pub lock_type: ForumPostLockType,
    pub cascading: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct LockForumPostRpcInput {
    pub forum_post_id: i64,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    pub lock_type: ForumPostLockType,
    #[serde(default)]
    pub cascading: bool,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UnlockForumPostRpcInput {
    pub forum_post_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetForumPostLockRpcInput {
    pub forum_post_id: i64,
}

#[derive(Debug, Clone)]
pub struct ForumTierLockStatus {
    pub locked: bool,
    pub can_post: bool,
}

impl ForumTierLockStatus {
    pub fn unlocked() -> Self {
        Self {
            locked: false,
            can_post: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CreateForumCategoryLockInput {
    pub reason: String,
    pub expires_at: Option<OffsetDateTime>,
    pub from_wikidot: bool,
    pub lock_type: PageLockType,
}

#[derive(Debug, Clone)]
pub struct CreateForumGroupLockInput {
    pub reason: String,
    pub expires_at: Option<OffsetDateTime>,
    pub from_wikidot: bool,
    pub lock_type: PageLockType,
}

#[derive(Deserialize, Debug, Clone)]
pub struct LockForumCategoryRpcInput {
    pub forum_category_id: i64,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub from_wikidot: bool,
    pub lock_type: PageLockType,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UnlockForumCategoryRpcInput {
    pub forum_category_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct LockForumGroupRpcInput {
    pub forum_group_id: i64,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub from_wikidot: bool,
    pub lock_type: PageLockType,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UnlockForumGroupRpcInput {
    pub forum_group_id: i64,
    pub ip_address: IpAddr,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_lock_types_are_read_leniently_and_written_canonically() {
        for (lock_type, canonical, spellings) in [
            (
                ForumPostLockType::StaffOnly,
                "staff_only",
                ["staff_only", " Staff-Only ", "STAFF"].as_slice(),
            ),
            (
                ForumPostLockType::ModeratorOnly,
                "moderator_only",
                &[
                    "moderator_only",
                    "moderator-only",
                    "Moderator",
                    "moderators_only",
                ],
            ),
        ] {
            assert_eq!(lock_type.to_string(), canonical);
            assert_eq!(serde_json::to_value(lock_type).unwrap(), canonical);
            for spelling in spellings {
                assert_eq!(spelling.parse(), Ok(lock_type), "{spelling}");
            }
        }
        for invalid in ["", "everyone", "staff only"] {
            assert_eq!(
                invalid.parse::<ForumPostLockType>(),
                Err("invalid forum post lock type")
            );
        }
    }
}
