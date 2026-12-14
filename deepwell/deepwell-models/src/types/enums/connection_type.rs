/*
 * types/enums/connection_type.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use sea_orm::DeriveActiveEnum;
use serde::{Deserialize, Serialize};
use strum_macros::{Display, EnumIter};

#[derive(
    EnumIter,
    Serialize,
    Deserialize,
    Debug,
    Copy,
    Clone,
    Hash,
    PartialEq,
    Eq,
    DeriveActiveEnum,
    Display,
)]
#[sea_orm(
    db_type = "Enum",
    enum_name = "connection_type",
    rename_all = "kebab-case"
)]
#[serde(rename_all = "kebab-case")]
#[strum(serialize_all = "kebab_case")]
pub enum ConnectionType {
    IncludeMessy,
    IncludeElements,
    Component,
    Link,
    Redirect,
}

impl std::str::FromStr for ConnectionType {
    type Err = strum::ParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        <Self as strum::IntoEnumIterator>::iter()
            .find(|variant| variant.to_string().eq_ignore_ascii_case(value))
            .ok_or(strum::ParseError::VariantNotFound)
    }
}

#[test]
fn name_serde() {
    use strum::IntoEnumIterator;

    for variant in ConnectionType::iter() {
        let output = serde_json::to_string(&variant).expect("Unable to serialize JSON");
        let serde_name: String =
            serde_json::from_str(&output).expect("Unable to deserialize JSON");

        assert_eq!(
            serde_name,
            variant.to_string(),
            "Serde name does not match variant name",
        );

        let database_value = sea_orm::ActiveEnum::to_value(&variant);
        assert_eq!(database_value.type_name.as_ref(), "connection_type");
        assert_eq!(database_value.value.as_ref(), serde_name.as_str());

        let converted: ConnectionType =
            serde_name.as_str().parse().expect("Could not convert item");

        assert_eq!(converted, variant, "Converted item does not match variant");
    }
}
