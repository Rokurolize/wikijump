/*
 * types/enums/user_type.rs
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

use sea_orm::DeriveValueType;
use serde::{Deserialize, Serialize};
use strum_macros::{Display, EnumIter, EnumString};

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
    DeriveValueType,
    EnumString,
    Display,
)]
#[sea_orm(value_type = "String")]
#[serde(rename_all = "kebab-case")]
#[strum(serialize_all = "kebab_case", ascii_case_insensitive)]
pub enum UserType {
    Regular,
    System,
    Site,
    Bot,
    Memorial,
}

#[cfg(test)]
mod tests {
    use super::UserType;
    use std::str::FromStr;

    #[test]
    fn memorial_user_type_round_trips_string_and_json() {
        assert_eq!(UserType::Memorial.to_string(), "memorial");
        assert_eq!(UserType::from_str("memorial").unwrap(), UserType::Memorial);
        let json = serde_json::to_string(&UserType::Memorial).unwrap();
        assert_eq!(json, r#""memorial""#);
        assert_eq!(
            serde_json::from_str::<UserType>(&json).unwrap(),
            UserType::Memorial
        );
    }
}
