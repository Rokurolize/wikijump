/*
 * endpoints/site_settings_transfer.rs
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
use crate::services::MutationAuthorization;
use crate::services::SettingsTransferService;
use crate::services::settings_transfer::{
    SiteSettingsExportInput, SiteSettingsExportOutput, SiteSettingsImportInput,
    SiteSettingsImportOutput,
};
use crate::types::{Action, Permission, Resource};

pub async fn site_settings_export(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteSettingsExportOutput> {
    let SiteSettingsExportInput {
        site,
        categories,
        ip_address,
    } = parse!(params, Site);
    let site_id = match site {
        crate::types::Reference::Id(site_id) => site_id,
        crate::types::Reference::Slug(_) => {
            return Err(Error::new(
                "site_settings_export requires a numeric site ID",
                ErrorType::BadRequest,
            )
            .into());
        }
    };

    let actor_user_id = MutationAuthorization::require_permission(
        ctx,
        site_id,
        None,
        Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::Edit,
        },
        "export site settings",
    )
    .await?;

    let (document, categories) = SettingsTransferService::export(
        ctx,
        site_id,
        categories,
        actor_user_id,
        ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to export site settings", ErrorType::Site))?;

    Ok(SiteSettingsExportOutput {
        document,
        categories,
    })
}

pub async fn site_settings_import(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteSettingsImportOutput> {
    let SiteSettingsImportInput {
        site,
        document,
        categories,
        ip_address,
    } = parse!(params, Site);
    let site_id = match site {
        crate::types::Reference::Id(site_id) => site_id,
        crate::types::Reference::Slug(_) => {
            return Err(Error::new(
                "site_settings_import requires a numeric site ID",
                ErrorType::BadRequest,
            )
            .into());
        }
    };

    let actor_user_id = MutationAuthorization::require_permission(
        ctx,
        site_id,
        None,
        Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::Edit,
        },
        "import site settings",
    )
    .await?;

    SettingsTransferService::import(
        ctx,
        site_id,
        document,
        categories,
        actor_user_id,
        ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to import site settings", ErrorType::Site))
}
