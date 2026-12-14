use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "site_ip_ban")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub ip_ban_id: i64,
    pub site_id: Option<i64>,
    #[sea_orm(column_type = "Text")]
    pub ban_mode: String,
    #[sea_orm(column_type = "Text")]
    pub match_key: String,
    #[sea_orm(column_type = "Text")]
    pub display_label: String,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
    pub created_by: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<TimeDateTimeWithTimeZone>,
    pub revoked_by: Option<i64>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
