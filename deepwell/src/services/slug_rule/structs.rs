use crate::types::SlugRuleKind;
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
pub struct CreateSlugRule {
    pub kind: SlugRuleKind,
    pub pattern: String,
    #[serde(default)]
    pub note: Option<String>,
}
