/*
 * tests/integration_a/link.rs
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

use crate::common;

use crate::common::TestRunner;
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::models::alias;
use deepwell::models::forum_category;
use deepwell::models::forum_group;
use deepwell::models::forum_thread;
use deepwell::models::forum_thread_backlink::{self, Entity as ForumThreadBacklink};
use deepwell::models::page::{self, Entity as PageTable};
use deepwell::services::alias::{AliasService, CreateAlias};
use deepwell::services::{LinkService, RequestContext};
use deepwell::types::{AliasType, ConnectionType, Reference};
use ftml::data::{Backlinks, PageRef};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Set,
};
use serde_json::json;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_n() -> u64 {
    FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed)
}

fn set_page_actor(runner: &mut TestRunner, site_id: i64, page: Reference<'static>) {
    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: Some(page),
    });
}

async fn test_site_id(runner: &TestRunner) -> i64 {
    run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site
        .site_id
}

async fn create_page(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    wikitext: &str,
) -> page::Model {
    create_page_with_layout(runner, site_id, slug, wikitext, "wikidot").await
}

async fn create_page_with_layout(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    wikitext: &str,
    layout: &str,
) -> page::Model {
    set_page_actor(
        runner,
        site_id,
        Reference::Slug(Cow::Owned(slug.to_owned())),
    );
    let output = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": wikitext,
            "title": slug,
            "alt_title": null,
            "slug": slug,
            "layout": layout,
            "revision_comments": "create link resolver fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(
        output.parser_errors.is_empty(),
        "unexpected parser errors: {:?}",
        output.parser_errors,
    );

    PageTable::find_by_id(output.page_id)
        .one(runner.context().transaction())
        .await
        .expect("page lookup should succeed")
        .expect("created page should exist")
}

#[tokio::test]
async fn repeated_explicit_site_includes_keep_count_and_timestamps() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id = test_site_id(&runner).await;
    let target_slug = format!("fixture-link-batch-{n}-target");
    let consumer_slug = format!("fixture-link-batch-{n}-consumer");
    let target = create_page(&mut runner, site_id, &target_slug, "Batch target").await;
    let source = format!("[[include :test:{target_slug}]]\n").repeat(176);
    let consumer = create_page(&mut runner, site_id, &consumer_slug, &source).await;

    let before = LinkService::get_from(runner.context(), consumer.page_id)
        .await
        .expect("outgoing links should load");
    assert_eq!(before.present.len(), 1);
    let connection = &before.present[0];
    assert_eq!(connection.to_page_id, target.page_id);
    assert_eq!(connection.connection_type, ConnectionType::IncludeMessy);
    assert_eq!(connection.count, 176);

    run_endpoint!(
        runner,
        page_rerender,
        json!({
            "site_id": site_id,
            "category_id": consumer.page_category_id,
            "page_id": consumer.page_id,
        }),
    );
    let after = LinkService::get_from(runner.context(), consumer.page_id)
        .await
        .expect("outgoing links should load after rerender");
    assert_eq!(after.present[0].count, 176);
    assert_eq!(after.present[0].created_at, connection.created_at);
    assert_eq!(after.present[0].updated_at, connection.updated_at);
}

#[tokio::test]
async fn explicit_site_resolution_preserves_alias_and_missing_semantics() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id = test_site_id(&runner).await;
    let target_slug = format!("fixture-link-semantics-{n}-target");
    let consumer_slug = format!("fixture-link-semantics-{n}-consumer");
    let alias_slug = format!("fixture-link-alias-{n}");
    let dangling_slug = format!("fixture-link-dangling-{n}");
    let missing_site_slug = format!("fixture-link-missing-site-{n}");
    let missing_page_slug = format!("fixture-link-missing-page-{n}");
    let target = create_page(&mut runner, site_id, &target_slug, "Semantic target").await;

    AliasService::create(
        runner.context(),
        CreateAlias {
            slug: alias_slug.clone(),
            alias_type: AliasType::Site,
            target_id: site_id,
            created_by: SYSTEM_USER_ID,
            bypass_filter: true,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("site alias should be created");
    alias::ActiveModel {
        alias_type: Set(AliasType::Site),
        created_by: Set(SYSTEM_USER_ID),
        target_id: Set(i64::MAX - i64::try_from(n).unwrap()),
        slug: Set(dangling_slug.clone()),
        ..Default::default()
    }
    .insert(runner.context().transaction())
    .await
    .expect("dangling alias fixture should be inserted");

    let source = format!(
        concat!(
            "[[include {target_slug}]]\n",
            "[[include :test:{target_slug}]]\n",
            "[[include :{alias_slug}:{target_slug}]]\n",
            "[[include :{alias_slug}:{target_slug}]]\n",
            "[[include :test:{missing_page_slug}]]\n",
            "[[include :{missing_site_slug}:{target_slug}]]\n",
            "[[include :{dangling_slug}:{target_slug}]]\n",
            "[[[{target_slug}|current link]]]\n",
            "[[[:test:{target_slug}|explicit link]]]\n"
        ),
        target_slug = target_slug,
        alias_slug = alias_slug,
        missing_page_slug = missing_page_slug,
        missing_site_slug = missing_site_slug,
        dangling_slug = dangling_slug,
    );
    let consumer = create_page(&mut runner, site_id, &consumer_slug, &source).await;
    let links = LinkService::get_from(runner.context(), consumer.page_id)
        .await
        .expect("outgoing links should load");

    let present = links
        .present
        .iter()
        .map(|connection| {
            (
                (connection.to_page_id, connection.connection_type),
                connection.count,
            )
        })
        .collect::<HashMap<_, _>>();
    assert_eq!(
        present,
        HashMap::from([
            ((target.page_id, ConnectionType::IncludeMessy), 4),
            ((target.page_id, ConnectionType::Link), 1),
        ]),
    );

    let missing = links
        .absent
        .iter()
        .map(|connection| {
            (
                (
                    connection.to_site_id,
                    connection.to_page_slug.clone(),
                    connection.connection_type,
                ),
                connection.count,
            )
        })
        .collect::<HashMap<_, _>>();
    assert_eq!(
        missing,
        HashMap::from([
            (
                (site_id, missing_page_slug, ConnectionType::IncludeMessy),
                1,
            ),
            (
                (site_id, format!("test:{target_slug}"), ConnectionType::Link,),
                1,
            ),
            (
                (
                    site_id,
                    format!(
                        "\u{1f}wikijump-cross-site\u{1f}{missing_site_slug}\u{1f}{target_slug}"
                    ),
                    ConnectionType::IncludeMessy,
                ),
                1,
            ),
            (
                (
                    site_id,
                    format!(
                        "\u{1f}wikijump-cross-site\u{1f}{dangling_slug}\u{1f}{target_slug}"
                    ),
                    ConnectionType::IncludeMessy,
                ),
                1,
            ),
        ]),
    );
}

#[tokio::test]
async fn redirect_connections_follow_the_redirect_scanner_and_module_removal() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id = test_site_id(&runner).await;
    let missing_slug = format!("fixture-redirect-connection-{n}-missing");
    let source_slug = format!("fixture-redirect-connection-{n}-source");
    let external_slug = format!("fixture-redirect-connection-{n}-external");

    let external = create_page(
        &mut runner,
        site_id,
        &external_slug,
        &format!(
            "[[module Redirect destination=\"https://example.com/{missing_slug}\"]]"
        ),
    )
    .await;
    let external_links = LinkService::get_from(runner.context(), external.page_id)
        .await
        .expect("external redirect links should load");
    assert!(
        external_links
            .absent
            .iter()
            .all(|connection| connection.connection_type != ConnectionType::Redirect)
            && external_links
                .present
                .iter()
                .all(|connection| connection.connection_type != ConnectionType::Redirect),
        "external redirect destinations must not create page connections",
    );

    let non_wikidot_slug = format!("fixture-redirect-connection-{n}-wikijump-layout");
    let non_wikidot = create_page_with_layout(
        &mut runner,
        site_id,
        &non_wikidot_slug,
        &format!("[[module Redirect destination=\"{missing_slug}\"]]"),
        "wikijump",
    )
    .await;
    let non_wikidot_links = LinkService::get_from(runner.context(), non_wikidot.page_id)
        .await
        .expect("non-Wikidot-layout redirect links should load");
    assert!(
        non_wikidot_links
            .absent
            .iter()
            .all(|connection| connection.connection_type != ConnectionType::Redirect)
            && non_wikidot_links
                .present
                .iter()
                .all(|connection| connection.connection_type != ConnectionType::Redirect),
        "a layout that disables Redirect must not create redirect connections",
    );

    let source = create_page(
        &mut runner,
        site_id,
        &source_slug,
        &format!("[[module Redirect destination=\"{missing_slug}?view=full#history\"]]"),
    )
    .await;
    let links = LinkService::get_from(runner.context(), source.page_id)
        .await
        .expect("redirect links should load");
    assert!(
        links
            .absent
            .iter()
            .any(|connection| connection.to_site_id == site_id
                && connection.to_page_slug == missing_slug
                && connection.connection_type == ConnectionType::Redirect
                && connection.count == 1),
        "missing redirect connection should be recorded",
    );
    assert!(
        links
            .absent
            .iter()
            .all(|connection| connection.connection_type != ConnectionType::Link),
        "a Redirect module must not become a link connection",
    );

    let target =
        create_page(&mut runner, site_id, &missing_slug, "redirect target").await;
    run_endpoint!(
        runner,
        page_rerender,
        json!({
            "site_id": site_id,
            "category_id": source.page_category_id,
            "page_id": source.page_id,
        }),
    );
    let links = LinkService::get_from(runner.context(), source.page_id)
        .await
        .expect("redirect links should load after target creation");
    assert!(
        links.present.iter().any(|connection| {
            connection.to_page_id == target.page_id
                && connection.connection_type == ConnectionType::Redirect
                && connection.count == 1
        }),
        "present redirect connection should be recorded",
    );
    assert!(
        links.absent.iter().all(|connection| {
            !(connection.to_site_id == site_id
                && connection.to_page_slug == missing_slug
                && connection.connection_type == ConnectionType::Redirect)
        }),
        "target creation should remove the missing redirect connection",
    );

    set_page_actor(&mut runner, site_id, Reference::Id(source.page_id));
    let edit_lease = common::acquire_page_edit_lease(
        &runner,
        site_id,
        &json!(source.page_id),
        ADMIN_USER_ID,
    )
    .await;
    run_endpoint!(
        runner,
        page_edit,
        json!({
            "lease": edit_lease,
            "site_id": site_id,
            "page": source.page_id,
            "last_revision_id": source.latest_revision_id,
            "wikitext": "ordinary content without a redirect",
            "revision_comments": "remove redirect module",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let links = LinkService::get_from(runner.context(), source.page_id)
        .await
        .expect("redirect links should load after module removal");
    assert!(
        links
            .absent
            .iter()
            .all(|connection| connection.connection_type != ConnectionType::Redirect)
            && links
                .present
                .iter()
                .all(|connection| connection.connection_type != ConnectionType::Redirect),
        "module removal should delete redirect connections",
    );
}

async fn create_forum_thread_fixture(
    runner: &TestRunner,
    site_id: i64,
    label: &str,
) -> i64 {
    let n = next_n();
    let sort_index = 1_000_000 + i32::try_from(n).expect("fixture counter fits in i32");
    let group = forum_group::ActiveModel {
        site_id: Set(site_id),
        created_by: Set(ADMIN_USER_ID),
        name: Set(format!("fixture-link-group-{label}-{n}")),
        description: Set(String::new()),
        visible: Set(true),
        sort_index: Set(sort_index),
        from_wikidot: Set(false),
        ..Default::default()
    }
    .insert(runner.context().transaction())
    .await
    .expect("forum group fixture should insert");

    let category = forum_category::ActiveModel {
        forum_group_id: Set(group.forum_group_id),
        site_id: Set(site_id),
        created_by: Set(ADMIN_USER_ID),
        name: Set(format!("fixture-link-category-{label}-{n}")),
        description: Set(String::new()),
        sort_index: Set(0),
        from_wikidot: Set(false),
        per_page_discussion: Set(Some(false)),
        ..Default::default()
    }
    .insert(runner.context().transaction())
    .await
    .expect("forum category fixture should insert");

    forum_thread::ActiveModel {
        forum_category_id: Set(category.forum_category_id),
        forum_group_id: Set(category.forum_group_id),
        site_id: Set(site_id),
        page_id: Set(None),
        created_by: Set(ADMIN_USER_ID),
        title: Set(format!("fixture-link-thread-{label}-{n}")),
        description: Set(String::new()),
        from_wikidot: Set(false),
        sticky: Set(false),
        ..Default::default()
    }
    .insert(runner.context().transaction())
    .await
    .expect("forum thread fixture should insert")
    .forum_thread_id
}

fn sorted_debug<T: std::fmt::Debug>(items: impl IntoIterator<Item = T>) -> Vec<String> {
    let mut values = items
        .into_iter()
        .map(|item| format!("{item:?}"))
        .collect::<Vec<_>>();
    values.sort();
    values
}

#[derive(Debug, PartialEq, Eq)]
struct LinkState {
    present: Vec<String>,
    absent: Vec<String>,
    external: Vec<String>,
    missing_files: Vec<String>,
    forum_backlinks: Vec<String>,
}

impl LinkState {
    fn is_empty(&self) -> bool {
        self.present.is_empty()
            && self.absent.is_empty()
            && self.external.is_empty()
            && self.missing_files.is_empty()
            && self.forum_backlinks.is_empty()
    }
}

async fn snapshot_link_state(runner: &TestRunner, page_id: i64) -> LinkState {
    let ctx = runner.context();
    let links = LinkService::get_from(ctx, page_id)
        .await
        .expect("page links should load");
    let missing_files = LinkService::get_missing_files_from(ctx, page_id)
        .await
        .expect("missing files should load");
    let forum_backlinks = ForumThreadBacklink::find()
        .filter(forum_thread_backlink::Column::PageId.eq(page_id))
        .all(ctx.transaction())
        .await
        .expect("forum thread backlinks should load");

    LinkState {
        present: sorted_debug(links.present),
        absent: sorted_debug(links.absent),
        external: sorted_debug(links.external),
        missing_files: sorted_debug(missing_files.files),
        forum_backlinks: sorted_debug(forum_backlinks),
    }
}

async fn install_link_write_traps(runner: &TestRunner, tables: &[&str]) {
    let txn = runner.context().transaction();
    let suffix = next_n();
    let function = format!("link_noop_guard_{suffix}");
    txn.execute_unprepared(&format!(
        "CREATE OR REPLACE FUNCTION {function}() RETURNS trigger LANGUAGE plpgsql AS $$ \
         BEGIN RAISE EXCEPTION 'unexpected link write statement on %', TG_TABLE_NAME; END $$"
    ))
    .await
    .expect("link write trap function should be created");

    for table in tables {
        txn.execute_unprepared(&format!(
            "CREATE TRIGGER {function}_{table} \
             BEFORE INSERT OR UPDATE OR DELETE ON {table} \
             FOR EACH STATEMENT EXECUTE FUNCTION {function}()"
        ))
        .await
        .expect("link write trap trigger should be created");
    }
}

async fn forum_backlink_thread_ids(runner: &TestRunner, page_id: i64) -> Vec<i64> {
    let mut ids = ForumThreadBacklink::find()
        .filter(forum_thread_backlink::Column::PageId.eq(page_id))
        .all(runner.context().transaction())
        .await
        .expect("forum thread backlinks should load")
        .into_iter()
        .map(|row| row.forum_thread_id)
        .collect::<Vec<_>>();
    ids.sort_unstable();
    ids
}

#[tokio::test]
async fn changing_only_external_counts_leaves_present_and_missing_links_untouched() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id = test_site_id(&runner).await;
    let source_slug = format!("fixture-link-partial-{n}");
    let missing_slug = format!("fixture-link-partial-missing-{n}");
    let source = create_page(&mut runner, site_id, &source_slug, "Source").await;
    let mut backlinks = Backlinks {
        internal_links: vec![
            PageRef::page_only(&source_slug),
            PageRef::page_only(&missing_slug),
        ],
        external_links: vec![Cow::Borrowed("https://example.invalid/partial")],
        ..Backlinks::default()
    };
    let ctx = runner.context();
    LinkService::update(ctx, site_id, source.page_id, &backlinks, None)
        .await
        .expect("initial link update should succeed");
    let initial = LinkService::get_from(ctx, source.page_id).await.unwrap();
    assert_eq!(initial.present.len(), 1);
    assert_eq!(initial.absent.len(), 1);
    assert_eq!(initial.external[0].count, 1);
    install_link_write_traps(&runner, &["page_connection", "page_connection_missing"])
        .await;

    backlinks
        .external_links
        .push(backlinks.external_links[0].clone());
    LinkService::update(ctx, site_id, source.page_id, &backlinks, None)
        .await
        .expect("only the external count should change");
    let changed = LinkService::get_from(ctx, source.page_id).await.unwrap();
    assert_eq!(changed.external[0].count, 2);
    backlinks.external_links.clear();
    LinkService::update(ctx, site_id, source.page_id, &backlinks, None)
        .await
        .expect("only the external link should be deleted");
    assert!(
        LinkService::get_from(ctx, source.page_id)
            .await
            .unwrap()
            .external
            .is_empty()
    );
}

#[tokio::test]
async fn unchanged_link_missing_file_and_forum_backlink_updates_perform_no_writes() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id = test_site_id(&runner).await;
    let target_slug = format!("fixture-link-noop-{n}-target");
    let source_slug = format!("fixture-link-noop-{n}-source");
    let empty_slug = format!("fixture-link-noop-{n}-empty");
    let missing_slug = format!("fixture-link-noop-{n}-missing");
    let external_url = format!("https://example.invalid/fixture-link-noop-{n}");
    let file_name = format!("missing-{n}.png");

    let _target =
        create_page(&mut runner, site_id, &target_slug, "No-op link target").await;
    let source =
        create_page(&mut runner, site_id, &source_slug, "No-op link source").await;
    let empty_page =
        create_page(&mut runner, site_id, &empty_slug, "No-op empty source").await;
    let thread_id = create_forum_thread_fixture(&runner, site_id, "noop").await;

    let backlinks = Backlinks {
        included_pages: vec![PageRef::page_only(&target_slug)],
        internal_links: vec![
            PageRef::page_only(&target_slug),
            PageRef::page_only(&target_slug),
            PageRef::page_only(&missing_slug),
        ],
        external_links: vec![Cow::Owned(external_url)],
    };
    let redirect = Some(PageRef::page_only(&missing_slug));
    let missing_files_html =
        format!(r#"<img src="/local--files/{source_slug}/{file_name}">"#);
    let forum_html = format!(r#"<a href="/forum/t-{thread_id}/fixture">thread</a>"#);

    {
        let ctx = runner.context();
        LinkService::update(ctx, site_id, source.page_id, &backlinks, redirect.clone())
            .await
            .expect("initial link update should succeed");
        LinkService::update_missing_files(
            ctx,
            site_id,
            source.page_id,
            &source_slug,
            &missing_files_html,
        )
        .await
        .expect("initial missing-file update should succeed");
        LinkService::update_forum_thread_backlinks(
            ctx,
            site_id,
            source.page_id,
            &forum_html,
            &Backlinks::default(),
        )
        .await
        .expect("initial forum backlink update should succeed");
    }

    let source_before = snapshot_link_state(&runner, source.page_id).await;
    assert!(!source_before.is_empty());
    let empty_before = snapshot_link_state(&runner, empty_page.page_id).await;
    assert!(empty_before.is_empty());

    install_link_write_traps(
        &runner,
        &[
            "page_connection",
            "page_connection_missing",
            "page_link",
            "page_file_missing",
            "forum_thread_backlink",
        ],
    )
    .await;

    {
        let ctx = runner.context();
        LinkService::update(ctx, site_id, source.page_id, &backlinks, redirect)
            .await
            .expect("unchanged link update should succeed without writing");
        LinkService::update_missing_files(
            ctx,
            site_id,
            source.page_id,
            &source_slug,
            &missing_files_html,
        )
        .await
        .expect("unchanged missing-file update should succeed without writing");
        LinkService::update_forum_thread_backlinks(
            ctx,
            site_id,
            source.page_id,
            &forum_html,
            &Backlinks::default(),
        )
        .await
        .expect("unchanged forum backlink update should succeed without writing");

        LinkService::update(
            ctx,
            site_id,
            empty_page.page_id,
            &Backlinks::default(),
            None,
        )
        .await
        .expect("empty link update should succeed without writing");
        LinkService::update_missing_files(
            ctx,
            site_id,
            empty_page.page_id,
            &empty_slug,
            "<p>no missing files</p>",
        )
        .await
        .expect("empty missing-file update should succeed without writing");
        LinkService::update_forum_thread_backlinks(
            ctx,
            site_id,
            empty_page.page_id,
            "<p>no forum links</p>",
            &Backlinks::default(),
        )
        .await
        .expect("empty forum backlink update should succeed without writing");
    }

    assert_eq!(
        snapshot_link_state(&runner, source.page_id).await,
        source_before,
        "unchanged updates must preserve stored rows and timestamps",
    );
    assert_eq!(
        snapshot_link_state(&runner, empty_page.page_id).await,
        empty_before,
        "empty updates must leave no stored rows",
    );
}

#[tokio::test]
async fn link_updates_apply_additions_removals_and_count_changes() {
    let mut runner = TestRunner::setup().await;
    let n = next_n();
    let site_id = test_site_id(&runner).await;
    let target_slug = format!("fixture-link-change-{n}-target");
    let source_slug = format!("fixture-link-change-{n}-source");
    let missing_a = format!("fixture-link-change-{n}-missing-a");
    let missing_b = format!("fixture-link-change-{n}-missing-b");
    let external_a = format!("https://example.invalid/fixture-link-change-{n}-a");
    let external_b = format!("https://example.invalid/fixture-link-change-{n}-b");
    let file_a = format!("file-a-{n}.png");
    let file_b = format!("file-b-{n}.png");

    let target =
        create_page(&mut runner, site_id, &target_slug, "Link change target").await;
    let source =
        create_page(&mut runner, site_id, &source_slug, "Link change source").await;
    let thread_a = create_forum_thread_fixture(&runner, site_id, "change-a").await;
    let thread_b = create_forum_thread_fixture(&runner, site_id, "change-b").await;

    let initial_backlinks = Backlinks {
        included_pages: vec![PageRef::page_only(&target_slug)],
        internal_links: vec![
            PageRef::page_only(&target_slug),
            PageRef::page_only(&target_slug),
            PageRef::page_only(&missing_a),
        ],
        external_links: vec![Cow::Owned(external_a.clone())],
    };
    let initial_files_html =
        format!(r#"<img src="/local--files/{source_slug}/{file_a}">"#);
    let initial_forum_html = format!(r#"<a href="/forum/t-{thread_a}/a">thread</a>"#);

    {
        let ctx = runner.context();
        LinkService::update(
            ctx,
            site_id,
            source.page_id,
            &initial_backlinks,
            Some(PageRef::page_only(&missing_a)),
        )
        .await
        .expect("initial link update should succeed");
        LinkService::update_missing_files(
            ctx,
            site_id,
            source.page_id,
            &source_slug,
            &initial_files_html,
        )
        .await
        .expect("initial missing-file update should succeed");
        LinkService::update_forum_thread_backlinks(
            ctx,
            site_id,
            source.page_id,
            &initial_forum_html,
            &Backlinks::default(),
        )
        .await
        .expect("initial forum backlink update should succeed");
    }

    let initial_links = LinkService::get_from(runner.context(), source.page_id)
        .await
        .expect("initial links should load");
    let initial_present = initial_links
        .present
        .iter()
        .map(|connection| {
            (
                (connection.to_page_id, connection.connection_type),
                connection.count,
            )
        })
        .collect::<HashMap<_, _>>();
    assert_eq!(
        initial_present,
        HashMap::from([
            ((target.page_id, ConnectionType::Link), 2),
            ((target.page_id, ConnectionType::IncludeMessy), 1),
        ])
    );
    let initial_missing = initial_links
        .absent
        .iter()
        .map(|connection| {
            (
                (
                    connection.to_site_id,
                    connection.to_page_slug.clone(),
                    connection.connection_type,
                ),
                connection.count,
            )
        })
        .collect::<HashMap<_, _>>();
    assert_eq!(
        initial_missing,
        HashMap::from([
            ((site_id, missing_a.clone(), ConnectionType::Link), 1),
            ((site_id, missing_a.clone(), ConnectionType::Redirect), 1),
        ])
    );
    let target_link_created_at = initial_links
        .present
        .iter()
        .find(|connection| {
            connection.to_page_id == target.page_id
                && connection.connection_type == ConnectionType::Link
        })
        .expect("target link connection should exist")
        .created_at;
    assert_eq!(initial_links.external.len(), 1);
    assert_eq!(initial_links.external[0].url, external_a);
    assert_eq!(initial_links.external[0].count, 1);
    let initial_files =
        LinkService::get_missing_files_from(runner.context(), source.page_id)
            .await
            .expect("initial missing files should load");
    assert_eq!(initial_files.files.len(), 1);
    assert_eq!(initial_files.files[0].file_name, file_a);
    assert_eq!(initial_files.files[0].count, 1);
    assert_eq!(
        forum_backlink_thread_ids(&runner, source.page_id).await,
        vec![thread_a]
    );

    let changed_backlinks = Backlinks {
        included_pages: Vec::new(),
        internal_links: vec![
            PageRef::page_only(&target_slug),
            PageRef::page_only(&missing_b),
        ],
        external_links: vec![
            Cow::Owned(external_a.clone()),
            Cow::Owned(external_a.clone()),
            Cow::Owned(external_b.clone()),
        ],
    };
    let changed_files_html = format!(
        concat!(
            r#"<img src="/local--files/{slug}/{file}">"#,
            r#"<img src="/local--files/{slug}/{file}">"#,
        ),
        slug = source_slug,
        file = file_b,
    );
    let changed_forum_html = format!(r#"<a href="/forum/t-{thread_b}/b">thread</a>"#);

    {
        let ctx = runner.context();
        LinkService::update(
            ctx,
            site_id,
            source.page_id,
            &changed_backlinks,
            Some(PageRef::page_only(&missing_b)),
        )
        .await
        .expect("changed link update should succeed");
        LinkService::update_missing_files(
            ctx,
            site_id,
            source.page_id,
            &source_slug,
            &changed_files_html,
        )
        .await
        .expect("changed missing-file update should succeed");
        LinkService::update_forum_thread_backlinks(
            ctx,
            site_id,
            source.page_id,
            &changed_forum_html,
            &Backlinks::default(),
        )
        .await
        .expect("changed forum backlink update should succeed");
    }

    let changed_links = LinkService::get_from(runner.context(), source.page_id)
        .await
        .expect("changed links should load");
    let changed_present = changed_links
        .present
        .iter()
        .map(|connection| {
            (
                (connection.to_page_id, connection.connection_type),
                connection.count,
            )
        })
        .collect::<HashMap<_, _>>();
    assert_eq!(
        changed_present,
        HashMap::from([((target.page_id, ConnectionType::Link), 1)])
    );
    let changed_target_link = changed_links
        .present
        .iter()
        .find(|connection| {
            connection.to_page_id == target.page_id
                && connection.connection_type == ConnectionType::Link
        })
        .expect("updated target link connection should exist");
    assert_eq!(changed_target_link.created_at, target_link_created_at);
    assert!(changed_target_link.updated_at.is_some());

    let changed_missing = changed_links
        .absent
        .iter()
        .map(|connection| {
            (
                (
                    connection.to_site_id,
                    connection.to_page_slug.clone(),
                    connection.connection_type,
                ),
                connection.count,
            )
        })
        .collect::<HashMap<_, _>>();
    assert_eq!(
        changed_missing,
        HashMap::from([
            ((site_id, missing_b.clone(), ConnectionType::Link), 1),
            ((site_id, missing_b.clone(), ConnectionType::Redirect), 1),
        ])
    );

    let changed_external = changed_links
        .external
        .iter()
        .map(|link| (link.url.clone(), link.count))
        .collect::<HashMap<_, _>>();
    assert_eq!(
        changed_external,
        HashMap::from([(external_a, 2), (external_b, 1)])
    );

    let changed_files =
        LinkService::get_missing_files_from(runner.context(), source.page_id)
            .await
            .expect("changed missing files should load");
    assert_eq!(changed_files.files.len(), 1);
    assert_eq!(changed_files.files[0].to_page_slug, source_slug);
    assert_eq!(changed_files.files[0].file_name, file_b);
    assert_eq!(changed_files.files[0].count, 2);
    assert_eq!(
        forum_backlink_thread_ids(&runner, source.page_id).await,
        vec![thread_b]
    );

    {
        let ctx = runner.context();
        LinkService::update(ctx, site_id, source.page_id, &Backlinks::default(), None)
            .await
            .expect("empty link update should remove stored links");
        LinkService::update_missing_files(
            ctx,
            site_id,
            source.page_id,
            &source_slug,
            "<p>no missing files</p>",
        )
        .await
        .expect("empty missing-file update should remove stored files");
        LinkService::update_forum_thread_backlinks(
            ctx,
            site_id,
            source.page_id,
            "<p>no forum links</p>",
            &Backlinks::default(),
        )
        .await
        .expect("empty forum backlink update should remove stored backlinks");
    }

    assert!(
        snapshot_link_state(&runner, source.page_id)
            .await
            .is_empty()
    );
}
