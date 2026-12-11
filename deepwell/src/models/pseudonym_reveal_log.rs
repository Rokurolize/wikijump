use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "pseudonym_reveal_log")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub reveal_id: i64,
    pub pseudonym_id: i64,
    pub site_id: i64,
    pub revealed_by: i64,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
