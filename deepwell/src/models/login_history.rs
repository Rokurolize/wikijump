use crate::types::LoginAttemptOutcome;
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "login_history")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub login_history_id: i64,
    pub user_id: Option<i64>,
    #[sea_orm(column_type = "Text", nullable)]
    pub attempted_identifier: Option<String>,
    pub outcome: LoginAttemptOutcome,
    #[sea_orm(column_type = "Text", nullable)]
    pub session_token: Option<String>,
    #[sea_orm(column_type = "Inet")]
    pub ip_address: IpNetwork,
    #[sea_orm(column_type = "Text")]
    pub user_agent: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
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
    #[sea_orm(
        belongs_to = "super::session::Entity",
        from = "Column::SessionToken",
        to = "super::session::Column::SessionToken",
        on_update = "NoAction",
        on_delete = "SetNull"
    )]
    Session,
}

impl Related<super::user::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::User.def()
    }
}

impl Related<super::session::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Session.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
