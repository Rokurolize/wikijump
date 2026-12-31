use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MassRollbackWindow {
    Hours6,
    Hours12,
    Day1,
    Days7,
    AllTime,
    Custom { seconds: i64 },
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MassRollbackItemKind {
    ForumPost,
    ForumThread,
    PageDraft,
    PageCreated,
    PageRevision,
}

impl MassRollbackItemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ForumPost => "forum_post",
            Self::ForumThread => "forum_thread",
            Self::PageDraft => "page_draft",
            Self::PageCreated => "page_created",
            Self::PageRevision => "page_revision",
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MassRollbackAction {
    Deleted,
    RevertedAndHidden,
    SkippedNotLatest,
}

impl MassRollbackAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deleted => "deleted",
            Self::RevertedAndHidden => "reverted_and_hidden",
            Self::SkippedNotLatest => "skipped_not_latest",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassRollbackPreviewInput {
    pub site_id: i64,
    pub target_user_id: i64,
    pub window: MassRollbackWindow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassRollbackPlannedItem {
    pub kind: MassRollbackItemKind,
    pub item_id: i64,
    pub label: String,
    pub planned_action: MassRollbackAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MassRollbackSummary {
    pub forum_posts_deleted: u64,
    pub forum_threads_deleted: u64,
    pub page_drafts_deleted: u64,
    pub pages_deleted: u64,
    pub revisions_reverted_and_hidden: u64,
    pub revisions_skipped_not_latest: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassRollbackPreviewOutput {
    pub site_id: i64,
    pub target_user_id: i64,
    pub window_seconds: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub cutoff_at: Option<OffsetDateTime>,
    pub target_is_staff: bool,
    pub member_duration_seconds: Option<i64>,
    /// True when the target user has been a site member for more than 7 days
    /// (UI displays membership tenure in red to prevent accidental mass rollback of established members).
    pub tenure_warning: bool,
    pub summary: MassRollbackSummary,
    pub planned_items: Vec<MassRollbackPlannedItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassRollbackExecuteInput {
    pub site_id: i64,
    pub target_user_id: i64,
    pub window: MassRollbackWindow,
    pub reason: String,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassRollbackUndoInput {
    pub batch_id: i64,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassRollbackBatchView {
    pub batch_id: i64,
    pub site_id: i64,
    pub target_user_id: i64,
    pub initiated_by: i64,
    pub window_seconds: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub cutoff_at: Option<OffsetDateTime>,
    pub reason: String,
    pub status: String,
    pub summary: MassRollbackSummary,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub undone_at: Option<OffsetDateTime>,
    pub undone_by: Option<i64>,
}

fn default_loopback() -> IpAddr {
    IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_without_an_address_or_actor_come_from_the_local_system() {
        let execute: MassRollbackExecuteInput = serde_json::from_str(
            r#"{"site_id":1,"target_user_id":2,"window":{"kind":"custom","seconds":60},"reason":"spam"}"#,
        )
        .unwrap();
        assert_eq!(execute.window, MassRollbackWindow::Custom { seconds: 60 });
        assert_eq!(execute.actor_user_id, 0);
        assert_eq!(execute.ip_address.to_string(), "127.0.0.1");

        let undo: MassRollbackUndoInput =
            serde_json::from_str(r#"{"batch_id":9,"ip_address":"192.0.2.1"}"#).unwrap();
        assert_eq!(undo.batch_id, 9);
        assert_eq!(undo.ip_address.to_string(), "192.0.2.1");
    }
}
