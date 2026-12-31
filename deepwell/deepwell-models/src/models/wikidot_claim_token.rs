use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "wikidot_claim_token")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub wikidot_claim_token_id: i64,
    pub wikidot_user_id: i32,
    #[sea_orm(column_type = "Text")]
    pub proof_kind: String,
    #[sea_orm(column_type = "Text")]
    pub token_hash: String,
    #[sea_orm(column_type = "Text", nullable)]
    pub challenge_nonce: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub verified_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub consumed_at: Option<TimeDateTimeWithTimeZone>,
    #[sea_orm(column_type = "Inet")]
    #[serde(with = "super::ip_network_serde")]
    pub created_ip: IpNetwork,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::wikidot_user::Entity",
        from = "Column::WikidotUserId",
        to = "super::wikidot_user::Column::UserId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    WikidotUser,
}

impl ActiveModelBehavior for ActiveModel {}
