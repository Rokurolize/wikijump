use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "vandalism_score")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub score_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    pub site_id: i64,
    pub page_id: i64,
    pub revision_id: i64,
    pub actor_user_id: Option<i64>,
    pub event_type: String,
    pub score: f64,
    pub threshold: f64,
    pub flagged: bool,
    pub model_version: String,
    pub heuristic_version: String,
    pub config_snapshot: Json,
    pub factors: Json,
    pub inputs: Json,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
