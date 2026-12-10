/*
 * services/vote/structs.rs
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

use std::net::IpAddr;
use time::OffsetDateTime;

pub type VoteValue = i16;

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct CreateVote {
    pub page_id: i64,
    pub user_id: i64,
    pub value: VoteValue,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct GetVote {
    pub page_id: i64,
    pub user_id: i64,
}

#[derive(Deserialize, Debug, Copy, Clone)]
#[serde(tag = "type", content = "id")]
pub enum VoteHistoryKind {
    Page(i64),
    User(i64),
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct GetVoteHistory {
    #[serde(flatten)]
    pub kind: VoteHistoryKind,
    pub start_id: i64,
    pub deleted: Option<bool>,
    pub disabled: Option<bool>,
    pub limit: u64,
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub descending: bool,
    #[serde(default)]
    pub site_id: Option<i64>,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct CountVoteHistory {
    #[serde(flatten)]
    pub kind: VoteHistoryKind,
    pub start_id: i64,
    pub deleted: Option<bool>,
    pub disabled: Option<bool>,
    #[serde(default)]
    pub site_id: Option<i64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct VoteAction {
    pub page_id: i64,
    pub user_id: i64,
    pub enable: bool,
    pub acting_user_id: i64,
    pub reason: String,
    #[serde(default)]
    pub ip_address: Option<IpAddr>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct BatchVoteAction {
    pub site_id: i64,
    pub user_id: i64,
    pub enable: bool,
    pub acting_user_id: i64,
    pub reason: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub since: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub until: Option<OffsetDateTime>,
    #[serde(default)]
    pub ip_address: Option<IpAddr>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct BatchVoteActionOutput {
    pub affected_votes: u64,
    pub affected_page_ids: Vec<i64>,
    pub enabled: bool,
    pub reason: String,
}
