use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "forum_critique_workflow")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub workflow_id: i64,
    pub site_id: i64,
    pub forum_category_id: Option<i64>,
    #[sea_orm(column_type = "Text")]
    pub name: String,
    pub required_greenlights: i32,
    pub allow_self_greenlight: bool,
    #[sea_orm(column_type = "Text", nullable)]
    pub auto_tag_on_greenlight: Option<String>,
    pub draft_forum_category_id: Option<i64>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
