use crate::common;

use crate::common::TestRunner;
use cuid2::cuid;
use deepwell::services::RequestContext;
use serde_json::json;

#[tokio::test]
async fn desktop_notifications_preference_defaults_false_and_persists() {
    let mut runner = TestRunner::setup().await;
    let run_id = cuid();
    let email = format!("desktop-notify-{run_id}@example.invalid");
    let name = format!("Desktop Notify {run_id}");

    runner.set_request_context(RequestContext {
        user_id: Some(deepwell::constants::ADMIN_USER_ID),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        platform_setting_update,
        json!({
            "registration_challenge_required": false,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    runner.set_request_context(RequestContext::default());
    let created = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": name,
            "email": email,
            "password": "correct horse battery staple",
            "locales": ["en"],
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let user_id = created.user_id;

    let fetched = run_endpoint!(runner, user_get, json!({ "user": user_id }),)
        .expect("user should be readable")
        .user
        .unwrap_wikijump()
        .expect("test user should be a Wikijump user");
    assert!(!fetched.desktop_notifications_enabled);

    runner.set_request_context(RequestContext {
        user_id: Some(user_id),
        ..Default::default()
    });
    let updated = run_endpoint!(
        runner,
        user_edit,
        json!({
            "user": user_id,
            "ip_address": common::IP_ADDRESS,
            "desktop_notifications_enabled": true,
        }),
    );
    assert!(updated.desktop_notifications_enabled);

    let fetched_again = run_endpoint!(runner, user_get, json!({ "user": user_id }),)
        .expect("user should be readable")
        .user
        .unwrap_wikijump()
        .expect("test user should be a Wikijump user");
    assert!(fetched_again.desktop_notifications_enabled);

    let updated_off = run_endpoint!(
        runner,
        user_edit,
        json!({
            "user": user_id,
            "ip_address": common::IP_ADDRESS,
            "desktop_notifications_enabled": false,
        }),
    );
    assert!(!updated_off.desktop_notifications_enabled);

    runner.teardown().await;
}
