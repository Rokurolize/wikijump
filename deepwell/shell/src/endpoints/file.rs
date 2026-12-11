/*
 * endpoints/file.rs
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

use super::prelude::*;
use crate::models::file::Model as FileModel;
use crate::models::file_revision::Model as FileRevisionModel;
use crate::services::file::{
    CreateFile, CreateFileBatch, CreateFileBatchOutput, CreateFileOutput, DeleteFile,
    DeleteFileOutput, EditFile, EditFileOutput, FilePresentationOutput, GetFile,
    GetFileDetails, GetFileOutput, GetFilePresentation, MoveFile, MoveFileOutput,
    RestoreFile, RestoreFileOutput, RollbackFile, SetFileDescription,
    SetFileDescriptionOutput, SetFileLicense, SetFileLicenseOutput, SetFileMetadata,
    SetFileMetadataOutput, is_fully_imported_page,
};
use crate::services::file_revision::GetFileRevisionRange;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::{BlobService, FileRevisionService};
use crate::types::{
    Action, Bytes, FetchDirection, FileDetails, FileLicense, Permission, Reference,
    Resource,
};

pub async fn file_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<GetFileOutput>> {
    let GetFileDetails {
        input,
        details,
        session_token,
    } = parse!(params, File);

    let make_error = || Error::new("failed to get file", ErrorType::File);

    ensure_parent_page_view_permission(
        ctx,
        input.site_id,
        input.page_id,
        session_token.as_deref(),
    )
    .await
    .or_raise(make_error)?;

    let file = FileService::get_optional(ctx, input)
        .await
        .or_raise(make_error)?;

    match file {
        None => Ok(None),
        Some(file) => {
            let revision = FileRevisionService::get_latest(
                ctx,
                file.site_id,
                file.page_id,
                file.file_id,
            )
            .await
            .or_raise(make_error)?;

            let output = build_file_response(ctx, file, revision, details)
                .await
                .or_raise(make_error)?;

            Ok(Some(output))
        }
    }
}

pub async fn file_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CreateFileOutput> {
    let input: CreateFile = parse!(params, File);

    info!(
        "Creating file on page ID {} in site ID {}",
        input.page_id, input.site_id,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new("failed to authenticate file create actor", ErrorType::File)
        })?;
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        input.page_id,
        Some(actor_user_id),
        Action::Edit,
        "edit this file's parent page",
    )
    .await
    .or_raise(|| Error::new("failed to check file create permission", ErrorType::File))?;

    if input.bypass_filter {
        crate::services::MutationAuthorization::require_filter_bypass_authority(
            ctx,
            input.site_id,
            "bypass file filters",
        )
        .await?;
    }
    ensure_page_not_fully_imported(ctx, input.site_id, input.page_id, "create a file")
        .await?;

    FileService::create(ctx, input)
        .await
        .or_raise(|| Error::new("failed to create file", ErrorType::File))
}

pub async fn file_create_batch(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CreateFileBatchOutput> {
    let input: CreateFileBatch = parse!(params, File);

    info!(
        "Creating {} files on page ID {} in site ID {}",
        input.files.len(),
        input.page_id,
        input.site_id,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new(
                "failed to authenticate batch file create actor",
                ErrorType::File,
            )
        })?;
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        input.page_id,
        Some(actor_user_id),
        Action::Edit,
        "edit this file's parent page",
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check batch file create permission",
            ErrorType::File,
        )
    })?;

    if input.bypass_filter {
        crate::services::MutationAuthorization::require_filter_bypass_authority(
            ctx,
            input.site_id,
            "bypass file filters",
        )
        .await?;
    }
    ensure_page_not_fully_imported(ctx, input.site_id, input.page_id, "create files")
        .await?;

    FileService::create_batch(ctx, input)
        .await
        .or_raise(|| Error::new("failed to create batch files", ErrorType::File))
}

pub async fn file_edit(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<EditFileOutput>> {
    let input: EditFile = parse!(params, File);

    info!(
        "Editing file ID {} in page ID {} in site ID {}",
        input.file_id, input.page_id, input.site_id,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new("failed to authenticate file edit actor", ErrorType::File)
        })?;
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        input.page_id,
        Some(actor_user_id),
        Action::Edit,
        "edit this file's parent page",
    )
    .await
    .or_raise(|| Error::new("failed to check file edit permission", ErrorType::File))?;

    if input.bypass_filter {
        crate::services::MutationAuthorization::require_filter_bypass_authority(
            ctx,
            input.site_id,
            "bypass file filters",
        )
        .await?;
    }
    ensure_page_not_fully_imported(ctx, input.site_id, input.page_id, "edit a file")
        .await?;

    ensure_file_mutation_ownership_by_id(
        ctx,
        input.file_id,
        actor_user_id,
        "edit this file",
    )
    .await
    .or_raise(|| Error::new("failed to check file edit ownership", ErrorType::File))?;

    FileService::edit(ctx, input)
        .await
        .or_raise(|| Error::new("failed to edit file", ErrorType::File))
}

pub async fn file_set_description(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SetFileDescriptionOutput> {
    let input: SetFileDescription = parse!(params, File);

    info!(
        "Setting description for file ID {} in page ID {} in site ID {}",
        input.file_id, input.page_id, input.site_id,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new(
                "failed to authenticate file description edit actor",
                ErrorType::File,
            )
        })?;
    crate::services::MutationAuthorization::require_permission(
        ctx,
        input.site_id,
        Some(Reference::Id(input.page_id)),
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::BypassLock,
        },
        "edit file description",
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check file description edit permission",
            ErrorType::File,
        )
    })?;
    ensure_page_not_fully_imported(
        ctx,
        input.site_id,
        input.page_id,
        "edit a file description",
    )
    .await?;

    FileService::set_description(
        ctx,
        SetFileDescription {
            user_id: actor_user_id,
            ..input
        },
    )
    .await
    .or_raise(|| Error::new("failed to set file description", ErrorType::File))
}

pub async fn file_set_license(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SetFileLicenseOutput> {
    let input: SetFileLicense = parse!(params, File);

    info!(
        "Setting license for file ID {} in page ID {} in site ID {}",
        input.file_id, input.page_id, input.site_id,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new(
                "failed to authenticate file license edit actor",
                ErrorType::File,
            )
        })?;
    crate::services::MutationAuthorization::require_permission(
        ctx,
        input.site_id,
        Some(Reference::Id(input.page_id)),
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::BypassLock,
        },
        "edit file license",
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check file license edit permission",
            ErrorType::File,
        )
    })?;
    ensure_page_not_fully_imported(
        ctx,
        input.site_id,
        input.page_id,
        "edit a file license",
    )
    .await?;

    FileService::set_license(
        ctx,
        SetFileLicense {
            user_id: actor_user_id,
            ..input
        },
    )
    .await
    .or_raise(|| Error::new("failed to set file license", ErrorType::File))
}

pub async fn file_set_metadata(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SetFileMetadataOutput> {
    let input: SetFileMetadata = parse!(params, File);

    info!(
        "Setting metadata for file ID {} in page ID {} in site ID {}",
        input.file_id, input.page_id, input.site_id,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new(
                "failed to authenticate file metadata edit actor",
                ErrorType::File,
            )
        })?;
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        input.page_id,
        Some(actor_user_id),
        Action::Edit,
        "edit file metadata on this page",
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check file metadata edit permission",
            ErrorType::File,
        )
    })?;
    ensure_page_not_fully_imported(
        ctx,
        input.site_id,
        input.page_id,
        "edit file metadata",
    )
    .await?;

    FileService::set_metadata(
        ctx,
        SetFileMetadata {
            user_id: actor_user_id,
            ..input
        },
    )
    .await
    .or_raise(|| Error::new("failed to set file metadata", ErrorType::File))
}

pub async fn file_get_presentation(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<FilePresentationOutput>> {
    let input: GetFilePresentation = parse!(params, File);
    let viewer_user_id = match input.session_token.as_deref() {
        Some(token) => SessionService::get_optional(ctx, token)
            .await
            .ok()
            .flatten()
            .filter(|session| !session.restricted)
            .map(|session| session.user_id),
        None => ctx.request().user_id().ok(),
    };
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        input.page_id,
        viewer_user_id,
        Action::View,
        "view this file's presentation",
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check file presentation view permission",
            ErrorType::File,
        )
    })?;

    FileService::get_presentation(ctx, input)
        .await
        .or_raise(|| Error::new("failed to get file presentation", ErrorType::File))
}

pub async fn file_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<DeleteFileOutput> {
    let input: DeleteFile = parse!(params, File);

    info!(
        "Deleting file {:?} in page ID {} in site ID {}",
        input.file, input.page_id, input.site_id,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new("failed to authenticate file delete actor", ErrorType::File)
        })?;
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        input.page_id,
        Some(actor_user_id),
        Action::Edit,
        "edit this file's parent page",
    )
    .await
    .or_raise(|| Error::new("failed to check file delete permission", ErrorType::File))?;

    ensure_page_not_fully_imported(ctx, input.site_id, input.page_id, "delete a file")
        .await?;

    let existing_file = FileService::get_optional(
        ctx,
        GetFile {
            site_id: input.site_id,
            page_id: input.page_id,
            file: input.file.clone(),
        },
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to load file for delete ownership check",
            ErrorType::File,
        )
    })?;
    if let Some(file) = existing_file {
        ensure_file_mutation_ownership(ctx, &file, actor_user_id, "delete this file")
            .await
            .or_raise(|| {
                Error::new("failed to check file delete ownership", ErrorType::File)
            })?;
    }

    FileService::delete(ctx, input)
        .await
        .or_raise(|| Error::new("failed to delete file", ErrorType::File))
}

pub async fn file_hard_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::file::HardDeleteFileOutput> {
    let input: DeleteFile = parse!(params, File);

    info!(
        "Hard deleting file {:?} in page ID {} in site ID {}",
        input.file, input.page_id, input.site_id,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new(
                "failed to authenticate file hard delete actor",
                ErrorType::File,
            )
        })?;
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        input.page_id,
        Some(actor_user_id),
        Action::Edit,
        "edit this file's parent page",
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check file hard delete permission",
            ErrorType::File,
        )
    })?;

    ensure_page_not_fully_imported(
        ctx,
        input.site_id,
        input.page_id,
        "hard delete a file",
    )
    .await?;

    let existing_file = FileService::get_optional(
        ctx,
        GetFile {
            site_id: input.site_id,
            page_id: input.page_id,
            file: input.file.clone(),
        },
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to load file for hard delete ownership check",
            ErrorType::File,
        )
    })?;
    if let Some(file) = existing_file {
        ensure_file_mutation_ownership(
            ctx,
            &file,
            actor_user_id,
            "hard delete this file",
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to check file hard delete ownership",
                ErrorType::File,
            )
        })?;
    }

    FileService::hard_delete(ctx, input)
        .await
        .or_raise(|| Error::new("failed to hard delete file", ErrorType::File))
}

pub async fn file_move(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<MoveFileOutput>> {
    let input: MoveFile = parse!(params, File);

    info!(
        "Moving file ID {} from page ID {} to page {:?} in site ID {}",
        input.file_id, input.current_page_id, input.destination_page, input.site_id,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new("failed to authenticate file move actor", ErrorType::File)
        })?;
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        input.current_page_id,
        Some(actor_user_id),
        Action::Edit,
        "edit this file's current parent page",
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check file current-page move permission",
            ErrorType::File,
        )
    })?;
    let destination =
        PageService::get(ctx, input.site_id, input.destination_page.clone())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load file destination page for move permission check",
                    ErrorType::File,
                )
            })?;
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        destination.page_id,
        Some(actor_user_id),
        Action::Edit,
        "edit this file's destination page",
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check file destination-page move permission",
            ErrorType::File,
        )
    })?;

    ensure_page_not_fully_imported(
        ctx,
        input.site_id,
        input.current_page_id,
        "move a file",
    )
    .await?;
    ensure_page_not_fully_imported(
        ctx,
        input.site_id,
        destination.page_id,
        "move a file",
    )
    .await?;

    ensure_file_mutation_ownership_by_id(
        ctx,
        input.file_id,
        actor_user_id,
        "move this file",
    )
    .await
    .or_raise(|| Error::new("failed to check file move ownership", ErrorType::File))?;

    FileService::r#move(ctx, input)
        .await
        .or_raise(|| Error::new("failed to move file", ErrorType::File))
}

pub async fn file_restore(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<RestoreFileOutput> {
    let input: RestoreFile = parse!(params, File);

    info!(
        "Restoring deleted file ID {} in page ID {} in site ID {}",
        input.file_id, input.page_id, input.site_id,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new("failed to authenticate file restore actor", ErrorType::File)
        })?;
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        input.page_id,
        Some(actor_user_id),
        Action::Edit,
        "edit this file's parent page",
    )
    .await
    .or_raise(|| {
        Error::new("failed to check file restore permission", ErrorType::File)
    })?;
    if let Some(ref new_page) = input.new_page {
        let destination = PageService::get(ctx, input.site_id, new_page.clone())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load file restore destination page for permission check",
                    ErrorType::File,
                )
            })?;
        ensure_parent_page_permission(
            ctx,
            input.site_id,
            destination.page_id,
            Some(actor_user_id),
            Action::Edit,
            "edit this file's restore destination page",
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to check file restore destination-page permission",
                ErrorType::File,
            )
        })?;
    }

    if input.bypass_filter {
        crate::services::MutationAuthorization::require_filter_bypass_authority(
            ctx,
            input.site_id,
            "bypass file filters",
        )
        .await?;
    }
    ensure_page_not_fully_imported(ctx, input.site_id, input.page_id, "restore a file")
        .await?;
    if let Some(ref new_page) = input.new_page {
        let destination = PageService::get(ctx, input.site_id, new_page.clone())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load file restore destination page for mirror check",
                    ErrorType::File,
                )
            })?;
        ensure_page_not_fully_imported(
            ctx,
            input.site_id,
            destination.page_id,
            "restore a file",
        )
        .await?;
    }

    ensure_file_mutation_ownership_by_id(
        ctx,
        input.file_id,
        actor_user_id,
        "restore this file",
    )
    .await
    .or_raise(|| Error::new("failed to check file restore ownership", ErrorType::File))?;

    FileService::restore(ctx, input)
        .await
        .or_raise(|| Error::new("failed to restore file", ErrorType::File))
}

pub async fn file_rollback(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<EditFileOutput>> {
    let input: RollbackFile = parse!(params, File);

    info!(
        "Rolling back file {:?} in page ID {} in site ID {} to revision number {}",
        input.file, input.page_id, input.site_id, input.revision_number,
    );

    let actor_user_id = require_authenticated_file_mutation_actor(ctx, input.user_id)
        .or_raise(|| {
            Error::new(
                "failed to authenticate file rollback actor",
                ErrorType::File,
            )
        })?;
    ensure_parent_page_permission(
        ctx,
        input.site_id,
        input.page_id,
        Some(actor_user_id),
        Action::Edit,
        "edit this file's parent page",
    )
    .await
    .or_raise(|| {
        Error::new("failed to check file rollback permission", ErrorType::File)
    })?;

    if input.bypass_filter {
        crate::services::MutationAuthorization::require_filter_bypass_authority(
            ctx,
            input.site_id,
            "bypass file filters",
        )
        .await?;
    }
    ensure_page_not_fully_imported(ctx, input.site_id, input.page_id, "roll back a file")
        .await?;

    let existing_file = FileService::get_optional(
        ctx,
        GetFile {
            site_id: input.site_id,
            page_id: input.page_id,
            file: input.file.clone(),
        },
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to load file for rollback ownership check",
            ErrorType::File,
        )
    })?;
    if let Some(file) = existing_file {
        ensure_file_mutation_ownership(ctx, &file, actor_user_id, "roll back this file")
            .await
            .or_raise(|| {
                Error::new("failed to check file rollback ownership", ErrorType::File)
            })?;
    }

    FileService::rollback(ctx, input)
        .await
        .or_raise(|| Error::new("failed to rollback file", ErrorType::File))
}

fn require_authenticated_file_mutation_actor(
    ctx: &ServiceContext<'_>,
    attribution_user_id: i64,
) -> Result<i64> {
    let request_user_id = ctx.request().user_id().or_raise(|| {
        Error::new(
            "file mutation requires an authenticated request context",
            ErrorType::NotAuthenticated,
        )
    })?;

    if request_user_id == attribution_user_id {
        Ok(request_user_id)
    } else {
        Err(Error::new(
            "file mutation user does not match authenticated request user",
            ErrorType::PermissionDenied,
        )
        .into())
    }
}

/// Ownership gate for mutations of an existing file.
///
/// Page edit permission alone is not enough to modify another user's
/// file: on an open site every member can edit every page, which let any
/// member silently replace or delete files uploaded by someone else
/// (ARTEX round 4, finding #641). The actor must be the file's original
/// uploader (the user on its create revision) or hold site-level edit
/// permission (site staff). Creating a new file is unaffected.
async fn ensure_file_mutation_ownership(
    ctx: &ServiceContext<'_>,
    file: &FileModel,
    actor_user_id: i64,
    action_name: &str,
) -> Result<()> {
    let make_error =
        || Error::new("failed to check file mutation ownership", ErrorType::File);

    let first_revisions = FileRevisionService::get_range(
        ctx,
        GetFileRevisionRange {
            site_id: file.site_id,
            page_id: file.page_id,
            file_id: file.file_id,
            revision_number: 0,
            revision_direction: FetchDirection::After,
            limit: 1,
            offset: 0,
        },
    )
    .await
    .or_raise(make_error)?;

    let uploader_id = first_revisions.first().map(|revision| revision.user_id);
    if uploader_id == Some(actor_user_id) {
        return Ok(());
    }

    let can_edit_site = PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id: Some(actor_user_id),
            site_id: file.site_id,
            page_reference: None,
        },
        Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::Edit,
        },
    )
    .await
    .or_raise(make_error)?;

    if can_edit_site {
        Ok(())
    } else {
        Err(Error::new(
            format!(
                "user does not have permission to {action_name}: \
                 only the file's uploader or site staff may modify an existing file"
            ),
            ErrorType::PermissionDenied,
        )
        .into())
    }
}

/// Resolves a file by ID (including deleted files, for restore) and
/// applies the ownership gate. A missing file is left to the mutation
/// itself so its usual not-found error is preserved.
async fn ensure_file_mutation_ownership_by_id(
    ctx: &ServiceContext<'_>,
    file_id: i64,
    actor_user_id: i64,
    action_name: &str,
) -> Result<()> {
    let file = FileService::get_direct_optional(ctx, file_id, true)
        .await
        .or_raise(|| {
            Error::new(
                "failed to load file for mutation ownership check",
                ErrorType::File,
            )
        })?;

    match file {
        Some(file) => {
            ensure_file_mutation_ownership(ctx, &file, actor_user_id, action_name).await
        }
        None => Ok(()),
    }
}

pub(super) async fn ensure_parent_page_view_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
    session_token: Option<&str>,
) -> Result<()> {
    let user_id = match session_token {
        Some("") | None => ctx.request().user_id,
        Some(token) => SessionService::get_optional(ctx, token)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to resolve parent page view session",
                    ErrorType::Permission,
                )
            })?
            .map(|session| session.user_id),
    };

    ensure_parent_page_permission(
        ctx,
        site_id,
        page_id,
        user_id,
        Action::View,
        "view this file's parent page",
    )
    .await
}

async fn ensure_parent_page_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
    user_id: Option<i64>,
    action: Action,
    action_name: &str,
) -> Result<()> {
    let make_error = || {
        Error::new(
            "failed to check parent page permission",
            ErrorType::Permission,
        )
    };

    let page = PageService::get(ctx, site_id, Reference::Id(page_id))
        .await
        .or_raise(make_error)?;

    let can_access =
        PermissionService::check_user_can_act_on_page(ctx, user_id, &page, action)
            .await
            .or_raise(make_error)?;

    if can_access {
        Ok(())
    } else {
        Err(Error::new(
            format!("user does not have permission to {action_name}"),
            ErrorType::PermissionDenied,
        )
        .into())
    }
}

async fn ensure_page_not_fully_imported(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
    action_name: &str,
) -> Result<()> {
    let page = PageService::get(ctx, site_id, Reference::Id(page_id))
        .await
        .or_raise(|| {
            Error::new(
                "failed to resolve parent page for mirror mutation check",
                ErrorType::File,
            )
        })?;

    let site = SiteService::get(ctx, Reference::Id(site_id))
        .await
        .or_raise(|| {
            Error::new(
                "failed to resolve site for mirror mutation check",
                ErrorType::File,
            )
        })?;

    if is_fully_imported_page(page.from_wikidot, site.from_wikidot) {
        Err(Error::new(
            format!(
                "cannot {action_name} on page ID {page_id} in site ID {site_id}: \
                 fully imported mirror pages are read-only, change their files \
                 through the Wikidot import instead",
            ),
            ErrorType::Permission,
        )
        .into())
    } else {
        Ok(())
    }
}

async fn build_file_response(
    ctx: &ServiceContext<'_>,
    file: FileModel,
    revision: FileRevisionModel,
    details: FileDetails,
) -> Result<GetFileOutput> {
    let data = BlobService::fetch_if_requested(ctx, details.data, &revision.s3_hash)
        .await
        .or_raise(|| Error::new("failed to build a file response", ErrorType::File))?;

    Ok(GetFileOutput {
        file_id: file.file_id,
        file_created_at: file.created_at,
        file_updated_at: file.updated_at,
        file_deleted_at: file.deleted_at,
        page_id: file.page_id,
        revision_id: revision.revision_id,
        revision_type: revision.revision_type,
        revision_created_at: revision.created_at,
        revision_number: revision.revision_number,
        revision_user_id: revision.user_id,
        name: file.name,
        description: file.description,
        license: file
            .license
            .as_deref()
            .and_then(|value| FileLicense::from_storage(value).ok()),
        license_note: file.license_note,
        data: data.map(Bytes::from),
        mime: revision.mime,
        size: revision.size,
        content_type_label: None,
        content_type_description: None,
        s3_hash: Bytes::from(revision.s3_hash),
        revision_comments: revision.comments,
        hidden_fields: revision.hidden,
    })
}
