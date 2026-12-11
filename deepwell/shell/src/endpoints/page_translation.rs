/*
 * endpoints/page_translation.rs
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
use crate::services::permission::PermissionService;
use crate::services::relation::{
    GetPageTranslations, PageTranslationGroup, RelationService, RemovePageTranslation,
    SetPageTranslation,
};
use crate::types::{Action, Permission, Reference, Resource};

async fn require_page_translation_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page: Reference<'_>,
    submitted_user_id: i64,
    action: &str,
) -> Result<()> {
    MutationAuthorization::require_matching_actor(ctx, submitted_user_id, action)?;

    let page_model = PageService::get(ctx, site_id, page).await.or_raise(|| {
        Error::new(
            format!("failed to load page to {action}"),
            ErrorType::PageTranslationRelation,
        )
    })?;

    PageLockService::require_write_allowed_for_page(ctx, &page_model, submitted_user_id)
        .await?;

    if PermissionService::slug_targets_reserved_admin_page(&page_model.slug) {
        MutationAuthorization::require_permission(
            ctx,
            site_id,
            None,
            Permission {
                resource_type: Resource::Site,
                resource_category: None,
                action: Action::Edit,
            },
            action,
        )
        .await?;
        return Ok(());
    }

    MutationAuthorization::require_permission(
        ctx,
        site_id,
        Some(Reference::Id(page_model.page_id)),
        Permission {
            resource_type: Resource::Page,
            resource_category: Some(Reference::Id(page_model.page_category_id)),
            action: Action::Edit,
        },
        action,
    )
    .await?;
    Ok(())
}

pub async fn page_translation_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageTranslationGroup> {
    let input: GetPageTranslations<'_> = parse!(params, PageTranslationRelation);

    RelationService::get_page_translations(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to get cross-wiki page translations",
                ErrorType::PageTranslationRelation,
            )
        })
}

pub async fn page_translation_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageTranslationGroup> {
    let input: SetPageTranslation<'_> = parse!(params, PageTranslationRelation);
    require_page_translation_permission(
        ctx,
        input.site_id,
        input.page.clone(),
        input.updated_by,
        "set page translation link",
    )
    .await?;

    RelationService::set_page_translation(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to set cross-wiki page translation",
                ErrorType::PageTranslationRelation,
            )
        })
}

pub async fn page_translation_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: RemovePageTranslation<'_> = parse!(params, PageTranslationRelation);
    require_page_translation_permission(
        ctx,
        input.site_id,
        input.page.clone(),
        input.removed_by,
        "remove page translation link",
    )
    .await?;

    RelationService::remove_page_translation(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to remove cross-wiki page translation",
                ErrorType::PageTranslationRelation,
            )
        })
}
