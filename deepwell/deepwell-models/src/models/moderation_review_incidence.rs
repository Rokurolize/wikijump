use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "moderation_review_incidence")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub incidence_id: i64,
    pub review_item_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    pub actor_user_id: Option<i64>,
    #[sea_orm(column_type = "Inet")]
    pub ip_address: IpNetwork,
    pub filter_id: i64,
    pub severity: String,
    pub object_type: String,
    pub object_id: String,
    pub field: String,
    pub public_reason: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub submitted_value: String,
    #[sea_orm(column_type = "JsonBinary")]
    pub context: Json,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::moderation_review_item::Entity",
        from = "Column::ReviewItemId",
        to = "super::moderation_review_item::Column::ReviewItemId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    ModerationReviewItem,
}

impl Related<super::moderation_review_item::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ModerationReviewItem.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
