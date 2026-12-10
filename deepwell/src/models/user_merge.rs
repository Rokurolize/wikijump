use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "user_merge")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub merge_id: i64,
    pub source_user_id: i64,
    pub target_user_id: i64,
    pub merged_by_user_id: i64,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
    pub summary: Json,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
