use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "forum_reply_notification")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub forum_reply_notification_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub read_at: Option<TimeDateTimeWithTimeZone>,
    pub site_id: i64,
    pub forum_thread_id: i64,
    pub parent_post_id: i64,
    pub reply_post_id: i64,
    pub recipient_user_id: i64,
    pub replier_user_id: i64,
    #[sea_orm(column_type = "Text")]
    pub reply_title: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
