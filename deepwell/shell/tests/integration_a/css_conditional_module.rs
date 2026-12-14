/*
 * tests/integration_a/css_conditional_module.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use crate::common;

use crate::common::TestRunner;
use cuid2::cuid;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::services::RequestContext;
use deepwell::services::view::{GetArticleViewOutput, GetPageViewOutput};
use deepwell::types::Reference;
use sea_orm::{ConnectionTrait, Statement, Value};
use serde_json::json;
use std::borrow::Cow;

fn mutation_context(runner: &mut TestRunner, site_id: i64, slug: &str) {
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: Some(Reference::Slug(Cow::Owned(slug.to_owned()))),
        ..Default::default()
    });
}

fn view_context(runner: &mut TestRunner, site_id: i64) {
    runner.set_request_context(RequestContext {
        site_id: Some(site_id),
        ..Default::default()
    });
}

async fn create_imported_fixture(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    wikitext: &str,
    tags: &[&str],
) -> (i64, i64) {
    mutation_context(runner, site_id, slug);
    let created = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": wikitext,
            "title": format!("Conditional CSS fixture {slug}"),
            "alt_title": null,
            "slug": slug,
            "tags": tags,
            "layout": "wikidot",
            "revision_comments": "create conditional CSS fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    runner
        .context()
        .transaction()
        .execute_raw(Statement::from_sql_and_values(
            runner.context().transaction().get_database_backend(),
            "UPDATE page SET from_wikidot = TRUE WHERE page_id = $1",
            [Value::from(created.page_id)],
        ))
        .await
        .expect("conditional CSS fixture should become cache-eligible imported content");
    (created.page_id, created.revision_id)
}

async fn article(runner: &mut TestRunner, site_id: i64, slug: &str) -> (bool, String) {
    view_context(runner, site_id);
    let output: GetArticleViewOutput = run_endpoint!(
        runner,
        article_view,
        json!({
            "site_id": site_id,
            "session_token": null,
            "route": {"slug": slug, "extra": ""},
            "locales": ["en-US", "en"],
        }),
    );
    let body = match output.page {
        GetPageViewOutput::Found {
            compiled_body_html, ..
        } => compiled_body_html,
        other => {
            panic!("expected a found conditional CSS article for {slug}, got {other:?}")
        }
    };
    let cache_key = output
        .article_page_cache_key
        .expect("conditional CSS fixture should have an anonymous article cache key");
    (body.contains("conditionalcssmarker"), cache_key)
}

async fn edit_tags(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    page_id: i64,
    last_revision_id: i64,
    tags: &[&str],
) -> i64 {
    mutation_context(runner, site_id, slug);
    let lease =
        common::acquire_page_edit_lease(runner, site_id, &json!(page_id), ADMIN_USER_ID)
            .await;
    let edited = run_endpoint!(
        runner,
        page_edit,
        json!({
            "lease": lease,
            "site_id": site_id,
            "page": page_id,
            "last_revision_id": last_revision_id,
            "revision_comments": "change conditional CSS fixture tags",
            "user_id": ADMIN_USER_ID,
            "tags": tags,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("tag-only edit should create a revision");
    edited.revision_id
}

async fn move_page(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    page_id: i64,
    last_revision_id: i64,
    new_slug: &str,
) -> i64 {
    mutation_context(runner, site_id, slug);
    let moved = run_endpoint!(
        runner,
        page_move,
        json!({
            "site_id": site_id,
            "page": page_id,
            "last_revision_id": last_revision_id,
            "new_slug": new_slug,
            "revision_comments": "move conditional CSS fixture category",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    moved.revision_id
}

#[tokio::test]
async fn conditional_css_show_follows_tag_only_edits_through_the_article_cache() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;
    let slug = format!("css-conditional-tags-{}", cuid());
    let source = concat!(
        "[[module CSS show=\"iftags:+alpha\"]]\n",
        ".conditionalcssmarker { color: red; }\n",
        "[[/module]]",
    );
    let (page_id, created_revision) =
        create_imported_fixture(&mut runner, site_id, &slug, source, &[]).await;

    let (initial_visible, initial_key) = article(&mut runner, site_id, &slug).await;
    let (initial_repeat_visible, initial_repeat_key) =
        article(&mut runner, site_id, &slug).await;
    assert!(!initial_visible);
    assert!(!initial_repeat_visible);
    assert_eq!(initial_repeat_key, initial_key);

    let alpha_revision = edit_tags(
        &mut runner,
        site_id,
        &slug,
        page_id,
        created_revision,
        &["alpha"],
    )
    .await;
    let (alpha_visible, alpha_key) = article(&mut runner, site_id, &slug).await;
    let (alpha_repeat_visible, alpha_repeat_key) =
        article(&mut runner, site_id, &slug).await;
    assert!(alpha_visible);
    assert!(alpha_repeat_visible);
    assert_eq!(alpha_repeat_key, alpha_key);
    assert_ne!(alpha_key, initial_key);

    let cleared_revision =
        edit_tags(&mut runner, site_id, &slug, page_id, alpha_revision, &[]).await;
    assert_ne!(cleared_revision, alpha_revision);
    let (cleared_visible, cleared_key) = article(&mut runner, site_id, &slug).await;
    let (cleared_repeat_visible, cleared_repeat_key) =
        article(&mut runner, site_id, &slug).await;
    assert!(!cleared_visible);
    assert!(!cleared_repeat_visible);
    assert_eq!(cleared_repeat_key, cleared_key);
    assert_ne!(cleared_key, alpha_key);
}

#[tokio::test]
async fn conditional_css_show_follows_category_moves_in_both_directions() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist");
    let site_id = site.site.site_id;
    let run_id = cuid();
    let fragment_slug = format!("csscatalpha:conditional-{run_id}");
    let other_slug = format!("csscatbeta:conditional-{run_id}");
    let source = concat!(
        "[[module CSS show=\"ifcategory:csscatalpha\"]]\n",
        ".conditionalcssmarker { color: red; }\n",
        "[[/module]]",
    );
    let (page_id, created_revision) =
        create_imported_fixture(&mut runner, site_id, &fragment_slug, source, &[]).await;

    let (fragment_visible, _) = article(&mut runner, site_id, &fragment_slug).await;
    assert!(fragment_visible);

    let other_revision = move_page(
        &mut runner,
        site_id,
        &fragment_slug,
        page_id,
        created_revision,
        &other_slug,
    )
    .await;
    let (other_visible, _) = article(&mut runner, site_id, &other_slug).await;
    assert!(!other_visible);

    let returned_revision = move_page(
        &mut runner,
        site_id,
        &other_slug,
        page_id,
        other_revision,
        &fragment_slug,
    )
    .await;
    assert_ne!(returned_revision, other_revision);
    let (returned_visible, _) = article(&mut runner, site_id, &fragment_slug).await;
    assert!(returned_visible);
}
