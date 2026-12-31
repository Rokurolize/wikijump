/*
 * types/enums/user_display_preferences.rs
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
pub enum UserColorScheme {
    System,
    Light,
    Dark,
}

impl UserColorScheme {
    pub fn as_str(self) -> &'static str {
        match self {
            UserColorScheme::System => "system",
            UserColorScheme::Light => "light",
            UserColorScheme::Dark => "dark",
        }
    }
}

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
pub enum UserFontPreference {
    Default,
    OpenDyslexic,
}

impl UserFontPreference {
    pub fn as_str(self) -> &'static str {
        match self {
            UserFontPreference::Default => "default",
            UserFontPreference::OpenDyslexic => "open-dyslexic",
        }
    }
}

#[derive(
    EnumIter,
    Serialize,
    Deserialize,
    Debug,
    Default,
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
pub enum UserNotificationDisplayMode {
    #[default]
    Standard,
    Subtle,
    BadgeOnly,
    Muted,
}

impl UserNotificationDisplayMode {
    pub fn as_str(self) -> &'static str {
        match self {
            UserNotificationDisplayMode::Standard => "standard",
            UserNotificationDisplayMode::Subtle => "subtle",
            UserNotificationDisplayMode::BadgeOnly => "badge-only",
            UserNotificationDisplayMode::Muted => "muted",
        }
    }

    pub fn suppresses_flashing(self) -> bool {
        !matches!(self, UserNotificationDisplayMode::Standard)
    }

    pub fn suppresses_desktop_popups(self) -> bool {
        matches!(
            self,
            UserNotificationDisplayMode::BadgeOnly | UserNotificationDisplayMode::Muted
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{UserColorScheme, UserFontPreference, UserNotificationDisplayMode};
    use sea_orm::{Value, sea_query::ValueType};

    #[test]
    fn display_preference_values_round_trip_through_json_and_database_values() {
        for (value, canonical) in [
            (UserColorScheme::System, "system"),
            (UserColorScheme::Light, "light"),
            (UserColorScheme::Dark, "dark"),
        ] {
            assert_eq!(value.as_str(), canonical);
            let json = serde_json::to_string(&value).expect("serialize color scheme");
            assert_eq!(json, format!(r#""{canonical}""#));
            assert_eq!(
                serde_json::from_str::<UserColorScheme>(&json)
                    .expect("deserialize color scheme"),
                value,
            );
            assert_eq!(
                <UserColorScheme as ValueType>::try_from(value.into())
                    .expect("round-trip color scheme database value"),
                value,
            );
        }

        for (value, canonical) in [
            (UserFontPreference::Default, "default"),
            (UserFontPreference::OpenDyslexic, "open-dyslexic"),
        ] {
            assert_eq!(value.as_str(), canonical);
            let json = serde_json::to_string(&value).expect("serialize font preference");
            assert_eq!(json, format!(r#""{canonical}""#));
            assert_eq!(
                serde_json::from_str::<UserFontPreference>(&json)
                    .expect("deserialize font preference"),
                value,
            );
            let database_value: Value = value.into();
            assert_eq!(database_value, Value::String(Some(canonical.to_owned())));
            assert_eq!(
                <UserFontPreference as ValueType>::try_from(database_value)
                    .expect("round-trip font preference database value"),
                value,
            );
        }

        for (value, canonical) in [
            (UserNotificationDisplayMode::Standard, "standard"),
            (UserNotificationDisplayMode::Subtle, "subtle"),
            (UserNotificationDisplayMode::BadgeOnly, "badge-only"),
            (UserNotificationDisplayMode::Muted, "muted"),
        ] {
            assert_eq!(value.as_str(), canonical);
            let json = serde_json::to_string(&value)
                .expect("serialize notification display mode");
            assert_eq!(json, format!(r#""{canonical}""#));
            assert_eq!(
                serde_json::from_str::<UserNotificationDisplayMode>(&json)
                    .expect("deserialize notification display mode"),
                value,
            );
            let database_value: Value = value.into();
            assert_eq!(database_value, Value::String(Some(canonical.to_owned())));
            assert_eq!(
                <UserNotificationDisplayMode as ValueType>::try_from(database_value)
                    .expect("round-trip notification display mode database value"),
                value,
            );
        }
    }

    #[test]
    fn notification_display_mode_helpers_match_expected_behavior() {
        assert!(!UserNotificationDisplayMode::Standard.suppresses_flashing());
        assert!(UserNotificationDisplayMode::Subtle.suppresses_flashing());
        assert!(!UserNotificationDisplayMode::Subtle.suppresses_desktop_popups());
        assert!(UserNotificationDisplayMode::BadgeOnly.suppresses_desktop_popups());
        assert!(UserNotificationDisplayMode::Muted.suppresses_desktop_popups());
    }

    #[test]
    fn invalid_display_preference_values_are_rejected() {
        assert!(serde_json::from_str::<UserColorScheme>(r#""blue""#).is_err());
        assert!(serde_json::from_str::<UserFontPreference>(r#""comic-sans""#).is_err());
        assert!(
            serde_json::from_str::<UserNotificationDisplayMode>(r#""flashing""#).is_err()
        );
    }
}
