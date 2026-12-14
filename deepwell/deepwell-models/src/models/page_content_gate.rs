use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "page_content_gate")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub page_id: i64,
    #[sea_orm(primary_key, auto_increment = false)]
    pub content_gate_id: i64,
    pub applied_by_user_id: Option<i64>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::page::Entity",
        from = "Column::PageId",
        to = "super::page::Column::PageId",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    Page,
    #[sea_orm(
        belongs_to = "super::site_content_gate::Entity",
        from = "Column::ContentGateId",
        to = "super::site_content_gate::Column::ContentGateId",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    SiteContentGate,
}

impl Related<super::page::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Page.def()
    }
}

impl Related<super::site_content_gate::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::SiteContentGate.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
