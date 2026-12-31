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
use std::sync::Arc;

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
        ) -> Result<Option<Arc<str>>> {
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

                let wikitext = PageRevisionService::get_wikitext_optional(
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
                })?;
                Ok(wikitext.map(Arc::from))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::page_category::Model as PageCategoryModel;
    use crate::models::site::Model as SiteModel;
    use crate::services::context::RenderAheadCache;
    use crate::services::context::test_state::{
        sample_category, sample_page, sample_revision, sample_site, sample_text,
        state_with_database,
    };
    use crate::services::render::wikidot_site;
    use crate::services::user::test_support::Script;
    use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait, Value};
    use std::collections::BTreeMap;

    #[tokio::test]
    async fn pages_in_one_batch_share_navigation_sources() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_errors([DbErr::Custom("offline".to_owned())])
            .append_query_results([[sample_page()]])
            .append_query_results([[BTreeMap::from([("0", Value::from("menu"))])]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction)
            .with_render_ahead_cache(Arc::new(RenderAheadCache::default()));
        let mut site = wikidot_site("scp-wiki", None);
        site.side_bar_page = String::new();
        ctx.cache_site_by_id(1, &site);

        let failed = SettingsService::get_nav_page_wikitext(&ctx, 1, None).await;
        assert!(failed.is_err());
        let mut sources = Vec::new();
        for _ in 0..2 {
            let navigation = SettingsService::get_nav_page_wikitext(&ctx, 1, None)
                .await
                .unwrap();
            assert!(navigation.side_bar_page_wikitext.is_none());
            sources.push(navigation.top_bar_page_wikitext.unwrap());
        }
        assert_eq!(&*sources[0], "menu");
        assert!(Arc::ptr_eq(&sources[0], &sources[1]));
    }
    fn site_with_bars(top_bar_page: &str, side_bar_page: &str) -> SiteModel {
        SiteModel {
            top_bar_page: str!(top_bar_page),
            side_bar_page: str!(side_bar_page),
            ..sample_site()
        }
    }

    fn category_with_bars(
        top_bar_page: Option<&str>,
        side_bar_page: Option<&str>,
    ) -> PageCategoryModel {
        PageCategoryModel {
            top_bar_page: top_bar_page.map(ToOwned::to_owned),
            side_bar_page: side_bar_page.map(ToOwned::to_owned),
            ..sample_category("news")
        }
    }

    async fn wikitext(ctx: &ServiceContext<'_>) -> Result<NavigationPageWikitext> {
        SettingsService::get_nav_page_wikitext(ctx, 1, Some(5)).await
    }

    #[tokio::test]
    async fn category_replaces_or_disables_the_bars_of_the_site() {
        let (navigation, sql) = Script::default()
            .rows([site_with_bars("nav:top", "nav:side")])
            .rows([category_with_bars(Some("nav:news"), Some(""))])
            .rows([sample_page()])
            .value("0", "news menu")
            .run(wikitext)
            .await;
        let navigation = navigation.unwrap();
        assert_eq!(
            navigation.top_bar_page_wikitext.as_deref(),
            Some("news menu")
        );
        assert!(matches!(
            navigation.top_bar_page,
            NavigationPage::Enabled(slug) if slug == "nav:news"
        ));
        assert!(navigation.side_bar_page_wikitext.is_none());
        assert!(matches!(navigation.side_bar_page, NavigationPage::Disabled));
        assert!(sql[2].contains(r#""page"."slug" = 'nav:news'"#));
        assert!(sql[2].contains(r#""page"."site_id" = 1"#));
        assert!(sql[2].contains(r#""page"."deleted_at" IS NULL"#));
    }

    #[tokio::test]
    async fn bars_whose_pages_do_not_exist_have_no_wikitext() {
        let (navigation, sql) = Script::default()
            .rows([site_with_bars("nav:top", "nav:side")])
            .rows([category_with_bars(None, None)])
            .no_rows()
            .no_rows()
            .run(wikitext)
            .await;
        let navigation = navigation.unwrap();
        assert!(navigation.top_bar_page_wikitext.is_none());
        assert!(navigation.side_bar_page_wikitext.is_none());
        for slug in ["nav:top", "nav:side"] {
            assert!(sql.iter().any(|sql| sql.contains(slug)), "{slug}");
        }
    }

    #[tokio::test]
    async fn navigation_wikitext_reports_database_failures() {
        Script::default()
            .rows([site_with_bars("nav:top", "")])
            .rows([category_with_bars(None, None)])
            .rows([sample_page()])
            .value("0", "menu")
            .assert_failures_surface(ErrorType::SiteSettings, wikitext)
            .await;

        Script::default()
            .rows([site_with_bars("nav:top", "")])
            .assert_failures_surface(ErrorType::SiteSettings, async |ctx| {
                SettingsService::get_nav_page_wikitext(ctx, 1, None).await
            })
            .await;
    }

    async fn html(ctx: &ServiceContext<'_>) -> Result<NavigationPageHtml> {
        SettingsService::get_nav_page_html(ctx, 1, None).await
    }

    /// The statements that check whether the stored body of a plain page may be served.
    fn stored_top_bar(script: Script) -> Script {
        script
            .rows([sample_page()])
            .value("0", "<p>menu</p>")
            .rows([sample_revision()])
            .rows([sample_text("menu")])
            .rows([sample_page()])
            .rows([sample_page()])
            .rows([sample_category("_default")])
            .value("exists", false)
            .value("sum", 0i64)
            .no_rows()
            .rows([sample_page()])
    }

    #[tokio::test]
    async fn stored_html_of_a_navigation_page_is_served() {
        let script = Script::default().rows([site_with_bars("nav:top", "")]);
        let script = stored_top_bar(script);
        let (navigation, sql) = script.run(html).await;
        let navigation = navigation.unwrap();
        assert_eq!(
            navigation.compiled_top_bar_html.as_deref(),
            Some("<p>menu</p>"),
        );
        assert_eq!(navigation.compiled_side_bar_html, None);
        assert!(sql[1].contains(r#""page"."slug" = 'nav:top'"#));
        assert!(sql[2].contains("compiled_body_html_hash"));

        script
            .assert_failures_surface(ErrorType::SiteSettings, html)
            .await;
    }

    #[tokio::test]
    async fn bar_without_a_page_or_a_compiled_body_has_no_html() {
        let missing_pages = Script::default()
            .rows([site_with_bars("nav:top", "nav:side")])
            .no_rows()
            .no_rows();
        let never_compiled = Script::default()
            .rows([site_with_bars("", "nav:side")])
            .rows([sample_page()])
            .no_rows();
        let disabled = Script::default().rows([site_with_bars("", "")]);
        for script in [missing_pages, never_compiled, disabled] {
            let (navigation, _) = script.run(html).await;
            let navigation = navigation.unwrap();
            assert_eq!(navigation.compiled_top_bar_html, None);
            assert_eq!(navigation.compiled_side_bar_html, None);
        }
    }

    #[tokio::test]
    async fn navigation_html_of_an_unknown_category_is_an_error() {
        let (navigation, _) = Script::default()
            .rows([sample_site()])
            .no_rows()
            .run(async |ctx| SettingsService::get_nav_page_html(ctx, 1, Some(9)).await)
            .await;
        assert_eq!(navigation.unwrap_err().error_type, ErrorType::SiteSettings);
    }
}
