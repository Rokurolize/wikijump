/*
 * services/file/structs.rs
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

use crate::services::blob::ContentTypeDescriptor;
use crate::services::file_revision::{
    CreateFileRevisionOutput, CreateFirstFileRevisionOutput,
};
use crate::types::{Bytes, FileDetails, FileLicense, FileRevisionType, Maybe, Reference};
use std::collections::BTreeMap;
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone)]
pub struct CreateFile {
    pub site_id: i64,
    pub page_id: i64,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub license: Option<FileLicense>,
    #[serde(default)]
    pub license_note: Option<String>,
    pub uploaded_blob_id: String,
    pub revision_comments: String,
    pub user_id: i64,

    #[serde(default)]
    pub bypass_filter: bool,
    pub ip_address: IpAddr,

    /// Allows internal users to upload directly.
    /// When this is present, the value of `uploaded_blob_id` is ignored.
    ///
    /// Must always be `None` when called via API.
    #[serde(default, skip)]
    pub(crate) direct_upload: Option<Vec<u8>>,
}

pub type CreateFileOutput = CreateFirstFileRevisionOutput;

#[derive(Deserialize, Debug, Clone)]
pub struct CreateFileBatchItem {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub uploaded_blob_id: String,
    #[serde(default)]
    pub revision_comments: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreateFileBatch {
    pub site_id: i64,
    pub page_id: i64,
    pub user_id: i64,
    pub files: Vec<CreateFileBatchItem>,
    #[serde(default)]
    pub revision_comments: String,
    #[serde(default)]
    pub bypass_filter: bool,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct CreateFileBatchOutput {
    pub uploaded: Vec<CreateFileOutput>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetFile<'a> {
    pub site_id: i64,
    pub page_id: i64,
    pub file: Reference<'a>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetFileDetails<'a> {
    #[serde(flatten)]
    pub input: GetFile<'a>,

    #[serde(default)]
    pub details: FileDetails,

    #[serde(default)]
    pub session_token: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct GetFileOutput {
    pub file_id: i64,

    #[serde(with = "time::serde::rfc3339")]
    pub file_created_at: OffsetDateTime,

    #[serde(with = "time::serde::rfc3339::option")]
    pub file_updated_at: Option<OffsetDateTime>,

    #[serde(with = "time::serde::rfc3339::option")]
    pub file_deleted_at: Option<OffsetDateTime>,
    pub page_id: i64,
    pub revision_id: i64,
    pub revision_type: FileRevisionType,

    #[serde(with = "time::serde::rfc3339")]
    pub revision_created_at: OffsetDateTime,
    pub revision_number: i32,
    pub revision_user_id: i64,
    pub name: String,
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<FileLicense>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license_note: Option<String>,
    pub data: Option<Bytes<'static>>,
    pub mime: String,
    pub size: i64,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type_label: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type_description: Option<String>,
    pub s3_hash: Bytes<'static>,
    pub revision_comments: String,
    pub hidden_fields: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageFiles {
    pub site_id: i64,
    pub page_id: i64,
    pub deleted: Maybe<bool>,
}

pub fn is_fully_imported_page(page_from_wikidot: bool, site_from_wikidot: bool) -> bool {
    page_from_wikidot && site_from_wikidot
}

#[derive(Debug, Clone)]
pub struct VisibleFileRow {
    pub file_id: i64,
    pub created_at: OffsetDateTime,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub content_type: ContentTypeDescriptor,
}

#[derive(Deserialize, Debug, Clone)]
pub struct EditFile {
    pub site_id: i64,
    pub page_id: i64,
    pub file_id: i64,
    pub user_id: i64,
    pub last_revision_id: i64,
    pub revision_comments: String,

    #[serde(flatten)]
    pub body: EditFileBody,

    #[serde(default)]
    pub bypass_filter: bool,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(default)]
pub struct EditFileBody {
    pub name: Maybe<String>,
    pub uploaded_blob_id: Maybe<String>,

    /// Allows internal users to upload directly.
    /// When this is present, the value of `uploaded_blob_id` is ignored
    /// (even though it still must be set).
    ///
    /// Must always be `Unset` when called via API.
    #[serde(skip)]
    pub(crate) direct_upload: Maybe<Vec<u8>>,
}

pub type EditFileOutput = CreateFileRevisionOutput;

#[derive(Deserialize, Debug, Clone)]
pub struct SetFileDescription {
    pub site_id: i64,
    pub page_id: i64,
    pub file_id: i64,
    pub user_id: i64,
    pub description: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SetFileDescriptionOutput {
    pub file_id: i64,
    pub description: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Default, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct FileMetadata {
    pub description: Option<String>,
    pub license: Option<String>,
    pub license_other: Option<String>,
    pub author_attribution: Option<String>,
    pub source_url: Option<String>,
    pub alt_text: Option<String>,
    pub custom_metadata: BTreeMap<String, String>,
}

impl FileMetadata {
    pub fn from_file_model(file: &crate::models::file::Model) -> Self {
        let custom_metadata = file
            .custom_metadata
            .as_object()
            .map(|obj| {
                obj.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                    .collect::<BTreeMap<_, _>>()
            })
            .unwrap_or_default();
        Self {
            description: file.description.clone(),
            license: file.license.clone(),
            license_other: file.license_other.clone(),
            author_attribution: file.author_attribution.clone(),
            source_url: file.source_url.clone(),
            alt_text: file.alt_text.clone(),
            custom_metadata,
        }
    }
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(default)]
pub struct FileMetadataPatch {
    pub description: Maybe<Option<String>>,
    pub license: Maybe<Option<String>>,
    pub license_other: Maybe<Option<String>>,
    pub author_attribution: Maybe<Option<String>>,
    pub source_url: Maybe<Option<String>>,
    pub alt_text: Maybe<Option<String>>,
    pub custom_metadata: Maybe<BTreeMap<String, String>>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SetFileMetadata {
    pub site_id: i64,
    pub page_id: i64,
    pub file_id: i64,
    pub user_id: i64,
    #[serde(flatten)]
    pub patch: FileMetadataPatch,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SetFileMetadataOutput {
    pub file_id: i64,
    pub metadata: FileMetadata,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetFilePresentation<'a> {
    pub site_id: i64,
    pub page_id: i64,
    pub file: Reference<'a>,
    #[serde(default)]
    pub include_revisions: bool,
    #[serde(default)]
    pub session_token: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct FileRevisionSummary {
    pub revision_id: i64,
    pub revision_number: i32,
    pub revision_type: FileRevisionType,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub user_id: i64,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub comments: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct FilePresentationOutput {
    pub file_id: i64,
    pub site_id: i64,
    pub page_id: i64,
    pub name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub deleted_at: Option<OffsetDateTime>,
    pub from_wikidot: bool,
    pub mime: String,
    pub size: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type_description: Option<String>,
    pub s3_hash: Bytes<'static>,
    pub latest_revision_id: i64,
    pub latest_revision_number: i32,
    pub latest_revision_user_id: i64,
    pub revision_count: usize,
    pub metadata: FileMetadata,
    pub revisions: Vec<FileRevisionSummary>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SetFileLicense {
    pub site_id: i64,
    pub page_id: i64,
    pub file_id: i64,
    pub user_id: i64,
    pub license: Option<FileLicense>,
    #[serde(default)]
    pub license_note: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SetFileLicenseOutput {
    pub file_id: i64,
    pub license: Option<FileLicense>,
    pub license_note: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct MoveFile<'a> {
    pub revision_comments: String,
    pub site_id: i64,
    pub file_id: i64,
    pub user_id: i64,
    pub last_revision_id: i64,
    pub name: Option<String>,
    pub current_page_id: i64,
    pub destination_page: Reference<'a>,
}

pub type MoveFileOutput = CreateFileRevisionOutput;

#[derive(Deserialize, Debug, Clone)]
pub struct DeleteFile<'a> {
    pub last_revision_id: i64,
    pub revision_comments: String,
    pub site_id: i64,
    pub page_id: i64,
    pub file: Reference<'a>,
    pub user_id: i64,
}

#[derive(Serialize, Debug, Clone)]
pub struct DeleteFileOutput {
    pub file_id: i64,
    pub file_revision_id: i64,
    pub file_revision_number: i32,
}

#[derive(Deserialize, Serialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FileDeletionMode {
    #[default]
    Soft,
    Hard,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct FileBlobUsage {
    pub file_id: i64,
    pub site_id: i64,
    pub page_id: i64,
    pub file_name: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct HardDeleteFileOutput {
    pub file_id: i64,
    pub deleted: bool,
    pub erased_blob_hashes: Vec<String>,
    pub blocking_usages: Vec<FileBlobUsage>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RestoreFile<'a> {
    pub revision_comments: String,
    pub new_page: Option<Reference<'a>>,
    pub new_name: Option<String>,
    pub site_id: i64,
    pub page_id: i64,
    pub file_id: i64,
    pub user_id: i64,

    #[serde(default)]
    pub bypass_filter: bool,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct RestoreFileOutput {
    pub page_id: i64,
    pub file_id: i64,
    pub name: String,
    pub file_revision_id: i64,
    pub file_revision_number: i32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RollbackFile<'a> {
    pub site_id: i64,
    pub page_id: i64,
    pub file: Reference<'a>,
    pub last_revision_id: i64,
    pub revision_number: i32,
    pub revision_comments: String,
    pub user_id: i64,

    #[serde(default)]
    pub bypass_filter: bool,
    pub ip_address: IpAddr,
}

#[cfg(test)]
mod tests {
    use super::{
        CreateFile, SetFileDescription, SetFileDescriptionOutput, is_fully_imported_page,
    };
    use serde_json::json;

    #[test]
    fn fully_imported_page_requires_both_flags() {
        assert!(is_fully_imported_page(true, true));
        assert!(!is_fully_imported_page(true, false));
        assert!(!is_fully_imported_page(false, true));
        assert!(!is_fully_imported_page(false, false));
    }

    #[test]
    fn create_file_description_defaults_to_none() {
        let parsed: CreateFile = serde_json::from_value(json!({
            "site_id": 1,
            "page_id": 2,
            "name": "photo.png",
            "uploaded_blob_id": "blob-1",
            "revision_comments": "",
            "user_id": 3,
            "ip_address": "127.0.0.1",
        }))
        .expect("CreateFile should deserialize without description");
        assert_eq!(parsed.description, None);
    }

    #[test]
    fn set_file_description_round_trips_json() {
        let parsed: SetFileDescription = serde_json::from_value(json!({
            "site_id": 1,
            "page_id": 2,
            "file_id": 3,
            "user_id": 4,
            "description": "CC BY-SA 3.0 photo",
            "ip_address": "127.0.0.1",
        }))
        .expect("SetFileDescription should deserialize");
        assert_eq!(parsed.file_id, 3);
        assert_eq!(parsed.description.as_deref(), Some("CC BY-SA 3.0 photo"));

        let cleared: SetFileDescription = serde_json::from_value(json!({
            "site_id": 1,
            "page_id": 2,
            "file_id": 3,
            "user_id": 4,
            "description": null,
            "ip_address": "127.0.0.1",
        }))
        .expect("SetFileDescription should accept null description");
        assert_eq!(cleared.description, None);

        let serialized = serde_json::to_value(SetFileDescriptionOutput {
            file_id: 3,
            description: Some("Updated".to_owned()),
        })
        .expect("SetFileDescriptionOutput should serialize");
        assert_eq!(serialized, json!({"file_id": 3, "description": "Updated"}));
    }
}
