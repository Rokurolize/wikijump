/*
 * services/settings/service/navigation.rs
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
use crate::services::settings::structs::NavigationPageSlugs;
use crate::services::settings::{
    NavigationPage, NavigationPageHtml, NavigationPageWikitext,
};
use crate::services::view::viewer_safe_compiled_body;
use crate::services::{
    CategoryService, PageRevisionService, PageService, ServiceContext, SiteService,
};
use crate::types::Reference;

impl SettingsService {
    pub async fn get_nav_page_slugs(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_id: Option<i64>,
    ) -> Result<NavigationPageSlugs> {
        let make_error = || {
            Error::new(
                match category_id {
                    Some(category_id) => format!(
                        "failed to get nav page slugs for site ID {}, category ID {}",
                        site_id, category_id,
                    ),
                    None => format!(
                        "failed to get nav page slugs for site ID {}, no category",
                        site_id,
                    ),
                },
                ErrorType::SiteSettings,
            )
        };

        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;

        let (override_top_bar, override_side_bar) = match category_id {
            None => (None, None),
            Some(category_id) => {
                let category =
                    CategoryService::get(ctx, site_id, Reference::Id(category_id))
                        .await
                        .or_raise(make_error)?;

                (category.top_bar_page, category.side_bar_page)
            }
        };

        Ok(NavigationPageSlugs {
            top_bar_page: override_top_bar.unwrap_or(site.top_bar_page).into(),
            side_bar_page: override_side_bar.unwrap_or(site.side_bar_page).into(),
        })
    }

    pub async fn get_nav_page_wikitext(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_id: Option<i64>,
    ) -> Result<NavigationPageWikitext> {
        let make_error = || {
            Error::new(
                match category_id {
                    Some(category_id) => format!(
                        "failed to get nav page wikitext contents for site ID {}, category ID {}",
                        site_id, category_id,
                    ),
                    None => format!(
                        "failed to get nav page wikitext contents for site ID {}, no category",
                        site_id,
                    ),
                },
                ErrorType::SiteSettings,
            )
        };

        let NavigationPageSlugs {
            top_bar_page,
            side_bar_page,
        } = Self::get_nav_page_slugs(ctx, site_id, category_id)
            .await
            .or_raise(make_error)?;

        async fn get_wikitext(
            ctx: &ServiceContext<'_>,
            site_id: i64,
            page: &NavigationPage,
        ) -> Result<Option<String>> {
            let page_slug = match page {
                NavigationPage::Enabled(page_slug) => page_slug,
                NavigationPage::Disabled => return Ok(None),
            };

            let load = async {
                let Some(page) = PageService::get_optional(
                    ctx,
                    site_id,
                    Reference::Slug(cow!(page_slug)),
                )
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to resolve navigation page '{}' in site ID {}",
                            page_slug, site_id,
                        ),
                        ErrorType::Page,
                    )
                })?
                else {
                    return Ok(None);
                };

                PageRevisionService::get_wikitext_optional(
                    ctx,
                    site_id,
                    Reference::Id(page.page_id),
                )
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to get wikitext for page '{}' in site ID {}",
                            page_slug, site_id,
                        ),
                        ErrorType::Text,
                    )
                })
            };
            match ctx.render_ahead_cache() {
                Some(cache) => cache.nav_source(site_id, page_slug, load).await,
                None => load.await,
            }
        }

        let (top_bar_wikitext_result, side_bar_wikitext_result) = join!(
            get_wikitext(ctx, site_id, &top_bar_page),
            get_wikitext(ctx, site_id, &side_bar_page),
        );

        let (top_bar_page_wikitext, side_bar_page_wikitext) = raise_multiple!(top_bar_wikitext_result, side_bar_wikitext_result; make_error);

        Ok(NavigationPageWikitext {
            top_bar_page,
            side_bar_page,
            top_bar_page_wikitext,
            side_bar_page_wikitext,
        })
    }

    pub async fn get_nav_page_html(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_id: Option<i64>,
    ) -> Result<NavigationPageHtml> {
        let make_error = || {
            Error::new(
                match category_id {
                    Some(category_id) => format!(
                        "failed to get nav page HTML for site ID {}, category ID {}",
                        site_id, category_id,
                    ),
                    None => format!(
                        "failed to get nav page HTML for site ID {}, no category",
                        site_id,
                    ),
                },
                ErrorType::SiteSettings,
            )
        };

        let NavigationPageSlugs {
            top_bar_page,
            side_bar_page,
        } = Self::get_nav_page_slugs(ctx, site_id, category_id)
            .await
            .or_raise(make_error)?;

        async fn get_html(
            ctx: &ServiceContext<'_>,
            site_id: i64,
            page: &NavigationPage,
        ) -> Result<Option<String>> {
            let page_slug = match page {
                NavigationPage::Enabled(page_slug) => page_slug,
                NavigationPage::Disabled => return Ok(None),
            };

            let Some(page) =
                PageService::get_optional(ctx, site_id, Reference::Slug(cow!(page_slug)))
                    .await
                    .or_raise(|| {
                        Error::new(
                            format!(
                                "failed to resolve navigation page '{}' in site ID {}",
                                page_slug, site_id,
                            ),
                            ErrorType::Page,
                        )
                    })?
            else {
                return Ok(None);
            };

            let stored = PageRevisionService::get_compiled_html_optional(
                ctx,
                site_id,
                Reference::Id(page.page_id),
            )
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to get HTML for page '{}' in site ID {}",
                        page_slug, site_id,
                    ),
                    ErrorType::Text,
                )
            })?;
            let Some(stored) = stored else {
                return Ok(None);
            };
            let revision = PageRevisionService::get_latest(ctx, site_id, page.page_id)
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to load revision for page '{}' in site ID {}",
                            page_slug, site_id,
                        ),
                        ErrorType::Page,
                    )
                })?;
            viewer_safe_compiled_body(
                ctx,
                site_id,
                page.page_id,
                &revision,
                None,
                ctx.request().user_id,
                stored,
            )
            .await
            .map(Some)
        }

        let (top_bar_html_result, side_bar_html_result) = join!(
            get_html(ctx, site_id, &top_bar_page),
            get_html(ctx, site_id, &side_bar_page),
        );

        let (compiled_top_bar_html, compiled_side_bar_html) =
            raise_multiple!(top_bar_html_result, side_bar_html_result; make_error);

        Ok(NavigationPageHtml {
            compiled_top_bar_html,
            compiled_side_bar_html,
        })
    }
}
