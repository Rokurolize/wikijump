/*
 * services/sandbox_export/structs.rs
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

use crate::types::Reference;
use std::net::IpAddr;

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct SandboxExportSafeguards {
    pub min_content_chars: usize,
    pub min_word_count: usize,
    pub reject_placeholder_markers: bool,
    pub blocked_draft_tags: Vec<String>,
    pub max_attachments: usize,
    pub max_fragments: usize,
    pub require_explicit_confirmation: bool,
}

impl Default for SandboxExportSafeguards {
    fn default() -> Self {
        Self {
            min_content_chars: 100,
            min_word_count: 20,
            reject_placeholder_markers: true,
            blocked_draft_tags: vec![
                "draft".to_owned(),
                "wip".to_owned(),
                "incomplete".to_owned(),
                "sandbox".to_owned(),
            ],
            max_attachments: 50,
            max_fragments: 20,
            require_explicit_confirmation: true,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "code")]
pub enum SandboxExportBlocker {
    SameSiteNotAllowed,
    ConfirmationRequired,
    TargetSlugAlreadyExists {
        target_slug: String,
    },
    FragmentTargetSlugAlreadyExists {
        target_slug: String,
    },
    ContentTooShort {
        actual_chars: usize,
        min_chars: usize,
    },
    WordCountTooLow {
        actual_words: usize,
        min_words: usize,
    },
    PlaceholderMarkerFound {
        marker: String,
    },
    DraftTagPresent {
        tag: String,
    },
    TooManyAttachments {
        count: usize,
        max: usize,
    },
    TooManyFragments {
        count: usize,
        max: usize,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SandboxFragmentMapping {
    pub source_page_id: i64,
    pub source_slug: String,
    pub target_slug: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SandboxAttachmentSummary {
    pub source_page_id: i64,
    pub source_file_id: i64,
    pub file_name: String,
    pub mime_type: String,
    pub size: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct PreviewSandboxExport<'a> {
    pub source_site_id: i64,
    pub source_page: Reference<'a>,
    pub target_site_id: i64,
    pub target_slug: String,
    #[serde(default)]
    pub target_title: Option<String>,
    #[serde(default)]
    pub target_tags: Option<Vec<String>>,
    #[serde(default = "default_true")]
    pub include_fragments: bool,
    #[serde(default = "default_true")]
    pub include_attachments: bool,
    #[serde(default)]
    pub safeguards: Option<SandboxExportSafeguards>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SandboxExportPreview {
    pub ready: bool,
    pub source_site_id: i64,
    pub source_page_id: i64,
    pub source_slug: String,
    pub target_site_id: i64,
    pub target_slug: String,
    pub target_title: String,
    pub fragments: Vec<SandboxFragmentMapping>,
    pub attachments: Vec<SandboxAttachmentSummary>,
    pub blockers: Vec<SandboxExportBlocker>,
    pub warnings: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ExecuteSandboxExport<'a> {
    pub source_site_id: i64,
    pub source_page: Reference<'a>,
    pub target_site_id: i64,
    pub target_slug: String,
    #[serde(default)]
    pub target_title: Option<String>,
    #[serde(default)]
    pub target_tags: Option<Vec<String>>,
    #[serde(default = "default_true")]
    pub include_fragments: bool,
    #[serde(default = "default_true")]
    pub include_attachments: bool,
    #[serde(default)]
    pub confirm_ready: bool,
    #[serde(default)]
    pub override_warnings_as_staff: bool,
    pub user_id: i64,
    pub ip_address: IpAddr,
    #[serde(default)]
    pub safeguards: Option<SandboxExportSafeguards>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ExportedFragmentSummary {
    pub source_page_id: i64,
    pub target_page_id: i64,
    pub source_slug: String,
    pub target_slug: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SandboxExportOutput {
    pub source_site_id: i64,
    pub source_page_id: i64,
    pub target_site_id: i64,
    pub target_page_id: i64,
    pub target_slug: String,
    pub exported_fragments: Vec<ExportedFragmentSummary>,
    pub exported_attachment_count: usize,
}
