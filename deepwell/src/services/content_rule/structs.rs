use crate::types::ContentRuleKind;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Debug, Clone)]
pub struct CreateContentRule {
    #[serde(default)]
    pub category_slug: Option<String>,
    pub kind: ContentRuleKind,
    pub pattern: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default = "default_staff_bypass")]
    pub staff_bypass: bool,
}

const fn default_staff_bypass() -> bool {
    true
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ContentRuleViolation {
    pub content_rule_id: i64,
    pub kind: ContentRuleKind,
    pub pattern: String,
    pub message: String,
}

#[cfg(test)]
mod tests;
