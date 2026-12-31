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
use crate::models::page::{self, Entity as Page};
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
use crate::services::page::exclude_foreign_snapshots;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::{
    AuditService, BlobService, FileRevisionService, FilterService, PageLockService,
    PageService, RelationService,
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
    user_id: i64,
    can_edit_site: bool,
}

impl DeletedFileAccess {
    fn permits(self, uploader_user_id: Option<i64>) -> bool {
        self.can_edit_site || uploader_user_id == Some(self.user_id)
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

    /// The viewer's access to deleted files on each listed page of a site. A
    /// page left out of the result grants no access.
    ///
    /// Without a page attribution a page reference adds no role, so unattributed
    /// pages share one decision per category.
    async fn deleted_file_access_by_page(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ids: &BTreeSet<i64>,
    ) -> Result<HashMap<i64, DeletedFileAccess>> {
        let Some(user_id) = ctx.request().user_id else {
            return Ok(HashMap::new());
        };

        let make_error =
            || Error::new("failed to check deleted file visibility", ErrorType::File);
        let pages = Page::find()
            .filter(
                Condition::all()
                    .add(page::Column::SiteId.eq(site_id))
                    .add(page::Column::PageId.is_in(page_ids.iter().copied()))
                    .add(page::Column::DeletedAt.is_null())
                    .add(exclude_foreign_snapshots(site_id)),
            )
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let found_page_ids = pages.iter().map(|page| page.page_id).collect::<Vec<_>>();
        let individually_checked = if pages.len() > 1 {
            RelationService::filter_attributed_page_ids(ctx, user_id, &found_page_ids)
                .await
                .or_raise(make_error)?
        } else {
            found_page_ids.into_iter().collect()
        };

        let site_context = CheckPermissionContext {
            user_id: Some(user_id),
            site_id,
            page_reference: None,
        };
        let mut edit_by_category = HashMap::new();
        let mut edit_site = None;
        let mut access_by_page = HashMap::with_capacity(pages.len());

        for page in pages {
            let category_id = page.page_category_id;
            let shared = !individually_checked.contains(&page.page_id)
                && !page.slug.eq_ignore_ascii_case("_admin");
            let known = shared
                .then(|| edit_by_category.get(&category_id).copied())
                .flatten();
            let can_edit_page = match known {
                Some(can_edit) => can_edit,
                None if shared => {
                    let can_edit = PermissionService::check_user_can(
                        ctx,
                        &site_context,
                        Permission {
                            resource_type: Resource::Page,
                            resource_category: Some(Reference::Id(category_id)),
                            action: Action::Edit,
                        },
                    )
                    .await
                    .or_raise(make_error)?;
                    edit_by_category.insert(category_id, can_edit);
                    can_edit
                }
                None => PermissionService::check_user_can_act_on_page(
                    ctx,
                    Some(user_id),
                    &page,
                    Action::Edit,
                )
                .await
                .or_raise(make_error)?,
            };
            if !can_edit_page {
                continue;
            }
            let can_edit_site = match edit_site {
                Some(can_edit) => can_edit,
                None => {
                    let can_edit = PermissionService::check_user_can(
                        ctx,
                        &site_context,
                        Permission {
                            resource_type: Resource::Site,
                            resource_category: None,
                            action: Action::Edit,
                        },
                    )
                    .await
                    .or_raise(make_error)?;
                    edit_site = Some(can_edit);
                    can_edit
                }
            };
            access_by_page.insert(
                page.page_id,
                DeletedFileAccess {
                    user_id,
                    can_edit_site,
                },
            );
        }

        Ok(access_by_page)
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
        let mut deleted_page_ids = BTreeMap::<i64, BTreeSet<i64>>::new();
        for file in files.iter().filter(|file| file.deleted_at.is_some()) {
            deleted_page_ids
                .entry(file.site_id)
                .or_default()
                .insert(file.page_id);
        }
        let mut access_by_page = HashMap::new();
        for (site_id, page_ids) in deleted_page_ids {
            let access =
                Self::deleted_file_access_by_page(ctx, site_id, &page_ids).await?;
            access_by_page.extend(
                access
                    .into_iter()
                    .map(|(page_id, access)| ((site_id, page_id), access)),
            );
        }

        Ok(files
            .into_iter()
            .filter(|file| {
                file.deleted_at.is_none()
                    || access_by_page
                        .get(&(file.site_id, file.page_id))
                        .is_some_and(|access| {
                            access.permits(uploaders.get(&file.file_id).copied())
                        })
            })
            .collect())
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
            let Some(mime) = row.mime.filter(|mime| !mime.is_empty()) else {
                return Ok(None);
            };
            let Some(content_type) = visible_content_type(
                row.content_type_label,
                row.content_type_description,
                &mime,
                fully_imported,
            ) else {
                return Ok(None);
            };
            let Some(size) = row.size.filter(|size| *size >= 0) else {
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

fn visible_content_type(
    label: Option<String>,
    description: Option<String>,
    mime: &str,
    fully_imported: bool,
) -> Option<ContentTypeDescriptor> {
    match (label, description) {
        (Some(label), Some(description)) => {
            if descriptor_field_is_valid(&label)
                && descriptor_field_is_valid(&description)
            {
                Some(ContentTypeDescriptor { label, description })
            } else {
                None
            }
        }
        (None, None) if fully_imported && descriptor_field_is_valid(mime) => {
            Some(ContentTypeDescriptor {
                label: mime.to_owned(),
                description: mime.to_owned(),
            })
        }
        _ => None,
    }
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

    use crate::constants::SYSTEM_USER_ID;
    use crate::models::{
        audit_log, blob_pending, filter, page_connection, role, role_permission, site,
    };
    use crate::runtime::ServerState;
    use crate::services::RequestContext;
    use crate::services::blob::EMPTY_BLOB_HASH;
    use crate::services::context::test_state::{sample_page, state_with_database};
    use crate::types::{
        AccessPolicy, FilterMatchKind, FilterSeverity, License, RelationObjectType,
        RelationType,
    };
    use sea_orm::{DatabaseTransaction, MockDatabase, MockExecResult, TransactionTrait};
    use std::net::{IpAddr, Ipv4Addr};

    const SITE_ID: i64 = 1;
    const PAGE_ID: i64 = 10;
    const FILE_ID: i64 = 100;
    const REVISION_ID: i64 = 1000;

    fn ip() -> IpAddr {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    }

    fn file_model() -> FileModel {
        FileModel {
            file_id: FILE_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            name: "photo.png".to_owned(),
            description: None,
            license: None,
            license_note: None,
            license_other: None,
            author_attribution: None,
            source_url: None,
            alt_text: None,
            custom_metadata: serde_json::json!({}),
            page_id: PAGE_ID,
            site_id: SITE_ID,
        }
    }

    fn deleted_file_model() -> FileModel {
        let mut model = file_model();
        model.deleted_at = Some(OffsetDateTime::UNIX_EPOCH);
        model
    }

    fn revision_model() -> FileRevisionModel {
        FileRevisionModel {
            revision_id: REVISION_ID,
            revision_type: FileRevisionType::Create,
            created_at: OffsetDateTime::UNIX_EPOCH,
            revision_number: 0,
            file_id: FILE_ID,
            page_id: PAGE_ID,
            site_id: SITE_ID,
            user_id: 9,
            name: "photo.png".to_owned(),
            s3_hash: vec![7; 64],
            mime: "image/png".to_owned(),
            size: 123,
            content_type_label: Some("PNG image".to_owned()),
            content_type_description: Some("Portable Network Graphics".to_owned()),
            changes: Vec::new(),
            comments: String::new(),
            hidden: Vec::new(),
        }
    }

    fn site_model() -> site::Model {
        site::Model {
            site_id: SITE_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            access_policy: AccessPolicy::Open,
            slug: "test-site".to_owned(),
            name: "Test Site".to_owned(),
            tagline: String::new(),
            description: String::new(),
            locale: "en".to_owned(),
            default_page: "start".to_owned(),
            top_bar_page: "nav:top".to_owned(),
            side_bar_page: "nav:side".to_owned(),
            preferred_domain: None,
            layout: None,
            license: License::CcBySa40,
            forum_max_nest_level: 3,
            favicon_source: None,
            ios_icon_source: None,
            windows_tile_source: None,
            settings_revision: 1,
            welcome_page: "system:welcome".to_owned(),
            google_analytics_enabled: false,
            google_analytics_profile: None,
            show_top_toolbar: true,
            show_bottom_toolbar: true,
            promote_on_other_sites: false,
            membership_by_application: false,
            membership_by_password: false,
            ban_search_enabled: false,
            forum_enabled: true,
            mailto_enabled: false,
            forum_signatures_enabled: false,
            forum_allow_self_delete: false,
            forum_necropost_threshold_days: None,
            forum_necropost_block: false,
            forum_collapsible_word_limit: None,
            block_cross_site_includes: false,
            enable_legacy_includes: true,
            allow_ad_hoc_tags: true,
            enable_section_editing: true,
            enable_append_editing: false,
            enable_data_forms: true,
            page_tags_help_copy: None,
            initial_score: 0,
            require_deletion_message: false,
            restrict_new_category_creation: false,
            exclude_deleted_user_votes: false,
            exclude_banned_user_votes: false,
            exclude_departed_user_votes: false,
            nice_score_easter_egg: false,
            custom_js_enabled: false,
            custom_js: None,
            delete_fragments_with_parent: false,
            hide_individual_votes: false,
            karma_enabled: false,
            max_image_file_size_bytes: None,
            max_image_width: None,
            max_image_height: None,
            forum_summary_wrap_length: None,
            forum_post_wrap_length: None,
            hide_score_before_vote: false,
            self_vote_blocked_values: Vec::new(),
            editor_layout: None,
            deny_empty_pages: false,
            drafts_enabled: true,
            draft_expiry_days: None,
            draft_require_discard_confirm: false,
            membership_password_hash: None,
            membership_application_passcode: None,
            membership_application_decline_message: None,
            membership_minimum_age: None,
            membership_application_cooldown_days: None,
            membership_application_instructions: None,
            membership_required_read_page: None,
            master_admin_user_id: Some(1),
            educational: false,
            educational_organization: None,
            educational_purpose: None,
            watchers_imported_at: None,
        }
    }

    fn pending_blob_model(user_id: i64) -> blob_pending::Model {
        blob_pending::Model {
            external_id: "blob-1".to_owned(),
            created_by: user_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            expires_at: OffsetDateTime::UNIX_EPOCH,
            expected_length: 0,
            s3_path: "pending/blob-1".to_owned(),
            s3_hash: Some(EMPTY_BLOB_HASH.to_vec()),
            presign_url: String::new(),
            site_id: Some(SITE_ID),
            page_id: Some(PAGE_ID),
            content_type_label: Some("empty file".to_owned()),
            content_type_description: Some("Empty blob".to_owned()),
        }
    }

    fn empty<M>() -> Vec<M> {
        Vec::new()
    }

    fn exec_ok(rows_affected: u64) -> MockExecResult {
        MockExecResult {
            last_insert_id: 0,
            rows_affected,
        }
    }

    async fn harness(db: MockDatabase) -> (ServerState, DatabaseTransaction) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    fn q_page(db: MockDatabase) -> MockDatabase {
        db.append_query_results([[sample_page()]])
    }

    fn q_file(db: MockDatabase, model: FileModel) -> MockDatabase {
        db.append_query_results([[model]])
    }

    fn q_no_file(db: MockDatabase) -> MockDatabase {
        db.append_query_results([empty::<file::Model>()])
    }

    fn q_revision(db: MockDatabase, model: FileRevisionModel) -> MockDatabase {
        db.append_query_results([[model]])
    }

    fn q_site(db: MockDatabase) -> MockDatabase {
        db.append_query_results([[site_model()]])
    }

    fn q_imported_page(db: MockDatabase) -> MockDatabase {
        let mut page = sample_page();
        page.from_wikidot = true;
        db.append_query_results([[page]])
    }

    fn q_imported_site(db: MockDatabase) -> MockDatabase {
        let mut site = site_model();
        site.from_wikidot = true;
        db.append_query_results([[site]])
    }

    fn q_no_conflict(db: MockDatabase) -> MockDatabase {
        q_no_file(db)
    }

    fn q_filter_clear(db: MockDatabase) -> MockDatabase {
        db.append_query_results([empty::<filter::Model>()])
    }

    fn q_audit(db: MockDatabase) -> MockDatabase {
        db.append_query_results([[audit_log::Model {
            event_id: 1,
            event_type: "file".to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            ip_address: "127.0.0.1".parse().unwrap(),
            user_id: None,
            site_id: Some(SITE_ID),
            page_id: Some(PAGE_ID),
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        }]])
    }

    fn q_process_page_edit(db: MockDatabase, site_cached: bool) -> MockDatabase {
        let db = db.append_query_results([empty::<page_connection::Model>()]);
        let db = if site_cached { db } else { q_site(db) };
        db.append_query_results([empty::<BTreeMap<String, Value>>()])
    }

    fn q_process_page_displace(db: MockDatabase) -> MockDatabase {
        let db = q_process_page_edit(db, false);
        db.append_query_results([empty::<page_connection::Model>()])
    }

    fn q_revision_create(db: MockDatabase, site_cached: bool) -> MockDatabase {
        let db = q_page(db);
        let db = q_process_page_edit(db, site_cached);
        let db = q_revision(db, revision_model());
        q_page(db)
    }

    fn set_description_input(description: Option<String>) -> SetFileDescription {
        SetFileDescription {
            site_id: SITE_ID,
            page_id: PAGE_ID,
            file_id: FILE_ID,
            user_id: SYSTEM_USER_ID,
            description,
            ip_address: ip(),
        }
    }

    #[tokio::test]
    async fn set_description_updates_description() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_page(db);
        let mut updated = file_model();
        updated.description = Some("A caption".to_owned());
        let db = q_audit(q_file(db, updated));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::set_description(
            &ctx,
            set_description_input(Some("  A caption  ".to_owned())),
        )
        .await
        .unwrap();
        assert_eq!(output.file_id, FILE_ID);
        assert_eq!(output.description.as_deref(), Some("A caption"));
    }

    #[tokio::test]
    async fn set_description_noop_when_unchanged() {
        let mut model = file_model();
        model.description = Some("keep".to_owned());
        let db = q_file(MockDatabase::new(DbBackend::Postgres), model);
        let db = q_page(db);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::set_description(
            &ctx,
            set_description_input(Some("keep".to_owned())),
        )
        .await
        .unwrap();
        assert_eq!(output.description.as_deref(), Some("keep"));
    }

    #[tokio::test]
    async fn set_description_rejects_deleted_or_foreign_file() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), deleted_file_model());
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::set_description(
            &ctx,
            set_description_input(Some("x".to_owned())),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("does not exist"));
        drop(ctx);

        let mut foreign = file_model();
        foreign.page_id = 99;
        let db = q_file(MockDatabase::new(DbBackend::Postgres), foreign);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            FileService::set_description(&ctx, set_description_input(None))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn set_description_missing_file_errors() {
        let db = q_no_file(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::set_description(&ctx, set_description_input(None))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to set description"));
    }

    fn set_license_input(
        license: Option<FileLicense>,
        license_note: Option<String>,
    ) -> SetFileLicense {
        SetFileLicense {
            site_id: SITE_ID,
            page_id: PAGE_ID,
            file_id: FILE_ID,
            user_id: SYSTEM_USER_ID,
            license,
            license_note,
            ip_address: ip(),
        }
    }

    #[tokio::test]
    async fn set_license_updates_license_and_note() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_page(db);
        let db = q_audit(q_file(db, file_model()));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::set_license(
            &ctx,
            set_license_input(
                Some(FileLicense::CcBySa40),
                Some("  attribution note  ".to_owned()),
            ),
        )
        .await
        .unwrap();
        assert_eq!(output.license, Some(FileLicense::CcBySa40));
        assert_eq!(output.license_note.as_deref(), Some("attribution note"));
    }

    #[tokio::test]
    async fn set_license_noop_when_unchanged() {
        let mut model = file_model();
        model.license = Some(FileLicense::Cc0.as_storage().to_owned());
        let db = q_file(MockDatabase::new(DbBackend::Postgres), model);
        let db = q_page(db);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::set_license(
            &ctx,
            set_license_input(Some(FileLicense::Cc0), None),
        )
        .await
        .unwrap();
        assert_eq!(output.license, Some(FileLicense::Cc0));
        assert_eq!(output.license_note, None);
    }

    #[tokio::test]
    async fn set_license_rejects_deleted_file() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), deleted_file_model());
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            FileService::set_license(&ctx, set_license_input(None, None))
                .await
                .is_err()
        );
    }

    fn set_metadata_input(patch: FileMetadataPatch) -> SetFileMetadata {
        SetFileMetadata {
            site_id: SITE_ID,
            page_id: PAGE_ID,
            file_id: FILE_ID,
            user_id: SYSTEM_USER_ID,
            patch,
            ip_address: ip(),
        }
    }

    #[tokio::test]
    async fn set_metadata_applies_patch() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_page(db);
        let db = q_audit(q_file(db, file_model()));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let patch = FileMetadataPatch {
            description: Maybe::Set(Some("Caption".to_owned())),
            license: Maybe::Set(Some("cc-by-sa-4.0".to_owned())),
            license_other: Maybe::Set(Some("custom terms".to_owned())),
            author_attribution: Maybe::Set(Some("Alice".to_owned())),
            source_url: Maybe::Set(Some("https://example.org/photo.png".to_owned())),
            alt_text: Maybe::Set(Some("A photo".to_owned())),
            custom_metadata: Maybe::Set(BTreeMap::from([(
                "camera".to_owned(),
                "35mm".to_owned(),
            )])),
        };
        let output = FileService::set_metadata(&ctx, set_metadata_input(patch))
            .await
            .unwrap();
        assert_eq!(output.metadata.description.as_deref(), Some("Caption"));
        assert_eq!(output.metadata.author_attribution.as_deref(), Some("Alice"));
        assert_eq!(
            output
                .metadata
                .custom_metadata
                .get("camera")
                .map(String::as_str),
            Some("35mm"),
        );
    }

    #[tokio::test]
    async fn set_metadata_noop_when_patch_empty() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_page(db);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::set_metadata(
            &ctx,
            set_metadata_input(FileMetadataPatch::default()),
        )
        .await
        .unwrap();
        assert_eq!(output.metadata, FileMetadata::default());
    }

    #[tokio::test]
    async fn set_metadata_rejects_foreign_file() {
        let mut foreign = file_model();
        foreign.page_id = 99;
        let db = q_file(MockDatabase::new(DbBackend::Postgres), foreign);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            FileService::set_metadata(
                &ctx,
                set_metadata_input(FileMetadataPatch::default())
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn get_presentation_includes_revision_summaries() {
        let mut second = revision_model();
        second.revision_id = REVISION_ID + 1;
        second.revision_number = 1;
        second.revision_type = FileRevisionType::Regular;
        second.size = 456;
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = db.append_query_results([[revision_model(), second]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::get_presentation(
            &ctx,
            GetFilePresentation {
                site_id: SITE_ID,
                page_id: PAGE_ID,
                file: Reference::Id(FILE_ID),
                include_revisions: true,
                session_token: None,
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(output.file_id, FILE_ID);
        assert_eq!(output.revision_count, 2);
        assert_eq!(output.latest_revision_id, REVISION_ID + 1);
        assert_eq!(output.size, 456);
        assert_eq!(output.revisions.len(), 2);
        assert_eq!(output.revisions[0].revision_number, 0);
    }

    #[tokio::test]
    async fn get_presentation_without_revisions() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = db.append_query_results([[revision_model()]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::get_presentation(
            &ctx,
            GetFilePresentation {
                site_id: SITE_ID,
                page_id: PAGE_ID,
                file: Reference::Slug("photo.png".into()),
                include_revisions: false,
                session_token: None,
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(output.revision_count, 1);
        assert!(output.revisions.is_empty());
        assert_eq!(output.mime, "image/png");
    }

    #[tokio::test]
    async fn get_presentation_missing_file_or_revisions() {
        let db = q_no_file(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = FileService::get_presentation(
            &ctx,
            GetFilePresentation {
                site_id: SITE_ID,
                page_id: PAGE_ID,
                file: Reference::Id(FILE_ID),
                include_revisions: true,
                session_token: None,
            },
        )
        .await
        .unwrap();
        assert!(output.is_none());
        drop(ctx);

        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = db.append_query_results([empty::<file_revision::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = FileService::get_presentation(
            &ctx,
            GetFilePresentation {
                site_id: SITE_ID,
                page_id: PAGE_ID,
                file: Reference::Id(FILE_ID),
                include_revisions: false,
                session_token: None,
            },
        )
        .await
        .unwrap();
        assert!(output.is_none());
    }

    #[tokio::test]
    async fn move_file_to_destination_page() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_revision(db, revision_model());
        let db = q_page(db);
        let db = q_page(db);
        let db = q_no_conflict(db);
        let db = q_file(db, file_model());
        let db = q_revision_create(db, false);
        let db = q_page(db);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::r#move(
            &ctx,
            MoveFile {
                revision_comments: String::new(),
                site_id: SITE_ID,
                file_id: FILE_ID,
                user_id: SYSTEM_USER_ID,
                last_revision_id: REVISION_ID,
                name: Some("moved.png".to_owned()),
                current_page_id: PAGE_ID,
                destination_page: Reference::Id(11),
            },
        )
        .await
        .unwrap();
        assert!(output.is_some());
    }

    #[tokio::test]
    async fn move_file_keeps_name_and_resolves_slug() {
        let mut destination = sample_page();
        destination.page_id = 11;
        destination.slug = "dest".to_owned();
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_revision(db, revision_model());
        let db = db.append_query_results([[destination]]);
        let db = q_page(db);
        let db = q_page(db);
        let db = q_no_conflict(db);
        let db = q_file(db, file_model());
        let db = q_revision_create(db, false);
        let db = q_page(db);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::r#move(
            &ctx,
            MoveFile {
                revision_comments: String::new(),
                site_id: SITE_ID,
                file_id: FILE_ID,
                user_id: SYSTEM_USER_ID,
                last_revision_id: REVISION_ID,
                name: None,
                current_page_id: PAGE_ID,
                destination_page: Reference::Slug("dest".into()),
            },
        )
        .await
        .unwrap();
        assert!(output.is_some());
    }

    #[tokio::test]
    async fn move_file_missing_file_errors() {
        let db = q_no_file(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::r#move(
            &ctx,
            MoveFile {
                revision_comments: String::new(),
                site_id: SITE_ID,
                file_id: FILE_ID,
                user_id: SYSTEM_USER_ID,
                last_revision_id: REVISION_ID,
                name: None,
                current_page_id: PAGE_ID,
                destination_page: Reference::Id(11),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to move file"));
    }

    #[tokio::test]
    async fn move_file_rejects_file_on_other_page() {
        let mut foreign = file_model();
        foreign.page_id = 99;
        let db = q_file(MockDatabase::new(DbBackend::Postgres), foreign);
        let db = q_revision(db, revision_model());
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::r#move(
            &ctx,
            MoveFile {
                revision_comments: String::new(),
                site_id: SITE_ID,
                file_id: FILE_ID,
                user_id: SYSTEM_USER_ID,
                last_revision_id: REVISION_ID,
                name: None,
                current_page_id: PAGE_ID,
                destination_page: Reference::Id(11),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to move file"));
    }

    fn delete_input() -> DeleteFile<'static> {
        DeleteFile {
            last_revision_id: REVISION_ID,
            revision_comments: String::new(),
            site_id: SITE_ID,
            page_id: PAGE_ID,
            file: Reference::Id(FILE_ID),
            user_id: SYSTEM_USER_ID,
        }
    }

    fn q_delete_flow(db: MockDatabase) -> MockDatabase {
        let db = q_file(db, file_model());
        let db = q_file(db, file_model());
        let db = q_page(db);
        let db = q_revision(db, revision_model());
        let db = q_revision_create(db, false);
        q_file(db, deleted_file_model())
    }

    #[tokio::test]
    async fn delete_file_soft_deletes() {
        let db = q_delete_flow(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::delete(&ctx, delete_input()).await.unwrap();
        assert_eq!(output.file_id, FILE_ID);
        assert_eq!(output.file_revision_id, REVISION_ID);
    }

    #[tokio::test]
    async fn delete_file_with_erased_s3_hash() {
        let db = q_delete_flow(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::delete_with_erased_s3_hash(&ctx, delete_input())
            .await
            .unwrap();
        assert_eq!(output.file_id, FILE_ID);
    }

    #[tokio::test]
    async fn delete_file_missing_or_unlocked_errors() {
        let db = q_no_file(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(FileService::delete(&ctx, delete_input()).await.is_err());
        drop(ctx);

        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_no_file(db);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::delete(&ctx, delete_input()).await.unwrap_err();
        assert!(error.to_string().contains("failed to delete file"));
    }

    fn q_hard_delete_prefix(db: MockDatabase) -> MockDatabase {
        let db = q_file(db, file_model());
        let db = q_file(db, file_model());
        let db = q_page(db);
        q_revision(db, revision_model())
    }

    #[tokio::test]
    async fn hard_delete_blocked_by_external_blob_usage() {
        let mut other_revision = revision_model();
        other_revision.revision_id = REVISION_ID + 50;
        other_revision.file_id = 77;
        let mut other_file = file_model();
        other_file.file_id = 77;
        other_file.name = "copy.png".to_owned();
        let db = q_hard_delete_prefix(MockDatabase::new(DbBackend::Postgres));
        let db = db.append_query_results([[revision_model()]]);
        let db = db.append_query_results([[other_revision]]);
        let db = db.append_query_results([[other_file]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::hard_delete(&ctx, delete_input())
            .await
            .unwrap();
        assert!(!output.deleted);
        assert_eq!(output.blocking_usages.len(), 1);
        assert_eq!(output.blocking_usages[0].file_id, 77);
        assert_eq!(output.blocking_usages[0].file_name, "copy.png");
    }

    #[tokio::test]
    async fn hard_delete_erases_unshared_blobs() {
        let mut empty_hash = revision_model();
        empty_hash.s3_hash = EMPTY_BLOB_HASH.to_vec();
        let mut duplicate = empty_hash.clone();
        duplicate.revision_id = REVISION_ID + 1;
        duplicate.revision_number = 1;
        let mut no_hash = revision_model();
        no_hash.revision_id = REVISION_ID + 2;
        no_hash.revision_number = 2;
        no_hash.s3_hash = Vec::new();
        let db = q_hard_delete_prefix(MockDatabase::new(DbBackend::Postgres));
        let db = db.append_query_results([[empty_hash, duplicate, no_hash]]);
        let db = db.append_query_results([empty::<file_revision::Model>()]);
        let db = db.append_exec_results([exec_ok(3), exec_ok(1)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::hard_delete(&ctx, delete_input())
            .await
            .unwrap();
        assert!(output.deleted);
        assert_eq!(output.erased_blob_hashes.len(), 1);
        assert!(output.blocking_usages.is_empty());
    }

    #[tokio::test]
    async fn hard_delete_without_revisions() {
        let db = q_hard_delete_prefix(MockDatabase::new(DbBackend::Postgres));
        let db = db.append_query_results([empty::<file_revision::Model>()]);
        let db = db.append_exec_results([exec_ok(0), exec_ok(1)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::hard_delete(&ctx, delete_input())
            .await
            .unwrap();
        assert!(output.deleted);
        assert!(output.erased_blob_hashes.is_empty());
    }

    fn restore_input() -> RestoreFile<'static> {
        RestoreFile {
            revision_comments: String::new(),
            new_page: None,
            new_name: None,
            site_id: SITE_ID,
            page_id: PAGE_ID,
            file_id: FILE_ID,
            user_id: SYSTEM_USER_ID,
            bypass_filter: false,
            ip_address: ip(),
        }
    }

    #[tokio::test]
    async fn restore_deleted_file() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), deleted_file_model());
        let db = q_page(db);
        let db = q_page(db);
        let db = q_no_conflict(db);
        let db = q_filter_clear(db);
        let db = q_revision(db, revision_model());
        let db = q_revision_create(db, false);
        let db = q_audit(q_file(db, file_model()));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::restore(&ctx, restore_input()).await.unwrap();
        assert_eq!(output.page_id, PAGE_ID);
        assert_eq!(output.file_id, FILE_ID);
        assert_eq!(output.name, "photo.png");
    }

    #[tokio::test]
    async fn restore_to_new_page_and_name() {
        let mut destination = sample_page();
        destination.page_id = 11;
        destination.slug = "dest".to_owned();
        let db = q_file(MockDatabase::new(DbBackend::Postgres), deleted_file_model());
        let db = db.append_query_results([[destination]]);
        let db = q_page(db);
        let db = q_page(db);
        let db = q_no_conflict(db);
        let db = q_filter_clear(db);
        let db = q_revision(db, revision_model());
        let db = q_revision_create(db, false);
        let db = q_audit(q_file(db, file_model()));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let mut input = restore_input();
        input.new_page = Some(Reference::Slug("dest".into()));
        input.new_name = Some("restored.png".to_owned());
        let output = FileService::restore(&ctx, input).await.unwrap();
        assert_eq!(output.page_id, 11);
        assert_eq!(output.name, "restored.png");
    }

    #[tokio::test]
    async fn restore_rejects_missing_foreign_and_active() {
        let db = q_no_file(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(FileService::restore(&ctx, restore_input()).await.is_err());
        drop(ctx);

        let mut foreign = deleted_file_model();
        foreign.page_id = 99;
        let db = q_file(MockDatabase::new(DbBackend::Postgres), foreign);
        let db = q_page(q_page(db));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::restore(&ctx, restore_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("do not match"));
        drop(ctx);

        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_page(q_page(db));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::restore(&ctx, restore_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("not currently deleted"));
    }

    fn rollback_input() -> RollbackFile<'static> {
        RollbackFile {
            site_id: SITE_ID,
            page_id: PAGE_ID,
            file: Reference::Id(FILE_ID),
            last_revision_id: REVISION_ID + 1,
            revision_number: 0,
            revision_comments: String::new(),
            user_id: SYSTEM_USER_ID,
            bypass_filter: false,
            ip_address: ip(),
        }
    }

    fn latest_revision() -> FileRevisionModel {
        let mut model = revision_model();
        model.revision_id = REVISION_ID + 1;
        model.revision_number = 1;
        model.revision_type = FileRevisionType::Regular;
        model.name = "new.png".to_owned();
        model.s3_hash = vec![8; 64];
        model
    }

    #[tokio::test]
    async fn rollback_to_previous_revision() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_file(db, file_model());
        let db = q_page(db);
        let db = q_revision(db, latest_revision());
        let db = q_revision(db, revision_model());
        let db = q_no_conflict(db);
        let db = q_filter_clear(db);
        let db = q_revision_create(db, false);
        let db = q_audit(q_file(db, file_model()));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::rollback(&ctx, rollback_input()).await.unwrap();
        assert!(output.is_some());
    }

    #[tokio::test]
    async fn rollback_with_hidden_fields_creates_no_revision() {
        let mut target = revision_model();
        target.hidden = vec![
            "name".to_owned(),
            "s3_hash".to_owned(),
            "mime".to_owned(),
            "size".to_owned(),
        ];
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_file(db, file_model());
        let db = q_page(db);
        let db = q_revision(db, latest_revision());
        let db = q_revision(db, target);
        let db = q_file(db, file_model());
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::rollback(&ctx, rollback_input()).await.unwrap();
        assert!(output.is_none());
    }

    #[tokio::test]
    async fn rollback_same_name_skips_conflict_check() {
        let mut target = revision_model();
        target.name = "new.png".to_owned();
        target.content_type_label = None;
        target.content_type_description = None;
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = q_file(db, file_model());
        let db = q_page(db);
        let db = q_revision(db, latest_revision());
        let db = q_revision(db, target);
        let db = q_revision_create(db, false);
        let db = q_audit(q_file(db, file_model()));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::rollback(&ctx, rollback_input()).await.unwrap();
        assert!(output.is_some());
    }

    #[tokio::test]
    async fn rollback_missing_file_errors() {
        let db = q_no_file(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(FileService::rollback(&ctx, rollback_input()).await.is_err());
    }

    #[tokio::test]
    async fn get_optional_get_and_get_id() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let found = FileService::get_optional(
            &ctx,
            GetFile {
                site_id: SITE_ID,
                page_id: PAGE_ID,
                file: Reference::Slug("photo.png".into()),
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(found.file_id, FILE_ID);
        drop(ctx);

        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let id = FileService::get_id(
            &ctx,
            GetFile {
                site_id: SITE_ID,
                page_id: PAGE_ID,
                file: Reference::Id(FILE_ID),
            },
        )
        .await
        .unwrap();
        assert_eq!(id, FILE_ID);
        drop(ctx);

        let db = q_no_file(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            FileService::get(
                &ctx,
                GetFile {
                    site_id: SITE_ID,
                    page_id: PAGE_ID,
                    file: Reference::Id(FILE_ID),
                },
            )
            .await
            .is_err()
        );
        drop(ctx);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::get_optional(
            &ctx,
            GetFile {
                site_id: SITE_ID,
                page_id: PAGE_ID,
                file: Reference::Id(FILE_ID),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to get file"));
    }

    #[tokio::test]
    async fn active_attachment_keys_resolves_pairs() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let keys = FileService::active_attachment_keys(&ctx, SITE_ID, &[])
            .await
            .unwrap();
        assert!(keys.is_empty());
        drop(ctx);

        let row = BTreeMap::from([
            ("slug".to_owned(), Value::String(Some("sample".to_owned()))),
            (
                "name".to_owned(),
                Value::String(Some("photo.png".to_owned())),
            ),
        ]);
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[row]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let wanted = vec![("sample".to_owned(), "photo.png".to_owned())];
        let keys = FileService::active_attachment_keys(&ctx, SITE_ID, &wanted)
            .await
            .unwrap();
        assert_eq!(keys, wanted);
    }

    fn first_revision_row(file_id: i64, user_id: i64) -> BTreeMap<String, Value> {
        BTreeMap::from([
            ("file_id".to_owned(), Value::BigInt(Some(file_id))),
            ("user_id".to_owned(), Value::BigInt(Some(user_id))),
        ])
    }

    #[tokio::test]
    async fn filter_visible_file_ids_hides_deleted_without_user() {
        let mut second_deleted = deleted_file_model();
        second_deleted.file_id = FILE_ID + 1;
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[
            file_model(),
            deleted_file_model(),
            second_deleted,
        ]]);
        let db = db.append_query_results([[
            first_revision_row(FILE_ID, 9),
            first_revision_row(FILE_ID + 1, 9),
        ]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let visible = FileService::filter_visible_file_ids(&ctx, &[FILE_ID, FILE_ID + 1])
            .await
            .unwrap();
        assert_eq!(visible, BTreeSet::from([FILE_ID]));
    }

    #[tokio::test]
    async fn filter_visible_file_ids_empty_and_errors() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let visible = FileService::filter_visible_file_ids(&ctx, &[])
            .await
            .unwrap();
        assert!(visible.is_empty());
        drop(ctx);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            FileService::filter_visible_file_ids(&ctx, &[FILE_ID])
                .await
                .is_err()
        );
        drop(ctx);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[deleted_file_model()]])
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::filter_visible_file_ids(&ctx, &[FILE_ID])
            .await
            .unwrap_err();
        assert!(error.to_string().contains("first-revision"));
    }

    fn ctx_as_user<'a>(
        state: &'a ServerState,
        transaction: &'a DatabaseTransaction,
        user_id: i64,
    ) -> ServiceContext<'a> {
        ServiceContext::new(state, transaction).with_request(RequestContext {
            user_id: Some(user_id),
            ..Default::default()
        })
    }

    #[tokio::test]
    async fn filter_visible_deleted_file_page_missing_or_error() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[deleted_file_model()]]);
        let db = db.append_query_results([[first_revision_row(FILE_ID, 9)]]);
        let db = db.append_query_results([empty::<crate::models::page::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as_user(&state, &transaction, 9);
        let visible = FileService::filter_visible_file_ids(&ctx, &[FILE_ID])
            .await
            .unwrap();
        assert!(visible.is_empty());
        drop(ctx);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[deleted_file_model()]]);
        let db = db.append_query_results([[first_revision_row(FILE_ID, 9)]]);
        let db = db.append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as_user(&state, &transaction, 9);
        let error = FileService::filter_visible_file_ids(&ctx, &[FILE_ID])
            .await
            .unwrap_err();
        assert!(error.to_string().contains("deleted file visibility"));
    }

    fn q_permission_denied(db: MockDatabase) -> MockDatabase {
        let db = db.append_query_results([empty::<crate::models::relation::Model>()]);
        let db = db.append_query_results([empty::<role::Model>()]);
        let db = db.append_query_results([empty::<role::Model>()]);
        let db = db.append_query_results([empty::<crate::models::relation::Model>()]);
        db.append_query_results([empty::<role_permission::Model>()])
    }

    #[tokio::test]
    async fn filter_visible_deleted_file_without_page_edit() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[deleted_file_model()]]);
        let db = db.append_query_results([[first_revision_row(FILE_ID, 9)]]);
        let db = q_page(db);
        let db = q_permission_denied(db);
        let (state, transaction) = harness(db).await;
        let ctx = ctx_as_user(&state, &transaction, 9);
        let visible = FileService::filter_visible_file_ids(&ctx, &[FILE_ID])
            .await
            .unwrap();
        assert!(visible.is_empty());
    }

    const SITE_WIDE: Option<i64> = None;

    fn role_model(role_id: i64) -> role::Model {
        role::Model {
            role_id,
            site_id: SITE_ID,
            name: format!("role-{role_id}"),
            description: String::new(),
            from_wikidot: false,
            is_virtual: false,
            require_mfa: false,
            parent_role_id: None,
            revision: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
        }
    }

    fn edit_grant(
        resource_type: Resource,
        resource_category_id: Option<i64>,
    ) -> role_permission::Model {
        role_permission::Model {
            permission_id: 1,
            role_id: 7,
            site_id: SITE_ID,
            resource_type,
            resource_category_id,
            action: Action::Edit,
        }
    }

    fn q_role_permissions(
        db: MockDatabase,
        permissions: Vec<role_permission::Model>,
    ) -> MockDatabase {
        db.append_query_results([empty::<crate::models::relation::Model>()])
            .append_query_results([[role_model(7)]])
            .append_query_results([empty::<role::Model>()])
            .append_query_results([empty::<crate::models::relation::Model>()])
            .append_query_results([permissions])
    }

    fn q_no_category_grant(db: MockDatabase) -> MockDatabase {
        db.append_query_results([empty::<role_permission::Model>()])
    }

    fn page_in(page_id: i64, page_category_id: i64, slug: &str) -> page::Model {
        page::Model {
            page_id,
            page_category_id,
            slug: slug.to_owned(),
            ..sample_page()
        }
    }

    fn deleted_file_on(file_id: i64, page_id: i64) -> FileModel {
        FileModel {
            file_id,
            page_id,
            ..deleted_file_model()
        }
    }

    fn attribution_row(page_id: i64, user_id: i64) -> crate::models::relation::Model {
        crate::models::relation::Model {
            relation_id: 1,
            relation_type: RelationType::PageAttribution,
            dest_type: RelationObjectType::Page,
            dest_id: page_id,
            from_type: RelationObjectType::User,
            from_id: user_id,
            metadata: serde_json::json!({}),
            created_by: user_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        }
    }

    async fn visible_ids_and_queries(
        db: MockDatabase,
        user_id: Option<i64>,
        file_ids: &[i64],
    ) -> (Vec<i64>, Vec<String>) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx =
            ServiceContext::new(&state, &transaction).with_request(RequestContext {
                user_id,
                ..RequestContext::default()
            });
        let visible = FileService::filter_visible_file_ids(&ctx, file_ids)
            .await
            .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql.starts_with("SELECT"))
            .collect();
        (visible.into_iter().collect(), queries)
    }

    #[tokio::test]
    async fn deleted_files_across_unattributed_pages_share_one_decision() {
        const PAGES: i64 = 30;
        let files = (0..PAGES).map(|n| deleted_file_on(100 + n, 10 + n));
        let uploaders = (0..PAGES).map(|n| first_revision_row(100 + n, 50 + n % 2));
        let pages = (0..PAGES).map(|n| page_in(10 + n, 5, &format!("page-{n}")));
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([files.collect::<Vec<_>>()])
            .append_query_results([uploaders.collect::<Vec<_>>()])
            .append_query_results([pages.collect::<Vec<_>>()])
            .append_query_results([empty::<crate::models::relation::Model>()]);
        let db = q_role_permissions(db, vec![edit_grant(Resource::Page, SITE_WIDE)]);
        let db = q_site(db);
        let db = q_no_category_grant(db);
        let db = q_site(db);

        let file_ids = (100..100 + PAGES).collect::<Vec<_>>();
        let (visible, queries) = visible_ids_and_queries(db, Some(50), &file_ids).await;

        let uploaded_by_viewer = (100..100 + PAGES).step_by(2).collect::<Vec<_>>();
        assert_eq!(visible, uploaded_by_viewer);
        assert_eq!(queries.len(), 12, "{queries:#?}");
    }

    #[tokio::test]
    async fn deleted_file_access_separates_categories_and_reserved_pages() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                deleted_file_on(100, 10),
                deleted_file_on(101, 11),
                deleted_file_on(102, 12),
                deleted_file_on(103, 13),
            ]])
            .append_query_results([[
                first_revision_row(100, 9),
                first_revision_row(101, 9),
                first_revision_row(102, 9),
                first_revision_row(103, 9),
            ]])
            .append_query_results([[
                page_in(10, 5, "open"),
                page_in(11, 6, "restricted"),
                page_in(12, 5, "_Admin"),
            ]])
            .append_query_results([empty::<crate::models::relation::Model>()]);
        let db = q_role_permissions(db, vec![edit_grant(Resource::Page, SITE_WIDE)]);
        let db = q_site(db);
        let db = q_no_category_grant(db);
        let db = q_site(db);
        let db = q_site(db);
        let db = db.append_query_results([[edit_grant(Resource::Page, Some(6))]]);
        let db = q_site(db);

        let (visible, _) =
            visible_ids_and_queries(db, Some(9), &[100, 101, 102, 103]).await;
        assert_eq!(visible, [100]);
    }

    #[tokio::test]
    async fn deleted_file_access_checks_attributed_pages_individually() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[deleted_file_on(100, 10), deleted_file_on(101, 11)]])
            .append_query_results([[
                first_revision_row(100, 9),
                first_revision_row(101, 9),
            ]])
            .append_query_results([[page_in(10, 5, "mine"), page_in(11, 5, "other")]])
            .append_query_results([[attribution_row(10, 9)]]);
        let db = q_role_permissions(db, vec![edit_grant(Resource::Page, SITE_WIDE)]);
        let db = q_site(db);
        let db = q_no_category_grant(db);
        let db = q_role_permissions(db, Vec::new());

        let (visible, queries) = visible_ids_and_queries(db, Some(9), &[100, 101]).await;
        assert_eq!(visible, [100], "{queries:#?}");
    }

    #[tokio::test]
    async fn anonymous_viewers_see_no_deleted_files_and_load_no_pages() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[file_model(), deleted_file_on(101, 11)]])
            .append_query_results([[first_revision_row(101, 9)]]);
        let (visible, queries) = visible_ids_and_queries(db, None, &[100, 101]).await;
        assert_eq!(visible, [100]);
        assert_eq!(queries.len(), 2, "{queries:#?}");
    }

    #[tokio::test]
    async fn get_all_by_deleted_flag() {
        for deleted in [Some(true), Some(false), None] {
            let db = MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[file_model()]]);
            let (state, transaction) = harness(db).await;
            let ctx = ServiceContext::new(&state, &transaction);
            let files = FileService::get_all(
                &ctx,
                SITE_ID,
                PAGE_ID,
                deleted,
                FileOrder::default(),
            )
            .await
            .unwrap();
            assert_eq!(files.len(), 1);
            drop(ctx);
        }

        for deleted in [Some(true), Some(false), None] {
            let db = MockDatabase::new(DbBackend::Postgres)
                .append_query_errors([DbErr::Custom("offline".to_owned())]);
            let (state, transaction) = harness(db).await;
            let ctx = ServiceContext::new(&state, &transaction);
            let error = FileService::get_all(
                &ctx,
                SITE_ID,
                PAGE_ID,
                deleted,
                FileOrder::default(),
            )
            .await
            .unwrap_err();
            assert!(error.to_string().contains("failed to get all"));
            drop(ctx);
        }
    }

    fn visible_row() -> BTreeMap<String, Value> {
        BTreeMap::from([
            ("file_id".to_owned(), Value::BigInt(Some(FILE_ID))),
            (
                "created_at".to_owned(),
                Value::TimeDateTimeWithTimeZone(Some(OffsetDateTime::UNIX_EPOCH)),
            ),
            (
                "name".to_owned(),
                Value::String(Some("photo.png".to_owned())),
            ),
            ("revision_id".to_owned(), Value::BigInt(Some(REVISION_ID))),
            (
                "mime".to_owned(),
                Value::String(Some("image/png".to_owned())),
            ),
            ("size".to_owned(), Value::BigInt(Some(123))),
            (
                "content_type_label".to_owned(),
                Value::String(Some("PNG image".to_owned())),
            ),
            (
                "content_type_description".to_owned(),
                Value::String(Some("Portable Network Graphics".to_owned())),
            ),
            (
                "hidden".to_owned(),
                Value::Array(
                    sea_orm::sea_query::ArrayType::String,
                    Some(Box::new(vec![Value::String(Some("comments".to_owned()))])),
                ),
            ),
        ])
    }

    #[tokio::test]
    async fn get_visible_rows_returns_rows() {
        let db = q_page(MockDatabase::new(DbBackend::Postgres));
        let db = q_site(db);
        let db = db.append_query_results([[visible_row()]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let rows = FileService::get_visible_rows(&ctx, SITE_ID, PAGE_ID, 10)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].file_id, FILE_ID);
        assert_eq!(rows[0].mime, "image/png");
        assert_eq!(rows[0].content_type.label, "PNG image");
    }

    #[tokio::test]
    async fn get_visible_rows_missing_page_or_site() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<crate::models::page::Model>()]);
        let db = db.append_query_results([empty::<BTreeMap<String, Value>>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let rows = FileService::get_visible_rows(&ctx, SITE_ID, PAGE_ID, 10)
            .await
            .unwrap()
            .unwrap();
        assert!(rows.is_empty());
        drop(ctx);

        let db = q_page(MockDatabase::new(DbBackend::Postgres));
        let db = db.append_query_results([empty::<site::Model>()]);
        let db = db.append_query_results([empty::<BTreeMap<String, Value>>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let rows = FileService::get_visible_rows(&ctx, SITE_ID, PAGE_ID, 10)
            .await
            .unwrap()
            .unwrap();
        assert!(rows.is_empty());
    }

    #[tokio::test]
    async fn get_visible_rows_rejects_overflow_limit() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::get_visible_rows(&ctx, SITE_ID, PAGE_ID, u64::MAX)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("visible file rows"));
    }

    #[tokio::test]
    async fn get_visible_rows_rejects_bad_rows() {
        let mut no_revision = visible_row();
        no_revision.insert("revision_id".to_owned(), Value::BigInt(None));
        let mut no_hidden = visible_row();
        no_hidden.insert(
            "hidden".to_owned(),
            Value::Array(sea_orm::sea_query::ArrayType::String, None),
        );
        let mut hidden_name = visible_row();
        hidden_name.insert(
            "hidden".to_owned(),
            Value::Array(
                sea_orm::sea_query::ArrayType::String,
                Some(Box::new(vec![Value::String(Some("name".to_owned()))])),
            ),
        );
        let mut no_label = visible_row();
        no_label.insert("content_type_label".to_owned(), Value::String(None));
        let mut negative_size = visible_row();
        negative_size.insert("size".to_owned(), Value::BigInt(Some(-1)));
        let mut empty_mime = visible_row();
        empty_mime.insert("mime".to_owned(), Value::String(Some(String::new())));

        for row in [
            no_revision,
            no_hidden,
            hidden_name,
            no_label,
            negative_size,
            empty_mime,
        ] {
            let db = q_page(MockDatabase::new(DbBackend::Postgres));
            let db = q_site(db);
            let db = db.append_query_results([[row]]);
            let (state, transaction) = harness(db).await;
            let ctx = ServiceContext::new(&state, &transaction);
            let rows = FileService::get_visible_rows(&ctx, SITE_ID, PAGE_ID, 10)
                .await
                .unwrap();
            assert!(rows.is_none());
            drop(ctx);
        }

        let db = q_page(MockDatabase::new(DbBackend::Postgres));
        let db = q_site(db);
        let db = db.append_query_results([[visible_row()]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let rows = FileService::get_visible_rows(&ctx, SITE_ID, PAGE_ID, 0)
            .await
            .unwrap();
        assert!(rows.is_none());
    }

    #[test]
    fn visible_content_type_falls_back_to_mime_only_for_imported_pages() {
        let stored = visible_content_type(
            Some("PNG image".to_owned()),
            Some("Portable Network Graphics".to_owned()),
            "image/png",
            false,
        )
        .unwrap();
        assert_eq!(stored.label, "PNG image");
        assert_eq!(stored.description, "Portable Network Graphics");

        assert!(visible_content_type(None, None, "image/png", false).is_none());
        assert!(
            visible_content_type(
                Some("bad\nlabel".to_owned()),
                Some("description".to_owned()),
                "image/png",
                false,
            )
            .is_none()
        );

        let fallback = visible_content_type(None, None, "image/png", true).unwrap();
        assert_eq!(fallback.label, "image/png");
        assert_eq!(fallback.description, "image/png");

        assert!(visible_content_type(None, None, "image/\npng", true).is_none());

        for (label, description) in [
            (String::new(), "description".to_owned()),
            ("PNG\nimage".to_owned(), "description".to_owned()),
            ("PNG\rimage".to_owned(), "description".to_owned()),
            ("PNG\0image".to_owned(), "description".to_owned()),
            ("label".to_owned(), String::new()),
            ("label".to_owned(), "bad\ndescription".to_owned()),
            ("label".to_owned(), "bad\rdescription".to_owned()),
            ("label".to_owned(), "bad\0description".to_owned()),
        ] {
            assert!(
                visible_content_type(Some(label), Some(description), "image/png", true,)
                    .is_none(),
            );
        }
        assert!(
            visible_content_type(Some("PNG".to_owned()), None, "image/gif", true)
                .is_none()
        );
        assert!(
            visible_content_type(None, Some("description".to_owned()), "image/gif", true)
                .is_none()
        );
    }

    #[tokio::test]
    async fn get_visible_rows_uses_mime_descriptor_only_for_null_imported_files() {
        let mut null_descriptor = visible_row();
        null_descriptor.insert("content_type_label".to_owned(), Value::String(None));
        null_descriptor
            .insert("content_type_description".to_owned(), Value::String(None));
        let db = q_imported_page(MockDatabase::new(DbBackend::Postgres));
        let db = q_imported_site(db);
        let db = db.append_query_results([[null_descriptor]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let rows = FileService::get_visible_rows(&ctx, SITE_ID, PAGE_ID, 10)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].content_type.label, "image/png");
        assert_eq!(rows[0].content_type.description, "image/png");
        drop(ctx);

        for (label, description) in [
            (String::new(), "Portable Network Graphics".to_owned()),
            (
                "PNG\nimage".to_owned(),
                "Portable Network Graphics".to_owned(),
            ),
            ("PNG image".to_owned(), String::new()),
            (
                "PNG image".to_owned(),
                "Portable\nNetwork Graphics".to_owned(),
            ),
            (
                "PNG image".to_owned(),
                "Portable\0Network Graphics".to_owned(),
            ),
        ] {
            let mut invalid_descriptor = visible_row();
            invalid_descriptor
                .insert("content_type_label".to_owned(), Value::String(Some(label)));
            invalid_descriptor.insert(
                "content_type_description".to_owned(),
                Value::String(Some(description)),
            );
            let db = q_imported_page(MockDatabase::new(DbBackend::Postgres));
            let db = q_imported_site(db);
            let db = db.append_query_results([[invalid_descriptor]]);
            let (state, transaction) = harness(db).await;
            let ctx = ServiceContext::new(&state, &transaction);
            let rows = FileService::get_visible_rows(&ctx, SITE_ID, PAGE_ID, 10)
                .await
                .unwrap();
            assert!(rows.is_none());
            drop(ctx);
        }

        let db = q_imported_page(MockDatabase::new(DbBackend::Postgres));
        let db = q_imported_site(db);
        let db = db.append_query_results([[visible_row()]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let rows = FileService::get_visible_rows(&ctx, SITE_ID, PAGE_ID, 10)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].content_type.label, "PNG image");
        assert_eq!(
            rows[0].content_type.description,
            "Portable Network Graphics"
        );
    }

    #[tokio::test]
    async fn get_visible_rows_sql_excludes_local_origin_files_on_imported_pages() {
        let database = q_imported_page(MockDatabase::new(DbBackend::Postgres));
        let database = q_imported_site(database);
        let database =
            database.append_query_results([empty::<BTreeMap<String, Value>>()]);
        let database = database.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let rows = FileService::get_visible_rows(&ctx, SITE_ID, PAGE_ID, 10)
            .await
            .unwrap()
            .unwrap();
        assert!(rows.is_empty());
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements: Vec<String> = database
            .into_transaction_log()
            .iter()
            .flat_map(|txn| txn.statements())
            .map(ToString::to_string)
            .collect();
        let select = statements
            .iter()
            .find(|sql| sql.contains("FROM file f"))
            .expect("visible file SELECT");
        assert!(
            select.contains("AND (f.from_wikidot OR TRUE = FALSE)"),
            "{select}",
        );
        assert!(!select.contains("content_type_label IS NULL"));
        assert!(!select.contains("content_type_description IS NULL"));
    }

    #[tokio::test]
    async fn get_direct_optional_variants() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), deleted_file_model());
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let found = FileService::get_direct_optional(&ctx, FILE_ID, false)
            .await
            .unwrap();
        assert!(found.is_none());
        drop(ctx);

        let db = q_file(MockDatabase::new(DbBackend::Postgres), deleted_file_model());
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let found = FileService::get_direct(&ctx, FILE_ID, true).await.unwrap();
        assert_eq!(found.file_id, FILE_ID);
        drop(ctx);

        let db = q_no_file(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(FileService::get_direct(&ctx, FILE_ID, false).await.is_err());
        drop(ctx);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::get_direct_optional(&ctx, FILE_ID, true)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("directly"));
    }

    #[tokio::test]
    async fn check_conflicts_detects_existing_name() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::check_conflicts(&ctx, PAGE_ID, "photo.png", "create")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("already exists"));
        drop(ctx);

        let db = q_no_file(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        FileService::check_conflicts(&ctx, PAGE_ID, "photo.png", "create")
            .await
            .unwrap();
        drop(ctx);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::check_conflicts(&ctx, PAGE_ID, "photo.png", "create")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("conflicts"));
    }

    #[tokio::test]
    async fn run_filter_variants() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        FileService::run_filter(&ctx, SITE_ID, None, None, ip(), false)
            .await
            .unwrap();
        drop(ctx);

        let db = q_filter_clear(MockDatabase::new(DbBackend::Postgres));
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        FileService::run_filter(
            &ctx,
            SITE_ID,
            Some(FILE_ID),
            Some("photo.png"),
            ip(),
            false,
        )
        .await
        .unwrap();
        drop(ctx);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error =
            FileService::run_filter(&ctx, SITE_ID, None, Some("photo.png"), ip(), false)
                .await
                .unwrap_err();
        assert!(error.to_string().contains("run filters"));
    }

    #[tokio::test]
    async fn run_filter_blocks_matching_name() {
        let blocking = filter::Model {
            filter_id: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            site_id: None,
            affects_user: false,
            affects_email: false,
            affects_page: false,
            affects_file: true,
            affects_forum: false,
            affects_message: false,
            match_kind: FilterMatchKind::Regex,
            severity: FilterSeverity::Block,
            public_reason: None,
            regex: "bad".to_owned(),
            description: "blocked word".to_owned(),
        };
        let db =
            MockDatabase::new(DbBackend::Postgres).append_query_results([[blocking]]);
        let db = q_audit(db);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error =
            FileService::run_filter(&ctx, SITE_ID, None, Some("bad.png"), ip(), false)
                .await
                .unwrap_err();
        assert!(error.to_string().contains("filter"));
    }

    fn create_input(user_id: i64) -> CreateFile {
        CreateFile {
            site_id: SITE_ID,
            page_id: PAGE_ID,
            name: "photo.png".to_owned(),
            description: None,
            license: None,
            license_note: None,
            uploaded_blob_id: "blob-1".to_owned(),
            revision_comments: String::new(),
            user_id,
            bypass_filter: false,
            ip_address: ip(),
            direct_upload: None,
        }
    }

    fn q_create_prefix(db: MockDatabase) -> MockDatabase {
        let db = q_page(db);
        let db = q_no_conflict(db);
        q_filter_clear(db)
    }

    #[tokio::test]
    async fn create_file_success() {
        let db = q_create_prefix(MockDatabase::new(DbBackend::Postgres));
        let db = q_file(db, file_model());
        let db = q_site(db);
        let db = db.append_query_results([[pending_blob_model(SYSTEM_USER_ID)]]);
        let db = q_page(db);
        let db = q_process_page_displace(db);
        let db = q_revision(db, revision_model());
        let db = q_page(db);
        let db = q_audit(db);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::create(&ctx, create_input(SYSTEM_USER_ID))
            .await
            .unwrap();
        assert_eq!(output.file_id, FILE_ID);
        assert_eq!(output.file_revision_id, REVISION_ID);
    }

    #[tokio::test]
    async fn create_file_insert_error() {
        let db = q_create_prefix(MockDatabase::new(DbBackend::Postgres));
        let db = db.append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::create(&ctx, create_input(SYSTEM_USER_ID))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to create file"));
    }

    #[tokio::test]
    async fn create_file_tail_failure_cleans_up() {
        let db = q_create_prefix(MockDatabase::new(DbBackend::Postgres));
        let db = q_file(db, file_model());
        let db = db.append_query_results([empty::<site::Model>()]);
        let db = db.append_query_results([empty::<blob_pending::Model>()]);
        let db = db.append_exec_results([exec_ok(1)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            FileService::create(&ctx, create_input(SYSTEM_USER_ID))
                .await
                .is_err()
        );
        drop(ctx);

        let db = q_create_prefix(MockDatabase::new(DbBackend::Postgres));
        let db = q_file(db, file_model());
        let db = db.append_query_results([empty::<site::Model>()]);
        let db = db.append_query_results([empty::<blob_pending::Model>()]);
        let db = db.append_exec_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            FileService::create(&ctx, create_input(SYSTEM_USER_ID))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn create_file_image_limits_moderator_check() {
        let mut site = site_model();
        site.max_image_file_size_bytes = Some(1000);
        let db = q_page(MockDatabase::new(DbBackend::Postgres));
        let db = db.append_query_results([empty::<crate::models::page_lock::Model>()]);
        let db = q_no_conflict(db);
        let db = q_filter_clear(db);
        let db = q_file(db, file_model());
        let db = db.append_query_results([[site]]);
        let db = q_permission_denied(db);
        let db = db.append_query_results([empty::<blob_pending::Model>()]);
        let db = db.append_exec_results([exec_ok(1)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let mut input = create_input(555);
        input.bypass_filter = true;
        assert!(FileService::create(&ctx, input).await.is_err());
    }

    #[tokio::test]
    async fn create_batch_uploads_each_file() {
        let mut db = MockDatabase::new(DbBackend::Postgres);
        for index in 0..2 {
            db = q_create_prefix(db);
            db = q_file(db, file_model());
            db = q_site(db);
            db = db.append_query_results([[pending_blob_model(SYSTEM_USER_ID)]]);
            db = q_page(db);
            db = if index == 0 {
                q_process_page_displace(db)
            } else {
                let db = db.append_query_results([empty::<page_connection::Model>()]);
                let db = db.append_query_results([empty::<BTreeMap<String, Value>>()]);
                db.append_query_results([empty::<page_connection::Model>()])
            };
            db = q_revision(db, revision_model());
            db = q_page(db);
            db = q_audit(db);
        }
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::create_batch(
            &ctx,
            CreateFileBatch {
                site_id: SITE_ID,
                page_id: PAGE_ID,
                user_id: SYSTEM_USER_ID,
                files: vec![
                    CreateFileBatchItem {
                        name: "photo.png".to_owned(),
                        description: None,
                        uploaded_blob_id: "blob-1".to_owned(),
                        revision_comments: None,
                    },
                    CreateFileBatchItem {
                        name: "other.png".to_owned(),
                        description: Some("Other".to_owned()),
                        uploaded_blob_id: "blob-1".to_owned(),
                        revision_comments: Some("second".to_owned()),
                    },
                ],
                revision_comments: "batch".to_owned(),
                bypass_filter: false,
                ip_address: ip(),
            },
        )
        .await
        .unwrap();
        assert_eq!(output.uploaded.len(), 2);
    }

    #[test]
    fn normalize_and_validate_file_name_rejects_long_and_slashes() {
        let mut long = "a".repeat(MAXIMUM_FILE_NAME_LENGTH);
        assert!(normalize_and_validate_file_name(&mut long).is_err());
        let mut slash = "dir/photo.png".to_owned();
        assert!(normalize_and_validate_file_name(&mut slash).is_err());
        let mut backslash = "dir\\photo.png".to_owned();
        assert!(normalize_and_validate_file_name(&mut backslash).is_err());
        let mut padded = "  photo.png  ".to_owned();
        normalize_and_validate_file_name(&mut padded).unwrap();
        assert_eq!(padded, "photo.png");
    }

    #[test]
    fn apply_file_metadata_patch_rejects_oversized_fields() {
        let current = FileMetadata::default();
        let patch = FileMetadataPatch {
            license: Maybe::Set(Some("x".repeat(65))),
            ..Default::default()
        };
        assert!(apply_file_metadata_patch(&current, patch).is_err());

        let patch = FileMetadataPatch {
            custom_metadata: Maybe::Set(BTreeMap::from([(
                "key".to_owned(),
                "v".repeat(MAXIMUM_FILE_CUSTOM_METADATA_VALUE_LENGTH + 1),
            )])),
            ..Default::default()
        };
        assert!(apply_file_metadata_patch(&current, patch).is_err());

        let many: BTreeMap<String, String> = (0..=MAXIMUM_FILE_CUSTOM_METADATA_ENTRIES)
            .map(|i| (format!("key-{i}"), "value".to_owned()))
            .collect();
        let patch = FileMetadataPatch {
            custom_metadata: Maybe::Set(many),
            ..Default::default()
        };
        assert!(apply_file_metadata_patch(&current, patch).is_err());
    }

    #[test]
    fn check_last_revision_rejects_stale_id() {
        assert!(check_last_revision(&revision_model(), REVISION_ID).is_ok());
        let error = check_last_revision(&revision_model(), REVISION_ID + 1).unwrap_err();
        assert!(error.to_string().contains("out-of-date"));
    }

    #[test]
    fn validate_file_batch_items_rejects_blank_name_and_blob() {
        let blank_name = vec![CreateFileBatchItem {
            name: "   ".to_owned(),
            description: None,
            uploaded_blob_id: "blob-1".to_owned(),
            revision_comments: None,
        }];
        assert!(validate_file_batch_items(&blank_name).is_err());

        let blank_blob = vec![CreateFileBatchItem {
            name: "photo.png".to_owned(),
            description: None,
            uploaded_blob_id: "  ".to_owned(),
            revision_comments: None,
        }];
        assert!(validate_file_batch_items(&blank_blob).is_err());
    }

    #[tokio::test]
    async fn move_file_lock_query_error() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::r#move(
            &ctx,
            MoveFile {
                revision_comments: String::new(),
                site_id: SITE_ID,
                file_id: FILE_ID,
                user_id: SYSTEM_USER_ID,
                last_revision_id: REVISION_ID,
                name: None,
                current_page_id: PAGE_ID,
                destination_page: Reference::Id(11),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to move file"));
    }

    #[tokio::test]
    async fn set_license_and_metadata_query_errors() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::set_license(&ctx, set_license_input(None, None))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to set license"));
        drop(ctx);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::set_metadata(
            &ctx,
            set_metadata_input(FileMetadataPatch::default()),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to set metadata"));
    }

    #[tokio::test]
    async fn get_presentation_query_error() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::get_presentation(
            &ctx,
            GetFilePresentation {
                site_id: SITE_ID,
                page_id: PAGE_ID,
                file: Reference::Id(FILE_ID),
                include_revisions: false,
                session_token: None,
            },
        )
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to get file presentation")
        );
    }

    #[tokio::test]
    async fn hard_delete_lock_query_error() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), file_model());
        let db = db.append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = FileService::hard_delete(&ctx, delete_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("failed to hard delete"));
    }

    #[tokio::test]
    async fn hard_delete_blocked_by_duplicate_external_refs() {
        let mut other_revision = revision_model();
        other_revision.revision_id = REVISION_ID + 50;
        other_revision.file_id = 77;
        let mut duplicate = other_revision.clone();
        duplicate.revision_id = REVISION_ID + 51;
        let mut other_file = file_model();
        other_file.file_id = 77;
        other_file.name = "copy.png".to_owned();
        let db = q_hard_delete_prefix(MockDatabase::new(DbBackend::Postgres));
        let db = db.append_query_results([[revision_model()]]);
        let db = db.append_query_results([[other_revision, duplicate]]);
        let db = db.append_query_results([[other_file]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = FileService::hard_delete(&ctx, delete_input())
            .await
            .unwrap();
        assert!(!output.deleted);
        assert_eq!(output.blocking_usages.len(), 1);
    }

    #[tokio::test]
    async fn restore_missing_destination_page_errors() {
        let db = q_file(MockDatabase::new(DbBackend::Postgres), deleted_file_model());
        let db = db.append_query_results([empty::<crate::models::page::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let mut input = restore_input();
        input.new_page = Some(Reference::Slug("missing".into()));
        let error = FileService::restore(&ctx, input).await.unwrap_err();
        assert!(error.to_string().contains("failed to restore"));
    }

    #[tokio::test]
    async fn active_attachment_keys_query_error() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let wanted = vec![("sample".to_owned(), "photo.png".to_owned())];
        let error = FileService::active_attachment_keys(&ctx, SITE_ID, &wanted)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("active attachments"));
    }
}
