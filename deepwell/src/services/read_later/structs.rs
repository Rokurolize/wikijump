use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone)]
pub struct AddReadLaterInput {
    pub user_id: i64,
    pub page_id: i64,
    #[serde(default)]
    pub position: Option<usize>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RemoveReadLaterInput {
    pub user_id: i64,
    pub page_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ReorderReadLaterInput {
    pub user_id: i64,
    pub page_ids: Vec<i64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct MoveReadLaterInput {
    pub user_id: i64,
    pub page_id: i64,
    pub position: usize,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListReadLaterInput {
    pub user_id: i64,
    #[serde(default)]
    pub site_id: Option<i64>,
    #[serde(default)]
    pub limit: Option<u64>,
    #[serde(default)]
    pub offset: Option<u64>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ReadLaterEntry {
    pub read_later_id: i64,
    pub user_id: i64,
    pub page_id: i64,
    pub site_id: i64,
    pub page_slug: String,
    pub position: i32,
    pub note: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ListReadLaterOutput {
    pub items: Vec<ReadLaterEntry>,
    pub total_count: usize,
    pub has_more: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct RemoveReadLaterOutput {
    pub removed: bool,
    pub remaining_count: usize,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ReorderReadLaterOutput {
    pub page_ids: Vec<i64>,
}
