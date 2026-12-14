use crate::types::SiteFamilyRole;
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "site_family_member")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub site_family_member_id: i64,
    pub site_family_id: i64,
    #[sea_orm(unique)]
    pub site_id: i64,
    #[sea_orm(column_type = "Text")]
    pub role: SiteFamilyRole,
    #[sea_orm(column_type = "Text", nullable)]
    pub role_label: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<TimeDateTimeWithTimeZone>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::site_family::Entity",
        from = "Column::SiteFamilyId",
        to = "super::site_family::Column::SiteFamilyId",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    SiteFamily,
    #[sea_orm(
        belongs_to = "super::site::Entity",
        from = "Column::SiteId",
        to = "super::site::Column::SiteId",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    Site,
}

impl Related<super::site_family::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::SiteFamily.def()
    }
}

impl Related<super::site::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Site.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
