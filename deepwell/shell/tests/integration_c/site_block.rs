/*
 * tests/integration_c/site_block.rs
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
use deepwell::constants::{ADMIN_USER_ID, SAMPLE_USER_ID};
use deepwell::error::prelude::*;
use deepwell::models::message::{self, Entity as MessageTable};
use deepwell::models::user::{self, Entity as WikijumpUser};
use deepwell::services::{RelationService, RequestContext};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

const GUEST_USER_ID: i64 = -6;

fn request_actor(user_id: i64) -> RequestContext {
    RequestContext {
        user_id: Some(user_id),
        ..Default::default()
    }
}

async fn test_site_id(runner: &TestRunner) -> i64 {
    run_endpoint!(runner, site_get, json!({ "site": "test" }))
        .expect("seeded test site should exist")
        .site
        .site_id
}

#[tokio::test]
async fn site_block_create_list_remove_and_member_constraint() {
    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;

    runner.set_request_context(request_actor(GUEST_USER_ID));
    let block = run_endpoint!(runner, site_block_create, json!({ "site": "test" }),);
    assert_eq!(block.site.site_id, site_id);
    assert_eq!(block.site.slug, "test");

    let list = run_endpoint!(runner, site_block_list);
    assert_eq!(list.blocks.len(), 1);
    assert_eq!(list.blocks[0].relation_id, block.relation_id);

    runner.set_request_context(request_actor(ADMIN_USER_ID));
    let error = run_endpoint_err!(
        runner,
        site_block_remove,
        json!({ "relation_id": block.relation_id }),
    );
    assert_contains_error!(error, ErrorType::RelationNotFound);

    runner.set_request_context(request_actor(GUEST_USER_ID));
    assert!(run_endpoint!(
        runner,
        site_block_remove,
        json!({ "relation_id": block.relation_id }),
    ));
    assert!(run_endpoint!(runner, site_block_list).blocks.is_empty());

    runner.set_request_context(request_actor(ADMIN_USER_ID));
    run_endpoint!(
        runner,
        membership_set,
        json!({
            "site_id": site_id,
            "user_id": GUEST_USER_ID,
            "metadata": {
                "accepted": {"cause": "accepted", "user_id": ADMIN_USER_ID},
            },
            "created_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    runner.set_request_context(request_actor(GUEST_USER_ID));
    let error = run_endpoint_err!(runner, site_block_create, json!({ "site": "test" }),);
    assert_contains_error!(error, ErrorType::SiteBlockMember);

    runner.set_request_context(request_actor(ADMIN_USER_ID));
    run_endpoint!(
        runner,
        membership_remove,
        json!({
            "site_id": site_id,
            "user_id": GUEST_USER_ID,
            "removed_by": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
            "reason": "test membership removal",
        }),
    );

    runner.set_request_context(request_actor(GUEST_USER_ID));
    let block_after_leaving =
        run_endpoint!(runner, site_block_create, json!({ "site": "test" }),);
    assert_eq!(block_after_leaving.site.site_id, site_id);
}

#[tokio::test]
async fn site_block_suppresses_invitation_email_without_changing_the_response() {
    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;

    let guest = WikijumpUser::find_by_id(GUEST_USER_ID)
        .one(runner.context().transaction())
        .await
        .unwrap()
        .unwrap();
    let mut guest: user::ActiveModel = guest.into();
    guest.email = Set("guest@example.com".to_owned());
    guest.update(runner.context().transaction()).await.unwrap();

    runner.set_request_context(request_actor(GUEST_USER_ID));
    run_endpoint!(runner, site_block_create, json!({ "site": "test" }),);

    runner.set_request_context(request_actor(ADMIN_USER_ID));
    let sent_before = runner
        .context()
        .email_mailer()
        .local_emails()
        .unwrap()
        .len();
    let creation = run_endpoint!(
        runner,
        membership_email_invitation_create,
        json!({
            "site_id": site_id,
            "email": "GUEST@EXAMPLE.COM",
            "recipient_name": "Guest",
            "message": "Join the test site",
            "to_contacts": false,
            "page_slug": "invitation",
        }),
    );
    assert!(creation.invitation_id > 0);
    assert!(!creation.hash.is_empty());
    assert_eq!(
        runner
            .context()
            .email_mailer()
            .local_emails()
            .unwrap()
            .len(),
        sent_before,
    );

    let control = run_endpoint!(
        runner,
        membership_email_invitation_create,
        json!({
            "site_id": site_id,
            "email": "stranger@example.com",
            "recipient_name": "Stranger",
            "message": "Join the test site",
            "to_contacts": false,
            "page_slug": "invitation",
        }),
    );
    assert!(control.invitation_id > 0);
    assert_eq!(
        runner
            .context()
            .email_mailer()
            .local_emails()
            .unwrap()
            .len(),
        sent_before + 1,
    );

    run_endpoint!(
        runner => password_reset_issue,
        common::make_params(json!({
            "email": "guest@example.com",
            "ip_address": common::IP_ADDRESS,
        }))
    );
    assert_eq!(
        runner
            .context()
            .email_mailer()
            .local_emails()
            .unwrap()
            .len(),
        sent_before + 2,
    );

    runner.set_request_context(request_actor(GUEST_USER_ID));
    let blocked = run_endpoint!(runner, site_block_list).blocks[0].clone();
    assert!(run_endpoint!(
        runner,
        site_block_remove,
        json!({ "relation_id": blocked.relation_id }),
    ));
    assert!(
        run_endpoint!(
            runner,
            page_get,
            json!({ "site_id": site_id, "page": "home" }),
        )
        .is_some()
    );

    runner.set_request_context(request_actor(ADMIN_USER_ID));
    let after_unblock = run_endpoint!(
        runner,
        membership_email_invitation_create,
        json!({
            "site_id": site_id,
            "email": "guest@example.com",
            "recipient_name": "Guest",
            "message": "Join the test site",
            "to_contacts": false,
            "page_slug": "invitation",
        }),
    );
    assert!(after_unblock.invitation_id > 0);
    assert_eq!(
        runner
            .context()
            .email_mailer()
            .local_emails()
            .unwrap()
            .len(),
        sent_before + 3,
    );
}

#[tokio::test]
async fn official_site_message_is_dropped_only_for_blocking_recipients() {
    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;

    runner.set_request_context(request_actor(GUEST_USER_ID));
    run_endpoint!(runner, site_block_create, json!({ "site": "test" }),);

    let site_user_id =
        RelationService::get_site_user_id_for_site(runner.context(), site_id)
            .await
            .unwrap();
    runner.set_request_context(request_actor(site_user_id));
    let draft = run_endpoint!(
        runner,
        message_draft_create,
        json!({
            "user_id": site_user_id,
            "recipients": [GUEST_USER_ID, SAMPLE_USER_ID],
            "carbon_copy": [],
            "blind_carbon_copy": [],
            "locale": "en",
            "subject": "Official site notice",
            "wikitext": "Official site message",
            "reply_to": null,
            "forwarded_from": null,
        }),
    );
    let record = run_endpoint!(
        runner,
        message_draft_send,
        json!({
            "message_draft_id": draft.external_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );

    let rows = MessageTable::find()
        .filter(message::Column::RecordId.eq(&record.external_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert!(!rows.iter().any(|row| row.user_id == GUEST_USER_ID));
    assert!(
        rows.iter()
            .any(|row| row.user_id == SAMPLE_USER_ID && row.flag_inbox)
    );
    assert!(
        rows.iter()
            .any(|row| row.user_id == site_user_id && row.flag_outbox)
    );

    runner.set_request_context(request_actor(GUEST_USER_ID));
    let blocked = run_endpoint!(runner, site_block_list).blocks[0].clone();
    assert!(run_endpoint!(
        runner,
        site_block_remove,
        json!({ "relation_id": blocked.relation_id }),
    ));

    runner.set_request_context(request_actor(site_user_id));
    let second_draft = run_endpoint!(
        runner,
        message_draft_create,
        json!({
            "user_id": site_user_id,
            "recipients": [GUEST_USER_ID],
            "carbon_copy": [],
            "blind_carbon_copy": [],
            "locale": "en",
            "subject": "Official site follow-up",
            "wikitext": "Official site follow-up",
            "reply_to": null,
            "forwarded_from": null,
        }),
    );
    let second_record = run_endpoint!(
        runner,
        message_draft_send,
        json!({
            "message_draft_id": second_draft.external_id,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let second_rows = MessageTable::find()
        .filter(message::Column::RecordId.eq(&second_record.external_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert!(
        second_rows
            .iter()
            .any(|row| row.user_id == GUEST_USER_ID && row.flag_inbox)
    );
}
