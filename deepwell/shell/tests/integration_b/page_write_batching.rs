/*
 * tests/integration_b/page_write_batching.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::common::{self, TestRunner};
use deepwell::constants::ADMIN_USER_ID;
use deepwell::error::{ErrorType, Result, exn_any_error};
use deepwell::models::page_parent::{self, Entity as PageParent};
use deepwell::services::page::{
    CreatePage, DeletePage, DeletePageOutput, PageService,
    collect_active_fragment_children,
};
use deepwell::services::page_hold::{CreatePageHoldInput, PageHoldService};
use deepwell::services::page_part::{
    CreatePagePartInput, PagePartListOutput, PagePartService,
};
use deepwell::services::parent::{ParentDescription, ParentService};
use deepwell::services::{RequestContext, ServiceContext, SiteService};
use deepwell::types::Reference;
use ftml::layout::Layout;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set,
};

const SITE_SLUG: &str = "scpaiueouiuiuiui";

async fn setup() -> (TestRunner, i64) {
    let mut runner = TestRunner::setup().await;
    let site_id = SiteService::get(runner.context(), Reference::from(SITE_SLUG))
        .await
        .expect("site should exist")
        .site_id;
    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: None,
    });
    (runner, site_id)
}

async fn create_page(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    slug: &str,
    wikitext: &str,
) -> i64 {
    PageService::create(
        ctx,
        CreatePage {
            site_id,
            wikitext: wikitext.to_owned(),
            title: format!("Title of {slug}"),
            alt_title: None,
            secondary_title: None,
            tags: Vec::new(),
            slug: slug.to_owned(),
            layout: Some(Layout::Wikidot),
            revision_comments: String::new(),
            user_id: ADMIN_USER_ID,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("page should be created")
    .page_id
}

async fn delete_page(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
    delete_fragments: Option<bool>,
) -> Result<DeletePageOutput> {
    let page = PageService::get(ctx, site_id, Reference::Id(page_id)).await?;
    PageService::delete_with_fragment_override(
        ctx,
        DeletePage {
            site_id,
            page: Reference::Id(page_id),
            last_revision_id: page
                .latest_revision_id
                .expect("page should have a revision"),
            revision_comments: String::new(),
            user_id: ADMIN_USER_ID,
            ip_address: common::IP_ADDRESS,
            deletion_message: None,
        },
        delete_fragments,
    )
    .await
}

async fn add_parent(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    parent_id: i64,
    child_id: i64,
) {
    ParentService::create(
        ctx,
        ParentDescription {
            site_id,
            parent: Reference::Id(parent_id),
            child: Reference::Id(child_id),
        },
    )
    .await
    .expect("parent should be added");
}

fn part_positions(output: &PagePartListOutput) -> Vec<(i32, i64)> {
    output
        .parts
        .iter()
        .map(|part| (part.part_index, part.page_part_id))
        .collect()
}

#[tokio::test]
async fn part_indices_stay_contiguous_through_reorders_and_deletes() {
    let (runner, site_id) = setup().await;
    let ctx = runner.context();
    let page_id = create_page(ctx, site_id, "batched-parts", "Parts").await;
    let page = || Reference::Id(page_id);

    let mut ids = Vec::new();
    for number in 0..6 {
        let part = PagePartService::create(
            ctx,
            site_id,
            CreatePagePartInput {
                page: page(),
                part_slug: None,
                title: format!("Part {number}"),
                wikitext: format!("Body {number}"),
            },
        )
        .await
        .expect("part should be created");
        ids.push(part.page_part_id);
    }

    let [a, b, c, d, e, f] = ids[..] else {
        panic!("six parts should exist");
    };
    let reordered = PagePartService::reorder(ctx, site_id, page(), &[b, a, f, e, d, c])
        .await
        .expect("parts that trade places should be reordered");
    assert_eq!(
        part_positions(&reordered),
        [(0, b), (1, a), (2, f), (3, e), (4, d), (5, c)],
    );

    for (deleted, remaining) in [
        (b, vec![(0, a), (1, f), (2, e), (3, d), (4, c)]),
        (e, vec![(0, a), (1, f), (2, d), (3, c)]),
        (c, vec![(0, a), (1, f), (2, d)]),
        (f, vec![(0, a), (1, d)]),
    ] {
        PagePartService::delete(ctx, site_id, page(), deleted)
            .await
            .expect("part should be deleted");
        let parts = PagePartService::list(ctx, site_id, page())
            .await
            .expect("parts should be listed");
        assert_eq!(part_positions(&parts), remaining);
    }
    let error = PagePartService::delete(ctx, site_id, page(), f)
        .await
        .expect_err("a deleted part cannot be deleted again");
    assert_eq!(error.error_type, ErrorType::PagePartNotFound);
    runner.teardown().await;
}

#[tokio::test]
async fn cycle_checks_follow_live_ancestors_only() {
    let (runner, site_id) = setup().await;
    let ctx = runner.context();
    let mut chain = Vec::new();
    for depth in 0..5 {
        let page_id =
            create_page(ctx, site_id, &format!("batched-chain-{depth}"), "Chain").await;
        if let Some(&parent_id) = chain.last() {
            add_parent(ctx, site_id, parent_id, page_id).await;
        }
        chain.push(page_id);
    }

    let cyclic = |parent: usize, child: usize| {
        ParentService::check_cycle(ctx, chain[parent], chain[child])
    };
    for parent in 0..chain.len() {
        for child in 0..chain.len() {
            assert_eq!(cyclic(parent, child).await.unwrap(), child <= parent);
        }
    }

    // The edges of a deleted page stay, but a cycle cannot run through it.
    delete_page(ctx, site_id, chain[2], None)
        .await
        .expect("page should be deleted");
    let edges = PageParent::find()
        .filter(page_parent::Column::ParentPageId.is_in(chain.iter().copied()))
        .count(ctx.transaction())
        .await
        .expect("parent edges should be counted");
    assert_eq!(edges, 4);
    assert!(!cyclic(4, 0).await.unwrap());
    assert!(!cyclic(4, 2).await.unwrap());
    assert!(cyclic(4, 3).await.unwrap());
    assert!(cyclic(2, 2).await.unwrap());
    runner.teardown().await;
}

#[tokio::test]
async fn a_fragment_cascade_deletes_every_level_or_nothing() {
    let (runner, site_id) = setup().await;
    let ctx = runner.context();
    let root = create_page(ctx, site_id, "batched-root", "Root").await;
    let first = create_page(ctx, site_id, "fragment:batched-first", "First").await;
    let second = create_page(ctx, site_id, "fragment:batched-second", "Second").await;
    let nested = create_page(ctx, site_id, "fragment:batched-nested", "Nested").await;
    let ordinary = create_page(ctx, site_id, "batched-ordinary", "Ordinary").await;
    for (parent, child) in [
        (root, first),
        (root, second),
        (root, ordinary),
        (first, nested),
        (second, nested),
    ] {
        add_parent(ctx, site_id, parent, child).await;
    }

    let mut collected = collect_active_fragment_children(ctx, site_id, root)
        .await
        .expect("fragments should be collected")
        .into_iter()
        .map(|page| page.page_id)
        .collect::<Vec<_>>();
    collected.sort_unstable();
    assert_eq!(collected, [first, second, nested]);

    PageHoldService::create(
        ctx,
        site_id,
        ADMIN_USER_ID,
        Reference::Id(nested),
        CreatePageHoldInput {
            page: Reference::Id(nested),
            reason: "review".to_owned(),
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("fragment should be held");
    let error = delete_page(ctx, site_id, root, Some(true))
        .await
        .expect_err("a held fragment should stop the cascade");
    assert!(exn_any_error(&error, |error| matches!(
        error.error_type,
        ErrorType::PageHoldActive { .. }
    )));
    PageHoldService::lift(
        ctx,
        site_id,
        ADMIN_USER_ID,
        Reference::Id(nested),
        common::IP_ADDRESS,
    )
    .await
    .expect("hold should be lifted");

    let mut deleted = delete_page(ctx, site_id, root, Some(true))
        .await
        .expect("page should be deleted with its fragments")
        .deleted_fragment_page_ids;
    deleted.sort_unstable();
    assert_eq!(deleted, [first, second, nested]);
    for page_id in [root, first, second, nested] {
        let page = PageService::get_optional(ctx, site_id, Reference::Id(page_id))
            .await
            .expect("page lookup should succeed");
        assert!(page.is_none(), "page ID {page_id} should be deleted");
    }
    PageService::get(ctx, site_id, Reference::Id(ordinary))
        .await
        .expect("an ordinary child should stay");
    runner.teardown().await;
}

#[tokio::test]
async fn fragments_are_collected_through_fragments_only() {
    let (runner, site_id) = setup().await;
    let ctx = runner.context();
    let root = create_page(ctx, site_id, "levels-root", "Root").await;
    let last = create_page(ctx, site_id, "fragment:levels-z", "Last").await;
    let first = create_page(ctx, site_id, "fragment:levels-a", "First").await;
    let shared = create_page(ctx, site_id, "fragment:levels-m", "Shared").await;
    let deep = create_page(ctx, site_id, "fragment:levels-b", "Deep").await;
    let deleted = create_page(ctx, site_id, "fragment:levels-c", "Deleted").await;
    let orphan = create_page(ctx, site_id, "fragment:levels-d", "Orphan").await;
    let ordinary = create_page(ctx, site_id, "levels-ordinary", "Ordinary").await;
    let hidden = create_page(ctx, site_id, "fragment:levels-e", "Hidden").await;
    for (parent, child) in [
        (root, last),
        (root, first),
        (root, deleted),
        (root, ordinary),
        (last, shared),
        (first, shared),
        (shared, deep),
        (deleted, orphan),
        (ordinary, hidden),
    ] {
        add_parent(ctx, site_id, parent, child).await;
    }
    delete_page(ctx, site_id, deleted, None)
        .await
        .expect("fragment should be deleted");
    // Parenting refuses cycles, so this one is written directly.
    page_parent::ActiveModel {
        parent_page_id: Set(deep),
        child_page_id: Set(shared),
        ..Default::default()
    }
    .insert(ctx.transaction())
    .await
    .expect("cycle should be stored");

    let collected = async |page_id: i64| {
        collect_active_fragment_children(ctx, site_id, page_id)
            .await
            .expect("fragments should be collected")
            .into_iter()
            .map(|page| page.page_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(collected(root).await, [first, deep, shared, last]);
    assert_eq!(collected(ordinary).await, [hidden]);
    assert!(collected(hidden).await.is_empty());
    runner.teardown().await;
}
