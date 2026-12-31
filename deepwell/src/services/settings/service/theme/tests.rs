/*
 * services/settings/service/theme/tests.rs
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

use super::*;
use crate::services::context::test_state::{sample_category, sample_page};
use crate::services::user::test_support::Script;

const THEME_URL: &str = "https://themes.example/theme.css";

fn external() -> ThemeSetting {
    ThemeSetting::External {
        url: str!(THEME_URL),
    }
}

fn external_category(slug: &str) -> PageCategoryModel {
    PageCategoryModel {
        theme_kind: str!("external"),
        theme_external_url: Some(str!(THEME_URL)),
        ..sample_category(slug)
    }
}

fn broken_category(slug: &str) -> PageCategoryModel {
    PageCategoryModel {
        theme_kind: str!("external"),
        ..sample_category(slug)
    }
}

#[tokio::test]
async fn theme_comes_from_the_page_then_category_then_default_then_platform() {
    let themed_page = PageModel {
        theme_kind: str!("custom"),
        theme_custom_css: Some(str!("body { color: red; }")),
        ..sample_page()
    };
    let custom = ThemeSetting::Custom {
        css: str!("body { color: red; }"),
    };
    let platform = ThemeSetting::BuiltIn { id: 1 };
    for (script, category_id, page_id, expected) in [
        (
            Script::default().rows([themed_page]),
            None,
            Some(10),
            custom,
        ),
        (
            Script::default()
                .rows([sample_page()])
                .rows([external_category("news")]),
            Some(6),
            Some(10),
            external(),
        ),
        (
            Script::default()
                .rows([sample_page()])
                .rows([sample_category("news")])
                .rows([external_category("_default")]),
            None,
            Some(10),
            external(),
        ),
        (
            Script::default()
                .rows([sample_category("news")])
                .rows([sample_category("_default")]),
            Some(5),
            None,
            platform.clone(),
        ),
        (
            Script::default().rows([sample_category("_default")]),
            Some(5),
            None,
            platform.clone(),
        ),
        (Script::default().no_rows(), None, None, platform),
    ] {
        let (theme, _) = script
            .run(async |ctx| {
                SettingsService::get_theme(ctx, 1, category_id, page_id).await
            })
            .await;
        assert_eq!(theme.unwrap(), expected);
        script
            .assert_failures_surface(ErrorType::SiteSettings, async |ctx| {
                SettingsService::get_theme(ctx, 1, category_id, page_id).await
            })
            .await;
    }
}

#[tokio::test]
async fn category_of_the_page_wins_over_the_requested_category() {
    let (theme, sql) = Script::default()
        .rows([sample_page()])
        .rows([external_category("news")])
        .run(async |ctx| SettingsService::get_theme(ctx, 1, Some(6), Some(10)).await)
        .await;
    assert_eq!(theme.unwrap(), external());
    assert!(sql[1].contains(r#""page_category"."category_id" = 5"#));
}

#[tokio::test]
async fn theme_of_a_page_on_another_site_is_not_disclosed() {
    let foreign = PageModel {
        site_id: 2,
        theme_kind: str!("custom"),
        theme_custom_css: Some(str!("body { color: red; }")),
        ..sample_page()
    };
    let (theme, _) = Script::default()
        .rows([foreign])
        .run(async |ctx| SettingsService::get_theme(ctx, 1, None, Some(10)).await)
        .await;
    let error = theme.unwrap_err();
    assert_eq!(error.error_type, ErrorType::SiteSettings);
    assert!(
        error
            .message
            .contains("does not belong to the requested site")
    );
}

#[tokio::test]
async fn unreadable_stored_theme_is_an_error_at_every_level() {
    let broken_page = PageModel {
        theme_kind: str!("external"),
        ..sample_page()
    };
    for script in [
        Script::default().rows([broken_page]),
        Script::default()
            .rows([sample_page()])
            .rows([broken_category("news")]),
        Script::default()
            .rows([sample_page()])
            .rows([sample_category("news")])
            .rows([broken_category("_default")]),
    ] {
        let (theme, _) = script
            .run(async |ctx| SettingsService::get_theme(ctx, 1, None, Some(10)).await)
            .await;
        assert_eq!(theme.unwrap_err().error_type, ErrorType::SiteSettings);
    }
}

#[test]
fn stored_theme_must_carry_a_safe_value_for_its_kind() {
    let built_in = theme_from_parts("built_in", Some(3), None, None).unwrap();
    assert_eq!(built_in, ThemeSetting::BuiltIn { id: 3 });

    for (kind, builtin_id, value, expected) in [
        ("built_in", None, None, ErrorType::SiteSettings),
        ("external", None, None, ErrorType::SiteSettings),
        ("custom", None, None, ErrorType::SiteSettings),
        ("unknown", None, None, ErrorType::SiteSettings),
        ("built_in", Some(0), None, ErrorType::BadRequest),
        (
            "external",
            None,
            Some("http://themes.example/theme.css"),
            ErrorType::BadRequest,
        ),
        (
            "external",
            None,
            Some("https://user:pass@themes.example/theme.css"),
            ErrorType::BadRequest,
        ),
        (
            "custom",
            None,
            Some("</STYLE><script>"),
            ErrorType::BadRequest,
        ),
    ] {
        let error = theme_from_parts(kind, builtin_id, value, value).unwrap_err();
        assert_eq!(error.error_type, expected, "{kind} {value:?}");
    }
}
