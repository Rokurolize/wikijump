use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "vandalism_user_restriction")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub restriction_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: TimeDateTimeWithTimeZone,
    pub user_id: i64,
    pub site_id: Option<i64>,
    pub vandalism_action_id: Option<i64>,
    pub rate_limit_multiplier: f64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub posting_blocked_until: Option<TimeDateTimeWithTimeZone>,
    pub frozen: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub lifted_at: Option<TimeDateTimeWithTimeZone>,
    pub lifted_by: Option<i64>,
    pub lift_reason: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
