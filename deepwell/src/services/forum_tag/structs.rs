/*
 * services/forum_tag/structs.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use serde::{Deserialize, Serialize};

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SetForumThreadTags {
    pub forum_thread_id: i64,
    pub tags: Vec<String>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ForumThreadTagMutation {
    pub forum_thread_id: i64,
    pub tag: String,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ListForumThreadsByTag {
    pub site_id: i64,
    pub tag: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ForumThreadTagsView {
    pub forum_thread_id: i64,
    pub tags: Vec<String>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SetForumPostTags {
    pub forum_post_id: i64,
    pub tags: Vec<String>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ForumPostTagMutation {
    pub forum_post_id: i64,
    pub tag: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ForumPostTagsView {
    pub forum_post_id: i64,
    pub tags: Vec<String>,
}
