#[macro_use]
mod common;

use self::common::TestRunner;
use deepwell::constants::{ADMIN_USER_ID, SAMPLE_USER_ID};
use deepwell::models::role_permission;
use deepwell::services::RequestContext;
use deepwell::services::forum_post::{CreateForumPost, ForumPostService};
use deepwell::services::permission::PermissionCache;
use deepwell::services::role::RoleService;
use deepwell::services::user::{UpdateUserBody, UserService};
use deepwell::types::{Action, Maybe, Reference, Resource};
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

async fn set_forum_signatures_enabled(
    runner: &mut TestRunner,
    site_id: i64,
    enabled: bool,
) {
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
            "forum_signatures_enabled": enabled,
            "ip_address": common::IP_ADDRESS,
        }),
    );
}

async fn create_group_category_thread_post(runner: &mut TestRunner, site_id: i64) -> i64 {
    as_admin(runner, site_id);
    let group = run_endpoint!(
        runner,
        forum_group_create,
        json!({
            "site_id": site_id,
            "name": "Signature group",
            "description": "forum signatures fixture",
        }),
    );
    let category = run_endpoint!(
        runner,
        forum_category_create,
        json!({
            "site_id": site_id,
            "forum_group_id": group.forum_group_id,
            "name": "Signature category",
            "description": "forum signatures fixture",
        }),
    );
    let thread = run_endpoint!(
        runner,
        forum_thread_create,
        json!({
            "site_id": site_id,
            "forum_category_id": category.forum_category_id,
            "title": "Signature thread",
            "description": "forum signatures fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    );
    ForumPostService::create(
        runner.context(),
        CreateForumPost {
            forum_thread_id: thread.forum_thread_id,
            parent_post_id: None,
            user_id: SAMPLE_USER_ID,
            title: "Signature post".to_owned(),
            wikitext: "post body".to_owned(),
            comments: "forum signature fixture".to_owned(),
            from_wikidot: false,
        },
    )
    .await
    .expect("forum post should be created");
    thread.forum_thread_id
}

async fn thread_body(runner: &mut TestRunner, site_id: i64, thread_id: i64) -> String {
    as_admin(runner, site_id);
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
    module.body
}

#[tokio::test]
async fn forum_signatures_switch_hides_and_restores_rendered_signatures() {
    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    grant_forum_create(&runner, site_id, "admin").await;
    grant_forum_create(&runner, site_id, "registered").await;

    let initial = run_endpoint!(runner, site_get, json!({"site": site_id}))
        .expect("site should load");
    assert!(
        initial.settings.forum_signatures_enabled,
        "signatures should be shown by default"
    );

    UserService::update(
        runner.context(),
        Reference::Id(SAMPLE_USER_ID),
        common::IP_ADDRESS,
        UpdateUserBody {
            forum_signature: Maybe::Set(Some(
                "**Forum signature**\nSecond line".to_owned(),
            )),
            ..Default::default()
        },
    )
    .await
    .expect("forum signature should be stored");

    let thread_id = create_group_category_thread_post(&mut runner, site_id).await;

    let before = thread_body(&mut runner, site_id, thread_id).await;
    assert!(
        before.contains(r#"<div class="signature"><hr class="signature-separator"/>"#)
    );
    assert!(before.contains("<strong>Forum signature</strong>"));

    set_forum_signatures_enabled(&mut runner, site_id, false).await;
    let disabled = run_endpoint!(runner, site_get, json!({"site": site_id}))
        .expect("site should load");
    assert!(!disabled.settings.forum_signatures_enabled);

    let hidden = thread_body(&mut runner, site_id, thread_id).await;
    assert!(!hidden.contains(r#"<div class="signature">"#));
    assert!(!hidden.contains("Forum signature"));

    let user = UserService::get(runner.context(), Reference::Id(SAMPLE_USER_ID))
        .await
        .expect("user should still exist");
    let forum_signature = match user {
        deepwell::services::user::User::Wikijump(user) => user.forum_signature,
        deepwell::services::user::User::Wikidot(_) => {
            panic!("expected wikijump user");
        }
    };
    assert_eq!(
        forum_signature.as_deref(),
        Some("**Forum signature**\nSecond line")
    );

    set_forum_signatures_enabled(&mut runner, site_id, true).await;
    let restored = thread_body(&mut runner, site_id, thread_id).await;
    assert!(
        restored.contains(r#"<div class="signature"><hr class="signature-separator"/>"#)
    );
    assert!(restored.contains("<strong>Forum signature</strong>"));
}
