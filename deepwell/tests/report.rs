#[macro_use]
mod common;

use self::common::TestRunner;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::error::prelude::ErrorType;
use deepwell::services::RequestContext;
use deepwell::services::audit::{AuditLogQuery, AuditQueryScope, list_audit_events};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::UserType;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

static N: AtomicU64 = AtomicU64::new(0);
fn n() -> u64 {
    N.fetch_add(1, Ordering::Relaxed)
}

async fn user(runner: &TestRunner, prefix: &str) -> i64 {
    let tag = n();
    UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("{prefix} {tag}"),
            email: format!("{prefix}-{tag}@example.invalid"),
            locales: vec!["en".into()],
            password: "report-test-password".into(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .unwrap()
    .user_id
}

#[tokio::test]
async fn user_report_create_is_idempotent_resolves_once_and_audits() {
    let mut runner = TestRunner::setup().await;
    let reporter = user(&runner, "report-reporter").await;
    let target = user(&runner, "report-target").await;
    runner.set_request_context(RequestContext {
        user_id: Some(reporter),
        ..Default::default()
    });
    let first = run_endpoint!(
        runner,
        report_create,
        json!({
            "object_type":"user","object_id":target.to_string(),"reason":"abusive","body":null,"ip_address":"127.0.0.10"
        })
    );
    assert!(first.created);
    let duplicate = run_endpoint!(
        runner,
        report_create,
        json!({
            "object_type":"user","object_id":target.to_string(),"reason":"abusive","body":null,"ip_address":"127.0.0.10"
        })
    );
    assert_eq!(duplicate.report_id, first.report_id);
    assert!(!duplicate.created);

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let detail = run_endpoint!(runner, report_get, json!({"report_id":first.report_id}));
    assert_eq!(detail.item.reporter_user_id, Some(reporter));
    assert_eq!(detail.item.report_reason.as_deref(), Some("abusive"));
    assert_eq!(detail.item.item_type, "report");
    let resolved = run_endpoint!(
        runner,
        report_resolve,
        json!({
            "report_id":first.report_id,"outcome":"action_taken","resolution_note":"reviewed","ip_address":"127.0.0.10"
        })
    );
    assert_eq!(resolved.status, "resolved");
    assert_eq!(resolved.resolved_by, Some(ADMIN_USER_ID));
    let reopened = run_endpoint_err!(
        runner,
        report_resolve,
        json!({
            "report_id":first.report_id,"outcome":"no_action","resolution_note":null,"ip_address":"127.0.0.10"
        })
    );
    let _ = reopened;

    let audit = list_audit_events(
        runner.context(),
        AuditLogQuery {
            scope: AuditQueryScope::Platform,
            event_type: Some("report.create".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(audit.events.iter().any(
        |event| event.metadata.get("review_item_id") == Some(&json!(first.report_id))
    ));

    runner.set_request_context(RequestContext {
        user_id: Some(reporter),
        ..Default::default()
    });
    let new_report = run_endpoint!(
        runner,
        report_create,
        json!({
            "object_type":"user","object_id":target.to_string(),"reason":"abusive","body":null,"ip_address":"127.0.0.10"
        })
    );
    assert!(new_report.created);
    assert_ne!(new_report.report_id, first.report_id);
}

#[tokio::test]
async fn report_subject_boundaries_and_self_report_are_enforced() {
    let mut runner = TestRunner::setup().await;
    let reporter = user(&runner, "report-access-reporter").await;
    runner.set_request_context(RequestContext {
        user_id: Some(reporter),
        ..Default::default()
    });
    for object_id in [
        reporter.to_string(),
        "999999999".into(),
        "not-a-number".into(),
    ] {
        let error = run_endpoint_err!(
            runner,
            report_create,
            json!({
                "object_type":"user","object_id":object_id,"reason":"abusive","body":null,"ip_address":"127.0.0.10"
            })
        );
        let _ = error;
    }

    let outsider = user(&runner, "report-outsider").await;
    let draft = run_endpoint!(
        runner,
        message_draft_create,
        json!({
            "user_id":reporter,"recipients":[outsider],"carbon_copy":[],"blind_carbon_copy":[],
            "locale":"en","subject":"private","wikitext":"body","reply_to":null,"forwarded_from":null
        })
    );
    let draft_error = run_endpoint_err!(
        runner,
        report_create,
        json!({
            "object_type":"message","object_id":draft.external_id,"reason":"abusive","body":null,"ip_address":"127.0.0.10"
        })
    );
    let _ = draft_error;
    let sent = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id":draft.external_id,"ip_address":"127.0.0.10"})
    );
    let created = run_endpoint!(
        runner,
        report_create,
        json!({
            "object_type":"message","object_id":sent.external_id,"reason":"abusive","body":"private context","ip_address":"127.0.0.10"
        })
    );
    assert!(created.created);

    runner.set_request_context(RequestContext {
        user_id: Some(outsider),
        ..Default::default()
    });
    let recipient_report = run_endpoint!(
        runner,
        report_create,
        json!({
            "object_type":"message","object_id":sent.external_id,"reason":"abusive","body":null,"ip_address":"127.0.0.10"
        })
    );
    assert!(recipient_report.created);

    let unrelated = user(&runner, "report-unrelated").await;
    runner.set_request_context(RequestContext {
        user_id: Some(unrelated),
        ..Default::default()
    });
    let inaccessible = run_endpoint_err!(
        runner,
        report_create,
        json!({
            "object_type":"message","object_id":sent.external_id,"reason":"abusive","body":null,"ip_address":"127.0.0.10"
        })
    );
    let nonexistent = run_endpoint_err!(
        runner,
        report_create,
        json!({
            "object_type":"message","object_id":"missing-message","reason":"abusive","body":null,"ip_address":"127.0.0.10"
        })
    );
    assert_contains_error!(inaccessible, ErrorType::MessageNotFound);
    assert_contains_error!(nonexistent, ErrorType::MessageNotFound);
}

#[tokio::test]
async fn report_review_authorization_is_platform_scoped() {
    let mut runner = TestRunner::setup().await;
    let reporter = user(&runner, "report-auth-reporter").await;
    let target = user(&runner, "report-auth-target").await;
    runner.set_request_context(RequestContext {
        user_id: Some(reporter),
        ..Default::default()
    });
    let report = run_endpoint!(
        runner,
        report_create,
        json!({
            "object_type":"user","object_id":target.to_string(),"reason":"abusive","body":null,"ip_address":"127.0.0.10"
        })
    );
    let denied =
        run_endpoint_err!(runner, report_get, json!({"report_id":report.report_id}));
    let _ = denied;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let list =
        run_endpoint!(runner, report_list, json!({"site_id":null,"status":"open"}));
    assert!(
        list.items
            .iter()
            .any(|item| item.review_item_id == report.report_id)
    );
}

#[tokio::test]
async fn user_report_flag_state_toggles_only_the_reporters_open_report() {
    let mut runner = TestRunner::setup().await;
    let reporter = user(&runner, "report-flag-reporter").await;
    let other_reporter = user(&runner, "report-flag-other").await;
    let target = user(&runner, "report-flag-target").await;

    runner.set_request_context(RequestContext {
        user_id: Some(reporter),
        ..Default::default()
    });
    let initial = run_endpoint!(
        runner,
        report_user_flag_get,
        json!({"target_user_id":target})
    );
    assert!(!initial.flagged);

    let report = run_endpoint!(
        runner,
        report_create,
        json!({
            "object_type":"user","object_id":target.to_string(),"reason":"abusive","body":null,"ip_address":"127.0.0.10"
        })
    );
    assert!(report.created);
    let flagged = run_endpoint!(
        runner,
        report_user_flag_get,
        json!({"target_user_id":target})
    );
    assert!(flagged.flagged);

    runner.set_request_context(RequestContext {
        user_id: Some(other_reporter),
        ..Default::default()
    });
    let other_state = run_endpoint!(
        runner,
        report_user_flag_get,
        json!({"target_user_id":target})
    );
    assert!(!other_state.flagged);

    runner.set_request_context(RequestContext {
        user_id: Some(reporter),
        ..Default::default()
    });
    let retracted = run_endpoint!(
        runner,
        report_user_flag_retract,
        json!({"target_user_id":target,"ip_address":"127.0.0.10"})
    );
    assert!(retracted.retracted);
    let unflagged = run_endpoint!(
        runner,
        report_user_flag_get,
        json!({"target_user_id":target})
    );
    assert!(!unflagged.flagged);
    let repeated_retract = run_endpoint!(
        runner,
        report_user_flag_retract,
        json!({"target_user_id":target,"ip_address":"127.0.0.10"})
    );
    assert!(!repeated_retract.retracted);

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let detail = run_endpoint!(runner, report_get, json!({"report_id":report.report_id}));
    assert_eq!(detail.item.status, "resolved");
    assert_eq!(
        detail.item.resolution_outcome.as_deref(),
        Some("reporter_retracted")
    );
    assert_eq!(detail.item.resolved_by, Some(reporter));

    runner.set_request_context(RequestContext {
        user_id: Some(reporter),
        ..Default::default()
    });
    let reflagged = run_endpoint!(
        runner,
        report_create,
        json!({
            "object_type":"user","object_id":target.to_string(),"reason":"abusive","body":null,"ip_address":"127.0.0.10"
        })
    );
    assert!(reflagged.created);
    assert_ne!(reflagged.report_id, report.report_id);
}
