use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "saml_identity_provider")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub provider_id: i64,
    #[sea_orm(column_type = "Text", unique)]
    pub slug: String,
    #[sea_orm(column_type = "Text")]
    pub display_name: String,
    #[sea_orm(column_type = "Text", unique)]
    pub entity_id: String,
    #[sea_orm(column_type = "Text")]
    pub sso_url: String,
    #[sea_orm(column_type = "Text", nullable)]
    pub slo_url: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub x509_certificate_pem: String,
    #[sea_orm(column_type = "Text")]
    pub name_id_format: String,
    #[sea_orm(column_type = "Text")]
    pub attribute_email: String,
    #[sea_orm(column_type = "Text")]
    pub attribute_username: String,
    pub enabled: bool,
    pub allow_auto_link_by_email: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<TimeDateTimeWithTimeZone>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
