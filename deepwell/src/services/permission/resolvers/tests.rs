/*
 * services/permission/resolvers/tests.rs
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
use crate::error::ErrorType;
use crate::models::forum_category::Model as ForumCategoryModel;
use crate::services::context::test_state::sample_category;
use crate::services::user::test_support::Script;
use time::OffsetDateTime;

fn forum_category(name: &str) -> ForumCategoryModel {
    ForumCategoryModel {
        forum_category_id: 8,
        forum_group_id: 3,
        site_id: 1,
        created_by: 7,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
        updated_at: None,
        deleted_by: None,
        deleted_at: None,
        name: str!(name),
        description: String::new(),
        sort_index: 0,
        from_wikidot: false,
        max_nest_level: None,
        per_page_discussion: None,
        layout: None,
    }
}

fn page_category_row() -> Script {
    Script::default().rows([sample_category("fragment")])
}

#[tokio::test]
async fn references_resolve_to_ids_only_for_category_scoped_resources() {
    let slug = || Reference::from("fragment");
    for (resource, reference, script, expected) in [
        (Resource::Page, Reference::Id(9), Script::default(), Some(9)),
        (Resource::Page, slug(), page_category_row(), Some(5)),
        (Resource::Page, slug(), Script::default().no_rows(), None),
        (
            Resource::ForumCategory,
            Reference::Id(8),
            Script::default(),
            Some(8),
        ),
        (Resource::ForumCategory, slug(), Script::default(), None),
        (Resource::Role, Reference::Id(9), Script::default(), None),
    ] {
        let (id, _) = script
            .run(async |ctx| {
                resolve_category_reference(ctx, 1, resource, &reference).await
            })
            .await;
        assert_eq!(id.unwrap(), expected, "{resource} {reference:?}");
    }
}

#[tokio::test]
async fn ids_resolve_to_names_only_for_category_scoped_resources() {
    let forum_row = Script::default().rows([forum_category("General")]);
    for (resource, reference, script, expected) in [
        (
            Resource::Page,
            Reference::Id(5),
            page_category_row(),
            Some("fragment"),
        ),
        (
            Resource::Page,
            Reference::Id(5),
            Script::default().no_rows(),
            None,
        ),
        (
            Resource::Page,
            Reference::from("theme"),
            Script::default(),
            Some("theme"),
        ),
        (
            Resource::ForumCategory,
            Reference::Id(8),
            forum_row,
            Some("General"),
        ),
        (
            Resource::ForumCategory,
            Reference::Id(8),
            Script::default().no_rows(),
            None,
        ),
        (
            Resource::ForumCategory,
            Reference::from("General"),
            Script::default(),
            None,
        ),
        (Resource::Site, Reference::Id(5), Script::default(), None),
    ] {
        let (name, _) = script
            .run(async |ctx| resolve_category_slug(ctx, 1, resource, &reference).await)
            .await;
        assert_eq!(
            name.unwrap().as_deref(),
            expected,
            "{resource} {reference:?}"
        );
    }
}

#[tokio::test]
async fn category_lookups_stay_inside_the_site_and_skip_deleted_forum_categories() {
    let script = Script::default().no_rows().no_rows().no_rows();
    let (_, sql) = script
        .run(async |ctx| {
            let slug = Reference::from("fragment");
            let id = resolve_category_reference(ctx, 1, Resource::Page, &slug).await;
            assert_eq!(id.unwrap(), None);
            for resource in [Resource::Page, Resource::ForumCategory] {
                let id = Reference::Id(8);
                let name = resolve_category_slug(ctx, 1, resource, &id).await;
                assert_eq!(name.unwrap(), None);
            }
        })
        .await;
    assert!(sql[0].contains(r#""page_category"."site_id" = 1"#));
    assert!(sql[0].contains(r#""page_category"."slug" = 'fragment'"#));
    assert!(sql[1].contains(r#""page_category"."site_id" = 1"#));
    assert!(sql[1].contains(r#""page_category"."category_id" = 8"#));
    assert!(sql[2].contains(r#""forum_category"."site_id" = 1"#));
    assert!(sql[2].contains(r#""forum_category"."forum_category_id" = 8"#));
    assert!(sql[2].contains(r#""forum_category"."deleted_at" IS NULL"#));
}

#[tokio::test]
async fn category_lookup_failures_are_not_mistaken_for_missing_categories() {
    let script = Script::default().no_rows();
    script
        .assert_failures_surface(ErrorType::PageCategory, async |ctx| {
            let slug = Reference::from("fragment");
            resolve_category_reference(ctx, 1, Resource::Page, &slug).await
        })
        .await;
    for (resource, expected) in [
        (Resource::Page, ErrorType::PageCategory),
        (Resource::ForumCategory, ErrorType::ForumCategory),
    ] {
        script
            .assert_failures_surface(expected, async |ctx| {
                resolve_category_slug(ctx, 1, resource, &Reference::Id(8)).await
            })
            .await;
    }
}
