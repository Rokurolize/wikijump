/*
 * tests/message.rs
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

#[macro_use]
mod common;

use self::common::TestRunner;
use cuid2::cuid;
use deepwell::api::{build_server_at, build_server_state_without_workers};
use deepwell::config::{Config, Secrets};
use deepwell::constants::{
    ADMIN_USER_ID, SAMPLE_USER_ID, WIKIDOT_ANONYMOUS_USER_SENTINEL_ID,
    WIKIDOT_DELETED_USER_SENTINEL_ID,
};
use deepwell::error::{ErrorType, exn_error_to_rpc_error};
use deepwell::models::message::{self, Entity as MessageTable};
use deepwell::models::message_draft::{self, Entity as MessageDraftTable};
use deepwell::models::message_recipient::{self, Entity as MessageRecipientTable};
use deepwell::models::message_record::{self, Entity as MessageRecordTable};
use deepwell::models::{known_user, wikidot_user};
use deepwell::services::session::CreateSession;
use deepwell::services::{
    AuthenticationAttemptService, MessageService, RequestContext, ServiceContext,
    SessionService, UserService,
};
use deepwell::types::{MessageRecipientType, Reference};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbBackend, EntityTrait,
    PaginatorTrait, QueryFilter, Set, Statement, TransactionTrait, Value,
};
use serde_json::json;
use std::env;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use time::macros::datetime;

fn public_error(error: deepwell::error::ExnError) -> (i32, String) {
    let error = exn_error_to_rpc_error(error);
    (error.code(), error.message().to_owned())
}

fn draft_params(subject: &str, wikitext: &str) -> serde_json::Value {
    json!({
        "user_id": ADMIN_USER_ID,
        "recipients": [SAMPLE_USER_ID],
        "carbon_copy": [],
        "blind_carbon_copy": [],
        "locale": "en",
        "subject": subject,
        "wikitext": wikitext,
        "reply_to": null,
        "forwarded_from": null,
    })
}

fn draft_params_for_recipient(
    recipient_user_id: i64,
    subject: &str,
    wikitext: &str,
) -> serde_json::Value {
    json!({
        "user_id": ADMIN_USER_ID,
        "recipients": [recipient_user_id],
        "carbon_copy": [],
        "blind_carbon_copy": [],
        "locale": "en",
        "subject": subject,
        "wikitext": wikitext,
        "reply_to": null,
        "forwarded_from": null,
    })
}

fn draft_params_for_sender(
    sender_user_id: i64,
    recipient_user_id: i64,
    subject: &str,
    wikitext: &str,
) -> serde_json::Value {
    json!({
        "user_id": sender_user_id,
        "recipients": [recipient_user_id],
        "carbon_copy": [],
        "blind_carbon_copy": [],
        "locale": "en",
        "subject": subject,
        "wikitext": wikitext,
        "reply_to": null,
        "forwarded_from": null,
    })
}

async fn create_message_user(runner: &TestRunner, label: &str) -> i64 {
    let fixture_id = cuid();
    let user = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": format!("message-rate-{label} {fixture_id}"),
            "email": format!("message-rate-{label}-{fixture_id}@example.invalid"),
            "locales": ["en"],
            "password": "fixture-password",
            "bypass_email_verification": true,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    user.user_id
}

async fn seed_authentication_bucket(
    runner: &TestRunner,
    bucket_key: &str,
    attempts: i64,
) {
    runner
        .context()
        .transaction()
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO authentication_attempt (bucket_key, window_started_at, attempts)
             VALUES ($1, NOW(), $2)
             ON CONFLICT (bucket_key)
             DO UPDATE SET window_started_at = NOW(), attempts = $2",
            [Value::from(bucket_key.to_owned()), Value::from(attempts)],
        ))
        .await
        .expect("authentication bucket seed should succeed");
}

async fn delete_authentication_bucket(runner: &TestRunner, bucket_key: &str) {
    runner
        .context()
        .transaction()
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "DELETE FROM authentication_attempt WHERE bucket_key = $1",
            [Value::from(bucket_key.to_owned())],
        ))
        .await
        .expect("authentication bucket delete should succeed");
}

async fn authentication_bucket_attempts(
    runner: &TestRunner,
    bucket_key: &str,
) -> Option<i64> {
    let row = runner
        .context()
        .transaction()
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT attempts FROM authentication_attempt WHERE bucket_key = $1",
            [Value::from(bucket_key.to_owned())],
        ))
        .await
        .expect("authentication bucket query should succeed");
    row.map(|row| {
        row.try_get("", "attempts")
            .expect("attempt count should be an integer")
    })
}

async fn message_table_counts(runner: &TestRunner, record_id: &str) -> (u64, u64, u64) {
    let txn = runner.context().transaction();
    let records = MessageRecordTable::find()
        .filter(message_record::Column::ExternalId.eq(record_id))
        .count(txn)
        .await
        .expect("message record count should load");
    let recipients = MessageRecipientTable::find()
        .filter(message_recipient::Column::RecordId.eq(record_id))
        .count(txn)
        .await
        .expect("message recipient count should load");
    let messages = MessageTable::find()
        .filter(message::Column::RecordId.eq(record_id))
        .count(txn)
        .await
        .expect("message mailbox count should load");
    (records, recipients, messages)
}

async fn insert_imported_user(
    runner: &TestRunner,
    user_id: i32,
    name: &str,
    slug: &str,
    is_deleted: bool,
) {
    known_user::ActiveModel {
        user_id: Set(i64::from(user_id)),
    }
    .insert(runner.context().transaction())
    .await
    .expect("known_user fixture should insert");

    wikidot_user::ActiveModel {
        user_id: Set(user_id),
        created_at: Set(datetime!(2008-07-19 21:26:10 UTC)),
        fetched_at: Set(datetime!(2026-08-13 00:00:00 UTC)),
        is_deleted: Set(is_deleted),
        name: Set(Some(name.to_owned())),
        slug: Set(Some(slug.to_owned())),
        avatar_s3_hash: Set(None),
        real_name: Set(None),
        gender: Set(None),
        birthday: Set(None),
        location: Set(None),
        biography: Set(None),
        website: Set(None),
        karma: Set(0),
        is_pro: Set(false),
    }
    .insert(runner.context().transaction())
    .await
    .expect("wikidot_user fixture should insert");
}

#[tokio::test]
async fn message_pagination_list_endpoints_default_and_clamp_limit_through_serialized_params()
 {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params("Pagination clamp fixture", "Pagination clamp body"),
    );

    for (params, expected_limit, expected_offset) in [
        (json!({}), 50, 0),
        (json!({"offset": 0, "limit": 1}), 1, 0),
        (json!({"offset": 0, "limit": 200}), 200, 0),
        (json!({"offset": 2, "limit": 201}), 200, 2),
        (json!({"offset": 0, "limit": 0}), 1, 0),
    ] {
        let sent = run_endpoint!(runner, message_sent_list, params.clone());
        assert_eq!(sent.limit, expected_limit);
        assert_eq!(sent.offset, expected_offset);

        let drafts = run_endpoint!(runner, message_draft_list, params);
        assert_eq!(drafts.limit, expected_limit);
        assert_eq!(drafts.offset, expected_offset);
    }

    let record = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );
    runner.set_request_context(RequestContext {
        user_id: Some(SAMPLE_USER_ID),
        ..Default::default()
    });
    let inbox = run_endpoint!(runner, message_inbox_list, json!({}));
    assert_eq!(inbox.limit, 50);
    assert_eq!(inbox.offset, 0);
    assert!(
        inbox
            .messages
            .iter()
            .any(|message| message.record_id == record.external_id),
    );
}

async fn production_rpc_message_list_request(
    client: &reqwest::Client,
    address: SocketAddr,
    session_token: &str,
    method: &str,
    params: serde_json::Value,
    id: u64,
) -> serde_json::Value {
    client
        .post(format!("http://{address}"))
        .bearer_auth(
            env::var("DEEPWELL_RPC_TOKEN").expect("test RPC token must be configured"),
        )
        .header("X-Deepwell-Site-Id", "42")
        .header("X-Deepwell-Page", "category:page")
        .header("X-Deepwell-Session-Token", session_token)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .send()
        .await
        .expect("message list RPC request should complete")
        .json()
        .await
        .expect("message list RPC response should be JSON")
}

#[tokio::test]
async fn message_pagination_production_rpc_list_limits_round_trip_through_json_rpc() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("message pagination RPC state should build");
    let database = state.database.clone();
    let session_token = {
        let txn = state
            .database
            .begin()
            .await
            .expect("message pagination session transaction should start");
        let ctx = ServiceContext::new(&state, &txn);
        let token = SessionService::create(
            &ctx,
            CreateSession {
                user_id: ADMIN_USER_ID,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                user_agent: "message-pagination-rpc-boundary".to_owned(),
                restricted: false,
            },
        )
        .await
        .expect("message pagination admin session should be created");
        txn.commit()
            .await
            .expect("message pagination session transaction should commit");
        token
    };
    let (address, handle) =
        build_server_at(state, SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
            .await
            .expect("message pagination RPC server should start");
    let client = reqwest::Client::new();

    for (id, method, params, expected_limit, expected_offset) in [
        (1, "message_sent_list", json!({}), 50, 0),
        (
            2,
            "message_sent_list",
            json!({"offset": 2, "limit": 201}),
            200,
            2,
        ),
        (
            3,
            "message_sent_list",
            json!({"offset": 0, "limit": 0}),
            1,
            0,
        ),
        (4, "message_draft_list", json!({}), 50, 0),
        (
            5,
            "message_draft_list",
            json!({"offset": 3, "limit": 201}),
            200,
            3,
        ),
    ] {
        let response = production_rpc_message_list_request(
            &client,
            address,
            &session_token,
            method,
            params,
            id,
        )
        .await;
        assert!(
            response.get("error").is_none(),
            "{method} should accept serialized pagination params through production JSON-RPC: {response}",
        );
        assert_eq!(response["result"]["limit"], expected_limit);
        assert_eq!(response["result"]["offset"], expected_offset);
    }

    handle
        .stop()
        .expect("message pagination RPC server should stop");
    handle.stopped().await;
    database
        .execute_unprepared(&format!(
            "DELETE FROM session WHERE session_token = '{}'",
            session_token.replace('\'', "''"),
        ))
        .await
        .expect("message pagination session cleanup should succeed");
}

#[tokio::test]
async fn message_pagination_sent_list_uses_limit_and_offset_as_a_database_window() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let sender_user_id = create_message_user(&runner, "pagination-sender").await;
    let recipient_user_id = create_message_user(&runner, "pagination-recipient").await;

    runner.set_request_context(RequestContext {
        user_id: Some(sender_user_id),
        ..Default::default()
    });
    let mut subjects = Vec::new();
    for index in 0..3 {
        let subject = format!("Pagination window message {index}");
        let draft = run_endpoint!(
            runner,
            message_draft_create,
            draft_params_for_sender(
                sender_user_id,
                recipient_user_id,
                &subject,
                "Pagination window body",
            ),
        );
        run_endpoint!(
            runner,
            message_draft_send,
            json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
        );
        subjects.push(subject);
    }

    let first_page =
        run_endpoint!(runner, message_sent_list, json!({"offset": 0, "limit": 2}),);
    assert_eq!(first_page.total, 3);
    assert_eq!(first_page.limit, 2);
    assert_eq!(first_page.offset, 0);
    assert_eq!(first_page.messages.len(), 2);
    assert_eq!(first_page.messages[0].subject, subjects[2]);
    assert_eq!(first_page.messages[1].subject, subjects[1]);

    let second_page =
        run_endpoint!(runner, message_sent_list, json!({"offset": 2, "limit": 2}),);
    assert_eq!(second_page.total, 3);
    assert_eq!(second_page.limit, 2);
    assert_eq!(second_page.offset, 2);
    assert_eq!(second_page.messages.len(), 1);
    assert_eq!(second_page.messages[0].subject, subjects[0]);

    runner.set_request_context(RequestContext {
        user_id: Some(recipient_user_id),
        ..Default::default()
    });
    let inbox_middle =
        run_endpoint!(runner, message_inbox_list, json!({"offset": 1, "limit": 1}),);
    assert_eq!(inbox_middle.total, 3);
    assert_eq!(inbox_middle.messages.len(), 1);
    assert_eq!(inbox_middle.messages[0].subject, subjects[1]);
}

#[tokio::test]
async fn self_only_message_has_unread_inbox_and_sent_state() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let draft = run_endpoint!(
        runner,
        message_draft_create,
        json!({
            "user_id": ADMIN_USER_ID,
            "recipients": [],
            "carbon_copy": [ADMIN_USER_ID, ADMIN_USER_ID],
            "blind_carbon_copy": [],
            "locale": "en",
            "subject": "Self only",
            "wikitext": "Message to self",
            "reply_to": null,
            "forwarded_from": null,
        }),
    );
    let record = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );

    let messages = MessageTable::find()
        .filter(message::Column::RecordId.eq(&record.external_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(messages.len(), 1);
    let sender_message = &messages[0];
    assert_eq!(sender_message.user_id, ADMIN_USER_ID);
    assert!(sender_message.flag_inbox);
    assert!(sender_message.flag_outbox);
    assert!(sender_message.flag_self);
    assert!(!sender_message.flag_read);

    let inbox = run_endpoint!(
        runner,
        message_inbox_list,
        json!({"offset": 0, "limit": 10}),
    );
    let inbox_message = inbox
        .messages
        .iter()
        .find(|message| message.record_id == record.external_id)
        .expect("self recipient should see the record in the inbox");
    assert!(inbox_message.flag_inbox);
    assert!(!inbox_message.flag_read);

    let sent =
        run_endpoint!(runner, message_sent_list, json!({"offset": 0, "limit": 10}),);
    let sent_message = sent
        .messages
        .iter()
        .find(|message| message.record_id == record.external_id)
        .expect("self sender should see the record in the sent list");
    assert!(sent_message.flag_outbox);
    assert!(sent_message.flag_self);

    let recipients = MessageRecipientTable::find()
        .filter(message_recipient::Column::RecordId.eq(&record.external_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(recipients.len(), 1);
    assert_eq!(recipients[0].recipient_id, ADMIN_USER_ID);
    assert_eq!(recipients[0].recipient_type, MessageRecipientType::Cc);
}

#[tokio::test]
async fn self_and_other_message_marks_sender_as_self_and_outbox() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let draft = run_endpoint!(
        runner,
        message_draft_create,
        json!({
            "user_id": ADMIN_USER_ID,
            "recipients": [SAMPLE_USER_ID, SAMPLE_USER_ID],
            "carbon_copy": [ADMIN_USER_ID],
            "blind_carbon_copy": [],
            "locale": "en",
            "subject": "Self and other",
            "wikitext": "Message to self and another user",
            "reply_to": null,
            "forwarded_from": null,
        }),
    );
    let record = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );

    let messages = MessageTable::find()
        .filter(message::Column::RecordId.eq(&record.external_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(messages.len(), 2);

    let sender_message = messages
        .iter()
        .find(|message| message.user_id == ADMIN_USER_ID)
        .unwrap();
    assert!(sender_message.flag_inbox);
    assert!(sender_message.flag_outbox);
    assert!(sender_message.flag_self);

    let recipient_message = messages
        .iter()
        .find(|message| message.user_id == SAMPLE_USER_ID)
        .unwrap();
    assert!(recipient_message.flag_inbox);
    assert!(!recipient_message.flag_outbox);
    assert!(!recipient_message.flag_self);

    let recipients = MessageRecipientTable::find()
        .filter(message_recipient::Column::RecordId.eq(&record.external_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(recipients.len(), 2);
    assert!(recipients.iter().any(|recipient| {
        recipient.recipient_id == ADMIN_USER_ID
            && recipient.recipient_type == MessageRecipientType::Cc
    }));
    assert!(recipients.iter().any(|recipient| {
        recipient.recipient_id == SAMPLE_USER_ID
            && recipient.recipient_type == MessageRecipientType::Regular
    }));
}

#[tokio::test]
async fn imported_wikidot_recipient_is_addressable_without_local_activation() {
    const IMPORTED_USER_ID: i32 = 700_101;

    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    insert_imported_user(
        &runner,
        IMPORTED_USER_ID,
        "Imported Recipient",
        "imported-recipient",
        false,
    )
    .await;
    let imported_user_id = i64::from(IMPORTED_USER_ID);
    assert!(
        UserService::get_real_optional(runner.context(), Reference::Id(imported_user_id))
            .await
            .expect("real-user lookup should succeed")
            .is_none(),
        "the imported identity must begin as a Wikidot-only row",
    );

    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params_for_recipient(
            imported_user_id,
            "Imported recipient",
            "Message to an imported Wikidot identity",
        ),
    );
    let record = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );

    assert!(
        UserService::get_real_optional(runner.context(), Reference::Id(imported_user_id))
            .await
            .expect("real-user lookup should succeed after send")
            .is_none(),
        "message delivery must not activate or authenticate the imported identity",
    );
    let recipient_rows = MessageRecipientTable::find()
        .filter(message_recipient::Column::RecordId.eq(&record.external_id))
        .all(runner.context().transaction())
        .await
        .expect("message recipient rows should load");
    assert_eq!(recipient_rows.len(), 1);
    assert_eq!(recipient_rows[0].recipient_id, imported_user_id);
    assert_eq!(
        recipient_rows[0].recipient_type,
        MessageRecipientType::Regular
    );

    let recipient_message = MessageService::get_message(
        runner.context(),
        &record.external_id,
        imported_user_id,
    )
    .await
    .expect("the imported recipient should have an inbox row");
    assert!(recipient_message.flag_inbox);
    assert!(!recipient_message.flag_outbox);
    assert!(!recipient_message.flag_self);

    let sent =
        run_endpoint!(runner, message_sent_list, json!({"offset": 0, "limit": 10}),);
    let sent_message = sent
        .messages
        .iter()
        .find(|message| message.record_id == record.external_id)
        .expect("sender should see the imported-recipient message");
    assert_eq!(sent_message.recipients.len(), 1);
    assert_eq!(sent_message.recipients[0].user_id, imported_user_id);
    assert_eq!(
        sent_message.recipients[0].user_name.as_deref(),
        Some("Imported Recipient"),
    );
    assert_eq!(
        sent_message.recipients[0].user_slug.as_deref(),
        Some("imported-recipient"),
    );
}

#[tokio::test]
async fn imported_wikidot_same_name_slug_collision_is_addressed_by_id_without_confusion()
{
    const IMPORTED_USER_A_ID: i32 = 700_201;
    const IMPORTED_USER_B_ID: i32 = 700_202;
    const COLLIDING_NAME: &str = "Imported Collision";
    const COLLIDING_SLUG: &str = "imported-collision";

    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    insert_imported_user(
        &runner,
        IMPORTED_USER_A_ID,
        COLLIDING_NAME,
        COLLIDING_SLUG,
        false,
    )
    .await;
    insert_imported_user(
        &runner,
        IMPORTED_USER_B_ID,
        COLLIDING_NAME,
        COLLIDING_SLUG,
        false,
    )
    .await;
    let imported_a = i64::from(IMPORTED_USER_A_ID);
    let imported_b = i64::from(IMPORTED_USER_B_ID);

    for user_id in [imported_a, imported_b] {
        assert!(
            UserService::get_real_optional(runner.context(), Reference::Id(user_id))
                .await
                .expect("real-user lookup should succeed")
                .is_none(),
            "colliding imported identities must start as Wikidot-only rows",
        );
    }

    let resolved_a =
        UserService::get_optional(runner.context(), Reference::Id(imported_a))
            .await
            .expect("ID lookup for imported identity A should succeed")
            .expect("imported identity A should resolve by ID");
    let resolved_b =
        UserService::get_optional(runner.context(), Reference::Id(imported_b))
            .await
            .expect("ID lookup for imported identity B should succeed")
            .expect("imported identity B should resolve by ID");
    assert_eq!(resolved_a.user_id(), imported_a);
    assert_eq!(resolved_b.user_id(), imported_b);
    assert_eq!(resolved_a.slug().as_deref(), Some(COLLIDING_SLUG));
    assert_eq!(resolved_b.slug().as_deref(), Some(COLLIDING_SLUG));

    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params_for_recipient(
            imported_a,
            "Imported collision",
            "Message to one imported identity in a same-name slug collision",
        ),
    );
    let record = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );

    for user_id in [imported_a, imported_b] {
        assert!(
            UserService::get_real_optional(runner.context(), Reference::Id(user_id))
                .await
                .expect("real-user lookup should succeed after send")
                .is_none(),
            "message delivery must not activate either colliding imported identity",
        );
    }

    let recipient_rows = MessageRecipientTable::find()
        .filter(message_recipient::Column::RecordId.eq(&record.external_id))
        .all(runner.context().transaction())
        .await
        .expect("message recipient rows should load");
    assert_eq!(recipient_rows.len(), 1);
    assert_eq!(recipient_rows[0].recipient_id, imported_a);
    assert_eq!(
        recipient_rows[0].recipient_type,
        MessageRecipientType::Regular
    );

    let colliding_recipient_rows = MessageRecipientTable::find()
        .filter(message_recipient::Column::RecipientId.eq(imported_b))
        .all(runner.context().transaction())
        .await
        .expect("colliding recipient rows should load");
    assert!(
        colliding_recipient_rows.is_empty(),
        "the colliding imported identity must not receive the message",
    );

    let selected_message =
        MessageService::get_message(runner.context(), &record.external_id, imported_a)
            .await
            .expect("the selected imported recipient should have an inbox row");
    assert!(selected_message.flag_inbox);
    assert!(!selected_message.flag_outbox);
    assert!(!selected_message.flag_self);

    let colliding_message = MessageService::get_message_optional(
        runner.context(),
        &record.external_id,
        imported_b,
    )
    .await
    .expect("colliding recipient message lookup should succeed");
    assert!(
        colliding_message.is_none(),
        "the colliding imported identity must not get a mailbox row",
    );

    let sent =
        run_endpoint!(runner, message_sent_list, json!({"offset": 0, "limit": 10}),);
    let sent_message = sent
        .messages
        .iter()
        .find(|message| message.record_id == record.external_id)
        .expect("sender should see the colliding-imported-recipient message");
    assert_eq!(sent_message.recipients.len(), 1);
    assert_eq!(sent_message.recipients[0].user_id, imported_a);
    assert_eq!(
        sent_message.recipients[0].user_name.as_deref(),
        Some(COLLIDING_NAME),
    );
    assert_eq!(
        sent_message.recipients[0].user_slug.as_deref(),
        Some(COLLIDING_SLUG),
    );

    let slug_lookup = UserService::get_optional(
        runner.context(),
        Reference::Slug(COLLIDING_SLUG.into()),
    )
    .await;
    assert!(
        slug_lookup.is_err(),
        "colliding imported slugs must fail closed rather than resolving to either identity",
    );
}

#[tokio::test]
async fn wikidot_sentinel_recipients_fail_closed_before_draft_and_send_side_effects() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let sentinels = [
        (
            WIKIDOT_DELETED_USER_SENTINEL_ID,
            "Deleted User Sentinel",
            "deleted-user-sentinel",
        ),
        (
            WIKIDOT_ANONYMOUS_USER_SENTINEL_ID,
            "Anonymous User Sentinel",
            "anonymous-user-sentinel",
        ),
    ];
    for (sentinel_user_id, name, slug) in sentinels {
        insert_imported_user(
            &runner,
            i32::try_from(sentinel_user_id).expect("sentinel fixture should fit i32"),
            name,
            slug,
            false,
        )
        .await;

        let error = run_endpoint_err!(
            runner,
            message_draft_create,
            draft_params_for_recipient(
                sentinel_user_id,
                "Sentinel recipient",
                "This draft must not be created",
            ),
        );
        assert_contains_error!(error, deepwell::error::ErrorType::UserNotFound);
    }
    assert_eq!(
        MessageDraftTable::find()
            .count(runner.context().transaction())
            .await
            .expect("message draft count should load"),
        0,
        "sentinel draft validation must happen before draft persistence",
    );

    for (sentinel_user_id, _, _) in sentinels {
        let draft = run_endpoint!(
            runner,
            message_draft_create,
            draft_params("Valid before recipient rewrite", "Valid body"),
        );
        message_draft::ActiveModel {
            external_id: Set(draft.external_id.clone()),
            recipients: Set(json!({"r": [sentinel_user_id], "cc": [], "bcc": []})),
            ..Default::default()
        }
        .update(runner.context().transaction())
        .await
        .expect("legacy sentinel recipient fixture should be stored");

        let error = run_endpoint_err!(
            runner,
            message_draft_send,
            json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
        );
        assert_contains_error!(error, deepwell::error::ErrorType::UserNotFound);
        assert!(
            MessageService::get_draft_optional(runner.context(), &draft.external_id)
                .await
                .expect("draft lookup should succeed")
                .is_some(),
            "a failed sentinel send must not consume the draft",
        );
    }

    assert_eq!(
        MessageRecordTable::find()
            .count(runner.context().transaction())
            .await
            .expect("message record count should load"),
        0,
    );
    assert_eq!(
        MessageRecipientTable::find()
            .count(runner.context().transaction())
            .await
            .expect("message recipient count should load"),
        0,
    );
    assert_eq!(
        MessageTable::find()
            .count(runner.context().transaction())
            .await
            .expect("message mailbox count should load"),
        0,
    );
}

#[tokio::test]
async fn missing_and_deleted_recipients_fail_closed_for_message_drafts() {
    const MISSING_USER_ID: i64 = 999_999_999;
    const DELETED_IMPORTED_USER_ID: i32 = 700_102;

    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    insert_imported_user(
        &runner,
        DELETED_IMPORTED_USER_ID,
        "Deleted Imported Recipient",
        "deleted-imported-recipient",
        true,
    )
    .await;
    let deleted_imported_user_id = i64::from(DELETED_IMPORTED_USER_ID);

    let deleted_real_user = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": "Deleted Message Recipient",
            "email": "deleted-message-recipient@example.invalid",
            "locales": ["en"],
            "password": "fixture-password",
            "bypass_email_verification": true,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    run_endpoint!(
        runner,
        user_delete,
        json!({
            "user": deleted_real_user.user_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    for recipient_user_id in [
        MISSING_USER_ID,
        deleted_imported_user_id,
        deleted_real_user.user_id,
    ] {
        let error = run_endpoint_err!(
            runner,
            message_draft_create,
            draft_params_for_recipient(
                recipient_user_id,
                "Unavailable recipient",
                "This draft must not be created",
            ),
        );
        assert_contains_error!(error, deepwell::error::ErrorType::UserNotFound);
    }

    assert_eq!(
        MessageDraftTable::find()
            .count(runner.context().transaction())
            .await
            .expect("message draft count should load"),
        0,
    );
}

#[tokio::test]
async fn message_send_sender_rate_limit_rejects_only_that_sender() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let sender = create_message_user(&runner, "capped-sender").await;
    let other_sender = create_message_user(&runner, "other-sender").await;
    let recipient = SAMPLE_USER_ID;

    seed_authentication_bucket(
        &runner,
        &AuthenticationAttemptService::message_send_user_bucket(sender),
        20,
    )
    .await;

    runner.set_request_context(RequestContext {
        user_id: Some(sender),
        ..Default::default()
    });
    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params_for_sender(sender, recipient, "Capped sender", "Rate-limited body"),
    );
    let error = run_endpoint_err!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );
    assert_contains_error!(error, ErrorType::RateLimited);
    let rate_error = extract_error!(error, ErrorType::RateLimited)
        .expect("rate-limit error should be present");
    assert!(
        rate_error
            .message
            .contains("direct message send rate limit"),
        "rate-limit error should carry message-send context: {}",
        rate_error.message,
    );
    assert_eq!(public_error(error).0, ErrorType::RateLimited.code());
    assert_eq!(
        message_table_counts(&runner, &draft.external_id).await,
        (0, 0, 0),
    );

    runner.set_request_context(RequestContext {
        user_id: Some(other_sender),
        ..Default::default()
    });
    let unaffected_draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params_for_sender(
            other_sender,
            recipient,
            "Unaffected sender",
            "This send is allowed",
        ),
    );
    let sent = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": unaffected_draft.external_id, "ip_address": "127.0.0.10"}),
    );
    assert_eq!(sent.sender_id, other_sender);
    assert_eq!(
        authentication_bucket_attempts(
            &runner,
            &AuthenticationAttemptService::message_send_user_bucket(other_sender),
        )
        .await,
        Some(1),
    );
    assert_eq!(
        authentication_bucket_attempts(
            &runner,
            &AuthenticationAttemptService::message_send_target_bucket(recipient),
        )
        .await,
        Some(1),
    );
}

#[tokio::test]
async fn message_send_recipient_rate_limit_is_per_recipient() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let sender = create_message_user(&runner, "recipient-cap-sender").await;
    let capped_recipient = create_message_user(&runner, "capped-recipient").await;
    let open_recipient = SAMPLE_USER_ID;

    seed_authentication_bucket(
        &runner,
        &AuthenticationAttemptService::message_send_target_bucket(capped_recipient),
        50,
    )
    .await;

    runner.set_request_context(RequestContext {
        user_id: Some(sender),
        ..Default::default()
    });
    let capped_draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params_for_sender(
            sender,
            capped_recipient,
            "Capped recipient",
            "Rate-limited body",
        ),
    );
    let error = run_endpoint_err!(
        runner,
        message_draft_send,
        json!({"message_draft_id": capped_draft.external_id, "ip_address": "127.0.0.10"}),
    );
    assert_contains_error!(error, ErrorType::RateLimited);
    assert_eq!(
        message_table_counts(&runner, &capped_draft.external_id).await,
        (0, 0, 0),
    );

    let open_draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params_for_sender(
            sender,
            open_recipient,
            "Open recipient",
            "This send is allowed",
        ),
    );
    let sent = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": open_draft.external_id, "ip_address": "127.0.0.10"}),
    );
    assert_eq!(sent.sender_id, sender);
    assert_eq!(
        authentication_bucket_attempts(
            &runner,
            &AuthenticationAttemptService::message_send_target_bucket(open_recipient),
        )
        .await,
        Some(1),
    );

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let other_sender_draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params_for_sender(
            ADMIN_USER_ID,
            capped_recipient,
            "Another sender",
            "The recipient cap still applies",
        ),
    );
    let error = run_endpoint_err!(
        runner,
        message_draft_send,
        json!({"message_draft_id": other_sender_draft.external_id, "ip_address": "127.0.0.10"}),
    );
    assert_contains_error!(error, ErrorType::RateLimited);
    assert_eq!(
        message_table_counts(&runner, &other_sender_draft.external_id).await,
        (0, 0, 0),
    );
}

#[tokio::test]
async fn successful_message_send_reserves_each_distinct_recipient_once() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let other_recipient = create_message_user(&runner, "bucket-other-recipient").await;

    let draft = run_endpoint!(
        runner,
        message_draft_create,
        json!({
            "user_id": ADMIN_USER_ID,
            "recipients": [SAMPLE_USER_ID],
            "carbon_copy": [SAMPLE_USER_ID, other_recipient],
            "blind_carbon_copy": [],
            "locale": "en",
            "subject": "Rate bucket accounting",
            "wikitext": "One reservation for each distinct recipient identity",
            "reply_to": null,
            "forwarded_from": null,
        }),
    );
    run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );

    assert_eq!(
        authentication_bucket_attempts(
            &runner,
            &AuthenticationAttemptService::message_send_user_bucket(ADMIN_USER_ID),
        )
        .await,
        Some(2),
        "the conservative sender fallback counts one send per distinct recipient",
    );
    assert_eq!(
        authentication_bucket_attempts(
            &runner,
            &AuthenticationAttemptService::message_send_target_bucket(SAMPLE_USER_ID),
        )
        .await,
        Some(1),
        "duplicate recipient rows still count as one send to that recipient",
    );
    assert_eq!(
        authentication_bucket_attempts(
            &runner,
            &AuthenticationAttemptService::message_send_target_bucket(other_recipient),
        )
        .await,
        Some(1),
    );
    assert_eq!(
        authentication_bucket_attempts(
            &runner,
            &AuthenticationAttemptService::message_send_target_bucket(ADMIN_USER_ID),
        )
        .await,
        None,
    );
}

#[tokio::test]
async fn rate_limited_message_send_is_atomic_and_preserves_the_draft() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let capped_recipient = create_message_user(&runner, "atomic-capped-recipient").await;
    let other_recipient = create_message_user(&runner, "atomic-other-recipient").await;

    seed_authentication_bucket(
        &runner,
        &AuthenticationAttemptService::message_send_target_bucket(capped_recipient),
        50,
    )
    .await;

    let subject = "Atomic rate-limited send";
    let wikitext = "This draft must survive the rate-limit rejection";
    let draft = run_endpoint!(
        runner,
        message_draft_create,
        json!({
            "user_id": ADMIN_USER_ID,
            "recipients": [SAMPLE_USER_ID],
            "carbon_copy": [capped_recipient],
            "blind_carbon_copy": [other_recipient],
            "locale": "en",
            "subject": subject,
            "wikitext": wikitext,
            "reply_to": null,
            "forwarded_from": null,
        }),
    );
    let error = run_endpoint_err!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );
    assert_contains_error!(error, ErrorType::RateLimited);
    assert_eq!(
        message_table_counts(&runner, &draft.external_id).await,
        (0, 0, 0),
        "a rate-limited send must not write partial message state",
    );

    let retained = run_endpoint!(
        runner,
        message_draft_get,
        json!({"message_draft_id": draft.external_id}),
    );
    assert_eq!(retained.subject, subject);
    assert_eq!(retained.wikitext, wikitext);

    delete_authentication_bucket(
        &runner,
        &AuthenticationAttemptService::message_send_target_bucket(capped_recipient),
    )
    .await;
    let sent = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );
    assert_eq!(
        message_table_counts(&runner, &sent.external_id).await,
        (1, 3, 4),
        "the preserved draft should send exactly once after the cap is cleared",
    );
}

#[tokio::test]
async fn message_draft_mutations_do_not_reveal_foreign_drafts() {
    const ABSENT_DRAFT_ID: &str = "c00000000000000000000000";

    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let editable = run_endpoint!(
        runner,
        message_draft_create,
        draft_params("Private editable draft", "Original edit body"),
    );
    let deletable = run_endpoint!(
        runner,
        message_draft_create,
        draft_params("Private deletable draft", "Original delete body"),
    );
    let sendable = run_endpoint!(
        runner,
        message_draft_create,
        draft_params("Private sendable draft", "Original send body"),
    );

    let edit_params = |message_draft_id: &str| {
        json!({
            "message_draft_id": message_draft_id,
            "recipients": [SAMPLE_USER_ID],
            "carbon_copy": [],
            "blind_carbon_copy": [],
            "locale": "en",
            "subject": "Unauthorized update",
            "wikitext": "Unauthorized body",
        })
    };

    macro_rules! assert_indistinguishable {
        ($endpoint:ident, $existing:expr, $absent:expr, $expected:expr $(,)?) => {{
            let existing_error =
                public_error(run_endpoint_err!(runner, $endpoint, $existing));
            let absent_error =
                public_error(run_endpoint_err!(runner, $endpoint, $absent));
            let expected = ($expected.code(), $expected.summary().to_owned());

            assert_eq!(existing_error, expected);
            assert_eq!(existing_error, absent_error);
        }};
    }

    runner.set_request_context(RequestContext {
        user_id: Some(SAMPLE_USER_ID),
        ..Default::default()
    });
    assert_indistinguishable!(
        message_draft_edit,
        edit_params(editable.external_id.as_str()),
        edit_params(ABSENT_DRAFT_ID),
        deepwell::error::ErrorType::MessageDraftNotFound,
    );
    assert_indistinguishable!(
        message_draft_delete,
        json!({"message_draft_id": deletable.external_id}),
        json!({"message_draft_id": ABSENT_DRAFT_ID}),
        deepwell::error::ErrorType::MessageDraftNotFound,
    );
    assert_indistinguishable!(
        message_draft_send,
        json!({"message_draft_id": sendable.external_id, "ip_address": "127.0.0.10"}),
        json!({"message_draft_id": ABSENT_DRAFT_ID, "ip_address": "127.0.0.10"}),
        deepwell::error::ErrorType::MessageDraftNotFound,
    );

    runner.set_request_context(RequestContext::default());
    assert_indistinguishable!(
        message_draft_edit,
        edit_params(editable.external_id.as_str()),
        edit_params(ABSENT_DRAFT_ID),
        deepwell::error::ErrorType::NotAuthenticated,
    );
    assert_indistinguishable!(
        message_draft_delete,
        json!({"message_draft_id": deletable.external_id}),
        json!({"message_draft_id": ABSENT_DRAFT_ID}),
        deepwell::error::ErrorType::NotAuthenticated,
    );
    assert_indistinguishable!(
        message_draft_send,
        json!({"message_draft_id": sendable.external_id, "ip_address": "127.0.0.10"}),
        json!({"message_draft_id": ABSENT_DRAFT_ID, "ip_address": "127.0.0.10"}),
        deepwell::error::ErrorType::NotAuthenticated,
    );

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    for expected in [&editable, &deletable, &sendable] {
        let actual =
            MessageService::get_draft(runner.context(), expected.external_id.as_str())
                .await
                .expect("a denied mutation must preserve the owner's draft");
        assert_eq!(&actual, expected);
    }
}

#[tokio::test]
async fn message_draft_lifecycle_sends_and_deletes_drafts() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params("Initial subject", "Initial **body**"),
    );
    assert_eq!(draft.user_id, ADMIN_USER_ID);
    assert_eq!(draft.subject, "Initial subject");

    runner.set_request_context(RequestContext {
        user_id: Some(SAMPLE_USER_ID),
        ..Default::default()
    });
    let error = run_endpoint_err!(
        runner,
        message_draft_edit,
        json!({
            "message_draft_id": draft.external_id,
            "recipients": [SAMPLE_USER_ID],
            "carbon_copy": [],
            "blind_carbon_copy": [],
            "locale": "en",
            "subject": "Unauthorized update",
            "wikitext": "Unauthorized body",
        }),
    );
    assert_contains_error!(error, deepwell::error::ErrorType::MessageDraftNotFound,);
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let edited = run_endpoint!(
        runner,
        message_draft_edit,
        json!({
            "message_draft_id": draft.external_id,
            "recipients": [SAMPLE_USER_ID],
            "carbon_copy": [],
            "blind_carbon_copy": [],
            "locale": "en",
            "subject": "Updated subject",
            "wikitext": "Updated body",
        }),
    );
    assert_eq!(edited.external_id, draft.external_id);
    assert_eq!(edited.subject, "Updated subject");
    assert!(edited.updated_at.is_some());

    let record = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": edited.external_id, "ip_address": "127.0.0.10"}),
    );
    assert_eq!(record.sender_id, ADMIN_USER_ID);
    assert_eq!(record.subject, "Updated subject");

    assert!(
        MessageService::get_draft_optional(runner.context(), &record.external_id)
            .await
            .unwrap()
            .is_none(),
    );

    let recipient_message = MessageService::get_message(
        runner.context(),
        &record.external_id,
        SAMPLE_USER_ID,
    )
    .await
    .unwrap();
    assert!(recipient_message.flag_inbox);
    assert!(!recipient_message.flag_outbox);
    assert!(!recipient_message.flag_self);

    let sender_message =
        MessageService::get_message(runner.context(), &record.external_id, ADMIN_USER_ID)
            .await
            .unwrap();
    assert!(!sender_message.flag_inbox);
    assert!(sender_message.flag_outbox);
    assert!(!sender_message.flag_self);

    let deletable = run_endpoint!(
        runner,
        message_draft_create,
        draft_params("Delete me", "Temporary body"),
    );
    run_endpoint!(
        runner,
        message_draft_delete,
        json!({"message_draft_id": deletable.external_id}),
    );
    assert!(
        MessageService::get_draft_optional(runner.context(), &deletable.external_id)
            .await
            .unwrap()
            .is_none(),
    );
}

#[tokio::test]
async fn message_reference_drafts_require_sender_or_recipient_access() {
    const UNRELATED_USER_ID: i64 = -6;
    const NONEXISTENT_MESSAGE_ID: &str = "c00000000000000000000000";

    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let source_draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params("Access-controlled message", "Private body"),
    );
    let source_message = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": source_draft.external_id, "ip_address": "127.0.0.10"}),
    );
    let source_message_id = source_message.external_id.as_str();
    let unrelated_drafts_before = MessageDraftTable::find()
        .filter(message_draft::Column::UserId.eq(UNRELATED_USER_ID))
        .count(runner.context().transaction())
        .await
        .expect("unrelated actor draft count should load");

    let reference_draft_params =
        |user_id: i64, reply_to: Option<&str>, forwarded_from: Option<&str>| {
            json!({
                "user_id": user_id,
                "recipients": [ADMIN_USER_ID],
                "carbon_copy": [],
                "blind_carbon_copy": [],
                "locale": "en",
                "subject": "Message access check",
                "wikitext": "Private response",
                "reply_to": reply_to,
                "forwarded_from": forwarded_from,
            })
        };

    runner.set_request_context(RequestContext {
        user_id: Some(SAMPLE_USER_ID),
        ..Default::default()
    });
    let recipient_reply = deepwell::endpoints::all::message_draft_create(
        runner.context(),
        common::make_params(reference_draft_params(
            SAMPLE_USER_ID,
            Some(source_message_id),
            None,
        )),
    )
    .await
    .expect("a recipient should be able to reply to a visible message");
    assert_eq!(recipient_reply.reply_to.as_deref(), Some(source_message_id),);
    let recipient_forward = deepwell::endpoints::all::message_draft_create(
        runner.context(),
        common::make_params(reference_draft_params(
            SAMPLE_USER_ID,
            None,
            Some(source_message_id),
        )),
    )
    .await
    .expect("a recipient should be able to forward a visible message");
    assert_eq!(
        recipient_forward.forwarded_from.as_deref(),
        Some(source_message_id),
    );

    runner.set_request_context(RequestContext {
        user_id: Some(UNRELATED_USER_ID),
        ..Default::default()
    });
    let unrelated_reply = deepwell::endpoints::all::message_draft_create(
        runner.context(),
        common::make_params(reference_draft_params(
            UNRELATED_USER_ID,
            Some(source_message_id),
            None,
        )),
    )
    .await
    .expect_err("an unrelated actor must not reply to a private message");
    let unrelated_reply_rpc = exn_error_to_rpc_error(unrelated_reply);
    assert_eq!(
        unrelated_reply_rpc.code(),
        deepwell::error::ErrorType::MessageNotFound.code(),
    );
    assert_eq!(
        unrelated_reply_rpc.message(),
        deepwell::error::ErrorType::MessageNotFound.summary(),
    );
    let unrelated_forward = deepwell::endpoints::all::message_draft_create(
        runner.context(),
        common::make_params(reference_draft_params(
            UNRELATED_USER_ID,
            None,
            Some(source_message_id),
        )),
    )
    .await
    .expect_err("an unrelated actor must not forward a private message");
    let unrelated_forward_rpc = exn_error_to_rpc_error(unrelated_forward);
    assert_eq!(
        unrelated_forward_rpc.code(),
        deepwell::error::ErrorType::MessageNotFound.code(),
    );
    assert_eq!(
        unrelated_forward_rpc.message(),
        deepwell::error::ErrorType::MessageNotFound.summary(),
    );

    let spoofed_recipient = deepwell::endpoints::all::message_draft_create(
        runner.context(),
        common::make_params(reference_draft_params(
            SAMPLE_USER_ID,
            Some(source_message_id),
            None,
        )),
    )
    .await
    .expect_err("an unrelated actor must not impersonate an authorized recipient");
    assert_contains_error!(
        spoofed_recipient,
        deepwell::error::ErrorType::PermissionDenied,
    );

    let unrelated_drafts_after = MessageDraftTable::find()
        .filter(message_draft::Column::UserId.eq(UNRELATED_USER_ID))
        .count(runner.context().transaction())
        .await
        .expect("unrelated actor draft count should reload");
    assert_eq!(
        unrelated_drafts_after, unrelated_drafts_before,
        "denied references must not create a draft",
    );

    let nonexistent_reply = deepwell::endpoints::all::message_draft_create(
        runner.context(),
        common::make_params(reference_draft_params(
            UNRELATED_USER_ID,
            Some(NONEXISTENT_MESSAGE_ID),
            None,
        )),
    )
    .await
    .expect_err("a nonexistent reply target must fail closed");
    let nonexistent_reply_rpc = exn_error_to_rpc_error(nonexistent_reply);
    assert_eq!(
        nonexistent_reply_rpc.code(),
        deepwell::error::ErrorType::MessageNotFound.code(),
    );
    assert_eq!(
        nonexistent_reply_rpc.message(),
        deepwell::error::ErrorType::MessageNotFound.summary(),
    );
    let nonexistent_forward = deepwell::endpoints::all::message_draft_create(
        runner.context(),
        common::make_params(reference_draft_params(
            UNRELATED_USER_ID,
            None,
            Some(NONEXISTENT_MESSAGE_ID),
        )),
    )
    .await
    .expect_err("a nonexistent forward target must fail closed");
    let nonexistent_forward_rpc = exn_error_to_rpc_error(nonexistent_forward);
    assert_eq!(
        nonexistent_forward_rpc.code(),
        deepwell::error::ErrorType::MessageNotFound.code(),
    );
    assert_eq!(
        nonexistent_forward_rpc.message(),
        deepwell::error::ErrorType::MessageNotFound.summary(),
    );
    assert_eq!(
        (unrelated_reply_rpc.code(), unrelated_reply_rpc.message()),
        (
            nonexistent_reply_rpc.code(),
            nonexistent_reply_rpc.message()
        ),
        "unauthorized and absent reply targets must have the same public error",
    );
    assert_eq!(
        (
            unrelated_forward_rpc.code(),
            unrelated_forward_rpc.message(),
        ),
        (
            nonexistent_forward_rpc.code(),
            nonexistent_forward_rpc.message(),
        ),
        "unauthorized and absent forward targets must have the same public error",
    );
}

#[tokio::test]
async fn message_read_views_list_owned_messages_and_hide_foreign_records() {
    const UNRELATED_USER_ID: i64 = -6;
    const ABSENT_MESSAGE_ID: &str = "c00000000000000000000000";

    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params("Readable subject", "Readable **body**"),
    );
    let draft_view = run_endpoint!(
        runner,
        message_draft_get,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );
    assert_eq!(draft_view.message_draft_id, draft.external_id);
    assert_eq!(draft_view.wikitext, "Readable **body**");
    assert_eq!(draft_view.recipients.len(), 1);
    assert_eq!(draft_view.recipients[0].user_id, SAMPLE_USER_ID);

    let draft_list = run_endpoint!(
        runner,
        message_draft_list,
        json!({"offset": 0, "limit": 10}),
    );
    assert!(
        draft_list
            .drafts
            .iter()
            .any(|listed| listed.message_draft_id == draft.external_id),
    );

    let record = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );

    let sent =
        run_endpoint!(runner, message_sent_list, json!({"offset": 0, "limit": 10}),);
    let sent_message = sent
        .messages
        .iter()
        .find(|message| message.record_id == record.external_id)
        .expect("sender should see the record in the sent list");
    assert!(sent_message.flag_outbox);
    assert_eq!(sent_message.sender.user_id, ADMIN_USER_ID);
    assert_eq!(sent_message.recipients[0].user_id, SAMPLE_USER_ID);

    let sender_view = run_endpoint!(
        runner,
        message_get,
        json!({"record_id": record.external_id}),
    );
    assert!(sender_view.body_html.contains("<strong>body</strong>"));
    assert_eq!(sender_view.summary.subject, "Readable subject");
    assert!(!sender_view.summary.flag_read);

    runner.set_request_context(RequestContext {
        user_id: Some(SAMPLE_USER_ID),
        ..Default::default()
    });
    let inbox = run_endpoint!(
        runner,
        message_inbox_list,
        json!({"offset": 0, "limit": 10}),
    );
    let inbox_message = inbox
        .messages
        .iter()
        .find(|message| message.record_id == record.external_id)
        .expect("recipient should see the record in the inbox");
    assert!(inbox_message.flag_inbox);
    assert!(!inbox_message.flag_read);

    let recipient_view = run_endpoint!(
        runner,
        message_get,
        json!({"record_id": record.external_id}),
    );
    assert_eq!(recipient_view.summary.record_id, record.external_id);
    assert!(recipient_view.summary.flag_read);

    let recipient_row = MessageService::get_message(
        runner.context(),
        &record.external_id,
        SAMPLE_USER_ID,
    )
    .await
    .unwrap();
    assert!(recipient_row.flag_read);

    runner.set_request_context(RequestContext {
        user_id: Some(UNRELATED_USER_ID),
        ..Default::default()
    });
    let foreign_error = run_endpoint_err!(
        runner,
        message_get,
        json!({"record_id": record.external_id}),
    );
    let absent_error =
        run_endpoint_err!(runner, message_get, json!({"record_id": ABSENT_MESSAGE_ID}),);
    let foreign_rpc_error = exn_error_to_rpc_error(foreign_error);
    let absent_rpc_error = exn_error_to_rpc_error(absent_error);
    assert_eq!(
        foreign_rpc_error.code(),
        absent_rpc_error.code(),
        "foreign and absent messages must have the same public error code",
    );
    assert_eq!(
        foreign_rpc_error.message(),
        absent_rpc_error.message(),
        "foreign and absent messages must have the same public error message",
    );

    let foreign_inbox = run_endpoint!(
        runner,
        message_inbox_list,
        json!({"offset": 0, "limit": 100}),
    );
    assert!(
        foreign_inbox
            .messages
            .iter()
            .all(|message| message.record_id != record.external_id),
    );
}

#[tokio::test]
async fn message_draft_read_views_do_not_reveal_foreign_drafts() {
    const UNRELATED_USER_ID: i64 = -6;
    const ABSENT_DRAFT_ID: &str = "c00000000000000000000000";

    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params("Private readable draft", "Private readable body"),
    );

    runner.set_request_context(RequestContext {
        user_id: Some(UNRELATED_USER_ID),
        ..Default::default()
    });
    let foreign_error = run_endpoint_err!(
        runner,
        message_draft_get,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );
    let absent_error = run_endpoint_err!(
        runner,
        message_draft_get,
        json!({"message_draft_id": ABSENT_DRAFT_ID}),
    );
    let foreign_rpc_error = exn_error_to_rpc_error(foreign_error);
    let absent_rpc_error = exn_error_to_rpc_error(absent_error);
    assert_eq!(foreign_rpc_error.code(), absent_rpc_error.code(),);
    assert_eq!(foreign_rpc_error.message(), absent_rpc_error.message(),);

    let foreign_drafts = run_endpoint!(
        runner,
        message_draft_list,
        json!({"offset": 0, "limit": 100}),
    );
    assert!(
        foreign_drafts
            .drafts
            .iter()
            .all(|listed| listed.message_draft_id != draft.external_id),
    );
}

#[tokio::test]
async fn inbox_open_marks_only_that_recipient_row_read() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let mut records = Vec::new();
    for subject in ["Read state first", "Read state second"] {
        let draft = run_endpoint!(
            runner,
            message_draft_create,
            draft_params(subject, "Read-state body"),
        );
        let record = run_endpoint!(
            runner,
            message_draft_send,
            json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
        );
        records.push(record);
    }
    let first_id = records[0].external_id.clone();
    let second_id = records[1].external_id.clone();

    runner.set_request_context(RequestContext {
        user_id: Some(SAMPLE_USER_ID),
        ..Default::default()
    });
    for _ in 0..2 {
        let inbox = run_endpoint!(
            runner,
            message_inbox_list,
            json!({"offset": 0, "limit": 10}),
        );
        for record_id in [&first_id, &second_id] {
            let message = inbox
                .messages
                .iter()
                .find(|message| message.record_id == *record_id)
                .expect("recipient should see both records in the inbox");
            assert!(!message.flag_read);
        }
    }

    let opened =
        run_endpoint!(runner, message_get, json!({"record_id": first_id.as_str()}),);
    assert!(opened.summary.flag_read);
    let reopened =
        run_endpoint!(runner, message_get, json!({"record_id": first_id.as_str()}),);
    assert!(reopened.summary.flag_read);

    let inbox = run_endpoint!(
        runner,
        message_inbox_list,
        json!({"offset": 0, "limit": 10}),
    );
    let first = inbox
        .messages
        .iter()
        .find(|message| message.record_id == first_id)
        .unwrap();
    let second = inbox
        .messages
        .iter()
        .find(|message| message.record_id == second_id)
        .unwrap();
    assert!(first.flag_read);
    assert!(!second.flag_read);

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let sender_view =
        run_endpoint!(runner, message_get, json!({"record_id": first_id.as_str()}),);
    assert!(sender_view.summary.flag_outbox);
    assert!(!sender_view.summary.flag_read);

    let sender_row =
        MessageService::get_message(runner.context(), &first_id, ADMIN_USER_ID)
            .await
            .unwrap();
    assert!(!sender_row.flag_read);
    let second_recipient_row =
        MessageService::get_message(runner.context(), &second_id, SAMPLE_USER_ID)
            .await
            .unwrap();
    assert!(!second_recipient_row.flag_read);
}

#[tokio::test]
async fn message_read_state_mutations_are_owner_inbox_scoped_and_idempotent() {
    const UNRELATED_USER_ID: i64 = -6;
    const ABSENT_MESSAGE_ID: &str = "c00000000000000000000000";

    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let draft = run_endpoint!(
        runner,
        message_draft_create,
        draft_params("Mutable read state", "Mutable read-state body"),
    );
    let record = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );
    let record_id = record.external_id.clone();

    runner.set_request_context(RequestContext {
        user_id: Some(SAMPLE_USER_ID),
        ..Default::default()
    });
    for _ in 0..2 {
        run_endpoint!(
            runner,
            message_mark_read,
            json!({"record_id": record_id.as_str()}),
        );
    }
    let recipient_row =
        MessageService::get_message(runner.context(), &record_id, SAMPLE_USER_ID)
            .await
            .unwrap();
    assert!(recipient_row.flag_read);

    for _ in 0..2 {
        run_endpoint!(
            runner,
            message_mark_unread,
            json!({"record_id": record_id.as_str()}),
        );
    }
    let recipient_row =
        MessageService::get_message(runner.context(), &record_id, SAMPLE_USER_ID)
            .await
            .unwrap();
    assert!(!recipient_row.flag_read);

    let expected_not_found = (
        deepwell::error::ErrorType::MessageNotFound.code(),
        deepwell::error::ErrorType::MessageNotFound
            .summary()
            .to_owned(),
    );
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    for endpoint in ["read", "unread"] {
        let error = if endpoint == "read" {
            run_endpoint_err!(
                runner,
                message_mark_read,
                json!({"record_id": record_id.as_str()}),
            )
        } else {
            run_endpoint_err!(
                runner,
                message_mark_unread,
                json!({"record_id": record_id.as_str()}),
            )
        };
        assert_eq!(public_error(error), expected_not_found.clone());
    }

    runner.set_request_context(RequestContext {
        user_id: Some(UNRELATED_USER_ID),
        ..Default::default()
    });
    for endpoint in ["read", "unread"] {
        let foreign_error = if endpoint == "read" {
            run_endpoint_err!(
                runner,
                message_mark_read,
                json!({"record_id": record_id.as_str()}),
            )
        } else {
            run_endpoint_err!(
                runner,
                message_mark_unread,
                json!({"record_id": record_id.as_str()}),
            )
        };
        let absent_error = if endpoint == "read" {
            run_endpoint_err!(
                runner,
                message_mark_read,
                json!({"record_id": ABSENT_MESSAGE_ID}),
            )
        } else {
            run_endpoint_err!(
                runner,
                message_mark_unread,
                json!({"record_id": ABSENT_MESSAGE_ID}),
            )
        };
        let foreign_public_error = public_error(foreign_error);
        assert_eq!(foreign_public_error, expected_not_found.clone());
        assert_eq!(foreign_public_error, public_error(absent_error));
    }

    let recipient_row =
        MessageService::get_message(runner.context(), &record_id, SAMPLE_USER_ID)
            .await
            .unwrap();
    assert!(!recipient_row.flag_read);
    let sender_row =
        MessageService::get_message(runner.context(), &record_id, ADMIN_USER_ID)
            .await
            .unwrap();
    assert!(!sender_row.flag_read);
}
