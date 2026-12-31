/*
 * services/category/service/lookup_tests.rs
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
use crate::error::exn_any_error;
use crate::services::context::test_database::TestDatabase;
use crate::services::context::test_state::sample_category;
use crate::services::view::{CategoryRedirectPolicy, RedirectPolicy};

const BY_ID: [&str; 2] = ["FROM \"page_category\"", "\"category_id\" = 5"];

#[tokio::test]
async fn an_existing_category_is_returned_without_creating_one() {
    let runtime = TestDatabase::new()
        .rows("FROM \"page_category\"", [sample_category("scp")])
        .start()
        .await;
    let category = CategoryService::get_or_create(&runtime.ctx(), 1, "scp")
        .await
        .unwrap();
    assert_eq!(category, sample_category("scp"));
    assert_eq!(runtime.count("INSERT INTO"), 0);
}

#[tokio::test]
async fn a_missing_category_is_created_and_cached_categories_are_dropped() {
    let runtime = TestDatabase::new()
        .rows(BY_ID, [sample_category("scp")])
        .rows("INSERT INTO \"page_category\"", [sample_category("tale")])
        .start()
        .await;
    let ctx = runtime.ctx();
    for _ in 0..2 {
        let category = CategoryService::get(&ctx, 1, Reference::Id(5)).await;
        assert_eq!(category.unwrap().slug, "scp");
    }
    assert_eq!(runtime.count(BY_ID), 1);

    let created = CategoryService::get_or_create(&ctx, 1, "tale")
        .await
        .unwrap();
    assert_eq!(created.slug, "tale");
    assert_eq!(
        runtime.count(["INSERT INTO \"page_category\"", "VALUES (1, 'tale')"]),
        1,
    );
    CategoryService::get(&ctx, 1, Reference::Id(5))
        .await
        .unwrap();
    assert_eq!(runtime.count(BY_ID), 2);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            CategoryService::get_or_create(ctx, 1, "tale").await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn a_category_can_be_locked_by_slug() {
    let runtime = TestDatabase::new()
        .rows("\"slug\" = 'scp'", [sample_category("scp")])
        .start()
        .await;
    let ctx = runtime.ctx();
    let locked = CategoryService::get_for_update(&ctx, 1, Reference::from("scp"))
        .await
        .unwrap();
    assert_eq!(locked.category_id, 5);
    assert_eq!(runtime.count(["\"slug\" = 'scp'", "FOR UPDATE"]), 1);

    let missing = CategoryService::get_for_update(&ctx, 1, Reference::Id(6))
        .await
        .unwrap_err();
    assert_eq!(missing.error_type, ErrorType::PageCategoryNotFound);
}

#[tokio::test]
async fn categories_are_listed_in_slug_order() {
    let runtime = TestDatabase::new()
        .rows(
            "FROM \"page_category\"",
            [sample_category("scp"), sample_category("tale")],
        )
        .start()
        .await;
    let categories = CategoryService::get_all(&runtime.ctx(), 1).await.unwrap();
    let slugs: Vec<_> = categories.iter().map(|category| &category.slug).collect();
    assert_eq!(slugs, ["scp", "tale"]);
    assert_eq!(
        runtime.count(["\"site_id\" = 1", "ORDER BY \"page_category\".\"slug\" ASC"]),
        1,
    );
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            CategoryService::get_all(ctx, 1).await
        })
        .await;
    assert_eq!(failed, 1);
}

#[tokio::test]
async fn active_categories_are_those_with_a_live_page_on_the_site() {
    let runtime = TestDatabase::new()
        .rows("FROM \"page_category\"", [sample_category("scp")])
        .start()
        .await;
    let categories = CategoryService::get_all_active(&runtime.ctx(), 1)
        .await
        .unwrap();
    assert_eq!(categories, [sample_category("scp")]);
    assert_eq!(
        runtime.count([
            "SELECT \"page_category_id\" FROM \"page\" WHERE \"site_id\" = 1",
            "COALESCE(\"deleted_at\") IS NULL",
        ]),
        1,
    );
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            CategoryService::get_all_active(ctx, 1).await
        })
        .await;
    assert_eq!(failed, 1);
}

async fn restrict_offsite_redirects(
    ctx: &ServiceContext<'_>,
    category_id: i64,
) -> Result<PageCategoryModel> {
    let policy = CategoryRedirectPolicy {
        policy: RedirectPolicy::RestrictOffsite,
        redirect_allowed_role_ids: vec![3, 4],
        offsite_redirect_allowed_role_ids: vec![7],
        require_redirect_confirmation: true,
    };
    CategoryService::set_redirect_policy(ctx, 1, Reference::Id(category_id), policy).await
}

#[tokio::test]
async fn setting_a_redirect_policy_stores_it_and_drops_the_cached_category() {
    let stored = PageCategoryModel {
        redirect_policy: "restrict_offsite".to_owned(),
        ..sample_category("scp")
    };
    let runtime = TestDatabase::new()
        .rows(BY_ID, [sample_category("scp")])
        .rows("UPDATE \"page_category\"", [stored.clone()])
        .start()
        .await;
    let ctx = runtime.ctx();
    assert_eq!(restrict_offsite_redirects(&ctx, 5).await.unwrap(), stored);
    for assignment in [
        "\"redirect_policy\" = 'restrict_offsite'",
        "\"redirect_allowed_role_ids\" = ARRAY [3,4]",
        "\"offsite_redirect_allowed_role_ids\" = ARRAY [7]",
        "\"require_redirect_confirmation\" = TRUE",
    ] {
        assert_eq!(
            runtime.count(["UPDATE \"page_category\"", assignment]),
            1,
            "{assignment}",
        );
    }
    let reads = runtime.count(["SELECT", BY_ID[0]]);
    CategoryService::get(&ctx, 1, Reference::Id(5))
        .await
        .unwrap();
    assert_eq!(runtime.count(["SELECT", BY_ID[0]]), reads + 1);

    let missing = restrict_offsite_redirects(&ctx, 6).await.unwrap_err();
    assert!(exn_any_error(&missing, |error| {
        error.error_type == ErrorType::PageCategoryNotFound
    }));
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            restrict_offsite_redirects(ctx, 5).await
        })
        .await;
    assert_eq!(failed, 2);
}
