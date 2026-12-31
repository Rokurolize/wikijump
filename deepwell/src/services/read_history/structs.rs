use sea_orm::FromQueryResult;
use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone)]
pub struct MarkReadInput {
    pub user_id: i64,
    pub site_id: i64,
    pub page_id: i64,
    #[serde(default)]
    pub revision_id: Option<i64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UnmarkReadInput {
    pub user_id: i64,
    pub page_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UnmarkReadOutput {
    pub removed: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListReadHistoryInput {
    pub user_id: i64,
    #[serde(default)]
    pub site_id: Option<i64>,
    #[serde(default)]
    pub limit: Option<u64>,
    #[serde(default)]
    pub offset: Option<u64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CheckReadHistoryInput {
    pub user_id: i64,
    pub page_ids: Vec<i64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ClearReadHistoryInput {
    pub user_id: i64,
    #[serde(default)]
    pub site_id: Option<i64>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ClearReadHistoryOutput {
    pub cleared_count: u64,
}

#[derive(FromQueryResult, Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ReadHistoryEntry {
    pub read_history_id: i64,
    pub user_id: i64,
    pub site_id: i64,
    pub page_id: i64,
    pub page_slug: String,
    pub last_read_revision_id: Option<i64>,
    pub read_count: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub first_read_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub last_read_at: OffsetDateTime,
}

#[derive(FromQueryResult, Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ReadHistoryStatus {
    pub page_id: i64,
    pub has_read: bool,
    pub read_count: i32,
    pub last_read_revision_id: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_read_at: Option<OffsetDateTime>,
    pub has_unread_updates: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ListReadHistoryOutput {
    pub items: Vec<ReadHistoryEntry>,
    pub total_count: usize,
    pub has_more: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct CheckReadHistoryOutput {
    pub statuses: Vec<ReadHistoryStatus>,
}
