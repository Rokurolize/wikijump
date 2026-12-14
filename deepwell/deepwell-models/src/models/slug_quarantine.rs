use crate::types::{SlugQuarantineEntityType, SlugQuarantineStatus};
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "slug_quarantine")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub quarantine_id: i64,
    #[sea_orm(column_type = "Text")]
    pub entity_type: SlugQuarantineEntityType,
    pub entity_id: i64,
    pub site_id: Option<i64>,
    #[sea_orm(column_type = "Text")]
    pub slug: String,
    #[sea_orm(column_type = "Text")]
    pub skeleton: String,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
    #[sea_orm(column_type = "Text", nullable)]
    pub conflicting_slug: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub status: SlugQuarantineStatus,
    pub reviewed_by_user_id: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub reviewed_at: Option<TimeDateTimeWithTimeZone>,
    #[sea_orm(column_type = "Text", nullable)]
    pub review_notes: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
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
    #[sea_orm(
        belongs_to = "super::known_user::Entity",
        from = "Column::ReviewedByUserId",
        to = "super::known_user::Column::UserId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    ReviewedBy,
}

impl Related<super::site::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Site.def()
    }
}

impl Related<super::known_user::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ReviewedBy.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
