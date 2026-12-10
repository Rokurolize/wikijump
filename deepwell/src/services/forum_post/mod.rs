/*
 * services/forum_post/mod.rs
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

mod compat_query;
mod notifications;
mod service;
mod source;
mod structs;

pub use self::compat_query::{
    ForumPostGetInput, ForumPostIdInput, ForumPostPageSummary, ForumPostPageSummaryInput,
    ForumPostSelectInput, WikidotForumPost, forum_post_get, forum_post_page_summary,
    forum_post_select,
};
pub use self::notifications::{
    ForumReplyNotificationListView, ListForumReplyNotifications,
    MarkAllForumReplyNotificationsReadOutput, MarkForumReplyNotificationRead,
    RecordReplyNotification, list_reply_notifications, mark_all_reply_notifications_read,
    mark_reply_notification_read, record_reply_notification, should_notify_reply_author,
};
pub use self::service::{
    ForumPostService, evaluate_forum_post_delete_permission, evaluate_necropost_status,
};
pub use self::source::{ForumPostSource, ForumPostSourceInput, forum_post_source_get};
pub use self::structs::{
    CreateForumPost, CreateForumPostOutput, DeleteForumPost, GetForumPost,
    NecropostCheckOutput, NecropostStatus, UpdateForumPost, UpdateForumPostBody,
    UpdateForumPostOutput,
};
