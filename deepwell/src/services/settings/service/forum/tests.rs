/*
 * services/settings/service/forum/tests.rs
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
use crate::models::forum_category::Model as ForumCategoryModel;
use crate::services::context::test_state::sample_site;
use crate::services::user::test_support::Script;
use time::OffsetDateTime;

fn forum_category(
    max_nest_level: Option<i16>,
    per_page_discussion: Option<bool>,
) -> ForumCategoryModel {
    ForumCategoryModel {
        forum_category_id: 8,
        forum_group_id: 2,
        site_id: 1,
        created_by: 7,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
        updated_at: None,
        deleted_by: None,
        deleted_at: None,
        name: str!("General"),
        description: String::new(),
        sort_index: 0,
        from_wikidot: false,
        max_nest_level,
        per_page_discussion,
        layout: None,
    }
}

#[tokio::test]
async fn forum_category_overrides_only_the_settings_it_defines() {
    for (category, max_nest_level, per_page_discussion) in [
        (forum_category(Some(9), Some(true)), 9, true),
        (forum_category(Some(0), None), 0, false),
        (forum_category(None, None), 3, false),
    ] {
        let (settings, sql) = Script::default()
            .rows([sample_site()])
            .rows([category])
            .run(async |ctx| SettingsService::get_forum_settings(ctx, 1, Some(8)).await)
            .await;
        let settings = settings.unwrap();
        assert_eq!(settings.max_nest_level, max_nest_level);
        assert_eq!(settings.per_page_discussion, per_page_discussion);
        assert!(sql[1].contains(r#""forum_category"."site_id" = 1"#));
        assert!(sql[1].contains(r#""forum_category"."forum_category_id" = 8"#));
        assert!(sql[1].contains(r#""forum_category"."deleted_at" IS NULL"#));
    }
}

#[tokio::test]
async fn nest_level_without_a_category_is_the_one_of_the_site() {
    let script = Script::default().rows([sample_site()]);
    let (max_nest_level, _) = script
        .run(async |ctx| SettingsService::get_forum_max_nest_level(ctx, 1, None).await)
        .await;
    assert_eq!(max_nest_level.unwrap(), 3);

    script
        .assert_failures_surface(ErrorType::Forum, async |ctx| {
            SettingsService::get_forum_max_nest_level(ctx, 1, None).await
        })
        .await;
}

#[tokio::test]
async fn category_that_cannot_be_loaded_is_an_error() {
    let site_only = Script::default().rows([sample_site()]);
    for script in [
        Script::default().no_rows(),
        site_only.clone().no_rows(),
        site_only.rows([forum_category(None, None)]).failing_at(1),
    ] {
        let (settings, _) = script
            .run(async |ctx| SettingsService::get_forum_settings(ctx, 1, Some(8)).await)
            .await;
        assert_eq!(settings.unwrap_err().error_type, ErrorType::Forum);
    }
}
