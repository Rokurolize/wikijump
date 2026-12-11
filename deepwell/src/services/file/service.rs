/*
 * services/file/service.rs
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

use super::image_limits::{ImageSizeLimits, is_image_mime_type, validate_uploaded_image};
use super::structs::{
    CreateFile, CreateFileBatch, CreateFileBatchItem, CreateFileBatchOutput,
    CreateFileOutput, DeleteFile, DeleteFileOutput, EditFile, EditFileBody,
    EditFileOutput, FileBlobUsage, FileMetadata, FileMetadataPatch,
    FilePresentationOutput, FileRevisionSummary, GetFile, GetFilePresentation,
    HardDeleteFileOutput, MoveFile, MoveFileOutput, RestoreFile, RestoreFileOutput,
    RollbackFile, SetFileDescription, SetFileDescriptionOutput, SetFileLicense,
    SetFileLicenseOutput, SetFileMetadata, SetFileMetadataOutput, VisibleFileRow,
    is_fully_imported_page,
};
use crate::error::prelude::{Error, ErrorType, ExnError, OptionExt, Result, ResultExt};
use crate::hash::{blob_hash_to_hex, slice_to_blob_hash};
use crate::models::file::{self, Entity as File, Model as FileModel};
use crate::models::file_revision::{
    self, Entity as FileRevision, Model as FileRevisionModel,
};
use crate::models::page::Entity as Page;
use crate::models::site::Entity as Site;
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, ObjectScope};
use crate::services::blob::{ContentTypeDescriptor, FinalizeBlobUploadOutput};
use crate::services::file_revision::{
    CreateFileRevision, CreateFileRevisionBody, CreateFirstFileRevision,
    CreateResurrectionFileRevision, CreateTombstoneFileRevision, FileBlob,
    GetFileRevision,
};
use crate::services::filter::{FilterClass, FilterType};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::{
    AuditService, BlobService, FileRevisionService, FilterService, PageLockService,
    PageService,
};
use crate::types::{
    Action, Bytes, FileLicense, FileOrder, FileRevisionType, Maybe, Permission,
    Reference, Resource, normalize_file_license_note,
};
use crate::utils::now;
use crate::utils::trim_spaces_in_place;
use pastey::paste;
use sea_orm::ActiveValue;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DbErr, EntityTrait,
    FromQueryResult, QueryFilter, QueryOrder, QuerySelect, Set, SqlErr, Statement, Value,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use time::OffsetDateTime;

pub const MAXIMUM_FILE_NAME_LENGTH: usize = 256;
pub const MAXIMUM_FILE_DESCRIPTION_LENGTH: usize = 1000;
pub const MAXIMUM_FILE_AUTHOR_ATTRIBUTION_LENGTH: usize = 256;
pub const MAXIMUM_FILE_ALT_TEXT_LENGTH: usize = 500;
pub const MAXIMUM_FILE_LICENSE_OTHER_LENGTH: usize = 500;
pub const MAXIMUM_FILE_SOURCE_URL_LENGTH: usize = 2048;
pub const MAXIMUM_FILE_CUSTOM_METADATA_ENTRIES: usize = 32;
pub const MAXIMUM_FILE_CUSTOM_METADATA_KEY_LENGTH: usize = 64;
pub const MAXIMUM_FILE_CUSTOM_METADATA_VALUE_LENGTH: usize = 1000;

const FILE_ACTIVE_UNIQUE_INDEX: &str = "file_active_page_name_unique";

#[derive(Debug, Clone, Copy)]
struct DeletedFileAccess {
    user_id: Option<i64>,
    can_edit_page: bool,
    can_edit_site: bool,
}

impl DeletedFileAccess {
    fn denied() -> Self {
        DeletedFileAccess {
            user_id: None,
            can_edit_page: false,
            can_edit_site: false,
        }
    }

    fn permits(self, uploader_user_id: Option<i64>) -> bool {
        let is_uploader = match (self.user_id, uploader_user_id) {
            (Some(user_id), Some(uploader_user_id)) => user_id == uploader_user_id,
            _ => false,
        };

        self.can_edit_page && (self.can_edit_site || is_uploader)
    }
}

#[derive(Debug)]
pub struct FileService;

impl FileService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        CreateFile {
            site_id,
            page_id,
            mut name,
            description,
            license,
            license_note,
            uploaded_blob_id,
            direct_upload,
            revision_comments,
            user_id,
            bypass_filter,
            ip_address,
        }: CreateFile,
    ) -> Result<CreateFileOutput> {
        info!("Creating file with name '{name}'");

        let txn = ctx.transaction();
        let name2 = name.clone();
        let is_direct_upload = direct_upload.is_some();
        let make_error = || {
            Error::new(
                format!(
                    "failed to create file '{}' on page ID {} on site ID {} by user ID {} (direct upload {}, bypass filter {})",
                    name2, page_id, site_id, user_id, is_direct_upload, bypass_filter,
                ),
                ErrorType::File,
            )
        };

        normalize_and_validate_file_name(&mut name).or_raise(make_error)?;
        let description = normalize_file_description(description).or_raise(make_error)?;
        let license_storage = license.map(|value| value.as_storage().to_owned());
        let license_note =
            normalize_file_license_note(license_note).or_raise(make_error)?;

        PageLockService::require_write_allowed(ctx, site_id, page_id, user_id).await?;

        Self::check_conflicts(ctx, page_id, &name, "create")
            .await
            .or_raise(make_error)?;

        Self::run_filter(ctx, site_id, None, Some(&name), ip_address, bypass_filter)
            .await
            .or_raise(make_error)?;

        let model = file::ActiveModel {
            name: Set(name.clone()),
            description: Set(description),
            license: Set(license_storage),
            license_note: Set(license_note),
            site_id: Set(site_id),
            page_id: Set(page_id),
            ..Default::default()
        };
        let file = match model.insert(txn).await {
            Ok(file) => file,
            Err(error) if is_file_active_unique_violation(&error) => {
                bail!(Error::new(
                    format!(
                        "cannot create file, one with name '{name}' on page ID {page_id} since one already exists",
                    ),
                    ErrorType::FileExists,
                ));
            }
            Err(error) => return Err(error).or_raise(make_error),
        };

        let tail = async {
            let site_row = Site::find_by_id(site_id)
                .one(txn)
                .await
                .or_raise(make_error)?;
            let image_limits = site_row
                .as_ref()
                .map(|s| ImageSizeLimits {
                    max_file_size_bytes: s.max_image_file_size_bytes,
                    max_width: s.max_image_width,
                    max_height: s.max_image_height,
                })
                .unwrap_or_default();
            let actor_is_moderator = if image_limits.is_configured() && bypass_filter {
                user_id == crate::constants::ADMIN_USER_ID
                    || user_id == crate::constants::SYSTEM_USER_ID
                    || PermissionService::check_user_can_access_admin(
                        ctx,
                        Some(user_id),
                        site_id,
                    )
                    .await
                    .or_raise(make_error)?
            } else {
                false
            };
            let direct_bytes_snapshot = if image_limits.is_configured() {
                direct_upload.clone()
            } else {
                None
            };

            let FinalizeBlobUploadOutput {
                s3_hash,
                mime,
                size,
                content_type,
                created: _,
            } = match direct_upload {
                None => BlobService::finish_page_upload(
                    ctx,
                    user_id,
                    site_id,
                    page_id,
                    &uploaded_blob_id,
                )
                .await
                .or_raise(make_error)?,
                Some(data) => BlobService::direct_upload(ctx, data, None)
                    .await
                    .or_raise(make_error)?,
            };

            if image_limits.is_configured() && is_image_mime_type(&mime) {
                if let Some(bytes) = direct_bytes_snapshot.as_deref() {
                    validate_uploaded_image(
                        bytes,
                        &mime,
                        image_limits,
                        bypass_filter,
                        actor_is_moderator,
                    )?;
                } else if let Some(max_bytes) = image_limits.max_file_size_bytes
                    && size > max_bytes
                    && !(bypass_filter && actor_is_moderator)
                {
                    let reason = format!(
                        "image file size {size} bytes exceeds site limit of {max_bytes} bytes"
                    );
                    bail!(Error::new(
                        reason.clone(),
                        ErrorType::ImageSizeLimitExceeded {
                            reasons: vec![reason],
                        },
                    ));
                }
            }

            let output = FileRevisionService::create_first(
                ctx,
                CreateFirstFileRevision {
                    page_id,
                    site_id,
                    file_id: file.file_id,
                    user_id,
                    name,
                    s3_hash,
                    size,
                    mime,
                    content_type: Some(content_type),
                    revision_comments,
                },
            )
            .await
            .or_raise(make_error)?;

            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::FileCreate {
                    user_id,
                    site_id,
                    page_id,
                    file_id: output.file_id,
                    revision_id: output.file_revision_id,
                },
            )
            .await
            .or_raise(make_error)?;

            Ok::<_, ExnError>(output)
        }
        .await;

        match tail {
            Ok(output) => Ok(output),
            Err(error) => {
                if let Err(cleanup_error) =
                    File::delete_by_id(file.file_id).exec(txn).await
                {
                    error!(
                        "failed to remove file row {} after a failed create: {cleanup_error}",
                        file.file_id,
                    );
                }
                Err(error)
            }
        }
    }

    fn revision_mutation_file_query(file_id: i64, site_id: i64) -> sea_orm::Select<File> {
        File::find_by_id(file_id)
            .filter(file::Column::SiteId.eq(site_id))
            .lock_exclusive()
    }

    async fn lock_file_for_revision_mutation(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        file_id: i64,
    ) -> Result<FileModel> {
        let txn = ctx.transaction();
        Self::revision_mutation_file_query(file_id, site_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to lock file ID {} in site ID {} for a revision mutation",
                        file_id, site_id,
                    ),
                    ErrorType::File,
                )
            })?
            .ok_or_raise(|| {
                Error::new(
                    format!(
                        "file ID {} does not exist on page ID {} in site ID {}",
                        file_id, page_id, site_id,
                    ),
                    ErrorType::FileNotFound,
                )
            })
    }

    async fn validate_file_revision_mutation(
        ctx: &ServiceContext<'_>,
        file: &FileModel,
        page_id: i64,
        last_revision_id: i64,
    ) -> Result<FileRevisionModel> {
        let last_revision =
            FileRevisionService::get_latest_for_file(ctx, file.site_id, file.file_id)
                .await?;

        check_last_revision(&last_revision, last_revision_id)?;

        if file.page_id != page_id || last_revision.page_id != page_id {
            bail!(Error::new(
                format!(
                    "file ID {} does not exist on page ID {} in site ID {}",
                    file.file_id, page_id, file.site_id,
                ),
                ErrorType::FileNotFound,
            ));
        }

        Ok(last_revision)
    }

    pub async fn edit(
        ctx: &ServiceContext<'_>,
        EditFile {
            site_id,
            page_id,
            file_id,
            user_id,
            last_revision_id,
            revision_comments,
            bypass_filter,
            body,
            ip_address,
        }: EditFile,
    ) -> Result<Option<EditFileOutput>> {
        info!("Editing file with ID {file_id}");

        let make_error = || {
            Error::new(
                format!(
                    "failed to edit file ID {} on page ID {} in site ID {} by user ID {}",
                    file_id, page_id, site_id, user_id,
                ),
                ErrorType::File,
            )
        };

        let txn = ctx.transaction();
        let file = Self::lock_file_for_revision_mutation(ctx, site_id, page_id, file_id)
            .await
            .or_raise(make_error)?;

        PageLockService::require_write_allowed(ctx, site_id, page_id, user_id).await?;

        let last_revision =
            Self::validate_file_revision_mutation(ctx, &file, page_id, last_revision_id)
                .await
                .or_raise(make_error)?;

        let EditFileBody {
            mut name,
            uploaded_blob_id,
            direct_upload,
        } = body;

        let mut new_name = ActiveValue::NotSet;

        if let Maybe::Set(ref mut name) = name {
            new_name = ActiveValue::Set(name.clone());

            normalize_and_validate_file_name(name).or_raise(make_error)?;

            Self::check_conflicts(ctx, page_id, name, "update")
                .await
                .or_raise(make_error)?;

            Self::run_filter(
                ctx,
                site_id,
                Some(file_id),
                Some(name),
                ip_address,
                bypass_filter,
            )
            .await
            .or_raise(make_error)?;
        }

        let blob = match uploaded_blob_id {
            Maybe::Unset => Maybe::Unset,
            Maybe::Set(ref id) => {
                let FinalizeBlobUploadOutput {
                    s3_hash,
                    mime,
                    size,
                    content_type,
                    created: _,
                } = match direct_upload {
                    Maybe::Unset => BlobService::finish_page_upload(
                        ctx, user_id, site_id, page_id, id,
                    )
                    .await
                    .or_raise(make_error)?,
                    Maybe::Set(data) => BlobService::direct_upload(ctx, data, None)
                        .await
                        .or_raise(make_error)?,
                };

                Maybe::Set(FileBlob {
                    s3_hash,
                    mime,
                    size,
                    content_type: Some(content_type),
                })
            }
        };

        let model = file::ActiveModel {
            file_id: Set(file_id),
            name: new_name,
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        let revision_output = FileRevisionService::create(
            ctx,
            CreateFileRevision {
                site_id,
                page_id,
                file_id,
                user_id,
                revision_comments,
                revision_type: FileRevisionType::Regular,
                body: CreateFileRevisionBody {
                    name,
                    blob,
                    ..Default::default()
                },
            },
            last_revision,
        )
        .await
        .or_raise(make_error)?;

        if let Some(ref output) = revision_output {
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::FileEdit {
                    user_id,
                    site_id,
                    page_id,
                    file_id,
                    revision_id: output.file_revision_id,
                },
            )
            .await
            .or_raise(make_error)?;
        }

        Ok(revision_output)
    }

    pub async fn set_description(
        ctx: &ServiceContext<'_>,
        SetFileDescription {
            site_id,
            page_id,
            file_id,
            user_id,
            description,
            ip_address,
        }: SetFileDescription,
    ) -> Result<SetFileDescriptionOutput> {
        info!(
            "Setting description for file ID {} on page ID {} in site ID {} by user ID {}",
            file_id, page_id, site_id, user_id,
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to set description for file ID {} on page ID {} in site ID {} by user ID {}",
                    file_id, page_id, site_id, user_id,
                ),
                ErrorType::File,
            )
        };

        let normalized_description =
            normalize_file_description(description).or_raise(make_error)?;

        let txn = ctx.transaction();
        let file = Self::lock_file_for_revision_mutation(ctx, site_id, page_id, file_id)
            .await
            .or_raise(make_error)?;

        if file.page_id != page_id || file.deleted_at.is_some() {
            bail!(Error::new(
                format!(
                    "file ID {} does not exist on page ID {} in site ID {}",
                    file_id, page_id, site_id,
                ),
                ErrorType::FileNotFound,
            ));
        }

        PageLockService::require_write_allowed(ctx, site_id, page_id, user_id).await?;

        if file.description == normalized_description {
            return Ok(SetFileDescriptionOutput {
                file_id,
                description: normalized_description,
            });
        }

        let model = file::ActiveModel {
            file_id: Set(file_id),
            description: Set(normalized_description.clone()),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::FileSetDescription {
                user_id,
                site_id,
                page_id,
                file_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(SetFileDescriptionOutput {
            file_id,
            description: normalized_description,
        })
    }

    pub async fn set_license(
        ctx: &ServiceContext<'_>,
        SetFileLicense {
            site_id,
            page_id,
            file_id,
            user_id,
            license,
            license_note,
            ip_address,
        }: SetFileLicense,
    ) -> Result<SetFileLicenseOutput> {
        info!(
            "Setting license for file ID {} on page ID {} in site ID {} by user ID {}",
            file_id, page_id, site_id, user_id,
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to set license for file ID {} on page ID {} in site ID {} by user ID {}",
                    file_id, page_id, site_id, user_id,
                ),
                ErrorType::File,
            )
        };

        let normalized_note =
            normalize_file_license_note(license_note).or_raise(make_error)?;
        let license_storage = license.map(|value| value.as_storage().to_owned());

        let txn = ctx.transaction();
        let file = Self::lock_file_for_revision_mutation(ctx, site_id, page_id, file_id)
            .await
            .or_raise(make_error)?;

        if file.page_id != page_id || file.deleted_at.is_some() {
            bail!(Error::new(
                format!(
                    "file ID {} does not exist on page ID {} in site ID {}",
                    file_id, page_id, site_id,
                ),
                ErrorType::FileNotFound,
            ));
        }

        PageLockService::require_write_allowed(ctx, site_id, page_id, user_id).await?;

        if file.license == license_storage && file.license_note == normalized_note {
            return Ok(SetFileLicenseOutput {
                file_id,
                license,
                license_note: normalized_note,
            });
        }

        let model = file::ActiveModel {
            file_id: Set(file_id),
            license: Set(license_storage),
            license_note: Set(normalized_note.clone()),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::FileSetLicense {
                user_id,
                site_id,
                page_id,
                file_id,
                license: license.map(FileLicense::as_storage),
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(SetFileLicenseOutput {
            file_id,
            license,
            license_note: normalized_note,
        })
    }

    pub async fn set_metadata(
        ctx: &ServiceContext<'_>,
        SetFileMetadata {
            site_id,
            page_id,
            file_id,
            user_id,
            patch,
            ip_address,
        }: SetFileMetadata,
    ) -> Result<SetFileMetadataOutput> {
        info!(
            "Setting metadata for file ID {} on page ID {} in site ID {} by user ID {}",
            file_id, page_id, site_id, user_id,
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to set metadata for file ID {} on page ID {} in site ID {} by user ID {}",
                    file_id, page_id, site_id, user_id,
                ),
                ErrorType::File,
            )
        };

        let txn = ctx.transaction();
        let file = Self::lock_file_for_revision_mutation(ctx, site_id, page_id, file_id)
            .await
            .or_raise(make_error)?;

        if file.page_id != page_id || file.deleted_at.is_some() {
            bail!(Error::new(
                format!(
                    "file ID {} does not exist on page ID {} in site ID {}",
                    file_id, page_id, site_id,
                ),
                ErrorType::FileNotFound,
            ));
        }

        PageLockService::require_write_allowed(ctx, site_id, page_id, user_id).await?;

        let current = FileMetadata::from_file_model(&file);
        let updated = apply_file_metadata_patch(&current, patch).or_raise(make_error)?;
        if updated == current {
            return Ok(SetFileMetadataOutput {
                file_id,
                metadata: updated,
            });
        }

        let custom_metadata_json =
            serde_json::to_value(&updated.custom_metadata).or_raise(make_error)?;
        let model = file::ActiveModel {
            file_id: Set(file_id),
            description: Set(updated.description.clone()),
            license: Set(updated.license.clone()),
            license_other: Set(updated.license_other.clone()),
            author_attribution: Set(updated.author_attribution.clone()),
            source_url: Set(updated.source_url.clone()),
            alt_text: Set(updated.alt_text.clone()),
            custom_metadata: Set(custom_metadata_json),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::FileSetMetadata {
                user_id,
                site_id,
                page_id,
                file_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(SetFileMetadataOutput {
            file_id,
            metadata: updated,
        })
    }

    pub async fn get_presentation(
        ctx: &ServiceContext<'_>,
        GetFilePresentation {
            site_id,
            page_id,
            file: file_ref,
            include_revisions,
            session_token: _,
        }: GetFilePresentation<'_>,
    ) -> Result<Option<FilePresentationOutput>> {
        let file_ref_debug = format!("{file_ref:?}");
        let make_error = || {
            Error::new(
                format!(
                    "failed to get file presentation for {} on page ID {} in site ID {}",
                    file_ref_debug, page_id, site_id,
                ),
                ErrorType::File,
            )
        };

        let Some(file) = Self::get_optional(
            ctx,
            GetFile {
                site_id,
                page_id,
                file: file_ref,
            },
        )
        .await
        .or_raise(make_error)?
        else {
            return Ok(None);
        };

        let revisions = crate::models::file_revision::Entity::find()
            .filter(crate::models::file_revision::Column::SiteId.eq(site_id))
            .filter(crate::models::file_revision::Column::FileId.eq(file.file_id))
            .order_by_asc(crate::models::file_revision::Column::RevisionNumber)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let Some(latest) = revisions.last() else {
            return Ok(None);
        };

        let revision_count = revisions.len();
        let revision_summaries = if include_revisions {
            revisions
                .iter()
                .map(|rev| FileRevisionSummary {
                    revision_id: rev.revision_id,
                    revision_number: rev.revision_number,
                    revision_type: rev.revision_type,
                    created_at: rev.created_at,
                    user_id: rev.user_id,
                    name: rev.name.clone(),
                    mime: rev.mime.clone(),
                    size: rev.size,
                    comments: rev.comments.clone(),
                })
                .collect()
        } else {
            Vec::new()
        };

        let metadata = FileMetadata::from_file_model(&file);
        Ok(Some(FilePresentationOutput {
            file_id: file.file_id,
            site_id: file.site_id,
            page_id: file.page_id,
            name: file.name,
            created_at: file.created_at,
            updated_at: file.updated_at,
            deleted_at: file.deleted_at,
            from_wikidot: file.from_wikidot,
            mime: latest.mime.clone(),
            size: latest.size,
            content_type_label: latest.content_type_label.clone(),
            content_type_description: latest.content_type_description.clone(),
            s3_hash: Bytes::from(latest.s3_hash.clone()),
            latest_revision_id: latest.revision_id,
            latest_revision_number: latest.revision_number,
            latest_revision_user_id: latest.user_id,
            revision_count,
            metadata,
            revisions: revision_summaries,
        }))
    }

    pub async fn r#move(
        ctx: &ServiceContext<'_>,
        MoveFile {
            name,
            site_id,
            current_page_id,
            destination_page,
            file_id,
            user_id,
            last_revision_id,
            revision_comments,
        }: MoveFile<'_>,
    ) -> Result<Option<MoveFileOutput>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to move file ID {} on page ID {} in site ID {} to new page {:?} by user ID {}",
                    file_id, current_page_id, site_id, destination_page, user_id,
                ),
                ErrorType::File,
            )
        };

        let txn = ctx.transaction();
        let file =
            Self::lock_file_for_revision_mutation(ctx, site_id, current_page_id, file_id)
                .await
                .or_raise(make_error)?;
        let last_revision = Self::validate_file_revision_mutation(
            ctx,
            &file,
            current_page_id,
            last_revision_id,
        )
        .await
        .or_raise(make_error)?;

        let destination_page_id =
            PageService::get_id(ctx, site_id, destination_page.borrow())
                .await
                .or_raise(make_error)?;

        PageLockService::require_write_allowed(ctx, site_id, current_page_id, user_id)
            .await?;
        PageLockService::require_write_allowed(
            ctx,
            site_id,
            destination_page_id,
            user_id,
        )
        .await?;

        let mut name = name.unwrap_or_else(|| last_revision.name.clone());

        info!(
            "Moving file with ID {} from page ID {} to {}",
            file_id, current_page_id, destination_page_id,
        );

        normalize_and_validate_file_name(&mut name).or_raise(make_error)?;

        Self::check_conflicts(ctx, destination_page_id, &name, "move")
            .await
            .or_raise(make_error)?;

        let model = file::ActiveModel {
            file_id: Set(file_id),
            updated_at: Set(Some(now())),
            name: Set(name),
            page_id: Set(destination_page_id),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        let revision_output = FileRevisionService::create(
            ctx,
            CreateFileRevision {
                site_id,
                page_id: current_page_id,
                file_id,
                user_id,
                revision_comments,
                revision_type: FileRevisionType::Move,
                body: CreateFileRevisionBody {
                    page_id: Maybe::Set(destination_page_id),
                    ..Default::default()
                },
            },
            last_revision,
        )
        .await
        .or_raise(make_error)?;

        Ok(revision_output)
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        input: DeleteFile<'_>,
    ) -> Result<DeleteFileOutput> {
        Self::delete_inner(ctx, input, false).await
    }

    pub async fn delete_with_erased_s3_hash(
        ctx: &ServiceContext<'_>,
        input: DeleteFile<'_>,
    ) -> Result<DeleteFileOutput> {
        Self::delete_inner(ctx, input, true).await
    }

    /// Permanently removes a file record, its revisions, and its stored S3
    /// blobs after verifying that none of the file's blobs are referenced by
    /// any other file. If any other file references the same blob(s), hard
    /// deletion is denied and `blocking_usages` lists every external use.
    pub async fn hard_delete(
        ctx: &ServiceContext<'_>,
        DeleteFile {
            last_revision_id,
            revision_comments: _,
            site_id,
            page_id,
            file: reference,
            user_id,
        }: DeleteFile<'_>,
    ) -> Result<HardDeleteFileOutput> {
        let txn = ctx.transaction();
        let FileModel { file_id, .. } = Self::get(
            ctx,
            GetFile {
                site_id,
                page_id,
                file: reference,
            },
        )
        .await
        .or_raise(|| Error::new("failed to hard delete file", ErrorType::File))?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to hard delete file ID {file_id} on page ID {page_id} in site ID {site_id} by user ID {user_id}",
                ),
                ErrorType::File,
            )
        };

        let file = Self::lock_file_for_revision_mutation(ctx, site_id, page_id, file_id)
            .await
            .or_raise(make_error)?;

        PageLockService::require_write_allowed(ctx, site_id, page_id, user_id).await?;
        let _ =
            Self::validate_file_revision_mutation(ctx, &file, page_id, last_revision_id)
                .await
                .or_raise(make_error)?;

        let target_revisions = FileRevision::find()
            .filter(file_revision::Column::FileId.eq(file_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        let mut blob_hashes: Vec<Vec<u8>> = Vec::new();
        for rev in &target_revisions {
            if !rev.s3_hash.is_empty() && !blob_hashes.contains(&rev.s3_hash) {
                blob_hashes.push(rev.s3_hash.clone());
            }
        }

        let mut external_file_ids: Vec<i64> = Vec::new();
        if !blob_hashes.is_empty() {
            let other_refs = FileRevision::find()
                .filter(file_revision::Column::FileId.ne(file_id))
                .filter(file_revision::Column::S3Hash.is_in(blob_hashes.clone()))
                .all(txn)
                .await
                .or_raise(make_error)?;
            for rev in other_refs {
                if !external_file_ids.contains(&rev.file_id) {
                    external_file_ids.push(rev.file_id);
                }
            }
        }

        if !external_file_ids.is_empty() {
            let external_files = File::find()
                .filter(file::Column::FileId.is_in(external_file_ids))
                .all(txn)
                .await
                .or_raise(make_error)?;
            let blocking_usages = filter_blocking_hard_delete_usages(
                file_id,
                external_files
                    .into_iter()
                    .map(|other| FileBlobUsage {
                        file_id: other.file_id,
                        site_id: other.site_id,
                        page_id: other.page_id,
                        file_name: other.name,
                    })
                    .collect(),
            );
            if !blocking_usages.is_empty() {
                return Ok(HardDeleteFileOutput {
                    file_id,
                    deleted: false,
                    erased_blob_hashes: Vec::new(),
                    blocking_usages,
                });
            }
        }

        FileRevision::delete_many()
            .filter(file_revision::Column::FileId.eq(file_id))
            .exec(txn)
            .await
            .or_raise(make_error)?;
        File::delete_by_id(file_id)
            .exec(txn)
            .await
            .or_raise(make_error)?;

        let mut erased_blob_hashes = Vec::with_capacity(blob_hashes.len());
        for hash in &blob_hashes {
            BlobService::hard_delete(ctx, hash)
                .await
                .or_raise(make_error)?;
            if let Some(fixed) = crate::hash::try_slice_to_blob_hash(hash) {
                erased_blob_hashes.push(blob_hash_to_hex(&fixed).to_string());
            }
        }

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        Ok(HardDeleteFileOutput {
            file_id,
            deleted: true,
            erased_blob_hashes,
            blocking_usages: Vec::new(),
        })
    }

    async fn delete_inner(
        ctx: &ServiceContext<'_>,
        DeleteFile {
            last_revision_id,
            revision_comments,
            site_id,
            page_id,
            file: reference,
            user_id,
        }: DeleteFile<'_>,
        erase_s3_hash: bool,
    ) -> Result<DeleteFileOutput> {
        let txn = ctx.transaction();

        let FileModel { file_id, .. } = Self::get(
            ctx,
            GetFile {
                site_id,
                page_id,
                file: reference,
            },
        )
        .await
        .or_raise(|| Error::new("failed to delete file", ErrorType::File))?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to delete file ID {} on page ID {} in site ID {} by user ID {} (erase S3 hash {})",
                    file_id, page_id, site_id, user_id, erase_s3_hash,
                ),
                ErrorType::File,
            )
        };

        let file = Self::lock_file_for_revision_mutation(ctx, site_id, page_id, file_id)
            .await
            .or_raise(make_error)?;

        PageLockService::require_write_allowed(ctx, site_id, page_id, user_id).await?;

        let last_revision =
            Self::validate_file_revision_mutation(ctx, &file, page_id, last_revision_id)
                .await
                .or_raise(make_error)?;

        let output = FileRevisionService::create_tombstone(
            ctx,
            CreateTombstoneFileRevision {
                site_id,
                page_id,
                file_id,
                user_id,
                revision_comments,
                erase_s3_hash,
            },
            last_revision,
        )
        .await
        .or_raise(make_error)?;

        let model = file::ActiveModel {
            file_id: Set(file_id),
            deleted_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        Ok(DeleteFileOutput {
            file_id,
            file_revision_id: output.file_revision_id,
            file_revision_number: output.file_revision_number,
        })
    }

    fn restore_file_query(file_id: i64) -> sea_orm::Select<File> {
        File::find_by_id(file_id).lock_exclusive()
    }

    pub async fn restore(
        ctx: &ServiceContext<'_>,
        RestoreFile {
            new_page,
            new_name,
            site_id,
            page_id,
            file_id,
            user_id,
            revision_comments,
            bypass_filter,
            ip_address,
        }: RestoreFile<'_>,
    ) -> Result<RestoreFileOutput> {
        let txn = ctx.transaction();
        let file = Self::restore_file_query(file_id)
            .one(txn)
            .await
            .or_raise(|| Error::new("failed to restore file", ErrorType::File))?
            .ok_or_raise(|| Error::new("file does not exist", ErrorType::FileNotFound))
            .or_raise(|| Error::new("failed to restore file", ErrorType::File))?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to restore (undelete) file ID {} originally on page ID {} in site ID {}, done by user ID {}",
                    file_id, page_id, site_id, user_id,
                ),
                ErrorType::File,
            )
        };

        let new_page_id =
            PageService::get_id(ctx, site_id, new_page.unwrap_or(Reference::Id(page_id)))
                .await
                .or_raise(make_error)?;

        PageLockService::require_write_allowed(ctx, site_id, page_id, user_id).await?;
        PageLockService::require_write_allowed(ctx, site_id, new_page_id, user_id)
            .await?;

        let mut new_name = new_name.unwrap_or(file.name);
        normalize_and_validate_file_name(&mut new_name).or_raise(make_error)?;

        if file.page_id != page_id {
            warn!(
                "File's page ID ({}) and passed page ID ({}) do not match",
                file.page_id, page_id,
            );
            bail!(Error::new(
                format!(
                    "cannot restore file, file's page ID ({}) and passed page ID ({}) do not match",
                    file.page_id, page_id,
                ),
                ErrorType::FileNotFound
            ));
        }

        if file.deleted_at.is_none() {
            warn!("File requested to be restored is not currently deleted");
            bail!(Error::new(
                "cannot restore file, it is not currently deleted",
                ErrorType::FileNotDeleted
            ));
        }

        Self::check_conflicts(ctx, new_page_id, &new_name, "restore")
            .await
            .or_raise(make_error)?;

        Self::run_filter(
            ctx,
            site_id,
            Some(file_id),
            Some(&new_name),
            ip_address,
            bypass_filter,
        )
        .await
        .or_raise(make_error)?;

        let last_revision =
            FileRevisionService::get_latest(ctx, site_id, page_id, file_id)
                .await
                .or_raise(make_error)?;

        let output = FileRevisionService::create_resurrection(
            ctx,
            CreateResurrectionFileRevision {
                site_id,
                page_id,
                file_id,
                user_id,
                new_page_id,
                new_name: new_name.clone(),
                revision_comments,
            },
            last_revision,
        )
        .await
        .or_raise(make_error)?;

        let model = file::ActiveModel {
            file_id: Set(file_id),
            page_id: Set(new_page_id),
            name: Set(new_name.clone()),
            deleted_at: Set(None),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::FileUndelete {
                user_id,
                site_id,
                page_id: new_page_id,
                file_id,
                revision_id: output.file_revision_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(RestoreFileOutput {
            page_id: new_page_id,
            file_id,
            name: new_name,
            file_revision_id: output.file_revision_id,
            file_revision_number: output.file_revision_number,
        })
    }

    pub async fn rollback(
        ctx: &ServiceContext<'_>,
        RollbackFile {
            site_id,
            page_id,
            file: reference,
            last_revision_id,
            revision_number,
            revision_comments,
            user_id,
            bypass_filter,
            ip_address,
        }: RollbackFile<'_>,
    ) -> Result<Option<EditFileOutput>> {
        let txn = ctx.transaction();

        let FileModel { file_id, .. } = Self::get(
            ctx,
            GetFile {
                site_id,
                page_id,
                file: reference,
            },
        )
        .await
        .or_raise(|| Error::new("failed to rollback file", ErrorType::File))?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to rollback file ID {} on page ID {} in site ID {} to revision {} by user ID {}",
                    file_id, page_id, site_id, revision_number, user_id,
                ),
                ErrorType::File,
            )
        };

        let file = Self::lock_file_for_revision_mutation(ctx, site_id, page_id, file_id)
            .await
            .or_raise(make_error)?;

        PageLockService::require_write_allowed(ctx, site_id, page_id, user_id).await?;

        let get_revision_input = GetFileRevision {
            site_id,
            page_id,
            file_id,
            revision_number,
        };

        let last_revision =
            Self::validate_file_revision_mutation(ctx, &file, page_id, last_revision_id)
                .await
                .or_raise(make_error)?;
        let target_revision = FileRevisionService::get(ctx, get_revision_input)
            .await
            .or_raise(make_error)?;

        let FileRevisionModel {
            name,
            s3_hash,
            mime,
            size,
            content_type_label,
            content_type_description,
            hidden,
            ..
        } = target_revision;

        let hide_name = hidden.iter().any(|field| field == "name");
        let hide_s3_hash = hidden.iter().any(|field| field == "s3_hash");
        let hide_mime = hidden.iter().any(|field| field == "mime");
        let hide_size = hidden.iter().any(|field| field == "size");

        let mut new_name = ActiveValue::NotSet;

        if !hide_name && last_revision.name != name {
            new_name = ActiveValue::Set(name.clone());

            Self::check_conflicts(ctx, page_id, &name, "rollback")
                .await
                .or_raise(make_error)?;

            Self::run_filter(
                ctx,
                site_id,
                Some(file_id),
                Some(&name),
                ip_address,
                bypass_filter,
            )
            .await
            .or_raise(make_error)?;
        }

        let blob = if hide_s3_hash || hide_mime || hide_size {
            Maybe::Unset
        } else {
            Maybe::Set(FileBlob {
                s3_hash: slice_to_blob_hash(&s3_hash),
                mime,
                size,
                content_type: match (content_type_label, content_type_description) {
                    (Some(label), Some(description)) => {
                        Some(crate::services::blob::ContentTypeDescriptor {
                            label,
                            description,
                        })
                    }
                    (None, None) => None,
                    _ => unreachable!("file revision descriptor columns are paired"),
                },
            })
        };

        let name_body = if hide_name {
            Maybe::Unset
        } else {
            Maybe::Set(name)
        };

        let revision_input = CreateFileRevision {
            site_id,
            page_id,
            file_id,
            user_id,
            revision_comments,
            revision_type: FileRevisionType::Rollback,
            body: CreateFileRevisionBody {
                name: name_body,
                blob,
                page_id: Maybe::Unset,
            },
        };

        let revision_output =
            FileRevisionService::create(ctx, revision_input, last_revision)
                .await
                .or_raise(make_error)?;

        let model = file::ActiveModel {
            file_id: Set(file_id),
            name: new_name,
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        if let Some(ref output) = revision_output {
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::FileRollback {
                    user_id,
                    site_id,
                    page_id,
                    file_id,
                    revision_id: output.file_revision_id,
                    revision_number,
                },
            )
            .await
            .or_raise(make_error)?;
        }

        Ok(revision_output)
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        GetFile {
            site_id,
            page_id,
            file: reference,
        }: GetFile<'_>,
    ) -> Result<Option<FileModel>> {
        let txn = ctx.transaction();
        let file = {
            let condition = match reference {
                Reference::Id(id) => file::Column::FileId.eq(id),
                Reference::Slug(ref name) => file::Column::Name.eq(name.as_ref()),
            };

            File::find()
                .filter(
                    Condition::all()
                        .add(condition)
                        .add(file::Column::SiteId.eq(site_id))
                        .add(file::Column::PageId.eq(page_id))
                        .add(file::Column::DeletedAt.is_null()),
                )
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to get file {:?} from page ID {} on site ID {}",
                            reference, page_id, site_id,
                        ),
                        ErrorType::File,
                    )
                })?
        };

        Ok(file)
    }

    #[inline]
    pub async fn get(ctx: &ServiceContext<'_>, input: GetFile<'_>) -> Result<FileModel> {
        find_or_error!(Self::get_optional(ctx, input), "file", File)
    }

    /// Active `(page slug, file name)` pairs from `keys` that `file_get` can
    /// resolve: the page and file rows both exist and are not deleted.
    pub async fn active_attachment_keys(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        keys: &[(String, String)],
    ) -> Result<Vec<(String, String)>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }

        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to resolve active attachments on site ID {site_id}"),
                ErrorType::File,
            )
        };
        let mut slugs = Vec::with_capacity(keys.len());
        let mut names = Vec::with_capacity(keys.len());
        for (slug, name) in keys {
            slugs.push(slug.clone());
            names.push(name.clone());
        }

        #[derive(Debug, FromQueryResult)]
        struct ActiveAttachmentKey {
            slug: String,
            name: String,
        }

        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            "SELECT p.slug AS slug, f.name AS name \
             FROM unnest($2::text[], $3::text[]) AS wanted(slug, name) \
             JOIN page p \
               ON p.site_id = $1 \
              AND p.deleted_at IS NULL \
              AND p.slug = wanted.slug \
             JOIN file f \
               ON f.site_id = p.site_id \
              AND f.page_id = p.page_id \
              AND f.deleted_at IS NULL \
              AND f.name = wanted.name",
            [Value::from(site_id), Value::from(slugs), Value::from(names)],
        );
        ActiveAttachmentKey::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(make_error)
            .map(|rows| rows.into_iter().map(|row| (row.slug, row.name)).collect())
    }

    async fn deleted_file_access(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
    ) -> Result<DeletedFileAccess> {
        let Some(user_id) = ctx.request().user_id else {
            return Ok(DeletedFileAccess::denied());
        };

        let make_error =
            || Error::new("failed to check deleted file visibility", ErrorType::File);
        let page = PageService::get_optional(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        let Some(page) = page else {
            return Ok(DeletedFileAccess::denied());
        };

        let can_edit_page = PermissionService::check_user_can_act_on_page(
            ctx,
            Some(user_id),
            &page,
            Action::Edit,
        )
        .await
        .or_raise(make_error)?;
        let can_edit_site = if can_edit_page {
            PermissionService::check_user_can(
                ctx,
                &CheckPermissionContext {
                    user_id: Some(user_id),
                    site_id,
                    page_reference: None,
                },
                Permission {
                    resource_type: Resource::Site,
                    resource_category: None,
                    action: Action::Edit,
                },
            )
            .await
            .or_raise(make_error)?
        } else {
            false
        };

        Ok(DeletedFileAccess {
            user_id: Some(user_id),
            can_edit_page,
            can_edit_site,
        })
    }

    async fn first_revision_users(
        ctx: &ServiceContext<'_>,
        file_ids: &[i64],
    ) -> Result<HashMap<i64, i64>> {
        if file_ids.is_empty() {
            return Ok(HashMap::new());
        }

        #[derive(Debug, FromQueryResult)]
        struct FirstRevisionUserRow {
            file_id: i64,
            user_id: i64,
        }

        let txn = ctx.transaction();
        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            concat!(
                "SELECT f.file_id, first_revision.user_id ",
                "FROM file f ",
                "JOIN LATERAL (",
                "SELECT fr.user_id ",
                "FROM file_revision fr ",
                "WHERE fr.file_id = f.file_id ",
                "AND fr.site_id = f.site_id ",
                "AND fr.page_id = f.page_id ",
                "AND fr.revision_number >= 0 ",
                "ORDER BY fr.revision_number ASC, fr.revision_id ASC LIMIT 1",
                ") first_revision ON TRUE ",
                "WHERE f.file_id = ANY($1::BIGINT[])",
            ),
            [Value::from(file_ids.to_vec())],
        );
        FirstRevisionUserRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load file first-revision users", ErrorType::File)
            })
            .map(|rows| {
                rows.into_iter()
                    .map(|row| (row.file_id, row.user_id))
                    .collect()
            })
    }

    async fn retain_visible_files(
        ctx: &ServiceContext<'_>,
        files: Vec<FileModel>,
    ) -> Result<Vec<FileModel>> {
        let deleted_file_ids = files
            .iter()
            .filter(|file| file.deleted_at.is_some())
            .map(|file| file.file_id)
            .collect::<Vec<_>>();
        let uploaders = Self::first_revision_users(ctx, &deleted_file_ids).await?;
        let mut access_by_page = HashMap::new();
        let mut visible = Vec::with_capacity(files.len());

        for file in files {
            if file.deleted_at.is_none() {
                visible.push(file);
                continue;
            }

            let key = (file.site_id, file.page_id);
            let access = match access_by_page.get(&key).copied() {
                Some(access) => access,
                None => {
                    let access =
                        Self::deleted_file_access(ctx, file.site_id, file.page_id)
                            .await?;
                    access_by_page.insert(key, access);
                    access
                }
            };
            if access.permits(uploaders.get(&file.file_id).copied()) {
                visible.push(file);
            }
        }

        Ok(visible)
    }

    pub async fn filter_visible_file_ids(
        ctx: &ServiceContext<'_>,
        file_ids: &[i64],
    ) -> Result<BTreeSet<i64>> {
        if file_ids.is_empty() {
            return Ok(BTreeSet::new());
        }

        let files = File::find()
            .filter(file::Column::FileId.is_in(file_ids.to_vec()))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load files for visibility filtering",
                    ErrorType::File,
                )
            })?;
        let visible = Self::retain_visible_files(ctx, files).await?;
        Ok(visible.into_iter().map(|file| file.file_id).collect())
    }

    pub async fn get_all(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        deleted: Option<bool>,
        order: FileOrder,
    ) -> Result<Vec<FileModel>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get all {}files on page ID {} on site ID {}",
                    match deleted {
                        Some(true) => "deleted ",
                        Some(false) => "active ",
                        None => "",
                    },
                    page_id,
                    site_id,
                ),
                ErrorType::File,
            )
        };

        let txn = ctx.transaction();
        let deleted_condition = match deleted {
            Some(true) => Some(file::Column::DeletedAt.is_not_null()),
            Some(false) => Some(file::Column::DeletedAt.is_null()),
            None => None,
        };

        let files = File::find()
            .filter(
                Condition::all()
                    .add(file::Column::SiteId.eq(site_id))
                    .add(file::Column::PageId.eq(page_id))
                    .add_option(deleted_condition),
            )
            .order_by(order.column.into_column(), order.direction)
            .all(txn)
            .await
            .or_raise(make_error)?;

        Self::retain_visible_files(ctx, files).await
    }

    pub async fn get_visible_rows(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        maximum_rows: u64,
    ) -> Result<Option<Vec<VisibleFileRow>>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to load visible file rows on page ID {} on site ID {}",
                    page_id, site_id,
                ),
                ErrorType::File,
            )
        };
        let query_limit = maximum_rows
            .checked_add(1)
            .and_then(|limit| i64::try_from(limit).ok())
            .ok_or_raise(make_error)?;
        let maximum_rows = usize::try_from(maximum_rows).or_raise(make_error)?;
        let txn = ctx.transaction();
        let fully_imported = match Page::find_by_id(page_id)
            .one(txn)
            .await
            .or_raise(make_error)?
        {
            Some(page) => match Site::find_by_id(page.site_id)
                .one(txn)
                .await
                .or_raise(make_error)?
            {
                Some(site) => {
                    is_fully_imported_page(page.from_wikidot, site.from_wikidot)
                }
                None => false,
            },
            None => false,
        };
        #[derive(Debug, FromQueryResult)]
        struct VisibleFileRowQuery {
            file_id: i64,
            created_at: OffsetDateTime,
            name: String,
            revision_id: Option<i64>,
            mime: Option<String>,
            size: Option<i64>,
            content_type_label: Option<String>,
            content_type_description: Option<String>,
            hidden: Option<Vec<String>>,
        }
        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            concat!(
                "SELECT f.file_id, f.created_at, f.name, latest.revision_id, latest.mime, latest.size, ",
                "latest.content_type_label, latest.content_type_description, latest.hidden ",
                "FROM file f ",
                "LEFT JOIN LATERAL (",
                "SELECT fr.revision_id, fr.mime, fr.size, fr.content_type_label, ",
                "fr.content_type_description, fr.hidden ",
                "FROM file_revision fr ",
                "WHERE fr.site_id = f.site_id AND fr.page_id = f.page_id ",
                "AND fr.file_id = f.file_id ",
                "ORDER BY fr.revision_number DESC, fr.revision_id DESC LIMIT 1",
                ") latest ON TRUE ",
                "WHERE f.site_id = $1 AND f.page_id = $2 AND f.deleted_at IS NULL ",
                "AND (f.from_wikidot OR $3 = FALSE) ",
                "ORDER BY f.name ASC, f.file_id ASC LIMIT $4",
            ),
            [
                Value::from(site_id),
                Value::from(page_id),
                Value::from(fully_imported),
                Value::from(query_limit),
            ],
        );
        let rows = VisibleFileRowQuery::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(make_error)?;
        if rows.len() > maximum_rows {
            return Ok(None);
        }

        let mut visible = Vec::with_capacity(rows.len());
        for row in rows {
            if row.revision_id.is_none() {
                return Ok(None);
            }
            let Some(hidden) = row.hidden else {
                return Ok(None);
            };
            if hidden.iter().any(|field| field != "comments") {
                return Ok(None);
            }
            let content_type =
                match (row.content_type_label, row.content_type_description) {
                    (Some(label), Some(description))
                        if descriptor_field_is_valid(&label)
                            && descriptor_field_is_valid(&description) =>
                    {
                        ContentTypeDescriptor { label, description }
                    }
                    _ => return Ok(None),
                };
            let Some(size) = row.size.filter(|size| *size >= 0) else {
                return Ok(None);
            };
            let Some(mime) = row.mime.filter(|mime| !mime.is_empty()) else {
                return Ok(None);
            };
            visible.push(VisibleFileRow {
                file_id: row.file_id,
                created_at: row.created_at,
                name: row.name,
                mime,
                size,
                content_type,
            });
        }
        Ok(Some(visible))
    }

    pub async fn get_id(ctx: &ServiceContext<'_>, input: GetFile<'_>) -> Result<i64> {
        Self::get(ctx, input).await.map(|file| file.file_id)
    }

    pub async fn get_direct_optional(
        ctx: &ServiceContext<'_>,
        file_id: i64,
        allow_deleted: bool,
    ) -> Result<Option<FileModel>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get file ID {} directly ({} deleted)",
                    file_id,
                    if allow_deleted { "allow" } else { "disallow" },
                ),
                ErrorType::File,
            )
        };

        let txn = ctx.transaction();
        let file = File::find()
            .filter(file::Column::FileId.eq(file_id))
            .one(txn)
            .await
            .or_raise(make_error)?;

        if let Some(ref file) = file
            && !allow_deleted
            && file.deleted_at.is_some()
        {
            return Ok(None);
        }

        Ok(file)
    }

    #[inline]
    pub async fn get_direct(
        ctx: &ServiceContext<'_>,
        file_id: i64,
        allow_deleted: bool,
    ) -> Result<FileModel> {
        find_or_error!(
            Self::get_direct_optional(ctx, file_id, allow_deleted),
            "file",
            File
        )
    }

    async fn check_conflicts(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        name: &str,
        action: &str,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to check file {} conflicts for file '{}' on page ID {}",
                    action, name, page_id,
                ),
                ErrorType::File,
            )
        };

        let txn = ctx.transaction();
        let result = File::find()
            .filter(
                Condition::all()
                    .add(file::Column::Name.eq(name))
                    .add(file::Column::PageId.eq(page_id))
                    .add(file::Column::DeletedAt.is_null()),
            )
            .one(txn)
            .await
            .or_raise(make_error)?;

        match result {
            None => Ok(()),
            Some(file) => {
                error!(
                    "File ID {} with name {} already exists on page ID {}, cannot {}",
                    file.file_id, name, page_id, action,
                );
                bail!(Error::new(
                    format!(
                        "cannot {} file, one with name '{}' on page ID {} since one already exists (file ID {})",
                        action, name, page_id, file.file_id
                    ),
                    ErrorType::FileExists
                ));
            }
        }
    }

    async fn run_filter(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        file_id: Option<i64>,
        name: Option<&str>,
        ip_address: IpAddr,
        override_requested: bool,
    ) -> Result<()> {
        info!("Checking file data against filters...");

        if let Some(name) = name {
            let make_error = || {
                Error::new(
                    format!(
                        "failed to run filters for '{}' in site ID {}",
                        name, site_id,
                    ),
                    ErrorType::File,
                )
            };

            let filter_matcher = FilterService::get_matcher(
                ctx,
                FilterClass::PlatformAndSite(site_id),
                FilterType::File,
            )
            .await
            .or_raise(make_error)?;

            let object = match file_id {
                Some(id) => ObjectScope::File(id),
                None => ObjectScope::Other,
            };

            filter_matcher
                .verify_or_override(
                    ctx,
                    "filename",
                    name,
                    object,
                    Some(site_id),
                    ip_address,
                    override_requested,
                )
                .await
                .or_raise(make_error)?;
        }

        Ok(())
    }
}

pub(crate) fn normalize_and_validate_file_name(name: &mut String) -> Result<()> {
    trim_spaces_in_place(name);
    debug!("Trimmed file name: '{name}'");

    if name.is_empty() {
        error!("File name is empty");
        bail!(Error::new(
            "empty file names are not allowed",
            ErrorType::FileNameEmpty,
        ));
    }

    if name.len() >= MAXIMUM_FILE_NAME_LENGTH {
        error!(
            "File name of invalid length: {} > {}",
            name.len(),
            MAXIMUM_FILE_NAME_LENGTH,
        );
        bail!(Error::new(
            format!(
                "file name is too long ({} > {} bytes): {}",
                name.len(),
                MAXIMUM_FILE_NAME_LENGTH,
                name,
            ),
            ErrorType::FileNameTooLong {
                length: name.len(),
                maximum: MAXIMUM_FILE_NAME_LENGTH,
            }
        ));
    }

    if name
        .chars()
        .any(|c| c.is_control() || c == '/' || c == '\\')
    {
        error!("File name contains control characters or slashes");
        bail!(Error::new(
            format!(
                "file name contains invalid characters (control chars or slashes): {}",
                name,
            ),
            ErrorType::FileNameInvalidCharacters
        ));
    }

    Ok(())
}

pub fn normalize_file_description(description: Option<String>) -> Result<Option<String>> {
    let Some(description) = description else {
        return Ok(None);
    };

    let trimmed = description.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let length = trimmed.chars().count();
    if length > MAXIMUM_FILE_DESCRIPTION_LENGTH {
        bail!(Error::new(
            format!(
                "file description exceeds maximum length of {} characters (got {})",
                MAXIMUM_FILE_DESCRIPTION_LENGTH, length,
            ),
            ErrorType::File,
        ));
    }

    Ok(Some(trimmed.to_owned()))
}

fn normalize_optional_file_text(
    value: Option<String>,
    field_name: &str,
    max_length: usize,
) -> Result<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let length = trimmed.chars().count();
    if length > max_length {
        bail!(Error::new(
            format!(
                "file {field_name} exceeds maximum length of {max_length} characters (got {length})",
            ),
            ErrorType::File,
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

pub fn normalize_file_source_url(url: Option<String>) -> Result<Option<String>> {
    let Some(normalized) =
        normalize_optional_file_text(url, "source URL", MAXIMUM_FILE_SOURCE_URL_LENGTH)?
    else {
        return Ok(None);
    };
    let parsed = reqwest::Url::parse(&normalized).map_err(|_| {
        Error::new("file source URL must be a valid URL", ErrorType::File)
    })?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!(Error::new(
            "file source URL must use http or https scheme",
            ErrorType::File,
        ));
    }
    Ok(Some(normalized))
}

pub fn normalize_file_custom_metadata(
    entries: BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>> {
    let mut normalized = BTreeMap::new();
    for (raw_key, raw_value) in entries {
        let key = raw_key.trim();
        if key.is_empty()
            || key.len() > MAXIMUM_FILE_CUSTOM_METADATA_KEY_LENGTH
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        {
            bail!(Error::new(
                format!("invalid file custom metadata key '{key}'"),
                ErrorType::File,
            ));
        }
        let value = raw_value.trim();
        if value.is_empty() {
            continue;
        }
        let value_len = value.chars().count();
        if value_len > MAXIMUM_FILE_CUSTOM_METADATA_VALUE_LENGTH {
            bail!(Error::new(
                format!(
                    "file custom metadata value for '{key}' exceeds maximum length of {MAXIMUM_FILE_CUSTOM_METADATA_VALUE_LENGTH} characters",
                ),
                ErrorType::File,
            ));
        }
        normalized.insert(key.to_owned(), value.to_owned());
        if normalized.len() > MAXIMUM_FILE_CUSTOM_METADATA_ENTRIES {
            bail!(Error::new(
                format!(
                    "file custom metadata cannot exceed {MAXIMUM_FILE_CUSTOM_METADATA_ENTRIES} entries",
                ),
                ErrorType::File,
            ));
        }
    }
    Ok(normalized)
}

pub fn apply_file_metadata_patch(
    current: &FileMetadata,
    patch: FileMetadataPatch,
) -> Result<FileMetadata> {
    let mut updated = current.clone();
    if let Maybe::Set(description) = patch.description {
        updated.description = normalize_file_description(description)?;
    }
    if let Maybe::Set(license) = patch.license {
        updated.license = normalize_optional_file_text(license, "license", 64)?;
    }
    if let Maybe::Set(license_other) = patch.license_other {
        updated.license_other = normalize_optional_file_text(
            license_other,
            "custom license text",
            MAXIMUM_FILE_LICENSE_OTHER_LENGTH,
        )?;
    }
    if let Maybe::Set(author_attribution) = patch.author_attribution {
        updated.author_attribution = normalize_optional_file_text(
            author_attribution,
            "author attribution",
            MAXIMUM_FILE_AUTHOR_ATTRIBUTION_LENGTH,
        )?;
    }
    if let Maybe::Set(source_url) = patch.source_url {
        updated.source_url = normalize_file_source_url(source_url)?;
    }
    if let Maybe::Set(alt_text) = patch.alt_text {
        updated.alt_text = normalize_optional_file_text(
            alt_text,
            "alt text",
            MAXIMUM_FILE_ALT_TEXT_LENGTH,
        )?;
    }
    if let Maybe::Set(custom_metadata) = patch.custom_metadata {
        updated.custom_metadata = normalize_file_custom_metadata(custom_metadata)?;
    }
    Ok(updated)
}

fn descriptor_field_is_valid(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(|c| matches!(c, '\r' | '\n' | '\0'))
}

fn is_file_active_unique_violation(error: &DbErr) -> bool {
    matches!(
        error.sql_err(),
        Some(SqlErr::UniqueConstraintViolation(message))
            if message.contains(FILE_ACTIVE_UNIQUE_INDEX)
    )
}

fn check_last_revision(
    last_revision_model: &FileRevisionModel,
    arg_last_revision_id: i64,
) -> Result<()> {
    if last_revision_model.revision_id != arg_last_revision_id {
        error!(
            "Latest revision ID in file table is {}, but user argument has ID {}",
            last_revision_model.revision_id, arg_last_revision_id,
        );
        bail!(Error::new(
            format!(
                "latest file revision ID in table is {}, but user is out-of-date as they passed in {}",
                last_revision_model.revision_id, arg_last_revision_id,
            ),
            ErrorType::NotLatestRevisionId,
        ));
    }

    Ok(())
}

pub const MAX_BATCH_FILE_UPLOAD_COUNT: usize = 25;

pub fn validate_file_batch_items(items: &[CreateFileBatchItem]) -> Result<()> {
    if items.is_empty() {
        bail!(Error::new(
            "batch file upload requires at least one file",
            ErrorType::BadRequest,
        ));
    }
    if items.len() > MAX_BATCH_FILE_UPLOAD_COUNT {
        bail!(Error::new(
            format!(
                "cannot upload more than {MAX_BATCH_FILE_UPLOAD_COUNT} files in one batch"
            ),
            ErrorType::BadRequest,
        ));
    }
    let mut seen_names = std::collections::HashSet::with_capacity(items.len());
    for item in items {
        let trimmed = item.name.trim();
        if trimmed.is_empty() {
            bail!(Error::new(
                "batch file upload contains an empty file name",
                ErrorType::BadRequest,
            ));
        }
        if item.uploaded_blob_id.trim().is_empty() {
            bail!(Error::new(
                format!("batch file '{trimmed}' is missing uploaded_blob_id"),
                ErrorType::BadRequest,
            ));
        }
        if !seen_names.insert(trimmed.to_lowercase()) {
            bail!(Error::new(
                format!("duplicate file name '{trimmed}' in batch upload"),
                ErrorType::BadRequest,
            ));
        }
    }
    Ok(())
}

impl FileService {
    pub async fn create_batch(
        ctx: &ServiceContext<'_>,
        input: CreateFileBatch,
    ) -> Result<CreateFileBatchOutput> {
        validate_file_batch_items(&input.files)?;

        let mut uploaded = Vec::with_capacity(input.files.len());
        for item in input.files {
            let revision_comments = item
                .revision_comments
                .unwrap_or_else(|| input.revision_comments.clone());
            let created = Self::create(
                ctx,
                CreateFile {
                    site_id: input.site_id,
                    page_id: input.page_id,
                    name: item.name,
                    description: item.description,
                    uploaded_blob_id: item.uploaded_blob_id,
                    revision_comments,
                    user_id: input.user_id,
                    bypass_filter: input.bypass_filter,
                    ip_address: input.ip_address,
                    direct_upload: None,
                    license: None,
                    license_note: None,
                },
            )
            .await?;
            uploaded.push(created);
        }

        Ok(CreateFileBatchOutput { uploaded })
    }
}

fn filter_blocking_hard_delete_usages(
    target_file_id: i64,
    usages: Vec<FileBlobUsage>,
) -> Vec<FileBlobUsage> {
    usages
        .into_iter()
        .filter(|usage| usage.file_id != target_file_id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{DbBackend, QueryTrait};

    #[test]
    fn revision_mutation_file_lookup_locks_the_file_without_a_page_filter() {
        let statement = FileService::revision_mutation_file_query(123, 456)
            .build(DbBackend::Postgres)
            .to_string();

        assert!(statement.contains(r#""file"."file_id" = 123"#));
        assert!(statement.contains(r#""file"."site_id" = 456"#));
        assert!(!statement.contains(
            r#""file"."page_id" =#));
        assert!(statement.ends_with("FOR UPDATE"));
    }

    #[test]
    fn restore_file_lookup_holds_an_exclusive_row_lock() {
        let statement = FileService::restore_file_query(123)
            .build(DbBackend::Postgres)
            .to_string();

        assert!(statement.contains(r#""file"."file_id" = 123"#
        ));
        assert!(statement.ends_with("FOR UPDATE"));
    }

    #[test]
    fn normalize_file_description_trims_and_clears_blank_values() {
        assert_eq!(normalize_file_description(None).unwrap(), None);
        assert_eq!(
            normalize_file_description(Some(String::new())).unwrap(),
            None
        );
        assert_eq!(
            normalize_file_description(Some("   \n\t  ".to_owned())).unwrap(),
            None,
        );
        assert_eq!(
            normalize_file_description(Some("  CC BY-SA 3.0 image  \n".to_owned()))
                .unwrap(),
            Some("CC BY-SA 3.0 image".to_owned()),
        );
    }

    #[test]
    fn normalize_file_description_enforces_maximum_character_length() {
        let exact_ascii = "a".repeat(MAXIMUM_FILE_DESCRIPTION_LENGTH);
        assert_eq!(
            normalize_file_description(Some(exact_ascii.clone())).unwrap(),
            Some(exact_ascii),
        );

        let exact_unicode = "あ".repeat(MAXIMUM_FILE_DESCRIPTION_LENGTH);
        assert_eq!(
            normalize_file_description(Some(exact_unicode.clone())).unwrap(),
            Some(exact_unicode),
        );

        let too_long = "a".repeat(MAXIMUM_FILE_DESCRIPTION_LENGTH + 1);
        assert!(normalize_file_description(Some(too_long)).is_err());
    }

    #[test]
    fn validate_file_batch_items_rejects_empty_oversized_and_duplicates() {
        assert_eq!(
            validate_file_batch_items(&[]).unwrap_err().error_type,
            ErrorType::BadRequest,
        );

        let valid = vec![
            CreateFileBatchItem {
                name: "alpha.png".to_owned(),
                description: None,
                uploaded_blob_id: "blob-1".to_owned(),
                revision_comments: None,
            },
            CreateFileBatchItem {
                name: "beta.jpg".to_owned(),
                description: Some("Caption".to_owned()),
                uploaded_blob_id: "blob-2".to_owned(),
                revision_comments: Some("Second file".to_owned()),
            },
        ];
        assert!(validate_file_batch_items(&valid).is_ok());

        let duplicate = vec![
            CreateFileBatchItem {
                name: "Photo.PNG".to_owned(),
                description: None,
                uploaded_blob_id: "blob-1".to_owned(),
                revision_comments: None,
            },
            CreateFileBatchItem {
                name: "photo.png".to_owned(),
                description: None,
                uploaded_blob_id: "blob-2".to_owned(),
                revision_comments: None,
            },
        ];
        assert_eq!(
            validate_file_batch_items(&duplicate)
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest,
        );

        let oversized: Vec<CreateFileBatchItem> = (0..=MAX_BATCH_FILE_UPLOAD_COUNT)
            .map(|i| CreateFileBatchItem {
                name: format!("file-{i}.txt"),
                description: None,
                uploaded_blob_id: format!("blob-{i}"),
                revision_comments: None,
            })
            .collect();
        assert_eq!(
            validate_file_batch_items(&oversized)
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest,
        );
    }

    #[test]
    fn file_deletion_mode_defaults_to_soft_and_filters_external_usages() {
        assert_eq!(
            super::super::structs::FileDeletionMode::default(),
            super::super::structs::FileDeletionMode::Soft,
        );
        let usages = vec![
            FileBlobUsage {
                file_id: 10,
                site_id: 1,
                page_id: 2,
                file_name: "self.png".to_owned(),
            },
            FileBlobUsage {
                file_id: 20,
                site_id: 1,
                page_id: 5,
                file_name: "other.png".to_owned(),
            },
        ];
        let blocking = filter_blocking_hard_delete_usages(10, usages);
        assert_eq!(blocking.len(), 1);
        assert_eq!(blocking[0].file_id, 20);
        assert_eq!(blocking[0].file_name, "other.png");
    }

    #[test]
    fn normalize_file_source_url_requires_http_or_https_scheme() {
        assert_eq!(normalize_file_source_url(None).unwrap(), None);
        assert_eq!(
            normalize_file_source_url(Some("   ".to_owned())).unwrap(),
            None,
        );
        assert_eq!(
            normalize_file_source_url(Some(
                "  https://commons.wikimedia.org/wiki/File:Example.jpg  ".to_owned()
            ))
            .unwrap(),
            Some("https://commons.wikimedia.org/wiki/File:Example.jpg".to_owned()),
        );
        assert!(
            normalize_file_source_url(Some("javascript:alert(1)".to_owned())).is_err()
        );
        assert!(normalize_file_source_url(Some("not-a-url".to_owned())).is_err());
    }

    #[test]
    fn normalize_file_custom_metadata_sanitizes_and_bounds_entries() {
        let mut raw = BTreeMap::new();
        raw.insert("  source_author ".to_owned(), "  Alice  ".to_owned());
        raw.insert("empty_val".to_owned(), "   ".to_owned());
        let normalized = normalize_file_custom_metadata(raw).unwrap();
        assert_eq!(normalized.len(), 1);
        assert_eq!(
            normalized.get("source_author").map(String::as_str),
            Some("Alice"),
        );

        let mut invalid_key = BTreeMap::new();
        invalid_key.insert("bad key with space".to_owned(), "val".to_owned());
        assert!(normalize_file_custom_metadata(invalid_key).is_err());
    }

    #[test]
    fn apply_file_metadata_patch_merges_only_specified_fields() {
        let current = FileMetadata {
            description: Some("Original".to_owned()),
            license: Some("cc-by-sa-3.0".to_owned()),
            license_other: None,
            author_attribution: Some("SeekGull".to_owned()),
            source_url: None,
            alt_text: None,
            custom_metadata: BTreeMap::from([("camera".to_owned(), "35mm".to_owned())]),
        };
        let patch = FileMetadataPatch {
            alt_text: Maybe::Set(Some("  Foggy harbor  ".to_owned())),
            source_url: Maybe::Set(Some("https://example.org/photo.jpg".to_owned())),
            ..Default::default()
        };
        let updated = apply_file_metadata_patch(&current, patch).unwrap();
        assert_eq!(updated.description.as_deref(), Some("Original"));
        assert_eq!(updated.author_attribution.as_deref(), Some("SeekGull"));
        assert_eq!(updated.alt_text.as_deref(), Some("Foggy harbor"));
        assert_eq!(
            updated.source_url.as_deref(),
            Some("https://example.org/photo.jpg")
        );
        assert_eq!(
            updated.custom_metadata.get("camera").map(String::as_str),
            Some("35mm")
        );
    }
}
