use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "page_translation_link")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub translation_link_id: i64,
    pub source_site_id: i64,
    pub source_page_id: i64,
    pub target_site_id: i64,
    pub target_page_id: i64,
    pub synced_source_revision_id: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_source_change_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_notified_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
