use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "site_family")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub site_family_id: i64,
    #[sea_orm(column_type = "Text", unique)]
    pub slug: String,
    #[sea_orm(column_type = "Text")]
    pub name: String,
    #[sea_orm(column_type = "Text")]
    pub description: String,
    pub mirror_staff_roles: bool,
    pub mirror_page_permissions: bool,
    pub mirror_categories: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<TimeDateTimeWithTimeZone>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::site_family_member::Entity")]
    SiteFamilyMember,
}

impl Related<super::site_family_member::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::SiteFamilyMember.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
