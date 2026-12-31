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
pub enum UserContentWarningMode {
    Warn,
    Hide,
}

impl UserContentWarningMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Warn => "warn",
            Self::Hide => "hide",
        }
    }
}

#[test]
fn mode_spelling_matches_json_and_display() {
    for (mode, spelling) in [
        (UserContentWarningMode::Warn, "warn"),
        (UserContentWarningMode::Hide, "hide"),
    ] {
        assert_eq!(mode.as_str(), spelling);
        assert_eq!(mode.to_string(), spelling);
        assert_eq!(
            serde_json::to_string(&mode).unwrap(),
            format!(r#""{spelling}""#),
        );
        assert_eq!(spelling.parse::<UserContentWarningMode>().unwrap(), mode);
    }
}
