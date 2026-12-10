use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum LifetimeStatKind {
    PagesCreated,
    PagesDeleted,
    PageRevisions,
    ForumPostsCreated,
    ForumPostsDeleted,
    ForumPostRevisions,
    VotesCastUp,
    VotesCastDown,
    VotesCastStars,
    VotesRemoved,
    TagsAdded,
    TagsRemoved,
    Logins,
    Logouts,
    PagesViewed,
    PmsSent,
    PmsReceived,
}

impl LifetimeStatKind {
    pub fn column_name(self) -> &'static str {
        match self {
            Self::PagesCreated => "pages_created",
            Self::PagesDeleted => "pages_deleted",
            Self::PageRevisions => "page_revisions",
            Self::ForumPostsCreated => "forum_posts_created",
            Self::ForumPostsDeleted => "forum_posts_deleted",
            Self::ForumPostRevisions => "forum_post_revisions",
            Self::VotesCastUp => "votes_cast_up",
            Self::VotesCastDown => "votes_cast_down",
            Self::VotesCastStars => "votes_cast_stars",
            Self::VotesRemoved => "votes_removed",
            Self::TagsAdded => "tags_added",
            Self::TagsRemoved => "tags_removed",
            Self::Logins => "logins",
            Self::Logouts => "logouts",
            Self::PagesViewed => "pages_viewed",
            Self::PmsSent => "pms_sent",
            Self::PmsReceived => "pms_received",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct GetLifetimeStatsInput {
    pub user_id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UserLifetimeStatsReport {
    pub user_id: i64,
    pub pages_created: i64,
    pub pages_deleted: i64,
    pub page_revisions: i64,
    pub forum_posts_created: i64,
    pub forum_posts_deleted: i64,
    pub forum_post_revisions: i64,
    pub votes_cast_up: i64,
    pub votes_cast_down: i64,
    pub votes_cast_stars: i64,
    pub total_votes_cast: i64,
    pub votes_removed: i64,
    pub tags_added: i64,
    pub tags_removed: i64,
    pub logins: i64,
    pub logouts: i64,
    pub pages_viewed: i64,
    pub pms_sent: i64,
    pub pms_received: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
}

impl UserLifetimeStatsReport {
    pub fn empty(user_id: i64) -> Self {
        Self {
            user_id,
            pages_created: 0,
            pages_deleted: 0,
            page_revisions: 0,
            forum_posts_created: 0,
            forum_posts_deleted: 0,
            forum_post_revisions: 0,
            votes_cast_up: 0,
            votes_cast_down: 0,
            votes_cast_stars: 0,
            total_votes_cast: 0,
            votes_removed: 0,
            tags_added: 0,
            tags_removed: 0,
            logins: 0,
            logouts: 0,
            pages_viewed: 0,
            pms_sent: 0,
            pms_received: 0,
            updated_at: None,
        }
    }
}
