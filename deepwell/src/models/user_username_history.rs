use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "user_username_history")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub history_id: i64,
    pub user_id: i64,
    #[sea_orm(column_type = "Text")]
    pub previous_name: String,
    #[sea_orm(column_type = "Text")]
    pub previous_slug: String,
    #[sea_orm(column_type = "Text")]
    pub new_name: String,
    #[sea_orm(column_type = "Text")]
    pub new_slug: String,
    pub changed_by: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub changed_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::user::Entity",
        from = "Column::UserId",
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
