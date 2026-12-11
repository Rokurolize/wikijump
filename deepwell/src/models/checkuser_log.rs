use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "checkuser_log")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub log_id: i64,
    pub site_id: Option<i64>,
    pub investigator_id: i64,
    #[sea_orm(column_type = "Text")]
    pub target_type: String,
    pub target_user_id: Option<i64>,
    #[sea_orm(column_type = "Text", nullable)]
    pub target_ip_label: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub public_reason: String,
    pub result_count: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
