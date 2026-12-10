use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagRenameRule {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassTagCriteria {
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub include_tags: Vec<String>,
    #[serde(default)]
    pub exclude_tags: Vec<String>,
    #[serde(default)]
    pub page_ids: Option<Vec<i64>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassTagOperation {
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
    #[serde(default)]
    pub rename_tags: Vec<TagRenameRule>,
}

impl MassTagOperation {
    pub fn is_empty(&self) -> bool {
        self.add_tags.is_empty()
            && self.remove_tags.is_empty()
            && self.rename_tags.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassTagPageSnapshot {
    pub page_id: i64,
    pub latest_revision_id: i64,
    pub current_tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassTagPageDiff {
    pub page_id: i64,
    pub slug: String,
    pub latest_revision_id: i64,
    pub before_tags: Vec<String>,
    pub after_tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MassTagPreviewInput {
    pub criteria: MassTagCriteria,
    pub operation: MassTagOperation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MassTagPreviewOutput {
    pub lock_token: String,
    pub affected_pages: Vec<MassTagPageDiff>,
    pub total_affected: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MassTagApplyInput {
    pub lock_token: String,
    pub page_ids: Vec<i64>,
    pub operation: MassTagOperation,
    #[serde(default)]
    pub revision_comments: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MassTagApplyOutput {
    pub updated_page_ids: Vec<i64>,
    pub total_updated: usize,
}
