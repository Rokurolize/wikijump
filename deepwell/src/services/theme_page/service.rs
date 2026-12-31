/*
 * services/theme_page/service.rs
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

use super::structs::{SetPageBaseTheme, ThemePageRecord, UpsertThemePage};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::page_category::Entity as PageCategory;
use crate::models::theme_page::{self, Entity as ThemePage, Model as ThemePageModel};
use crate::services::ServiceContext;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder,
    Set,
};

pub const MAX_THEME_CSS_BYTES: usize = 512 * 1024;

#[derive(Debug)]
pub struct ThemePageService;

impl From<ThemePageModel> for ThemePageRecord {
    fn from(model: ThemePageModel) -> Self {
        Self {
            page_id: model.page_id,
            site_id: model.site_id,
            theme_css: model.theme_css,
            demo_wikitext: model.demo_wikitext,
            replaces_base_css: model.replaces_base_css,
        }
    }
}

pub fn validate_theme_css(css: &str) -> Result<()> {
    if css.len() > MAX_THEME_CSS_BYTES {
        bail!(Error::new(
            format!(
                "theme CSS exceeds maximum allowed size of {} bytes",
                MAX_THEME_CSS_BYTES
            ),
            ErrorType::BadRequest,
        ));
    }
    if css.to_ascii_lowercase().contains("</style") {
        bail!(Error::new(
            "theme CSS must not contain closing </style tags",
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

/// Resolves the effective base stylesheet for a page when a base theme page
/// is selected. When `replaces_base_css` is true, the theme CSS replaces the
/// site's regular base CSS completely instead of layering overrides on top.
pub fn resolve_effective_base_css(
    default_base_css: &str,
    theme_page: Option<&ThemePageRecord>,
) -> String {
    match theme_page {
        Some(theme) if theme.replaces_base_css => theme.theme_css.clone(),
        Some(theme) => {
            if default_base_css.is_empty() {
                theme.theme_css.clone()
            } else if theme.theme_css.is_empty() {
                default_base_css.to_owned()
            } else {
                format!("{default_base_css}\n{}", theme.theme_css)
            }
        }
        None => default_base_css.to_owned(),
    }
}

/// Exports a structured theme page (separate CSS and demo wikitext) into
/// legacy Wikidot `[[iftags]]` + `[[module CSS]]` wikitext.
pub fn export_iftags_wikitext(theme_css: &str, demo_wikitext: &str) -> String {
    let mut out = String::new();
    if !demo_wikitext.trim().is_empty() {
        out.push_str("[[iftags +theme]]\n");
        out.push_str(demo_wikitext.trim_end());
        out.push_str("\n[[/iftags]]\n\n");
    }
    out.push_str("[[module CSS]]\n");
    out.push_str(theme_css.trim_end());
    out.push_str("\n[[/module]]\n");
    out
}

impl ThemePageService {
    pub async fn get(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Option<ThemePageRecord>> {
        let record = ThemePage::find_by_id(page_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load theme page for page ID {page_id}"),
                    ErrorType::DatabaseQuery,
                )
            })?;
        Ok(record.map(ThemePageRecord::from))
    }

    pub async fn list_for_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<ThemePageRecord>> {
        let rows = ThemePage::find()
            .filter(theme_page::Column::SiteId.eq(site_id))
            .order_by_asc(theme_page::Column::PageId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to list theme pages for site ID {site_id}"),
                    ErrorType::DatabaseQuery,
                )
            })?;
        Ok(rows.into_iter().map(ThemePageRecord::from).collect())
    }

    pub async fn upsert(
        ctx: &ServiceContext<'_>,
        input: UpsertThemePage,
    ) -> Result<ThemePageRecord> {
        validate_theme_css(&input.theme_css)?;

        let txn = ctx.transaction();
        let page = Page::find_by_id(input.page_id)
            .one(txn)
            .await
            .or_raise(|| Error::new("failed to load page", ErrorType::DatabaseQuery))?
            .ok_or_else(|| {
                Error::new(
                    format!("page ID {} not found", input.page_id),
                    ErrorType::PageNotFound,
                )
            })?;

        if page.site_id != input.site_id {
            bail!(Error::new(
                "page does not belong to the specified site",
                ErrorType::BadRequest,
            ));
        }

        let category = PageCategory::find_by_id(page.page_category_id)
            .one(txn)
            .await
            .or_raise(|| Error::new("failed to load category", ErrorType::DatabaseQuery))?
            .ok_or_else(|| {
                Error::new("page category not found", ErrorType::PageCategoryNotFound)
            })?;

        if !category.is_theme_category {
            bail!(Error::new(
                "theme page records can only be created in categories marked as theme categories",
                ErrorType::BadRequest,
            ));
        }

        let timestamp = now();
        let saved = if let Some(existing) = ThemePage::find_by_id(input.page_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to query theme page", ErrorType::DatabaseQuery)
            })? {
            let mut active = existing.into_active_model();
            active.theme_css = Set(input.theme_css);
            active.demo_wikitext = Set(input.demo_wikitext);
            active.replaces_base_css = Set(input.replaces_base_css);
            active.updated_at = Set(timestamp);
            active.update(txn).await.or_raise(|| {
                Error::new("failed to update theme page", ErrorType::DatabaseQuery)
            })?
        } else {
            let active = theme_page::ActiveModel {
                page_id: Set(input.page_id),
                site_id: Set(input.site_id),
                theme_css: Set(input.theme_css),
                demo_wikitext: Set(input.demo_wikitext),
                replaces_base_css: Set(input.replaces_base_css),
                created_at: Set(timestamp),
                updated_at: Set(timestamp),
            };
            active.insert(txn).await.or_raise(|| {
                Error::new("failed to create theme page", ErrorType::DatabaseQuery)
            })?
        };

        ctx.defer_public_content_cache_invalidate_site(input.site_id)?;
        Ok(ThemePageRecord::from(saved))
    }

    pub async fn delete(ctx: &ServiceContext<'_>, page_id: i64) -> Result<bool> {
        let txn = ctx.transaction();
        let Some(existing) =
            ThemePage::find_by_id(page_id).one(txn).await.or_raise(|| {
                Error::new(
                    format!("failed to delete theme page {page_id}"),
                    ErrorType::DatabaseQuery,
                )
            })?
        else {
            return Ok(false);
        };
        let deleted =
            ThemePage::delete_by_id(page_id)
                .exec(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        format!("failed to delete theme page {page_id}"),
                        ErrorType::DatabaseQuery,
                    )
                })?;
        if deleted.rows_affected > 0 {
            ctx.defer_public_content_cache_invalidate_site(existing.site_id)?;
        }
        Ok(deleted.rows_affected > 0)
    }

    pub async fn set_page_base_theme(
        ctx: &ServiceContext<'_>,
        input: SetPageBaseTheme,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let page = Page::find_by_id(input.page_id)
            .one(txn)
            .await
            .or_raise(|| Error::new("failed to load page", ErrorType::DatabaseQuery))?
            .ok_or_else(|| {
                Error::new(
                    format!("page ID {} not found", input.page_id),
                    ErrorType::PageNotFound,
                )
            })?;

        if page.site_id != input.site_id {
            bail!(Error::new(
                "page does not belong to the specified site",
                ErrorType::BadRequest,
            ));
        }

        if let Some(theme_page_id) = input.base_theme_page_id {
            let theme = ThemePage::find_by_id(theme_page_id)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new("failed to load theme page", ErrorType::DatabaseQuery)
                })?
                .ok_or_else(|| {
                    Error::new(
                        format!("theme page ID {theme_page_id} not found"),
                        ErrorType::BadRequest,
                    )
                })?;
            if theme.site_id != input.site_id {
                bail!(Error::new(
                    "base theme page must belong to the same site",
                    ErrorType::BadRequest,
                ));
            }
        }

        let mut active: page::ActiveModel = page.into_active_model();
        active.base_theme_page_id = Set(input.base_theme_page_id);
        active.updated_at = Set(Some(now()));
        active.update(txn).await.or_raise(|| {
            Error::new("failed to update page base theme", ErrorType::DatabaseQuery)
        })?;
        ctx.defer_public_content_cache_invalidate_site(input.site_id)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::page_category;
    use crate::services::context::test_database::TestDatabase;
    use crate::services::context::test_state::{sample_category, sample_page};

    fn stored_theme() -> ThemePageModel {
        ThemePageModel {
            page_id: 10,
            site_id: 1,
            theme_css: "a {}".to_owned(),
            demo_wikitext: "Demo".to_owned(),
            replaces_base_css: true,
            created_at: now(),
            updated_at: now(),
        }
    }

    fn theme_category() -> page_category::Model {
        page_category::Model {
            is_theme_category: true,
            ..sample_category("theme")
        }
    }

    fn new_theme() -> UpsertThemePage {
        serde_json::from_value(serde_json::json!({
            "site_id": 1,
            "page_id": 10,
            "theme_css": "b {}",
        }))
        .unwrap()
    }

    #[test]
    fn test_validate_theme_css() {
        assert!(validate_theme_css("body { background: #111; }").is_ok());
        assert!(validate_theme_css("body {} </style><script>alert(1)</script>").is_err());
        assert!(validate_theme_css(&"a".repeat(MAX_THEME_CSS_BYTES + 1)).is_err());
    }

    #[test]
    fn test_resolve_effective_base_css_replaces_vs_overlays() {
        let sigma = "body { color: #333; }";
        let bhl = ThemePageRecord {
            page_id: 10,
            site_id: 1,
            theme_css: "body { color: #000; }".into(),
            demo_wikitext: "Demo".into(),
            replaces_base_css: true,
        };
        assert_eq!(
            resolve_effective_base_css(sigma, Some(&bhl)),
            "body { color: #000; }"
        );

        let overlay = ThemePageRecord {
            replaces_base_css: false,
            ..bhl
        };
        assert_eq!(
            resolve_effective_base_css(sigma, Some(&overlay)),
            "body { color: #333; }\nbody { color: #000; }"
        );
        assert_eq!(resolve_effective_base_css(sigma, None), sigma);
        assert_eq!(
            resolve_effective_base_css("", Some(&overlay)),
            overlay.theme_css
        );
        let empty = ThemePageRecord {
            theme_css: String::new(),
            ..overlay
        };
        assert_eq!(resolve_effective_base_css(sigma, Some(&empty)), sigma);
    }

    #[test]
    fn test_export_iftags_wikitext() {
        let exported =
            export_iftags_wikitext("body { color: red; }", "How to use this theme");
        assert_eq!(
            exported,
            "[[iftags +theme]]\nHow to use this theme\n[[/iftags]]\n\n[[module CSS]]\nbody { color: red; }\n[[/module]]\n"
        );

        let css_only = export_iftags_wikitext("body { color: blue; }", "   ");
        assert_eq!(
            css_only,
            "[[module CSS]]\nbody { color: blue; }\n[[/module]]\n"
        );
    }

    #[tokio::test]
    async fn theme_pages_are_read_by_page_and_by_site() {
        let runtime = TestDatabase::new()
            .rows(
                ["FROM \"theme_page\"", "\"page_id\" = 10"],
                [stored_theme()],
            )
            .rows(["FROM \"theme_page\"", "\"site_id\" = 1"], [stored_theme()])
            .start()
            .await;
        let ctx = runtime.ctx();
        let expected = ThemePageRecord::from(stored_theme());
        assert_eq!(
            ThemePageService::get(&ctx, 10).await.unwrap(),
            Some(expected.clone())
        );
        assert_eq!(ThemePageService::get(&ctx, 11).await.unwrap(), None);
        assert_eq!(
            ThemePageService::list_for_site(&ctx, 1).await.unwrap(),
            [expected]
        );
        assert!(
            ThemePageService::list_for_site(&ctx, 2)
                .await
                .unwrap()
                .is_empty()
        );
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                ThemePageService::get(ctx, 10).await?;
                ThemePageService::list_for_site(ctx, 1).await
            })
            .await;
        assert_eq!(failed, 2);
    }

    #[tokio::test]
    async fn saving_a_theme_creates_or_updates_it_and_invalidates_the_site() {
        assert!(new_theme().replaces_base_css);
        let writes = TestDatabase::new()
            .rows("FROM \"page\"", [sample_page()])
            .rows("FROM \"page_category\"", [theme_category()]);
        for (database, write) in [
            (
                writes
                    .clone()
                    .rows("INSERT INTO \"theme_page\"", [stored_theme()]),
                ["INSERT INTO \"theme_page\"", "(10, 1, 'b {}', ''"],
            ),
            (
                writes
                    .rows("UPDATE \"theme_page\"", [stored_theme()])
                    .rows("FROM \"theme_page\"", [stored_theme()]),
                [
                    "UPDATE \"theme_page\"",
                    "\"theme_css\" = 'b {}', \"demo_wikitext\" = ''",
                ],
            ),
        ] {
            let runtime = database.start().await;
            let ctx = runtime.ctx();
            let saved = ThemePageService::upsert(&ctx, new_theme()).await.unwrap();
            assert_eq!(saved, ThemePageRecord::from(stored_theme()));
            assert_eq!(runtime.count(write), 1);
            assert!(
                ctx.drain_post_commit_actions()
                    .unwrap()
                    .invalidates_public_content(1)
            );
            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    ThemePageService::upsert(ctx, new_theme()).await
                })
                .await;
            assert_eq!(failed, 4);
        }
    }

    #[tokio::test]
    async fn a_theme_is_only_saved_for_a_page_in_a_theme_category_of_its_site() {
        let foreign_page = page::Model {
            site_id: 2,
            ..sample_page()
        };
        let with_page = || TestDatabase::new().rows("FROM \"page\"", [sample_page()]);
        for (database, expected) in [
            (TestDatabase::new(), ErrorType::PageNotFound),
            (
                TestDatabase::new().rows("FROM \"page\"", [foreign_page]),
                ErrorType::BadRequest,
            ),
            (with_page(), ErrorType::PageCategoryNotFound),
            (
                with_page().rows("FROM \"page_category\"", [sample_category("_default")]),
                ErrorType::BadRequest,
            ),
        ] {
            let runtime = database.start().await;
            let ctx = runtime.ctx();
            let error = ThemePageService::upsert(&ctx, new_theme())
                .await
                .unwrap_err();
            assert_eq!(error.error_type, expected);
            assert_eq!(runtime.count("\"theme_page\""), 0);
            assert!(ctx.drain_post_commit_actions_vec().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn deleting_a_theme_invalidates_its_site_only_when_a_row_went_away() {
        let deletion = |count| {
            TestDatabase::new()
                .affects("DELETE FROM \"theme_page\"", count)
                .rows("FROM \"theme_page\"", [stored_theme()])
        };
        for (database, expected) in [
            (deletion(1), true),
            (deletion(0), false),
            (TestDatabase::new(), false),
        ] {
            let runtime = database.start().await;
            let ctx = runtime.ctx();
            assert_eq!(ThemePageService::delete(&ctx, 10).await.unwrap(), expected);
            assert_eq!(
                ctx.drain_post_commit_actions()
                    .unwrap()
                    .invalidates_public_content(1),
                expected,
            );
        }
        let runtime = deletion(1).start().await;
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                ThemePageService::delete(ctx, 10).await
            })
            .await;
        assert_eq!(failed, 2);
    }

    #[tokio::test]
    async fn a_page_base_theme_can_be_set_and_cleared() {
        for (base_theme_page_id, assignment, statements) in [
            (Some(30), "\"base_theme_page_id\" = 30", 3),
            (None, "\"base_theme_page_id\" = NULL", 2),
        ] {
            let input = SetPageBaseTheme {
                site_id: 1,
                page_id: 10,
                base_theme_page_id,
            };
            let runtime = TestDatabase::new()
                .rows("UPDATE \"page\"", [sample_page()])
                .rows("FROM \"page\"", [sample_page()])
                .rows(
                    ["FROM \"theme_page\"", "\"page_id\" = 30"],
                    [stored_theme()],
                )
                .start()
                .await;
            let ctx = runtime.ctx();
            ThemePageService::set_page_base_theme(&ctx, input.clone())
                .await
                .unwrap();
            assert_eq!(runtime.count(["UPDATE \"page\"", assignment]), 1);
            assert!(
                ctx.drain_post_commit_actions()
                    .unwrap()
                    .invalidates_public_content(1)
            );
            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    ThemePageService::set_page_base_theme(ctx, input.clone()).await
                })
                .await;
            assert_eq!(failed, statements);
        }
    }

    #[tokio::test]
    async fn a_base_theme_must_exist_on_the_site_of_the_page() {
        let foreign_page = page::Model {
            site_id: 2,
            ..sample_page()
        };
        let foreign_theme = ThemePageModel {
            site_id: 2,
            ..stored_theme()
        };
        let with_page = || TestDatabase::new().rows("FROM \"page\"", [sample_page()]);
        for (database, expected) in [
            (TestDatabase::new(), ErrorType::PageNotFound),
            (
                TestDatabase::new().rows("FROM \"page\"", [foreign_page]),
                ErrorType::BadRequest,
            ),
            (with_page(), ErrorType::BadRequest),
            (
                with_page().rows("FROM \"theme_page\"", [foreign_theme]),
                ErrorType::BadRequest,
            ),
        ] {
            let runtime = database.start().await;
            let ctx = runtime.ctx();
            let input = SetPageBaseTheme {
                site_id: 1,
                page_id: 10,
                base_theme_page_id: Some(30),
            };
            let error = ThemePageService::set_page_base_theme(&ctx, input)
                .await
                .unwrap_err();
            assert_eq!(error.error_type, expected);
            assert_eq!(runtime.count("UPDATE"), 0);
            assert!(ctx.drain_post_commit_actions_vec().unwrap().is_empty());
        }
    }
}
