/*
 * services/settings/service/theme.rs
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

use super::SettingsService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::Model as PageModel;
use crate::models::page_category::Model as PageCategoryModel;
use crate::services::settings::ThemeSetting;
use crate::services::{CategoryService, PageService, ServiceContext};
use crate::types::Reference;
use std::borrow::Cow;

impl SettingsService {
    pub async fn get_theme(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_id: Option<i64>,
        page_id: Option<i64>,
    ) -> Result<ThemeSetting> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to resolve theme for site ID {site_id}, category ID {category_id:?}, page ID {page_id:?}"
                ),
                ErrorType::SiteSettings,
            )
        };
        let mut category_id = category_id;
        if let Some(page_id) = page_id {
            let page = PageService::get_direct(ctx, page_id, true)
                .await
                .or_raise(make_error)?;
            if page.site_id != site_id {
                return Err(Error::new(
                    "page does not belong to the requested site",
                    ErrorType::SiteSettings,
                )
                .into());
            }
            let theme = theme_from_page_storage(&page).or_raise(make_error)?;
            if !matches!(theme, ThemeSetting::Inherit) {
                return Ok(theme);
            }
            category_id = Some(page.page_category_id);
        }

        let category = match category_id {
            Some(category_id) => Some(
                CategoryService::get(ctx, site_id, Reference::Id(category_id))
                    .await
                    .or_raise(make_error)?,
            ),
            None => None,
        };
        if let Some(category) = category.as_ref() {
            let theme = theme_from_category_storage(category).or_raise(make_error)?;
            if !matches!(theme, ThemeSetting::Inherit) {
                return Ok(theme);
            }
        }

        let default_category = match category.as_ref() {
            Some(category) if category.slug == "_default" => None,
            _ => CategoryService::get_optional(
                ctx,
                site_id,
                Reference::Slug(Cow::Borrowed("_default")),
            )
            .await
            .or_raise(make_error)?,
        };
        if let Some(default_category) = default_category.as_ref() {
            let theme =
                theme_from_category_storage(default_category).or_raise(make_error)?;
            if !matches!(theme, ThemeSetting::Inherit) {
                return Ok(theme);
            }
        }

        Ok(ThemeSetting::default())
    }
}

fn theme_from_parts(
    kind: &str,
    builtin_id: Option<i64>,
    external_url: Option<&str>,
    custom_css: Option<&str>,
) -> Result<ThemeSetting> {
    let theme = match kind {
        "inherit" => ThemeSetting::Inherit,
        "built_in" => ThemeSetting::BuiltIn {
            id: builtin_id.ok_or_else(|| {
                Error::new("built-in theme is missing its ID", ErrorType::SiteSettings)
            })?,
        },
        "external" => ThemeSetting::External {
            url: str!(external_url.ok_or_else(|| {
                Error::new("external theme is missing its URL", ErrorType::SiteSettings)
            })?),
        },
        "custom" => ThemeSetting::Custom {
            css: str!(custom_css.ok_or_else(|| {
                Error::new("custom theme is missing its CSS", ErrorType::SiteSettings)
            })?),
        },
        _ => {
            return Err(
                Error::new("unknown stored theme kind", ErrorType::SiteSettings).into(),
            );
        }
    };
    theme.validate()?;
    Ok(theme)
}

fn theme_from_category_storage(category: &PageCategoryModel) -> Result<ThemeSetting> {
    theme_from_parts(
        &category.theme_kind,
        category.theme_builtin_id,
        category.theme_external_url.as_deref(),
        category.theme_custom_css.as_deref(),
    )
}

fn theme_from_page_storage(page: &PageModel) -> Result<ThemeSetting> {
    theme_from_parts(
        &page.theme_kind,
        page.theme_builtin_id,
        page.theme_external_url.as_deref(),
        page.theme_custom_css.as_deref(),
    )
}

#[cfg(test)]
mod tests;
