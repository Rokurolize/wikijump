use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "page_move_history")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub page_move_history_id: i64,
    pub site_id: i64,
    pub page_id: i64,
    pub revision_id: i64,
    pub moved_by_user_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub moved_at: TimeDateTimeWithTimeZone,
    pub from_category_id: i64,
    #[sea_orm(column_type = "Text")]
    pub from_slug: String,
    pub to_category_id: i64,
    #[sea_orm(column_type = "Text")]
    pub to_slug: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::site::Entity",
        from = "Column::SiteId",
        to = "super::site::Column::SiteId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    Site,
    #[sea_orm(
        belongs_to = "super::page::Entity",
        from = "Column::PageId",
        to = "super::page::Column::PageId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    Page,
    #[sea_orm(
        belongs_to = "super::page_revision::Entity",
        from = "Column::RevisionId",
        to = "super::page_revision::Column::RevisionId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    Revision,
    #[sea_orm(
        belongs_to = "super::known_user::Entity",
        from = "Column::MovedByUserId",
        to = "super::known_user::Column::UserId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    MovedBy,
}

impl Related<super::site::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Site.def()
    }
}

impl Related<super::page::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Page.def()
    }
}

impl Related<super::page_revision::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Revision.def()
    }
}

impl Related<super::known_user::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::MovedBy.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
