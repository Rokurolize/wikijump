use crate::models::notification::Model as NotificationModel;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationCategory {
    PrivateMessage,
    SiteApplication,
    Forum,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKind {
    ForumReply,
    ForumMention,
    PrivateMessage,
    SiteInvitation,
    SiteApplication,
    TranslationSourceChanged,
    PageWatchEdit,
    PageWatchMove,
    PageWatchDelete,
    PageWatchDiscussion,
    System,
}

impl NotificationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ForumReply => "forum_reply",
            Self::ForumMention => "forum_mention",
            Self::PrivateMessage => "private_message",
            Self::SiteInvitation => "site_invitation",
            Self::SiteApplication => "site_application",
            Self::TranslationSourceChanged => "translation_source_changed",
            Self::PageWatchEdit => "page_watch_edit",
            Self::PageWatchMove => "page_watch_move",
            Self::PageWatchDelete => "page_watch_delete",
            Self::PageWatchDiscussion => "page_watch_discussion",
            Self::System => "system",
        }
    }

    pub fn category(self) -> NotificationCategory {
        match self {
            Self::PrivateMessage => NotificationCategory::PrivateMessage,
            Self::SiteApplication => NotificationCategory::SiteApplication,
            Self::ForumReply | Self::ForumMention => NotificationCategory::Forum,
            Self::SiteInvitation
            | Self::TranslationSourceChanged
            | Self::PageWatchEdit
            | Self::PageWatchMove
            | Self::PageWatchDelete
            | Self::PageWatchDiscussion
            | Self::System => NotificationCategory::System,
        }
    }

    pub fn counts_toward_indicator(self) -> bool {
        !matches!(self, Self::SiteApplication)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingSiteApplicationSummary {
    pub site_id: i64,
    pub site_name: String,
    pub site_slug: String,
    pub pending_count: u64,
    pub category: NotificationCategory,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct CreateNotification {
    pub user_id: i64,
    pub site_id: Option<i64>,
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
    pub url: Option<String>,
    pub actor_user_id: Option<i64>,
    pub forum_thread_id: Option<i64>,
    pub forum_post_id: Option<i64>,
}

#[derive(Clone, Copy, Debug)]
pub struct NotifyForumReply<'a> {
    pub recipient_user_id: i64,
    pub actor_user_id: i64,
    pub site_id: i64,
    pub forum_thread_id: i64,
    pub forum_post_id: i64,
    pub thread_title: &'a str,
    pub post_title: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageWatchEventKind<'a> {
    Edited,
    Moved {
        old_slug: &'a str,
    },
    Deleted,
    DiscussionPost {
        forum_thread_id: i64,
        forum_post_id: i64,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct NotifyPageWatchers<'a> {
    pub site_id: i64,
    pub page_id: i64,
    pub page_slug: &'a str,
    pub page_title: &'a str,
    pub actor_user_id: i64,
    pub event: PageWatchEventKind<'a>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ListNotifications {
    pub user_id: i64,
    #[serde(default)]
    pub unread_only: bool,
    #[serde(default)]
    pub kind: Option<NotificationKind>,
    #[serde(default)]
    pub limit: Option<u64>,
    #[serde(default)]
    pub offset: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct NotificationListView {
    pub notifications: Vec<NotificationModel>,
    pub total_count: u64,
    pub unread_count: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnreadCountOutput {
    pub unread_count: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MarkAllReadOutput {
    pub updated_count: u64,
}
