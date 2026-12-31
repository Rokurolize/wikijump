use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentGatePreferenceMode {
    ShowAlways,
    Gate,
    HideAlways,
}

impl ContentGatePreferenceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ShowAlways => "show_always",
            Self::Gate => "gate",
            Self::HideAlways => "hide_always",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "show_always" => Self::ShowAlways,
            "hide_always" => Self::HideAlways,
            _ => Self::Gate,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggeredContentGate {
    pub content_gate_id: i64,
    pub tag: String,
    pub label: String,
    pub warning_message: String,
    pub min_age: Option<i16>,
    pub require_membership: bool,
    pub require_authenticated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentGateDecision {
    Allow,
    ConfirmGate,
    Hide,
    DenyAuthentication,
    DenyMembership,
    DenyAge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentGateEvaluation {
    pub decision: ContentGateDecision,
    pub gates: Vec<TriggeredContentGate>,
    pub required_min_age: Option<i16>,
}

impl ContentGateEvaluation {
    pub fn protects_content(&self) -> bool {
        matches!(
            self.decision,
            ContentGateDecision::Hide
                | ContentGateDecision::DenyAuthentication
                | ContentGateDecision::DenyMembership
                | ContentGateDecision::DenyAge
        )
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ContentGateViewerContext {
    pub authenticated: bool,
    pub is_site_member: bool,
    pub birthday: Option<Date>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UpsertSiteContentGate {
    pub site_id: i64,
    pub tag: String,
    pub label: String,
    #[serde(default)]
    pub warning_message: String,
    #[serde(default)]
    pub min_age: Option<i16>,
    #[serde(default)]
    pub require_membership: bool,
    #[serde(default)]
    pub require_authenticated: bool,
    #[serde(default)]
    pub allowed_editor_role_ids: Vec<i64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct UserSiteContentGatePreferenceOutput {
    pub site_id: i64,
    pub tag: String,
    pub mode: ContentGatePreferenceMode,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[cfg(test)]
mod tests;
