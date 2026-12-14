use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "wikidot_user_bridge")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub bridge_id: i64,
    #[sea_orm(unique)]
    pub wikijump_user_id: i64,
    #[sea_orm(unique)]
    pub wikidot_user_id: i32,
    #[sea_orm(column_type = "Text")]
    pub wikidot_username: String,
    #[sea_orm(column_type = "Text")]
    pub wikidot_slug: String,
    pub sync_profile_fields: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_synced_at: Option<TimeDateTimeWithTimeZone>,
    #[sea_orm(column_type = "Text")]
    pub last_sync_status: String,
    #[sea_orm(column_type = "Text", nullable)]
    pub last_sync_error: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub verified_via: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<TimeDateTimeWithTimeZone>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::user::Entity",
        from = "Column::WikijumpUserId",
        to = "super::user::Column::UserId",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    User,
}

impl Related<super::user::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::User.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
