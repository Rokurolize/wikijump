use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "registration_challenge")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub registration_challenge_id: i64,
    #[sea_orm(column_type = "Text", unique)]
    pub challenge_hash: String,
    #[sea_orm(column_type = "Text")]
    pub answer_hash: String,
    #[sea_orm(column_type = "Text", unique, nullable)]
    pub proof_hash: Option<String>,
    pub failed_attempts: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub consumed_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub proof_expires_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub proof_consumed_at: Option<TimeDateTimeWithTimeZone>,
    #[sea_orm(column_type = "Inet")]
    #[serde(with = "super::ip_network_serde")]
    pub created_ip: IpNetwork,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
