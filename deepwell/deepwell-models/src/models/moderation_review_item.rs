use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "moderation_review_item")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub review_item_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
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
    pub dedupe_key: String,
    pub occurrence_count: i64,
    pub reporter_user_id: Option<i64>,
    pub report_reason: Option<String>,
    pub report_body: Option<String>,
    pub resolution_note_visibility: String,
    pub vandalism_score_id: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
