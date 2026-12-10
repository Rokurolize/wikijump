use crate::types::SlugQuarantineEntityType;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct CheckConfusableSlugInput {
    pub entity_type: SlugQuarantineEntityType,
    pub slug: String,
    #[serde(default)]
    pub site_id: Option<i64>,
    #[serde(default)]
    pub exclude_entity_id: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateSlugQuarantineInput {
    pub entity_type: SlugQuarantineEntityType,
    pub entity_id: i64,
    #[serde(default)]
    pub site_id: Option<i64>,
    pub slug: String,
    pub reason: String,
    #[serde(default)]
    pub conflicting_slug: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ListSlugQuarantineInput {
    #[serde(default)]
    pub entity_type: Option<SlugQuarantineEntityType>,
    #[serde(default)]
    pub site_id: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReviewSlugQuarantineInput {
    pub quarantine_id: i64,
    #[serde(default)]
    pub review_notes: Option<String>,
}
