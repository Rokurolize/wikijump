use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "role")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub role_id: i64,
    pub site_id: i64,
    #[sea_orm(column_type = "Text")]
    pub name: String,
    #[sea_orm(column_type = "Text")]
    pub description: String,
    pub from_wikidot: bool,
    pub is_virtual: bool,
    pub require_mfa: bool,
    pub parent_role_id: Option<i64>,
    pub revision: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub deleted_at: Option<TimeDateTimeWithTimeZone>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "Entity",
        from = "Column::ParentRoleId",
        to = "Column::RoleId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    ParentRole,
    #[sea_orm(
        belongs_to = "super::site::Entity",
        from = "Column::SiteId",
        to = "super::site::Column::SiteId",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    Site,
    #[sea_orm(has_many = "super::user_role::Entity")]
    UserRole,
}

impl ActiveModelBehavior for ActiveModel {}

#[test]
fn assignments_join_on_their_role_id() {
    use sea_orm::{DbBackend, JoinType, QuerySelect, QueryTrait};

    let statement = Entity::find()
        .select_only()
        .column(Column::RoleId)
        .join(JoinType::InnerJoin, Relation::UserRole.def())
        .build(DbBackend::Postgres);

    assert_eq!(
        statement.to_string(),
        r#"SELECT "role"."role_id" FROM "role" INNER JOIN "user_role" ON "role"."role_id" = "user_role"."role_id""#,
    );
}
