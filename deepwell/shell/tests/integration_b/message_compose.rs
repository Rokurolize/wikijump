/*
 * tests/integration_b/message_compose.rs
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
use deepwell::constants::ADMIN_USER_ID;
use deepwell::error::{ErrorType, exn_any_error};
use deepwell::services::RequestContext;
use deepwell::services::message::{CreateMessageDraft, MessageService};
use serde_json::json;

fn set_actor(runner: &mut TestRunner, user_id: Option<i64>) {
    runner.set_request_context(RequestContext {
        user_id,
        ..Default::default()
    });
}

async fn create_user(runner: &TestRunner, prefix: &str, fixture_id: &str) -> i64 {
    let user = run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": format!("{prefix} {fixture_id}"),
            "email": format!("{prefix}-{fixture_id}@example.invalid"),
            "locales": ["en"],
            "password": "fixture-password",
            "bypass_email_verification": true,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    user.user_id
}

#[tokio::test]
async fn compose_key_replay_converges_after_durable_send() {
    let mut runner = TestRunner::setup().await;
    set_actor(&mut runner, Some(ADMIN_USER_ID));
    let sender_id = create_user(&runner, "Compose Sender", "compose-replay").await;
    let recipient_id = create_user(&runner, "Compose Recipient", "compose-replay").await;
    set_actor(&mut runner, Some(sender_id));

    let compose_key = "compose-replay-key-0001".to_owned();
    let draft = MessageService::create_draft(
        runner.context(),
        CreateMessageDraft {
            user_id: sender_id,
            recipients: vec![recipient_id],
            carbon_copy: vec![],
            blind_carbon_copy: vec![],
            locale: "en".to_owned(),
            subject: "Hello".to_owned(),
            wikitext: "A private message".to_owned(),
            reply_to: None,
            forwarded_from: None,
            compose_key: Some(compose_key.clone()),
        },
    )
    .await
    .expect("create draft");

    let sent = run_endpoint!(
        runner,
        message_draft_send,
        json!({
            "message_draft_id": draft.external_id,
            "ip_address": "192.0.2.80",
            "compose_key": compose_key,
        }),
    );
    let sent_record_id = sent.message.external_id.clone();

    // Durable-state replay (equivalent to process restart: no in-memory session, DB state remains).
    let replay_create = MessageService::create_draft(
        runner.context(),
        CreateMessageDraft {
            user_id: sender_id,
            recipients: vec![recipient_id],
            carbon_copy: vec![],
            blind_carbon_copy: vec![],
            locale: "en".to_owned(),
            subject: "Hello".to_owned(),
            wikitext: "A private message".to_owned(),
            reply_to: None,
            forwarded_from: None,
            compose_key: Some(compose_key.clone()),
        },
    )
    .await;
    let err = replay_create.expect_err("replayed create should report already-sent");
    assert!(
        exn_any_error(&err, |error| {
            error.error_type
                == ErrorType::MessageDraftAlreadySent {
                    record_id: sent_record_id.clone(),
                }
        }),
        "expected MessageDraftAlreadySent with record id, got {err:?}"
    );
    assert!(
        exn_any_error(&err, |error| {
            error.data() == serde_json::json!({ "record_id": sent_record_id.clone() })
        }),
        "expected structured record_id data, got {err:?}"
    );

    // Replay send after draft deletion: endpoint must return existing record by compose key.
    let replay_send = run_endpoint!(
        runner,
        message_draft_send,
        json!({
            "message_draft_id": draft.external_id,
            "ip_address": "192.0.2.81",
            "compose_key": compose_key,
        }),
    );
    assert_eq!(replay_send.message.external_id, sent_record_id);

    set_actor(&mut runner, Some(recipient_id));
    let inbox = run_endpoint!(
        runner,
        message_inbox_list,
        json!({ "offset": 0, "limit": 20 }),
    );
    let inbox = serde_json::to_value(&inbox).unwrap();
    let messages = inbox["messages"].as_array().expect("messages array");
    let matching = messages
        .iter()
        .filter(|m| m["record_id"] == sent_record_id)
        .count();
    assert_eq!(matching, 1, "recipient should receive exactly one message");
}
