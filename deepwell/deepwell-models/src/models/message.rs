use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "message")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub internal_id: i64,
    #[sea_orm(column_type = "Text")]
    pub record_id: String,
    pub user_id: i64,
    pub flag_read: bool,
    pub flag_inbox: bool,
    pub flag_outbox: bool,
    pub flag_self: bool,
    pub flag_trash: bool,
    pub flag_star: bool,
    pub tags: Vec<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::known_user::Entity",
        from = "Column::UserId",
        to = "super::known_user::Column::UserId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    KnownUser,
    #[sea_orm(
        belongs_to = "super::message_record::Entity",
        from = "Column::RecordId",
        to = "super::message_record::Column::ExternalId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    MessageRecord,
}

impl Related<super::message_record::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::MessageRecord.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

#[test]
fn records_join_on_their_external_id() {
    use sea_orm::{DbBackend, QuerySelect, QueryTrait};

    let statement = Entity::find()
        .inner_join(super::message_record::Entity)
        .select_only()
        .column(Column::InternalId)
        .build(DbBackend::Postgres);

    assert_eq!(
        statement.to_string(),
        r#"SELECT "message"."internal_id" FROM "message" INNER JOIN "message_record" ON "message"."record_id" = "message_record"."external_id""#,
    );
}
