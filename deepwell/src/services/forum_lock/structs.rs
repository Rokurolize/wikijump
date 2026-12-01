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
use serde::Deserialize;
use std::net::IpAddr;
use time::OffsetDateTime;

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
