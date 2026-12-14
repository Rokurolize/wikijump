use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "site_content_gate")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub content_gate_id: i64,
    pub site_id: i64,
    #[sea_orm(column_type = "Text")]
    pub tag: String,
    #[sea_orm(column_type = "Text")]
    pub label: String,
    #[sea_orm(column_type = "Text")]
    pub warning_message: String,
    pub min_age: Option<i16>,
    pub require_membership: bool,
    pub require_authenticated: bool,
    pub allowed_editor_role_ids: Vec<i64>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<TimeDateTimeWithTimeZone>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::site::Entity",
        from = "Column::SiteId",
        to = "super::site::Column::SiteId",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    Site,
    #[sea_orm(has_many = "super::page_content_gate::Entity")]
    PageContentGate,
}

impl Related<super::site::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Site.def()
    }
}

impl Related<super::page_content_gate::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::PageContentGate.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
