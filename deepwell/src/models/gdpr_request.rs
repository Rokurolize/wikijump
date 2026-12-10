use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "gdpr_request")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub request_id: i64,
    pub user_id: i64,
    #[sea_orm(column_type = "Text")]
    pub request_type: String,
    #[sea_orm(column_type = "Text")]
    pub status: String,
    pub anonymize_revisions: bool,
    #[sea_orm(column_type = "Text", nullable)]
    pub reason: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub requested_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub completed_at: Option<TimeDateTimeWithTimeZone>,
    pub summary: Json,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::user::Entity",
        from = "Column::UserId",
        to = "super::user::Column::UserId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    User,
}

impl Related<super::user::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::User.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
