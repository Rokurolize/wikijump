use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "mass_rollback_batch")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub batch_id: i64,
    pub site_id: i64,
    pub target_user_id: i64,
    pub initiated_by: i64,
    pub window_seconds: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub cutoff_at: Option<TimeDateTimeWithTimeZone>,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
    #[sea_orm(column_type = "Text")]
    pub status: String,
    pub summary: Json,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub undone_at: Option<TimeDateTimeWithTimeZone>,
    pub undone_by: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
