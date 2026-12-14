/*
 * tests/integration_b/page_slug_url.rs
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
use deepwell::error::ErrorType;
use deepwell::error::exn_error_to_rpc_error;
use deepwell::services::RequestContext;
use deepwell::types::Reference;
use serde_json::json;
use std::borrow::Cow;

const SITE_SLUG: &str = "scpaiueouiuiuiui";

fn set_admin_request_context(runner: &mut TestRunner, site_id: i64, slug: &str) {
    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: Some(Reference::Slug(Cow::Owned(slug.to_owned()))),
    });
}

#[tokio::test]
async fn url_slugs_are_rejected_before_normalization() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({ "site": SITE_SLUG }))
        .expect("editable local authoring site should exist")
        .site;
    let site_id = site.site_id;

    let url_slug = "https://scp-wiki.wikidot.com/scp-001";
    let flattened_slug = "https-scp-wiki-wikidot-com-scp-001";

    set_admin_request_context(&mut runner, site_id, flattened_slug);
    let create_error = run_endpoint_err!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": "a URL slug must not create a page",
            "title": "URL slug",
            "alt_title": null,
            "slug": url_slug,
            "layout": "wikidot",
            "revision_comments": "reject URL slug",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(create_error, ErrorType::PageSlugIsUrl);
    let create_rpc_error = exn_error_to_rpc_error(create_error);
    assert_eq!(create_rpc_error.code(), 4306);
    assert_eq!(create_rpc_error.message(), "Page slug cannot be a URL");
    assert!(
        run_endpoint!(
            runner,
            page_get,
            json!({ "site_id": site_id, "page": flattened_slug }),
        )
        .is_none(),
        "a rejected URL slug must not create the normalized page '{flattened_slug}'",
    );

    let page_slug = format!("url-slug-target-{}", cuid());
    set_admin_request_context(&mut runner, site_id, &page_slug);
    let created = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": "URL rename target",
            "title": "URL rename target",
            "alt_title": null,
            "slug": page_slug.clone(),
            "layout": "wikidot",
            "revision_comments": "create URL rename target",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_eq!(created.slug, page_slug);

    let move_error = run_endpoint_err!(
        runner,
        page_move,
        json!({
            "site_id": site_id,
            "page": created.page_id,
            "new_slug": "http://example.com/moved-page",
            "last_revision_id": created.revision_id,
            "revision_comments": "reject URL rename",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(move_error, ErrorType::PageSlugIsUrl);
    let unchanged = run_endpoint!(
        runner,
        page_get,
        json!({ "site_id": site_id, "page": created.page_id }),
    )
    .expect("the page must survive a rejected rename");
    assert_eq!(unchanged.slug, page_slug);
    assert!(
        run_endpoint!(
            runner,
            page_get,
            json!({ "site_id": site_id, "page": "http-example-com-moved-page" }),
        )
        .is_none(),
        "a rejected URL rename must not create the normalized destination page",
    );

    let draft_url_slug = "https://example.com/draft-page";
    let draft_flattened_slug = "https-example-com-draft-page";
    set_admin_request_context(&mut runner, site_id, draft_flattened_slug);
    let draft_error = run_endpoint_err!(
        runner,
        page_draft_save,
        json!({
            "site_id": site_id,
            "user_id": ADMIN_USER_ID,
            "page_id": null,
            "slug": draft_url_slug,
            "title": "URL draft",
            "wikitext": "a URL draft must not be stored",
            "comments": "reject URL draft",
        }),
    );
    assert_contains_error!(draft_error, ErrorType::PageSlugIsUrl);
    assert!(
        !run_endpoint!(
            runner,
            page_draft_exists,
            json!({
                "site_id": site_id,
                "user_id": ADMIN_USER_ID,
                "page_id": null,
                "slug": draft_flattened_slug,
            }),
        ),
        "a rejected URL draft must not be stored under its normalized slug",
    );
}
