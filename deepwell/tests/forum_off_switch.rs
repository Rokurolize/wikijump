#[macro_use]
mod common;

use self::common::TestRunner;
use deepwell::constants::{ADMIN_USER_ID, SAMPLE_USER_ID};
use deepwell::error::ErrorType;
use deepwell::models::role_permission;
use deepwell::services::RequestContext;
use deepwell::services::forum_thread::{ForumThreadService, GetForumThread};
use deepwell::services::permission::PermissionCache;
use deepwell::services::role::RoleService;
use deepwell::types::{Action, Reference, Resource};
use sea_orm::{ActiveModelTrait, Set};
use serde_json::json;
use std::borrow::Cow;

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

async fn test_site_id(runner: &TestRunner) -> i64 {
    run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site
        .site_id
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

async fn set_forum_enabled(runner: &mut TestRunner, site_id: i64, enabled: bool) {
    as_admin(runner, site_id);
    let site = run_endpoint!(runner, site_get, json!({"site": site_id}))
        .expect("site should load");
    run_endpoint!(
        runner,
        site_update,
        json!({
            "site": site_id,
            "user_id": ADMIN_USER_ID,
            "expected_settings_revision": site.site.settings_revision,
            "forum_enabled": enabled,
            "ip_address": common::IP_ADDRESS,
        }),
    );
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
            "description": "forum off switch fixture",
        }),
    );
    let category = run_endpoint!(
        runner,
        forum_category_create,
        json!({
            "site_id": site_id,
            "forum_group_id": group.forum_group_id,
            "name": format!("{label} category"),
            "description": "forum off switch fixture",
        }),
    );
    let thread = run_endpoint!(
        runner,
        forum_thread_create,
        json!({
            "site_id": site_id,
            "forum_category_id": category.forum_category_id,
            "title": format!("{label} thread"),
            "description": "forum off switch fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    (
        group.forum_group_id,
        category.forum_category_id,
        thread.forum_thread_id,
    )
}

fn module_status(
    output: &deepwell::services::render::WikidotForumModuleResponse,
) -> &str {
    &output.status
}

#[tokio::test]
async fn forum_off_switch_defaults_to_enabled_and_enforces_for_ordinary_users() {
    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    as_admin(&mut runner, site_id);

    let initial = run_endpoint!(runner, site_get, json!({"site": site_id}))
        .expect("site should load");
    assert!(
        initial.settings.forum_enabled,
        "a site that never touched the switch must keep forums enabled"
    );

    grant_forum_create(&runner, site_id, "admin").await;
    grant_forum_create(&runner, site_id, "registered").await;
    let (_, category_id, thread_id) =
        create_group_category_thread(&mut runner, site_id, "preserved").await;

    as_member(&mut runner, site_id);
    let before = run_endpoint!(
        runner,
        wikidot_forum_module,
        json!({
            "site_id": site_id,
            "module_name": "forum/ForumViewThreadModule",
            "parameters": {"t": thread_id.to_string()},
        }),
    );
    assert_eq!(module_status(&before), "ok");

    set_forum_enabled(&mut runner, site_id, false).await;
    let disabled = run_endpoint!(runner, site_get, json!({"site": site_id}))
        .expect("site should load");
    assert!(!disabled.settings.forum_enabled);

    as_member(&mut runner, site_id);
    let group_error = run_endpoint_err!(
        runner,
        forum_group_create,
        json!({
            "site_id": site_id,
            "name": "Blocked Group",
            "description": "should be rejected",
        }),
    );
    assert_contains_error!(group_error, ErrorType::ForumDisabled);
    let category_error = run_endpoint_err!(
        runner,
        forum_category_create,
        json!({
            "site_id": site_id,
            "forum_group_id": category_id,
            "name": "Blocked Category",
            "description": "should be rejected",
        }),
    );
    assert_contains_error!(category_error, ErrorType::ForumDisabled);
    let thread_error = run_endpoint_err!(
        runner,
        forum_thread_create,
        json!({
            "site_id": site_id,
            "forum_category_id": category_id,
            "title": "Blocked Thread",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(thread_error, ErrorType::ForumDisabled);
    let post_error = run_endpoint_err!(
        runner,
        forum_post_create,
        json!({
            "site_id": site_id,
            "forum_thread_id": thread_id,
            "title": "Blocked Post",
            "wikitext": "must not be persisted",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert_contains_error!(post_error, ErrorType::ForumDisabled);

    let discussion_error = run_endpoint_err!(
        runner,
        wikidot_page_discussion_create,
        json!({
            "site_id": site_id,
            "page_id": 123456789,
        }),
    );
    assert_contains_error!(discussion_error, ErrorType::ForumDisabled);

    let select_error =
        run_endpoint_err!(runner, forum_post_select, json!({"site_id": site_id}),);
    assert_contains_error!(select_error, ErrorType::ForumDisabled);
    let get_error = run_endpoint_err!(
        runner,
        forum_post_get,
        json!({"site_id": site_id, "posts": []}),
    );
    assert_contains_error!(get_error, ErrorType::ForumDisabled);
    let source_error = run_endpoint_err!(
        runner,
        forum_post_source_get,
        json!({"site_id": site_id, "forum_post_id": 1}),
    );
    assert_contains_error!(source_error, ErrorType::ForumDisabled);
    let summary_error = run_endpoint_err!(
        runner,
        forum_post_page_summary,
        json!({"site_id": site_id, "page": "some-page"}),
    );
    assert_contains_error!(summary_error, ErrorType::ForumDisabled);

    let module = run_endpoint!(
        runner,
        wikidot_forum_module,
        json!({
            "site_id": site_id,
            "module_name": "forum/ForumViewThreadModule",
            "parameters": {"t": thread_id.to_string()},
        }),
    );
    assert_eq!(module_status(&module), "forum_disabled");
    let feed_error = run_endpoint_err!(
        runner,
        wikidot_forum_feed,
        json!({"site_id": site_id, "kind": "posts"}),
    );
    assert_contains_error!(feed_error, ErrorType::ForumDisabled);

    as_admin(&mut runner, site_id);
    let admin_module = run_endpoint!(
        runner,
        wikidot_forum_module,
        json!({
            "site_id": site_id,
            "module_name": "forum/ForumViewThreadModule",
            "parameters": {"t": thread_id.to_string()},
        }),
    );
    assert_eq!(module_status(&admin_module), "ok");
    let admin_posts = run_endpoint!(
        runner,
        forum_post_get,
        json!({"site_id": site_id, "posts": []}),
    );
    assert!(admin_posts.is_empty());
    let admin_source = run_endpoint!(
        runner,
        forum_post_source_get,
        json!({"site_id": site_id, "forum_post_id": 1}),
    );
    assert!(admin_source.is_none());

    set_forum_enabled(&mut runner, site_id, true).await;
    as_member(&mut runner, site_id);
    let after = run_endpoint!(
        runner,
        wikidot_forum_module,
        json!({
            "site_id": site_id,
            "module_name": "forum/ForumViewThreadModule",
            "parameters": {"t": thread_id.to_string()},
        }),
    );
    assert_eq!(module_status(&after), "ok");
}

#[tokio::test]
async fn forum_off_switch_preserves_content_across_an_off_on_cycle() {
    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    grant_forum_create(&runner, site_id, "admin").await;
    grant_forum_create(&runner, site_id, "registered").await;
    let (_, category_id, thread_id) =
        create_group_category_thread(&mut runner, site_id, "preserved cycle").await;

    set_forum_enabled(&mut runner, site_id, false).await;
    set_forum_enabled(&mut runner, site_id, true).await;

    as_member(&mut runner, site_id);
    let preserved = ForumThreadService::get(
        runner.context(),
        GetForumThread {
            forum_thread_id: thread_id,
            include_deleted: false,
        },
    )
    .await
    .expect("thread created before disabling forums must survive the cycle");
    assert_eq!(preserved.title, "preserved cycle thread");
    assert_eq!(preserved.description, "forum off switch fixture");
    assert_eq!(preserved.forum_category_id, category_id);

    let module = run_endpoint!(
        runner,
        wikidot_forum_module,
        json!({
            "site_id": site_id,
            "module_name": "forum/ForumViewThreadModule",
            "parameters": {"t": thread_id.to_string()},
        }),
    );
    assert_eq!(module.status, "ok");
    assert!(module.body.contains("preserved cycle thread"));

    let new_thread = run_endpoint!(
        runner,
        forum_thread_create,
        json!({
            "site_id": site_id,
            "forum_category_id": category_id,
            "title": "Thread After Reenable",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    assert!(new_thread.forum_thread_id > 0);
}
