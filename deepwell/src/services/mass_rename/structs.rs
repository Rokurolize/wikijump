use crate::types::Reference;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassRenamePagePreview {
    pub page_id: i64,
    pub slug: String,
    pub latest_revision_id: i64,
    pub include_replacements: usize,
    pub link_replacements: usize,
    pub total_replacements: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MassRenamePreviewInput<'a> {
    pub page: Reference<'a>,
    pub new_slug: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MassRenamePreviewOutput {
    pub target_page_id: i64,
    pub old_slug: String,
    pub new_slug: String,
    pub target_latest_revision_id: i64,
    pub lock_token: String,
    pub referencing_pages: Vec<MassRenamePagePreview>,
    pub total_referencing_pages: usize,
    pub total_replacements: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MassRenameApplyInput<'a> {
    pub page: Reference<'a>,
    pub new_slug: String,
    pub last_revision_id: i64,
    #[serde(default)]
    pub lock_token: Option<String>,
    #[serde(default)]
    pub revision_comments: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MassRenameApplyOutput {
    pub target_page_id: i64,
    pub old_slug: String,
    pub new_slug: String,
    pub move_revision_id: i64,
    pub updated_page_ids: Vec<i64>,
    pub total_updated_pages: usize,
    pub total_replacements: usize,
}
