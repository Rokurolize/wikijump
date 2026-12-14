use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "mass_rollback_item")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub item_record_id: i64,
    pub batch_id: i64,
    #[sea_orm(column_type = "Text")]
    pub item_kind: String,
    pub item_id: i64,
    #[sea_orm(column_type = "Text")]
    pub action_taken: String,
    pub previous_state: Json,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
