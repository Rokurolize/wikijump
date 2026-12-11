use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "wikidot_username_capture")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub capture_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[sea_orm(column_type = "Text")]
    pub captured_wikidot_username: String,
    #[sea_orm(column_type = "Text", unique)]
    pub captured_wikidot_slug: String,
    pub captured_wikidot_user_id: Option<i64>,
    pub beneficiary_user_id: i64,
    pub approved_by_user_id: i64,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
