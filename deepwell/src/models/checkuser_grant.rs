use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "checkuser_grant")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub grant_id: i64,
    pub site_id: Option<i64>,
    pub user_id: i64,
    pub granted_by: i64,
    #[sea_orm(column_type = "Text")]
    pub acknowledgment_text: String,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
    #[serde(with = "time::serde::rfc3339")]
    pub granted_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<TimeDateTimeWithTimeZone>,
    pub revoked_by: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
