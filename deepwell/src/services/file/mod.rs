/*
 * services/file/mod.rs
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

pub mod image_limits;
mod service;
mod structs;

pub use self::image_limits::{
    EmbeddedImageRef, ExternalImageMetadata, ImageDimensions, ImageSizeLimits,
    ImageSizeViolation, check_embedded_image_limits, enforce_embedded_image_limits,
    extract_embedded_images, is_image_mime_type, parse_image_dimensions,
    validate_uploaded_image,
};
pub(crate) use self::service::normalize_and_validate_file_name;
pub use self::service::{
    FileService, MAXIMUM_FILE_ALT_TEXT_LENGTH, MAXIMUM_FILE_AUTHOR_ATTRIBUTION_LENGTH,
    MAXIMUM_FILE_CUSTOM_METADATA_ENTRIES, MAXIMUM_FILE_CUSTOM_METADATA_KEY_LENGTH,
    MAXIMUM_FILE_CUSTOM_METADATA_VALUE_LENGTH, MAXIMUM_FILE_DESCRIPTION_LENGTH,
    MAXIMUM_FILE_LICENSE_OTHER_LENGTH, MAXIMUM_FILE_SOURCE_URL_LENGTH,
    normalize_file_custom_metadata, normalize_file_description,
    normalize_file_source_url,
};
pub use self::structs::{
    CreateFile, CreateFileBatch, CreateFileBatchItem, CreateFileBatchOutput,
    CreateFileOutput, DeleteFile, DeleteFileOutput, EditFile, EditFileBody,
    EditFileOutput, FileBlobUsage, FileDeletionMode, FileMetadata, FileMetadataPatch,
    FilePresentationOutput, FileRevisionSummary, GetFile, GetFileDetails, GetFileOutput,
    GetFilePresentation, GetPageFiles, HardDeleteFileOutput, MoveFile, MoveFileOutput,
    RestoreFile, RestoreFileOutput, RollbackFile, SetFileDescription,
    SetFileDescriptionOutput, SetFileLicense, SetFileLicenseOutput, SetFileMetadata,
    SetFileMetadataOutput, VisibleFileRow, is_fully_imported_page,
};
