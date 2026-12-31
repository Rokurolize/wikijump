/*
 * services/settings/service/page/tests.rs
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
use crate::models::page_category::Model as PageCategoryModel;
use crate::models::site::Model as SiteModel;
use crate::services::context::test_state::{sample_category, sample_site};
use crate::services::user::test_support::Script;

fn with_discussion(slug: &str, per_page_discussion: Option<bool>) -> PageCategoryModel {
    PageCategoryModel {
        per_page_discussion,
        ..sample_category(slug)
    }
}

#[tokio::test]
async fn discussion_setting_falls_back_to_the_default_category_then_off() {
    for (own, default, enabled) in [
        (
            Some(true),
            vec![with_discussion("_default", Some(false))],
            true,
        ),
        (
            Some(false),
            vec![with_discussion("_default", Some(true))],
            false,
        ),
        (None, vec![with_discussion("_default", Some(true))], true),
        (None, vec![with_discussion("_default", None)], false),
        (None, vec![], false),
    ] {
        let (settings, sql) = Script::default()
            .rows([with_discussion("news", own)])
            .rows(default)
            .run(async |ctx| {
                SettingsService::get_page_discussion_settings(ctx, 1, 5).await
            })
            .await;
        assert_eq!(settings.unwrap(), PageDiscussionSettings { enabled });
        assert!(sql[0].contains(r#""page_category"."category_id" = 5"#));
        assert!(sql[1].contains(r#""page_category"."slug" = '_default'"#));
        for sql in sql {
            assert!(sql.contains(r#""page_category"."site_id" = 1"#));
            assert!(!sql.contains("FOR UPDATE"));
        }
    }
}

#[tokio::test]
async fn default_category_is_not_looked_up_twice() {
    let script = Script::default().rows([with_discussion("_default", Some(true))]);
    let (settings, _) = script
        .run(async |ctx| SettingsService::get_page_discussion_settings(ctx, 1, 5).await)
        .await;
    assert!(settings.unwrap().enabled);

    let (settings, _) = script
        .run(async |ctx| {
            SettingsService::get_page_discussion_settings_for_update(ctx, 1, 5).await
        })
        .await;
    assert!(settings.unwrap().enabled);
}

#[tokio::test]
async fn discussion_setting_for_an_update_locks_both_categories() {
    let script = Script::default()
        .rows([with_discussion("news", None)])
        .rows([with_discussion("_default", Some(true))]);
    let (settings, sql) = script
        .run(async |ctx| {
            SettingsService::get_page_discussion_settings_for_update(ctx, 1, 5).await
        })
        .await;
    assert!(settings.unwrap().enabled);
    assert!(sql.iter().all(|sql| sql.ends_with("FOR UPDATE")));

    script
        .assert_failures_surface(ErrorType::SiteSettings, async |ctx| {
            SettingsService::get_page_discussion_settings_for_update(ctx, 1, 5).await
        })
        .await;
    script
        .assert_failures_surface(ErrorType::SiteSettings, async |ctx| {
            SettingsService::get_page_discussion_settings(ctx, 1, 5).await
        })
        .await;
}

fn configured_site() -> SiteModel {
    SiteModel {
        initial_score: 5,
        exclude_deleted_user_votes: true,
        exclude_banned_user_votes: true,
        exclude_departed_user_votes: true,
        nice_score_easter_egg: true,
        hide_score_before_vote: true,
        self_vote_blocked_values: vec![1],
        ..sample_site()
    }
}

fn site_wide_rating() -> PageRatingSettings {
    PageRatingSettings {
        enabled: true,
        permission: PageRatingPermission::Registered,
        visibility: PageRatingVisibility::Visible,
        rating_type: PageRatingType::PlusMinus,
        initial_score: 5,
        exclude_deleted_user_votes: true,
        exclude_banned_user_votes: true,
        exclude_departed_user_votes: true,
        nice_score_easter_egg: true,
        rating_hide_duration_seconds: None,
        hide_score_before_vote: true,
        self_vote_blocked_values: vec![1],
    }
}

fn rated_category(slug: &str) -> PageCategoryModel {
    PageCategoryModel {
        rating_enabled: Some(false),
        rating_permission: Some(str!("members")),
        rating_visibility: Some(str!("anonymous")),
        rating_type: Some(str!("stars")),
        rating_hide_duration_seconds: Some(60),
        hide_score_before_vote: Some(false),
        self_vote_blocked_values: Some(vec![-1, 1]),
        ..sample_category(slug)
    }
}

fn category_rating() -> PageRatingSettings {
    PageRatingSettings {
        enabled: false,
        permission: PageRatingPermission::Members,
        visibility: PageRatingVisibility::Anonymous,
        rating_type: PageRatingType::Stars,
        rating_hide_duration_seconds: Some(60),
        hide_score_before_vote: false,
        self_vote_blocked_values: vec![-1, 1],
        ..site_wide_rating()
    }
}

#[tokio::test]
async fn rating_settings_come_from_the_category_then_default_then_site() {
    let contradicting_default = PageCategoryModel {
        rating_enabled: Some(true),
        rating_permission: Some(str!("registered")),
        rating_visibility: Some(str!("visible")),
        rating_type: Some(str!("plus")),
        rating_hide_duration_seconds: Some(90),
        hide_score_before_vote: Some(true),
        self_vote_blocked_values: Some(Vec::new()),
        ..sample_category("_default")
    };
    let corrupt = PageCategoryModel {
        rating_permission: Some(str!("everyone")),
        rating_visibility: Some(str!("hidden")),
        rating_type: Some(str!("hearts")),
        ..sample_category("news")
    };
    for (category, default, expected) in [
        (
            rated_category("news"),
            vec![contradicting_default],
            category_rating(),
        ),
        (
            sample_category("news"),
            vec![rated_category("_default")],
            category_rating(),
        ),
        (
            sample_category("news"),
            vec![sample_category("_default")],
            site_wide_rating(),
        ),
        (sample_category("news"), vec![], site_wide_rating()),
        (corrupt, vec![], site_wide_rating()),
    ] {
        let script = Script::default()
            .rows([configured_site()])
            .rows([category])
            .rows(default);
        let (settings, sql) = script
            .run(async |ctx| SettingsService::get_page_rating_settings(ctx, 1, 5).await)
            .await;
        assert_eq!(settings.unwrap(), expected);
        assert!(sql[1].contains(r#""page_category"."category_id" = 5"#));
        assert!(sql[2].contains(r#""page_category"."slug" = '_default'"#));

        script
            .assert_failures_surface(ErrorType::SiteSettings, async |ctx| {
                SettingsService::get_page_rating_settings(ctx, 1, 5).await
            })
            .await;
    }
}

#[tokio::test]
async fn category_can_switch_off_an_inherited_score_hiding_window() {
    let category = PageCategoryModel {
        rating_hide_duration_seconds: Some(0),
        ..sample_category("news")
    };
    let (settings, _) = Script::default()
        .rows([sample_site()])
        .rows([category])
        .rows([rated_category("_default")])
        .run(async |ctx| SettingsService::get_page_rating_settings(ctx, 1, 5).await)
        .await;
    assert_eq!(settings.unwrap().rating_hide_duration_seconds, None);
}

#[tokio::test]
async fn category_id_zero_means_the_default_category() {
    let (settings, sql) = Script::default()
        .rows([configured_site()])
        .rows([rated_category("_default")])
        .run(async |ctx| SettingsService::get_page_rating_settings(ctx, 1, 0).await)
        .await;
    assert_eq!(settings.unwrap(), category_rating());
    assert!(sql[1].contains(r#""page_category"."slug" = '_default'"#));
}
