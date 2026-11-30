use sea_orm::prelude::TimeDateTimeWithTimeZone;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::net::IpAddr;
#[derive(Deserialize, Debug, Clone)]
pub struct ListModerationReviewItems {
    pub site_id: Option<i64>,
    pub status: Option<String>,
    pub item_type: Option<String>,
    pub object_type: Option<String>,
    pub cursor: Option<i64>,
    pub limit: Option<u64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetModerationReviewItem {
    pub review_item_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ResolveModerationReviewItem {
    pub review_item_id: i64,
    pub outcome: String,
    pub resolution_note: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ContentFlagWarning {
    pub field: String,
    pub reason_category: String,
    pub public_reason: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ModerationReviewItemView {
    pub review_item_id: i64,
    pub created_at: TimeDateTimeWithTimeZone,
    pub updated_at: TimeDateTimeWithTimeZone,
    pub resolved_at: Option<TimeDateTimeWithTimeZone>,
    pub site_id: Option<i64>,
    pub item_type: String,
    pub object_type: String,
    pub object_id: String,
    pub filter_id: Option<i64>,
    pub field: Option<String>,
    pub status: String,
    pub resolution_outcome: Option<String>,
    pub resolved_by: Option<i64>,
    pub resolution_note: Option<String>,
    pub occurrence_count: i64,
    pub reporter_user_id: Option<i64>,
    pub report_reason: Option<String>,
    pub report_body: Option<String>,
    pub resolution_note_visibility: String,
    pub vandalism_score_id: Option<i64>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ModerationReviewIncidenceView {
    pub incidence_id: i64,
    pub review_item_id: i64,
    pub created_at: TimeDateTimeWithTimeZone,
    pub actor_user_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip_address: Option<IpAddr>,
    pub filter_id: i64,
    pub severity: String,
    pub object_type: String,
    pub object_id: String,
    pub field: String,
    pub public_reason: Option<String>,
    pub submitted_value: String,
    pub context: JsonValue,
}

#[derive(Serialize, Debug, Clone)]
pub struct ModerationReviewItemListView {
    pub items: Vec<ModerationReviewItemView>,
    pub next_cursor: Option<i64>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ModerationReviewItemDetailView {
    pub item: ModerationReviewItemView,
    pub incidences: Vec<ModerationReviewIncidenceView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vandalism_score: Option<crate::services::vandalism::VandalismScoreView>,
}
