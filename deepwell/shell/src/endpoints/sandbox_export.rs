/*
 * endpoints/sandbox_export.rs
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
use crate::services::permission::{PermissionService, PermissionTarget};
use crate::services::sandbox_export::{
    ExecuteSandboxExport, PreviewSandboxExport, SandboxExportOutput,
    SandboxExportPreview, SandboxExportService,
};
use crate::types::Action;

async fn require_sandbox_source_viewable(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page: crate::types::Reference<'_>,
) -> Result<()> {
    let Some(source_page) = PageService::get_optional(ctx, site_id, page)
        .await
        .or_raise(|| Error::new("failed to load sandbox source page", ErrorType::Page))?
    else {
        return Err(
            Error::new("page is not viewable", ErrorType::PermissionDenied).into(),
        );
    };

    let can_view = PermissionService::check_user_can_view_page(
        ctx,
        ctx.request().user_id,
        &source_page,
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check source page view permission",
            ErrorType::Permission,
        )
    })?;
    if !can_view {
        return Err(
            Error::new("page is not viewable", ErrorType::PermissionDenied).into(),
        );
    }
    Ok(())
}

pub async fn sandbox_export_preview(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SandboxExportPreview> {
    let input: PreviewSandboxExport<'_> = parse!(params, Page);
    require_sandbox_source_viewable(ctx, input.source_site_id, input.source_page.clone())
        .await?;

    SandboxExportService::preview(ctx, input)
        .await
        .or_raise(|| Error::new("failed to preview sandbox export", ErrorType::Page))
}

pub async fn sandbox_export_execute(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SandboxExportOutput> {
    let mut input: ExecuteSandboxExport<'_> = parse!(params, Page);
    let Some(actor_user_id) = ctx.request().user_id else {
        return Err(Error::new(
            "authentication required to export sandbox work",
            ErrorType::PermissionDenied,
        )
        .into());
    };
    if actor_user_id != input.user_id {
        return Err(Error::new(
            "request actor does not match sandbox export user",
            ErrorType::PermissionDenied,
        )
        .into());
    }

    require_sandbox_source_viewable(ctx, input.source_site_id, input.source_page.clone())
        .await?;

    let can_create_on_target = PermissionService::can_user_as(
        ctx,
        Some(actor_user_id),
        Some(input.target_site_id),
        Action::Create,
        PermissionTarget::Site,
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check target site create permission",
            ErrorType::Permission,
        )
    })?;
    if !can_create_on_target {
        return Err(Error::new(
            "user lacks permission to create pages on target site",
            ErrorType::PermissionDenied,
        )
        .into());
    }

    if input.override_warnings_as_staff {
        let is_target_staff = PermissionService::can_user_as(
            ctx,
            Some(actor_user_id),
            Some(input.target_site_id),
            Action::Edit,
            PermissionTarget::Site,
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to check target site staff override permission",
                ErrorType::Permission,
            )
        })?;
        if !is_target_staff {
            input.override_warnings_as_staff = false;
        }
    }

    SandboxExportService::export(ctx, input)
        .await
        .or_raise(|| Error::new("failed to execute sandbox export", ErrorType::Page))
}
