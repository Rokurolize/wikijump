use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "page_series_entry")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub page_series_entry_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    pub page_series_id: i64,
    pub page_id: i64,
    pub position: i32,
    #[sea_orm(column_type = "Text", nullable)]
    pub label: Option<String>,
    pub added_by_user_id: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::page_series::Entity",
        from = "Column::PageSeriesId",
        to = "super::page_series::Column::PageSeriesId",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    PageSeries,
    #[sea_orm(
        belongs_to = "super::page::Entity",
        from = "Column::PageId",
        to = "super::page::Column::PageId",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    Page,
}

impl Related<super::page_series::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::PageSeries.def()
    }
}

impl Related<super::page::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Page.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
