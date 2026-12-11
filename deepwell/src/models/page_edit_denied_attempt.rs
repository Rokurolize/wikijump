use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "page_edit_denied_attempt")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub attempt_id: i64,
    pub site_id: i64,
    pub page_id: Option<i64>,
    #[sea_orm(column_type = "Text")]
    pub slug: String,
    pub user_id: Option<i64>,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
    #[sea_orm(column_type = "Text", nullable)]
    pub source_ip_hash: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub attempted_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
