/*
 * services/page_meta_tag/service/write_tests.rs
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
use crate::services::context::test_database::{TestDatabase, row};
use sea_orm::Value;

const STORED: &str = "FROM \"page_meta_tag\"";
const INSERT: &str = "INSERT INTO \"page_meta_tag\"";
const DELETE: &str = "DELETE FROM \"page_meta_tag\"";
const SITE_SCOPE: &str = "\"page_id\" IS NULL";
const PAGE_SCOPE: &str = "\"page_id\" = 10";

fn stored_tag() -> page_meta_tag::Model {
    page_meta_tag::Model {
        page_meta_tag_id: 1,
        site_id: 1,
        page_id: Some(10),
        name: "robots".to_owned(),
        content: "noindex".to_owned(),
        all_pages: false,
    }
}

fn page_tag() -> SetPageMetaTag {
    SetPageMetaTag {
        site_id: 1,
        page_id: 10,
        name: "robots".to_owned(),
        content: "noindex".to_owned(),
        all_pages: false,
    }
}

fn page_tag_name() -> DeletePageMetaTag {
    DeletePageMetaTag {
        site_id: 1,
        page_id: 10,
        name: "robots".to_owned(),
        all_pages: false,
    }
}

fn scope_with(tags: i64) -> TestDatabase {
    TestDatabase::new()
        .rows("COUNT(*)", [row([("num_items", Value::from(tags))])])
        .rows(INSERT, [stored_tag()])
}

fn invalidates_site(ctx: &ServiceContext<'_>) -> bool {
    ctx.drain_post_commit_actions()
        .unwrap()
        .invalidates_public_content(1)
}

#[tokio::test]
async fn a_new_tag_is_stored_in_its_scope_and_invalidates_the_site() {
    let runtime = scope_with(MAX_META_TAGS_PER_SCOPE as i64 - 1).start().await;
    let ctx = runtime.ctx();
    PageMetaTagService::set(&ctx, page_tag()).await.unwrap();
    assert!(invalidates_site(&ctx));
    assert_eq!(runtime.count([STORED, PAGE_SCOPE]), 2);
    assert_eq!(runtime.count([INSERT, "'robots'", "'noindex'", "FALSE"]), 1);

    PageMetaTagService::set_site_tag(&ctx, 1, "author".to_owned(), "Roe".to_owned())
        .await
        .unwrap();
    assert!(invalidates_site(&ctx));
    assert_eq!(runtime.count([STORED, SITE_SCOPE]), 2);
    assert_eq!(
        runtime.count([INSERT, "NULL", "'author'", "'Roe'", "TRUE"]),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageMetaTagService::set(ctx, page_tag()).await
        })
        .await;
    assert_eq!(failed, 3);
}

#[tokio::test]
async fn storing_a_pair_that_is_already_there_changes_nothing() {
    let runtime = TestDatabase::new()
        .rows([STORED, "\"content\" = 'noindex'"], [stored_tag()])
        .start()
        .await;
    let ctx = runtime.ctx();
    PageMetaTagService::set(&ctx, page_tag()).await.unwrap();
    assert_eq!(runtime.count(INSERT), 0);
    assert!(!invalidates_site(&ctx));
}

#[tokio::test]
async fn a_full_scope_takes_no_further_tag() {
    let runtime = scope_with(MAX_META_TAGS_PER_SCOPE as i64).start().await;
    let ctx = runtime.ctx();
    let error = PageMetaTagService::set(&ctx, page_tag()).await.unwrap_err();
    assert_eq!(error.error_type, ErrorType::Page);
    assert!(format!("{error:?}").contains("reached its safe bound"));
    assert_eq!(runtime.count(INSERT), 0);
    assert!(!invalidates_site(&ctx));
}

#[tokio::test]
async fn deleting_invalidates_the_site_only_when_a_tag_was_there() {
    for deleted in [1, 0] {
        let runtime = TestDatabase::new().affects(DELETE, deleted).start().await;
        let ctx = runtime.ctx();

        PageMetaTagService::delete(&ctx, page_tag_name())
            .await
            .unwrap();
        assert_eq!(invalidates_site(&ctx), deleted > 0);
        assert_eq!(runtime.count([DELETE, PAGE_SCOPE, "'robots'"]), 1);

        PageMetaTagService::delete_pair(&ctx, page_tag())
            .await
            .unwrap();
        assert_eq!(invalidates_site(&ctx), deleted > 0);
        assert_eq!(
            runtime.count([DELETE, PAGE_SCOPE, "'robots'", "\"content\" = 'noindex'"]),
            1,
        );

        PageMetaTagService::delete_site_tag(&ctx, 1, "author".to_owned())
            .await
            .unwrap();
        assert_eq!(invalidates_site(&ctx), deleted > 0);
        assert_eq!(runtime.count([DELETE, SITE_SCOPE, "'author'"]), 1);
    }
}

#[tokio::test]
async fn a_failed_delete_is_reported() {
    let runtime = TestDatabase::new().affects(DELETE, 1).start().await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageMetaTagService::delete(ctx, page_tag_name()).await?;
            PageMetaTagService::delete_pair(ctx, page_tag()).await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn malformed_names_and_contents_reach_no_query() {
    let runtime = TestDatabase::new().start().await;
    let ctx = runtime.ctx();
    let bad_name = || SetPageMetaTag {
        name: "bad name".to_owned(),
        ..page_tag()
    };
    let bad_content = || SetPageMetaTag {
        content: "x".repeat(MAX_META_TAG_CONTENT_CHARS + 1),
        ..page_tag()
    };
    for result in [
        PageMetaTagService::set(&ctx, bad_name()).await,
        PageMetaTagService::set(&ctx, bad_content()).await,
        PageMetaTagService::delete_pair(&ctx, bad_name()).await,
        PageMetaTagService::delete_pair(&ctx, bad_content()).await,
        PageMetaTagService::delete_site_tag(&ctx, 1, "bad name".to_owned()).await,
    ] {
        assert_eq!(result.unwrap_err().error_type, ErrorType::BadRequest);
    }
    assert_eq!(runtime.statements(), ["BEGIN"]);
}
