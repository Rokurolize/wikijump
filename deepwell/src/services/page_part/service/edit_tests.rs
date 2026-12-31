/*
 * services/page_part/service/edit_tests.rs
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
use crate::services::context::test_database::TestDatabase;
use crate::services::context::test_state::sample_page;

const PAGE: Reference<'static> = Reference::Id(10);

fn part(
    page_part_id: i64,
    part_index: i32,
    slug: Option<&str>,
    title: &str,
) -> PagePartModel {
    PagePartModel {
        page_part_id,
        page_id: 10,
        part_index,
        part_slug: slug.map(str::to_owned),
        title: title.to_owned(),
        wikitext: format!("Body {part_index}"),
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
    }
}

fn two_parts() -> TestDatabase {
    TestDatabase::new()
        .rows("FROM \"page\"", [sample_page()])
        .rows(
            "FROM \"page_part\"",
            [part(1, 0, Some("one"), "One"), part(2, 1, None, "Two")],
        )
        .rows("INSERT INTO \"page_part\"", [part(3, 2, None, "Three")])
        .rows(
            "UPDATE \"page_part\"",
            [part(2, 1, Some("second"), "Second")],
        )
}

fn changes(page_part_id: i64) -> UpdatePagePartInput<'static> {
    UpdatePagePartInput {
        page: PAGE,
        page_part_id,
        part_slug: None,
        title: None,
        wikitext: None,
    }
}

#[tokio::test]
async fn a_part_is_found_by_index_or_slug_with_its_neighbours() {
    let runtime = two_parts().start().await;
    let ctx = runtime.ctx();
    let by_index = PagePartSelector::Index(1);
    let second = PagePartService::get(&ctx, 1, PAGE, &by_index)
        .await
        .unwrap();
    assert_eq!((second.page_part_id, second.total_parts), (2, 2));
    assert_eq!(second.wikitext, "Body 1");
    assert_eq!(second.previous_part_index, Some(0));
    assert_eq!(second.next_part_index, None);

    let by_slug = PagePartSelector::Slug("One".to_owned());
    let first = PagePartService::get(&ctx, 1, PAGE, &by_slug).await.unwrap();
    assert_eq!((first.page_part_id, first.next_part_index), (1, Some(1)));

    for selector in [
        PagePartSelector::Index(2),
        PagePartSelector::Slug("three".to_owned()),
        PagePartSelector::Slug("  ".to_owned()),
    ] {
        let error = PagePartService::get(&ctx, 1, PAGE, &selector)
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::PagePartNotFound);
    }

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PagePartService::get(ctx, 1, PAGE, &by_index).await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn a_new_part_goes_last_and_cannot_take_a_used_slug() {
    let runtime = two_parts().start().await;
    let input = |slug: &str| CreatePagePartInput {
        page: PAGE,
        part_slug: Some(slug.to_owned()),
        title: " Three ".to_owned(),
        wikitext: "Body 2".to_owned(),
    };
    let error = PagePartService::create(&runtime.ctx(), 1, input("ONE"))
        .await
        .unwrap_err();
    assert_eq!(error.error_type, ErrorType::PagePartExists);
    assert_eq!(runtime.count("INSERT INTO"), 0);

    let created = PagePartService::create(&runtime.ctx(), 1, input("Part Three"))
        .await
        .unwrap();
    assert_eq!((created.part_index, created.total_parts), (2, 3));
    assert_eq!(
        runtime.count(["INSERT INTO \"page_part\"", "'part-three'", "'Three'"]),
        1,
    );
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PagePartService::create(ctx, 1, input("three")).await
        })
        .await;
    assert_eq!(failed, 3);
}

#[tokio::test]
async fn an_update_writes_every_given_field() {
    let runtime = two_parts().start().await;
    let input = || UpdatePagePartInput {
        part_slug: Some(Some(" Second ".to_owned())),
        title: Some(" Second ".to_owned()),
        wikitext: Some("New body".to_owned()),
        ..changes(2)
    };
    let updated = PagePartService::update(&runtime.ctx(), 1, input())
        .await
        .unwrap();
    assert_eq!(updated.part_slug.as_deref(), Some("second"));
    assert_eq!((updated.part_index, updated.total_parts), (1, 2));
    assert_eq!(
        runtime.count([
            "UPDATE \"page_part\"",
            "\"part_slug\" = 'second'",
            "\"title\" = 'Second'",
            "\"wikitext\" = 'New body'",
            "\"page_part_id\" = 2",
        ]),
        1,
    );
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PagePartService::update(ctx, 1, input()).await
        })
        .await;
    assert_eq!(failed, 3);
}

#[tokio::test]
async fn an_update_leaves_missing_fields_alone_and_can_clear_the_slug() {
    let runtime = two_parts().start().await;
    PagePartService::update(&runtime.ctx(), 1, changes(1))
        .await
        .unwrap();
    assert_eq!(
        runtime.count(["UPDATE \"page_part\"", "\"updated_at\" = '"]),
        1
    );
    for column in ["part_slug", "title", "wikitext"] {
        let assignment = format!("\"{column}\" =");
        assert_eq!(
            runtime.count(["UPDATE \"page_part\"", assignment.as_str()]),
            0
        );
    }

    let cleared = UpdatePagePartInput {
        part_slug: Some(None),
        ..changes(1)
    };
    PagePartService::update(&runtime.ctx(), 1, cleared)
        .await
        .unwrap();
    assert_eq!(
        runtime.count(["UPDATE \"page_part\"", "\"part_slug\" = NULL"]),
        1
    );
}

#[tokio::test]
async fn an_update_may_keep_its_own_slug_but_not_take_another_parts() {
    let runtime = two_parts().start().await;
    let slug = |page_part_id, slug: &str| UpdatePagePartInput {
        part_slug: Some(Some(slug.to_owned())),
        ..changes(page_part_id)
    };
    for (input, expected) in [
        (slug(2, "one"), ErrorType::PagePartExists),
        (slug(2, "cat:part"), ErrorType::BadRequest),
        (slug(9, "nine"), ErrorType::PagePartNotFound),
    ] {
        let error = PagePartService::update(&runtime.ctx(), 1, input)
            .await
            .unwrap_err();
        assert_eq!(error.error_type, expected);
    }
    assert_eq!(runtime.count("UPDATE \"page_part\""), 0);

    PagePartService::update(&runtime.ctx(), 1, slug(1, "one"))
        .await
        .unwrap();
    assert_eq!(runtime.count("UPDATE \"page_part\""), 1);
}
