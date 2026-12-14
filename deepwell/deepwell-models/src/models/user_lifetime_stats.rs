use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "user_lifetime_stats")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub user_id: i64,
    pub pages_created: i64,
    pub pages_deleted: i64,
    pub page_revisions: i64,
    pub forum_posts_created: i64,
    pub forum_posts_deleted: i64,
    pub forum_post_revisions: i64,
    pub votes_cast_up: i64,
    pub votes_cast_down: i64,
    pub votes_cast_stars: i64,
    pub votes_removed: i64,
    pub tags_added: i64,
    pub tags_removed: i64,
    pub logins: i64,
    pub logouts: i64,
    pub pages_viewed: i64,
    pub pms_sent: i64,
    pub pms_received: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
