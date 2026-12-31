/*
 * services/forum_critique/structs.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::types::ForumCritiqueStage;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct UpsertForumCritiqueWorkflow {
    pub site_id: i64,
    #[serde(default)]
    pub forum_category_id: Option<i64>,
    pub name: String,
    #[serde(default = "default_required_greenlights")]
    pub required_greenlights: i32,
    #[serde(default)]
    pub allow_self_greenlight: bool,
    #[serde(default)]
    pub auto_tag_on_greenlight: Option<String>,
    #[serde(default)]
    pub draft_forum_category_id: Option<i64>,
}

fn default_required_greenlights() -> i32 {
    super::DEFAULT_REQUIRED_GREENLIGHTS
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct GrantForumGreenlight {
    pub forum_thread_id: i64,
    #[serde(default)]
    pub comment: String,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RevokeForumGreenlight {
    pub forum_thread_id: i64,
    #[serde(default)]
    pub reviewer_user_id: Option<i64>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdvanceCritiqueToDraft {
    pub forum_thread_id: i64,
    #[serde(default)]
    pub draft_url: Option<String>,
    #[serde(default)]
    pub promoted_thread_id: Option<i64>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SetForumCritiqueStage {
    pub forum_thread_id: i64,
    pub stage: ForumCritiqueStage,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ForumGreenlightView {
    pub greenlight_id: i64,
    pub reviewer_user_id: i64,
    pub comment: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ForumCritiqueView {
    pub forum_thread_id: i64,
    pub site_id: i64,
    pub workflow_id: Option<i64>,
    pub stage: ForumCritiqueStage,
    pub required_greenlights: i32,
    pub active_greenlight_count: usize,
    pub is_greenlighted: bool,
    pub greenlights: Vec<ForumGreenlightView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub promoted_thread_id: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn workflow_requests_default_to_two_greenlights_from_other_users() {
        let input: UpsertForumCritiqueWorkflow =
            serde_json::from_value(json!({"site_id": 1, "name": "Critique"})).unwrap();
        assert_eq!(
            input,
            UpsertForumCritiqueWorkflow {
                site_id: 1,
                forum_category_id: None,
                name: "Critique".to_owned(),
                required_greenlights: 2,
                allow_self_greenlight: false,
                auto_tag_on_greenlight: None,
                draft_forum_category_id: None,
            },
        );
    }
}
