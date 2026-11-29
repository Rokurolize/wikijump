#[macro_use]
mod common;

use self::common::TestRunner;
use deepwell::constants::{ADMIN_USER_ID, SAMPLE_USER_ID};
use deepwell::error::exn_error_to_rpc_error;
use deepwell::models::audit_log::{Column as AuditLogColumn, Entity as AuditLog};
use deepwell::models::message::{self, Entity as MessageTable};
use deepwell::models::message_draft::{self, Entity as MessageDraftTable};
use deepwell::models::message_recipient::{self, Entity as MessageRecipientTable};
use deepwell::models::message_record::{self, Entity as MessageRecordTable};
use deepwell::models::moderation_review_incidence::{
    Column as IncidenceColumn, Entity as Incidence,
};
use deepwell::models::moderation_review_item::{
    Column as ItemColumn, Entity as ReviewItem,
};
use deepwell::models::site::{Column as SiteColumn, Entity as Site};
use deepwell::services::RequestContext;
use deepwell::services::filter::{CreateFilter, FilterService};
use deepwell::services::relation::{RelationObject, RelationService, UserBlockData};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::{FilterMatchKind, FilterSeverity, RelationType, UserType};
use sea_orm::{
    ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};

static N: AtomicU64 = AtomicU64::new(0);

fn n() -> u64 {
    N.fetch_add(1, Ordering::Relaxed)
}

fn message_filter(pattern: &str, severity: FilterSeverity) -> CreateFilter {
    CreateFilter {
        affects_user: false,
        affects_email: false,
        affects_page: false,
        affects_file: false,
        affects_forum: false,
        affects_message: true,
        match_kind: FilterMatchKind::Regex,
        severity,
        public_reason: None,
        case_sensitive: false,
        regex: pattern.to_owned(),
        description: format!("message filter test {pattern}"),
    }
}

fn other_type_filter(pattern: &str, index: usize) -> CreateFilter {
    let mut filter = message_filter(pattern, FilterSeverity::Block);
    filter.affects_message = false;
    match index {
        0 => filter.affects_user = true,
        1 => filter.affects_email = true,
        2 => filter.affects_page = true,
        3 => filter.affects_file = true,
        4 => filter.affects_forum = true,
        _ => unreachable!(),
    }
    filter
}

async fn create_user(runner: &TestRunner, label: &str) -> i64 {
    let id = n();
    UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("DM Filter {label} {id}"),
            email: format!("dm-filter-{label}-{id}@example.invalid"),
            locales: vec!["en".into()],
            password: "message-filter-test-password".into(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("message filter test user should be created")
    .user_id
}

async fn first_site_id(runner: &TestRunner) -> i64 {
    Site::find()
        .order_by_asc(SiteColumn::SiteId)
        .one(runner.context().transaction())
        .await
        .expect("site lookup should succeed")
        .expect("seed should contain a site")
        .site_id
}

fn draft_json(
    sender_id: i64,
    recipients: [i64; 3],
    subject: &str,
    wikitext: &str,
) -> Value {
    json!({
        "user_id": sender_id,
        "recipients": [recipients[0]],
        "carbon_copy": [recipients[1]],
        "blind_carbon_copy": [recipients[2]],
        "locale": "en",
        "subject": subject,
        "wikitext": wikitext,
        "reply_to": null,
        "forwarded_from": null,
    })
}

async fn table_counts(runner: &TestRunner, record_id: &str) -> (u64, u64, u64) {
    let txn = runner.context().transaction();
    let records = MessageRecordTable::find()
        .filter(message_record::Column::ExternalId.eq(record_id))
        .count(txn)
        .await
        .unwrap();
    let recipients = MessageRecipientTable::find()
        .filter(message_recipient::Column::RecordId.eq(record_id))
        .count(txn)
        .await
        .unwrap();
    let messages = MessageTable::find()
        .filter(message::Column::RecordId.eq(record_id))
        .count(txn)
        .await
        .unwrap();
    (records, recipients, messages)
}

#[tokio::test]
async fn message_filter_type_is_manageable_through_filter_rpc() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let unique = format!("manage-message-{}", n());
    let created = run_endpoint!(
        runner,
        filter_create,
        json!({
            "site_id": null,
            "affects_user": false,
            "affects_email": false,
            "affects_page": false,
            "affects_file": false,
            "affects_forum": false,
            "affects_message": true,
            "match_kind": "regex",
            "severity": "flag",
            "public_reason": null,
            "case_sensitive": false,
            "regex": unique,
            "description": "message type management test",
            "ip_address": "127.0.0.10",
        })
    );
    assert!(created.affects_message);
    assert!(!created.affects_page);
    assert_eq!(created.severity, FilterSeverity::Flag);

    let message_list = run_endpoint!(
        runner,
        filter_list,
        json!({"site_id": null, "filter_type": "Message", "deleted": false})
    );
    assert!(
        message_list
            .filters
            .iter()
            .any(|filter| filter.filter_id == created.filter_id)
    );
    let page_list = run_endpoint!(
        runner,
        filter_list,
        json!({"site_id": null, "filter_type": "Page", "deleted": false})
    );
    assert!(
        !page_list
            .filters
            .iter()
            .any(|filter| filter.filter_id == created.filter_id)
    );

    let updated = run_endpoint!(
        runner,
        filter_update,
        json!({
            "filter_id": created.filter_id,
            "description": "updated message type management test",
            "ip_address": "127.0.0.10",
        })
    );
    assert!(updated.affects_message);
    assert_eq!(updated.description, "updated message type management test");

    let ordinary_user = create_user(&runner, "manager-denied").await;
    runner.set_request_context(RequestContext {
        user_id: Some(ordinary_user),
        ..Default::default()
    });
    let denied = run_endpoint_err!(
        runner,
        filter_create,
        json!({
            "site_id": null,
            "affects_user": false,
            "affects_email": false,
            "affects_page": false,
            "affects_file": false,
            "affects_forum": false,
            "affects_message": true,
            "case_sensitive": false,
            "regex": format!("unauthorized-message-{}", n()),
            "description": "unauthorized message filter",
            "ip_address": "127.0.0.10",
        })
    );
    assert_contains_error!(denied, deepwell::error::ErrorType::PermissionDenied);

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let deleted = run_endpoint!(
        runner,
        filter_delete,
        json!({"filter_id": created.filter_id, "ip_address": "127.0.0.10"})
    );
    assert!(deleted.deleted_at.is_some());
    let restored = run_endpoint!(
        runner,
        filter_restore,
        json!({"filter_id": created.filter_id, "ip_address": "127.0.0.10"})
    );
    assert!(restored.deleted_at.is_none());
}

#[tokio::test]
async fn flagged_message_send_is_atomic_creates_one_review_item_and_hides_mailbox() {
    let mut runner = TestRunner::setup().await;
    let sender = create_user(&runner, "flag-sender").await;
    let recipient_a = SAMPLE_USER_ID;
    let recipient_b = create_user(&runner, "flag-recipient-b").await;
    let recipient_c = create_user(&runner, "flag-recipient-c").await;
    let site_id = first_site_id(&runner).await;
    let unique = format!("flag-dm-{}", n());

    for index in 0..5 {
        let pattern = format!("{unique}-other-{index}");
        FilterService::create(runner.context(), None, other_type_filter(&pattern, index))
            .await
            .expect("other-type filter should be created");
    }
    FilterService::create(
        runner.context(),
        Some(site_id),
        message_filter(&format!("{unique}-site-only"), FilterSeverity::Block),
    )
    .await
    .expect("site message filter should be created");
    let flag_rule = FilterService::create(
        runner.context(),
        None,
        message_filter(&format!("{unique}-flag"), FilterSeverity::Flag),
    )
    .await
    .expect("message flag filter should be created");

    runner.set_request_context(RequestContext {
        user_id: Some(sender),
        ..Default::default()
    });
    let mailbox_secret = format!("mailbox-secret-{unique}");
    let unflagged = run_endpoint!(
        runner,
        message_draft_create,
        draft_json(
            sender,
            [recipient_a, recipient_b, recipient_c],
            &format!("ordinary {unique}"),
            &mailbox_secret,
        )
    );
    run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": unflagged.external_id, "ip_address": "127.0.0.10"})
    );

    let other_type_text = (0..5)
        .map(|index| format!("{unique}-other-{index}"))
        .collect::<Vec<_>>()
        .join(" ");
    let subject = format!("flagged subject {unique}-flag");
    let body = format!("ordinary body {other_type_text} {unique}-site-only");
    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_json(
            sender,
            [recipient_a, recipient_b, recipient_c],
            &subject,
            &body,
        )
    );
    let sent = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"})
    );
    assert_eq!(sent.content_flags.len(), 1);
    assert_eq!(sent.content_flags[0].field, "subject");

    let (records, recipients, messages) = table_counts(&runner, &sent.external_id).await;
    assert_eq!((records, recipients, messages), (1, 3, 4));
    let recipient_rows = MessageRecipientTable::find()
        .filter(message_recipient::Column::RecordId.eq(&sent.external_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    for (recipient, recipient_type) in [
        (recipient_a, "regular"),
        (recipient_b, "cc"),
        (recipient_c, "bcc"),
    ] {
        assert!(recipient_rows.iter().any(|row| {
            row.recipient_id == recipient
                && row.recipient_type
                    == match recipient_type {
                        "regular" => deepwell::types::MessageRecipientType::Regular,
                        "cc" => deepwell::types::MessageRecipientType::Cc,
                        "bcc" => deepwell::types::MessageRecipientType::Bcc,
                        _ => unreachable!(),
                    }
        }));
    }

    let items = ReviewItem::find()
        .filter(ItemColumn::ObjectType.eq("message"))
        .filter(ItemColumn::ObjectId.eq(&sent.external_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].filter_id, Some(flag_rule.filter_id));
    assert_eq!(items[0].occurrence_count, 1);
    assert_eq!(items[0].site_id, None);
    let incidences = Incidence::find()
        .filter(IncidenceColumn::ReviewItemId.eq(items[0].review_item_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(incidences.len(), 1);
    assert_eq!(incidences[0].field, "subject");
    assert_eq!(incidences[0].submitted_value, subject);

    let denied = run_endpoint_err!(
        runner,
        moderation_review_get,
        json!({"review_item_id": items[0].review_item_id})
    );
    assert_contains_error!(denied, deepwell::error::ErrorType::PermissionDenied);

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let detail = run_endpoint!(
        runner,
        moderation_review_get,
        json!({"review_item_id": items[0].review_item_id})
    );
    let serialized = serde_json::to_string(&detail).unwrap();
    assert!(serialized.contains(&subject));
    assert!(!serialized.contains(&mailbox_secret));
}

#[tokio::test]
async fn blocked_message_send_has_public_shape_durable_audit_and_no_partial_writes() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let recipient_b = create_user(&runner, "block-recipient-b").await;
    let recipient_c = create_user(&runner, "block-recipient-c").await;
    let unique = format!("block-dm-{}", n());
    let regex = format!("blocked-[0-9]+-{unique}");
    let rule = FilterService::create(
        runner.context(),
        None,
        message_filter(&regex, FilterSeverity::Block),
    )
    .await
    .expect("message block filter should be created");

    let subject = format!("ordinary blocked-send subject {unique}");
    let body = format!("blocked-123-{unique} in the body");
    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_json(
            ADMIN_USER_ID,
            [SAMPLE_USER_ID, recipient_b, recipient_c],
            &subject,
            &body,
        )
    );
    let edited = run_endpoint!(
        runner,
        message_draft_edit,
        json!({
            "message_draft_id": draft.external_id,
            "recipients": [SAMPLE_USER_ID],
            "carbon_copy": [recipient_b],
            "blind_carbon_copy": [recipient_c],
            "locale": "en",
            "subject": subject,
            "wikitext": body,
        })
    );
    assert_eq!(edited.external_id, draft.external_id);

    let error = run_endpoint_err!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"})
    );
    assert_contains_error!(error, deepwell::error::ErrorType::FilterViolation { .. });
    let rpc_error = exn_error_to_rpc_error(error);
    assert_eq!(rpc_error.code(), 5100);
    assert_eq!(
        rpc_error.message(),
        "The request violates a configured content filter"
    );
    let data: Value = serde_json::from_str(
        rpc_error
            .data()
            .expect("filter error should carry public data")
            .get(),
    )
    .expect("filter error data should be JSON");
    let extra = data["extra"].as_array().expect("extra should be an array");
    assert!(extra.iter().any(|entry| {
        entry["field"] == json!("wikitext")
            && entry["value"] == json!(body)
            && entry["failed_count"] == json!(1)
    }));
    let serialized = data.to_string();
    assert!(!serialized.contains(&regex));
    assert!(!serialized.contains("message filter test"));
    assert!(!serialized.contains("filter_id"));

    let (records, recipients, messages) = table_counts(&runner, &draft.external_id).await;
    assert_eq!((records, recipients, messages), (0, 0, 0));
    assert!(
        MessageDraftTable::find()
            .filter(message_draft::Column::ExternalId.eq(&draft.external_id))
            .count(runner.context().transaction())
            .await
            .unwrap()
            == 1
    );

    let audit_rows = AuditLog::find()
        .filter(AuditLogColumn::EventType.eq("filter.violation"))
        .order_by_desc(AuditLogColumn::EventId)
        .limit(50)
        .all(&runner.state().database)
        .await
        .expect("durable audit query should succeed");
    let audit = audit_rows
        .iter()
        .find(|row| {
            row.extra_string_1.as_deref().is_some_and(|metadata| {
                serde_json::from_str::<Value>(metadata)
                    .map(|metadata| metadata["filter_id"] == json!(rule.filter_id))
                    .unwrap_or(false)
            })
        })
        .expect("blocked message send should write durable filter evidence");
    let metadata: Value = serde_json::from_str(audit.extra_string_1.as_deref().unwrap())
        .expect("filter audit metadata should be JSON");
    assert_eq!(metadata["field"], json!("wikitext"));
    assert_eq!(metadata["value"], json!(body));
    AuditLog::delete_by_id(audit.event_id)
        .exec(&runner.state().database)
        .await
        .expect("durable test audit row should be removable");
}

#[tokio::test]
async fn flagged_message_body_review_incidence_is_limited_to_match_context() {
    let mut runner = TestRunner::setup().await;
    let sender = create_user(&runner, "excerpt-sender").await;
    let recipient_b = create_user(&runner, "excerpt-recipient-b").await;
    let recipient_c = create_user(&runner, "excerpt-recipient-c").await;
    let unique = format!("excerpt-dm-{}", n());
    let regex = format!("private-needle-[0-9]+-{unique}");
    FilterService::create(
        runner.context(),
        None,
        message_filter(&regex, FilterSeverity::Flag),
    )
    .await
    .expect("message flag filter should be created");

    let start_marker = format!("private-start-{unique}");
    let end_marker = format!("private-end-{unique}");
    let matched_text = format!("private-needle-123-{unique}");
    let body = format!(
        "{start_marker}{} {matched_text} {}{end_marker}",
        "a".repeat(360),
        "z".repeat(360),
    );
    runner.set_request_context(RequestContext {
        user_id: Some(sender),
        ..Default::default()
    });
    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_json(
            sender,
            [SAMPLE_USER_ID, recipient_b, recipient_c],
            &format!("ordinary excerpt subject {unique}"),
            &body,
        )
    );
    let sent = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"})
    );
    assert_eq!(sent.content_flags.len(), 1);
    assert_eq!(sent.content_flags[0].field, "wikitext");

    let items = ReviewItem::find()
        .filter(ItemColumn::ObjectType.eq("message"))
        .filter(ItemColumn::ObjectId.eq(&sent.external_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    let incidences = Incidence::find()
        .filter(IncidenceColumn::ReviewItemId.eq(items[0].review_item_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(incidences.len(), 1);
    let submitted = &incidences[0].submitted_value;
    assert!(submitted.contains(&matched_text));
    assert!(!submitted.contains(&start_marker));
    assert!(!submitted.contains(&end_marker));
    assert!(submitted.starts_with('…'));
    assert!(submitted.ends_with('…'));
    assert!(submitted.chars().count() <= 242);

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let detail = run_endpoint!(
        runner,
        moderation_review_get,
        json!({"review_item_id": items[0].review_item_id})
    );
    let serialized = serde_json::to_string(&detail).unwrap();
    assert!(serialized.contains(&matched_text));
    assert!(!serialized.contains(&start_marker));
    assert!(!serialized.contains(&end_marker));
}

#[tokio::test]
async fn recipient_block_precedes_message_filtering_and_remains_atomic() {
    let mut runner = TestRunner::setup().await;
    let sender = create_user(&runner, "ordering-sender").await;
    let recipient_b = create_user(&runner, "ordering-recipient-b").await;
    let recipient_c = create_user(&runner, "ordering-recipient-c").await;
    let unique = format!("ordering-dm-{}", n());
    let rule = FilterService::create(
        runner.context(),
        None,
        message_filter(&unique, FilterSeverity::Block),
    )
    .await
    .expect("message block filter should be created");

    RelationService::create(
        runner.context(),
        RelationType::UserBlock,
        RelationObject::User(SAMPLE_USER_ID),
        RelationObject::User(sender),
        sender,
        &UserBlockData {
            reason: "message filter ordering test".to_owned(),
        },
    )
    .await
    .expect("user block fixture should be created");

    runner.set_request_context(RequestContext {
        user_id: Some(sender),
        ..Default::default()
    });
    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_json(
            sender,
            [SAMPLE_USER_ID, recipient_b, recipient_c],
            &format!("{unique} subject"),
            "ordinary ordering body",
        )
    );
    let error = run_endpoint_err!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"})
    );
    assert_contains_error!(error, deepwell::error::ErrorType::UserBlockedUser);
    assert_no_error!(error, deepwell::error::ErrorType::FilterViolation { .. });
    let (records, recipients, messages) = table_counts(&runner, &draft.external_id).await;
    assert_eq!((records, recipients, messages), (0, 0, 0));

    let audit_rows = AuditLog::find()
        .filter(AuditLogColumn::EventType.eq("filter.violation"))
        .order_by_desc(AuditLogColumn::EventId)
        .limit(50)
        .all(&runner.state().database)
        .await
        .expect("durable audit query should succeed");
    assert!(!audit_rows.iter().any(|row| {
        row.extra_string_1.as_deref().is_some_and(|metadata| {
            serde_json::from_str::<Value>(metadata)
                .map(|metadata| metadata["filter_id"] == json!(rule.filter_id))
                .unwrap_or(false)
        })
    }));
}
