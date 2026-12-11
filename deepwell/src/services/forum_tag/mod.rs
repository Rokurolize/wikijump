/*
 * services/forum_tag/mod.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

mod service;
mod structs;

pub use self::service::{
    ForumTagService, MAX_FORUM_TAG_LENGTH, MAX_FORUM_TAGS_PER_ITEM, diff_forum_tags,
    is_hidden_forum_tag, normalize_forum_tag, normalize_forum_tag_list,
};
pub use self::structs::{
    ForumPostTagMutation, ForumPostTagsView, ForumThreadTagMutation, ForumThreadTagsView,
    ListForumThreadsByTag, SetForumPostTags, SetForumThreadTags,
};
