/*
 * endpoints/theme_page.rs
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
use crate::services::theme_page::{
    ExportThemePageIftags, SetPageBaseTheme, ThemePageRecord, ThemePageService,
    UpsertThemePage, export_iftags_wikitext,
};
use crate::types::{Action, Permission, Reference, Resource};

fn ensure_request_site_matches(
    request_site_id: Option<i64>,
    target_site_id: i64,
    action: &str,
) -> Result<()> {
    if request_site_id.is_some_and(|site_id| site_id != target_site_id) {
        bail!(Error::new(
            format!("{action} target site does not match request site"),
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

#[derive(Deserialize, Debug)]
struct PageIdParams {
    page_id: i64,
}

#[derive(Deserialize, Debug)]
struct SiteIdParams {
    site_id: i64,
}

pub async fn theme_page_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<ThemePageRecord>> {
    let PageIdParams { page_id } = parse!(params, Page);
    ThemePageService::get(ctx, page_id).await
}

pub async fn theme_page_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<ThemePageRecord>> {
    let SiteIdParams { site_id } = parse!(params, Site);
    ThemePageService::list_for_site(ctx, site_id).await
}

pub async fn theme_page_upsert(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ThemePageRecord> {
    let input: UpsertThemePage = parse!(params, Page);
    ensure_request_site_matches(
        ctx.request().site_id,
        input.site_id,
        "theme page upsert",
    )?;
    MutationAuthorization::require_permission(
        ctx,
        input.site_id,
        Some(Reference::Id(input.page_id)),
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::Edit,
        },
        "upsert a theme page",
    )
    .await?;
    ThemePageService::upsert(ctx, input).await
}

pub async fn theme_page_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let PageIdParams { page_id } = parse!(params, Page);
    MutationAuthorization::require_authenticated(ctx, "delete a theme page")?;
    let Some(existing) = ThemePageService::get(ctx, page_id).await? else {
        return Ok(false);
    };
    ensure_request_site_matches(
        ctx.request().site_id,
        existing.site_id,
        "theme page delete",
    )?;
    MutationAuthorization::require_permission(
        ctx,
        existing.site_id,
        Some(Reference::Id(page_id)),
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::Edit,
        },
        "delete a theme page",
    )
    .await?;
    ThemePageService::delete(ctx, page_id).await
}

pub async fn page_set_base_theme(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: SetPageBaseTheme = parse!(params, Page);
    ensure_request_site_matches(
        ctx.request().site_id,
        input.site_id,
        "page base theme update",
    )?;
    MutationAuthorization::require_permission(
        ctx,
        input.site_id,
        Some(Reference::Id(input.page_id)),
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::Edit,
        },
        "set a page's base theme",
    )
    .await?;
    ThemePageService::set_page_base_theme(ctx, input).await
}

pub async fn theme_page_export_iftags(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<String> {
    let input: ExportThemePageIftags = parse!(params, Page);
    Ok(export_iftags_wikitext(
        &input.theme_css,
        &input.demo_wikitext,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_site_guard_rejects_cross_site_theme_mutations() {
        assert!(ensure_request_site_matches(None, 42, "theme page upsert").is_ok());
        assert!(ensure_request_site_matches(Some(42), 42, "theme page upsert").is_ok());

        let err = ensure_request_site_matches(Some(7), 42, "theme page upsert")
            .expect_err("mismatched request site_id must fail");
        assert_eq!(err.error_type, ErrorType::BadRequest);
    }
}
