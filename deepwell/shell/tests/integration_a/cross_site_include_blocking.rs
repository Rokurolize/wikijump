/*
 * tests/integration_a/cross_site_include_blocking.rs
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
use cuid2::cuid;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::services::page_revision::{PageRevisionService, RerenderType};
use deepwell::services::{PageService, RequestContext};
use deepwell::types::{PageId, Reference, RerenderDepth};
use serde_json::json;

fn admin_context(runner: &mut TestRunner) {
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
}

async fn create_site(runner: &mut TestRunner, slug: &str, name: &str) -> i64 {
    admin_context(runner);
    run_endpoint!(
        runner,
        platform_setting_update,
        json!({
            "registration_challenge_required": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": slug,
            "name": name,
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": null,
            "license": "cc0",
            "locale": "en",
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .site_id
}

async fn create_page(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    title: &str,
    wikitext: &str,
) -> i64 {
    admin_context(runner);
    run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": wikitext,
            "title": title,
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "create",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .page_id
}

async fn page_html(runner: &mut TestRunner, site_id: i64, page_id: i64) -> String {
    runner.set_request_context(RequestContext {
        user_id: None,
        site_id: Some(site_id),
        ..Default::default()
    });
    let page = run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": site_id,
            "page": page_id,
            "details": {"compiled_html": true},
        }),
    )
    .expect("page should be readable");
    page.compiled_body_html.unwrap_or_default()
}

async fn set_block_cross_site_includes(
    runner: &mut TestRunner,
    site_id: i64,
    slug: &str,
    enabled: bool,
) {
    admin_context(runner);
    let site = run_endpoint!(runner, site_get, json!({"site": slug}))
        .expect("site should exist");
    run_endpoint!(
        runner,
        site_update,
        json!({
            "site": site_id,
            "user_id": ADMIN_USER_ID,
            "expected_settings_revision": site.site.settings_revision,
            "block_cross_site_includes": enabled,
            "ip_address": common::IP_ADDRESS,
        }),
    );
}

async fn rerender_page(runner: &mut TestRunner, site_id: i64, page_id: i64) {
    let page = PageService::get(runner.context(), site_id, Reference::Id(page_id))
        .await
        .expect("page should exist");
    PageRevisionService::rerender(
        runner.context(),
        PageId::from_page_model(&page),
        RerenderDepth::default(),
        RerenderType::Full,
    )
    .await
    .expect("rerender should succeed");
}
#[tokio::test]
async fn cross_site_include_blocking_respects_source_site_setting() {
    let mut runner = TestRunner::setup().await;
    let run_id = cuid();
    let source_slug = format!("xinc-src-{run_id}");
    let consumer_slug = format!("xinc-con-{run_id}");
    let source_site_id = create_site(&mut runner, &source_slug, "Source").await;
    let consumer_site_id = create_site(&mut runner, &consumer_slug, "Consumer").await;

    let shared_slug = "shared-page";
    let shared_canary = format!("XINC-CANARY-{run_id}");
    let source_page_id = create_page(
        &mut runner,
        source_site_id,
        shared_slug,
        "Shared",
        &shared_canary,
    )
    .await;

    let consumer_page_id = create_page(
        &mut runner,
        consumer_site_id,
        "consumer",
        "Consumer",
        &format!("[[include :{source_slug}:{shared_slug}]]"),
    )
    .await;
    let same_site_page_id = create_page(
        &mut runner,
        source_site_id,
        "local-include",
        "Local include",
        &format!("[[include {shared_slug}]]"),
    )
    .await;

    let before = page_html(&mut runner, consumer_site_id, consumer_page_id).await;
    assert!(
        before.contains(&shared_canary),
        "default/off should render cross-site include as today:\n{before}",
    );
    let same_site_before =
        page_html(&mut runner, source_site_id, same_site_page_id).await;
    assert!(
        same_site_before.contains(&shared_canary),
        "same-site include should render before blocking:\n{same_site_before}",
    );

    set_block_cross_site_includes(&mut runner, source_site_id, &source_slug, true).await;
    rerender_page(&mut runner, consumer_site_id, consumer_page_id).await;

    let blocked = page_html(&mut runner, consumer_site_id, consumer_page_id).await;
    assert!(
        !blocked.contains(&shared_canary),
        "blocked cross-site include must not render source content:\n{blocked}",
    );
    assert!(
        blocked.contains("error-block")
            || blocked.contains("does not exist")
            || blocked.contains("存在しません"),
        "blocked cross-site include should fail closed in the unresolvable-include shape:\n{blocked}",
    );

    rerender_page(&mut runner, source_site_id, same_site_page_id).await;
    let same_site_after = page_html(&mut runner, source_site_id, same_site_page_id).await;
    assert_eq!(
        same_site_after, same_site_before,
        "same-site includes must be unaffected by cross-site blocking",
    );

    set_block_cross_site_includes(&mut runner, source_site_id, &source_slug, false).await;
    rerender_page(&mut runner, consumer_site_id, consumer_page_id).await;
    let after_off = page_html(&mut runner, consumer_site_id, consumer_page_id).await;
    assert!(
        after_off.contains(&shared_canary),
        "turning blocking off should restore the include:\n{after_off}",
    );

    let _ = source_page_id;
}

#[tokio::test]
async fn revision_pin_is_native_only_and_obeys_cross_site_blocking() {
    let mut runner = TestRunner::setup().await;
    let run_id = cuid();
    let source_slug = format!("pin-src-{run_id}");
    let consumer_slug = format!("pin-con-{run_id}");
    let source = create_site(&mut runner, &source_slug, "Source").await;
    let consumer = create_site(&mut runner, &consumer_slug, "Consumer").await;
    create_page(&mut runner, source, "shared", "Shared", "SHARED-{$rev}").await;
    create_page(&mut runner, consumer, "shared", "Local", "LOCAL-CONTENT").await;
    let page = create_page(
        &mut runner, consumer, "reader", "Reader",
        &format!("[[include :{source_slug}:shared@rev=0 |rev=pinned]]\n[[include :{source_slug}:shared |rev=live]]"),
    ).await;

    for layout in ["wikidot", "wikijump"] {
        admin_context(&mut runner);
        run_endpoint!(
            runner,
            page_set_layout,
            json!({
                "site_id": consumer, "page_id": page, "layout": layout,
                "user_id": ADMIN_USER_ID, "ip_address": common::IP_ADDRESS,
            })
        );
        rerender_page(&mut runner, consumer, page).await;
        let html = page_html(&mut runner, consumer, page).await;
        assert!(html.contains("SHARED-live"), "{html}");
        assert_eq!(
            html.contains("SHARED-pinned"),
            layout == "wikijump",
            "{html}"
        );
        assert_eq!(html.contains("@rev=0"), layout == "wikidot", "{html}");
        assert!(!html.contains("LOCAL-CONTENT"), "{html}");
    }

    runner.context().drain_post_commit_actions().unwrap();
    set_block_cross_site_includes(&mut runner, source, &source_slug, true).await;
    let queued_after_block = runner
        .context()
        .drain_post_commit_actions()
        .expect("post-commit actions should drain");
    assert!(queued_after_block.invalidates_public_content(consumer));
    rerender_page(&mut runner, consumer, page).await;
    let blocked = page_html(&mut runner, consumer, page).await;
    assert!(
        !blocked.contains("SHARED-") && !blocked.contains("LOCAL-CONTENT"),
        "{blocked}"
    );
    assert!(
        blocked.contains("Included revision 0 is unavailable."),
        "{blocked}"
    );
}
