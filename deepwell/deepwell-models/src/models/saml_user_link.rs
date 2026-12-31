use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "saml_user_link")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub saml_user_link_id: i64,
    pub provider_id: i64,
    pub user_id: i64,
    #[sea_orm(column_type = "Text")]
    pub external_subject: String,
    #[sea_orm(column_type = "Text", nullable)]
    pub external_email: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_login_at: Option<TimeDateTimeWithTimeZone>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::saml_identity_provider::Entity",
        from = "Column::ProviderId",
        to = "super::saml_identity_provider::Column::ProviderId",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    Provider,
    #[sea_orm(
        belongs_to = "super::user::Entity",
        from = "Column::UserId",
        to = "super::user::Column::UserId",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    User,
}

impl ActiveModelBehavior for ActiveModel {}
