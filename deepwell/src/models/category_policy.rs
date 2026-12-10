use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "category_policy")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub category_policy_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<TimeDateTimeWithTimeZone>,
    pub site_id: i64,
    #[sea_orm(column_type = "Text")]
    pub category_slug: String,
    #[sea_orm(column_type = "JsonBinary")]
    pub settings_overrides: Json,
    #[sea_orm(column_type = "JsonBinary")]
    pub content_policy: Json,
    #[sea_orm(column_type = "JsonBinary", nullable)]
    pub template_schema: Option<Json>,
    pub require_template_for_creation: bool,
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
}

impl Related<super::site::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Site.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
