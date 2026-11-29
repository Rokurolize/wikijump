use sea_orm::DeriveValueType;
use serde::{Deserialize, Serialize};
use strum_macros::{Display, EnumString};

#[derive(
    DeriveValueType,
    Serialize,
    Deserialize,
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    EnumString,
    Display,
)]
#[sea_orm(value_type = "String")]
#[strum(serialize_all = "snake_case", ascii_case_insensitive)]
#[serde(rename_all = "snake_case")]
pub enum FilterMatchKind {
    Regex,
    Substring,
}

impl Default for FilterMatchKind {
    fn default() -> Self {
        FilterMatchKind::Regex
    }
}

#[derive(
    DeriveValueType,
    Serialize,
    Deserialize,
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    EnumString,
    Display,
)]
#[sea_orm(value_type = "String")]
#[strum(serialize_all = "snake_case", ascii_case_insensitive)]
#[serde(rename_all = "snake_case")]
pub enum FilterSeverity {
    Block,
    Flag,
}

impl Default for FilterSeverity {
    fn default() -> Self {
        FilterSeverity::Block
    }
}
