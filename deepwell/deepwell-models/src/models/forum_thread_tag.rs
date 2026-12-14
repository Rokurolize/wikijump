use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "forum_thread_tag")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub forum_thread_tag_id: i64,
    pub site_id: i64,
    pub forum_thread_id: i64,
    #[sea_orm(column_type = "Text")]
    pub tag: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    pub created_by: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
