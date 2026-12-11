/*
 * services/recommendation/structs.rs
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

use std::collections::BTreeSet;

#[derive(Deserialize, Debug, Clone)]
pub struct SimilarPagesInput {
    pub site_id: i64,
    pub page_id: i64,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UserRecommendationsInput {
    pub site_id: i64,
    pub user_id: i64,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default = "default_true")]
    pub exclude_authored: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum RecommendationReason {
    SharedTags { tags: Vec<String> },
    SimilarVoters { overlap_count: usize },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct RecommendedPage {
    pub page_id: i64,
    pub slug: String,
    pub title: String,
    pub tags: Vec<String>,
    pub score: f64,
    pub reasons: Vec<RecommendationReason>,
}

#[derive(Debug, Clone)]
pub struct CandidateArticle {
    pub page_id: i64,
    pub slug: String,
    pub title: String,
    pub tags: Vec<String>,
    pub upvoter_ids: BTreeSet<i64>,
    pub author_user_id: Option<i64>,
}
