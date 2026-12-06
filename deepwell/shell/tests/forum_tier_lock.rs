#[macro_use]
mod common;

use self::common::TestRunner;
use deepwell::constants::{ADMIN_USER_ID, SAMPLE_USER_ID};
use deepwell::error::ErrorType;
use deepwell::models::role_permission;
use deepwell::services::RequestContext;
use deepwell::services::permission::PermissionCache;
use deepwell::services::role::RoleService;
use deepwell::types::{Action, Reference, Resource};
use sea_orm::{ActiveModelTrait, Set};
use serde_json::json;
use std::borrow::Cow;

async fn test_site_id(runner: &TestRunner) -> i64 {
    run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site
        .site_id
}

fn as_admin(runner: &mut TestRunner, site_id: i64) {
    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: None,
    });
}

fn as_member(runner: &mut TestRunner, site_id: i64) {
    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(SAMPLE_USER_ID),
        site_id: Some(site_id),
        page_reference: None,
    });
}

async fn grant_forum_create(runner: &TestRunner, site_id: i64, role_slug: &str) {
    let role = RoleService::get(
        runner.context(),
        site_id,
        Reference::Slug(Cow::Borrowed(role_slug)),
    )
    .await
    .expect("role should exist");
    role_permission::ActiveModel {
        role_id: Set(role.role_id),
        site_id: Set(site_id),
        resource_type: Set(Resource::ForumCategory),
        resource_category_id: Set(None),
        action: Set(Action::Create),
        ..Default::default()
    }
    .insert(runner.context().transaction())
    .await
    .expect("forum create permission should be inserted");
    PermissionCache::invalidate_site(runner.context(), site_id)
        .await
        .expect("permission cache should be invalidated");
}

async fn create_group_category_thread(
    runner: &mut TestRunner,
    site_id: i64,
    label: &str,
) -> (i64, i64, i64) {
    as_admin(runner, site_id);
    let group = run_endpoint!(
        runner,
        forum_group_create,
        json!({
            "site_id": site_id,
            "name": format!("{label} group"),
            "description": "forum tier lock fixture",
        }),
    );
    let category = run_endpoint!(
        runner,
        forum_category_create,
        json!({
            "site_id": site_id,
            "forum_group_id": group.forum_group_id,
            "name": format!("{label} category"),
            "description": "forum tier lock fixture",
        }),
    );
    let thread = run_endpoint!(
        runner,
        forum_thread_create,
        json!({
            "site_id": site_id,
            "forum_category_id": category.forum_category_id,
            "title": format!("{label} thread"),
            "description": "forum tier lock fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    (
        group.forum_group_id,
        category.forum_category_id,
        thread.forum_thread_id,
    )
}

#[tokio::test]
async fn category_lock_blocks_thread_creation_and_posting_until_unlocked() {
    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    grant_forum_create(&runner, site_id, "admin").await;
    grant_forum_create(&runner, site_id, "registered").await;
    let (_group_id, category_id, thread_id) =
        create_group_category_thread(&mut runner, site_id, "category lock").await;

    as_admin(&mut runner, site_id);
    run_endpoint!(
        runner,
        forum_category_lock_create,
        json!({
            "forum_category_id": category_id,
            "reason": "maintenance",
            "lock_type": "permission-only",
            "from_wikidot": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    as_member(&mut runner, site_id);
    let thread_error = run_endpoint_err!(
        runner,
        forum_thread_create,
        json!({
            "site_id": site_id,
            "forum_category_id": category_id,
            "title": "Blocked thread",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(thread_error, ErrorType::PermissionDenied);

    let post_error = run_endpoint_err!(
        runner,
        forum_post_create,
        json!({
            "site_id": site_id,
            "forum_thread_id": thread_id,
            "title": "Blocked post",
            "wikitext": "should not be posted",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(post_error, ErrorType::PermissionDenied);

    as_admin(&mut runner, site_id);
    run_endpoint!(
        runner,
        forum_category_lock_remove,
        json!({
            "forum_category_id": category_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    as_member(&mut runner, site_id);
    let new_thread = run_endpoint!(
        runner,
        forum_thread_create,
        json!({
            "site_id": site_id,
            "forum_category_id": category_id,
            "title": "Allowed after unlock",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(new_thread.forum_thread_id > 0);

    let post = run_endpoint!(
        runner,
        forum_post_create,
        json!({
            "site_id": site_id,
            "forum_thread_id": thread_id,
            "title": "Allowed post",
            "wikitext": "posted after unlock",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(post.forum_post_id > 0);
}

#[tokio::test]
async fn group_lock_blocks_categories_under_group_until_unlocked() {
    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    grant_forum_create(&runner, site_id, "admin").await;
    grant_forum_create(&runner, site_id, "registered").await;
    let (group_id, category_id, thread_id) =
        create_group_category_thread(&mut runner, site_id, "group lock").await;

    as_admin(&mut runner, site_id);
    let second_category = run_endpoint!(
        runner,
        forum_category_create,
        json!({
            "site_id": site_id,
            "forum_group_id": group_id,
            "name": "group lock second category",
            "description": "forum tier lock fixture",
        }),
    );
    let second_thread = run_endpoint!(
        runner,
        forum_thread_create,
        json!({
            "site_id": site_id,
            "forum_category_id": second_category.forum_category_id,
            "title": "group lock second thread",
            "description": "forum tier lock fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );

    run_endpoint!(
        runner,
        forum_group_lock_create,
        json!({
            "forum_group_id": group_id,
            "reason": "group maintenance",
            "lock_type": "permission-only",
            "from_wikidot": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    as_member(&mut runner, site_id);
    for (cid, tid) in [
        (category_id, thread_id),
        (
            second_category.forum_category_id,
            second_thread.forum_thread_id,
        ),
    ] {
        let thread_error = run_endpoint_err!(
            runner,
            forum_thread_create,
            json!({
                "site_id": site_id,
                "forum_category_id": cid,
                "title": "Blocked by group lock",
                "ip_address": common::IP_ADDRESS,
            }),
        );
        assert_contains_error!(thread_error, ErrorType::PermissionDenied);

        let post_error = run_endpoint_err!(
            runner,
            forum_post_create,
            json!({
                "site_id": site_id,
                "forum_thread_id": tid,
                "title": "Blocked by group lock",
                "wikitext": "should not be posted",
                "ip_address": common::IP_ADDRESS,
            }),
        );
        assert_contains_error!(post_error, ErrorType::PermissionDenied);
    }

    as_admin(&mut runner, site_id);
    run_endpoint!(
        runner,
        forum_group_lock_remove,
        json!({
            "forum_group_id": group_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    as_member(&mut runner, site_id);
    let new_thread = run_endpoint!(
        runner,
        forum_thread_create,
        json!({
            "site_id": site_id,
            "forum_category_id": category_id,
            "title": "Allowed after group unlock",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(new_thread.forum_thread_id > 0);

    let post = run_endpoint!(
        runner,
        forum_post_create,
        json!({
            "site_id": site_id,
            "forum_thread_id": second_thread.forum_thread_id,
            "title": "Allowed after group unlock",
            "wikitext": "posted after group unlock",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(post.forum_post_id > 0);
}
