use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "message_warrant")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub message_warrant_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: TimeDateTimeWithTimeZone,
    pub issued_by_user_id: i64,
    pub revoked_by_user_id: Option<i64>,
    pub disciplinary_item_id: Option<i64>,
    #[sea_orm(column_type = "Text")]
    pub disciplinary_reference: String,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
    pub target_user_id: Option<i64>,
    pub counterparty_user_id: Option<i64>,
    #[sea_orm(column_type = "Text", nullable)]
    pub target_record_id: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub window_start: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub window_end: Option<TimeDateTimeWithTimeZone>,
    pub matched_message_count: i64,
    pub execution_count: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_executed_at: Option<TimeDateTimeWithTimeZone>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
