/*
 * services/anonymization/structs.rs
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

use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Deserialize, Debug, Clone)]
pub struct AnonymizePagesInput {
    pub site_id: i64,
    pub page_ids: Vec<i64>,
    #[serde(default)]
    pub target_user_id: Option<i64>,
    pub actor_user_id: i64,
    #[serde(default)]
    pub reason: String,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct AnonymizePagesOutput {
    pub site_id: i64,
    pub pages_processed: usize,
    pub page_revisions_anonymized: u64,
    pub file_revisions_anonymized: u64,
    pub attributions_removed: u64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct AnonymizeUserInput {
    pub user_id: i64,
    #[serde(default)]
    pub delete_user: bool,
    pub actor_user_id: i64,
    #[serde(default)]
    pub reason: String,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct AnonymizeUserOutput {
    pub user_id: i64,
    pub page_revisions_anonymized: u64,
    pub file_revisions_anonymized: u64,
    pub forum_post_revisions_anonymized: u64,
    pub votes_anonymized: u64,
    pub attributions_removed: u64,
    pub account_deleted: bool,
}
