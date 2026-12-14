use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "vandalism_action")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub action_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: TimeDateTimeWithTimeZone,
    pub score_id: i64,
    pub review_item_id: i64,
    pub site_id: i64,
    pub page_id: i64,
    pub target_user_id: i64,
    pub reverted_revision_id: Option<i64>,
    pub revert_revision_id: Option<i64>,
    pub effective_score: f64,
    pub prior_flag_count: i64,
    pub actions_taken: Json,
    pub status: String,
    pub reviewed_by: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub reviewed_at: Option<TimeDateTimeWithTimeZone>,
    pub review_note: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
