use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "message_warrant_log")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub message_warrant_log_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    pub message_warrant_id: i64,
    pub actor_user_id: i64,
    #[sea_orm(column_type = "Text")]
    pub action: String,
    pub conditions_summary: Json,
    pub matched_message_count: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
