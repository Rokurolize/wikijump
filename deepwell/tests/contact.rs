/*
 * tests/contact.rs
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
use deepwell::constants::ADMIN_USER_ID;
use deepwell::error::ErrorType;
use deepwell::models::{known_user, wikidot_user};
use deepwell::services::RequestContext;
use sea_orm::{ActiveModelTrait, Set};
use serde_json::json;
use time::macros::datetime;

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

async fn insert_imported_user(runner: &TestRunner, user_id: i32, fixture_id: &str) {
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
        is_deleted: Set(false),
        name: Set(Some(format!("Imported {fixture_id}"))),
        slug: Set(Some(format!("imported-{fixture_id}"))),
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
async fn user_contact_lifecycle_and_authorization() {
    let mut runner = TestRunner::setup().await;
    set_actor(&mut runner, Some(ADMIN_USER_ID));
    let fixture_id = cuid();
    let alpha = create_user(&runner, "contact-alpha", &fixture_id).await;
    let beta = create_user(&runner, "contact-beta", &fixture_id).await;
    let gamma = create_user(&runner, "contact-gamma", &fixture_id).await;

    set_actor(&mut runner, None);
    let error = run_endpoint_err!(runner, contact_list);
    assert_contains_error!(error, ErrorType::NotAuthenticated);

    set_actor(&mut runner, Some(alpha));
    let sent = run_endpoint!(runner, contact_request_send, json!({ "user_id": beta }),);
    assert_eq!(sent.user.user_id, beta);

    let error =
        run_endpoint_err!(runner, contact_request_send, json!({ "user_id": beta }),);
    assert_contains_error!(error, ErrorType::BadRequest);

    let alpha_list = run_endpoint!(runner, contact_list);
    assert!(alpha_list.contacts.is_empty());
    assert!(alpha_list.incoming_requests.is_empty());
    assert_eq!(alpha_list.outgoing_requests.len(), 1);
    assert_eq!(
        alpha_list.outgoing_requests[0].relation_id,
        sent.relation_id
    );

    set_actor(&mut runner, Some(beta));
    let beta_list = run_endpoint!(runner, contact_list);
    assert!(beta_list.contacts.is_empty());
    assert_eq!(beta_list.incoming_requests.len(), 1);
    assert_eq!(beta_list.incoming_requests[0].user.user_id, alpha);
    assert!(beta_list.outgoing_requests.is_empty());

    set_actor(&mut runner, Some(gamma));
    let error = run_endpoint_err!(
        runner,
        contact_request_accept,
        json!({ "relation_id": sent.relation_id }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);
    let error = run_endpoint_err!(
        runner,
        contact_request_decline,
        json!({ "relation_id": sent.relation_id }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);
    let error = run_endpoint_err!(
        runner,
        contact_request_cancel,
        json!({ "relation_id": sent.relation_id }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    set_actor(&mut runner, Some(alpha));
    let error = run_endpoint_err!(
        runner,
        contact_request_accept,
        json!({ "relation_id": sent.relation_id }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    assert!(run_endpoint!(
        runner,
        contact_request_cancel,
        json!({ "relation_id": sent.relation_id }),
    ));
    assert!(
        run_endpoint!(runner, contact_list)
            .outgoing_requests
            .is_empty()
    );

    let reverse =
        run_endpoint!(runner, contact_request_send, json!({ "user_id": beta }),);
    set_actor(&mut runner, Some(beta));
    assert!(run_endpoint!(
        runner,
        contact_request_decline,
        json!({ "relation_id": reverse.relation_id }),
    ));
    assert!(
        run_endpoint!(runner, contact_list)
            .incoming_requests
            .is_empty()
    );

    set_actor(&mut runner, Some(alpha));
    let accepted_request =
        run_endpoint!(runner, contact_request_send, json!({ "user_id": beta }),);
    set_actor(&mut runner, Some(beta));
    let contact = run_endpoint!(
        runner,
        contact_request_accept,
        json!({ "relation_id": accepted_request.relation_id }),
    );
    assert_eq!(contact.user.user_id, alpha);

    for user_id in [alpha, beta] {
        set_actor(&mut runner, Some(user_id));
        let list = run_endpoint!(runner, contact_list);
        assert_eq!(list.contacts.len(), 1);
        assert_eq!(list.contacts[0].relation_id, contact.relation_id);
        assert_eq!(
            list.contacts[0].user.user_id,
            if user_id == alpha { beta } else { alpha },
        );
        assert!(list.incoming_requests.is_empty());
        assert!(list.outgoing_requests.is_empty());
    }

    set_actor(&mut runner, Some(gamma));
    let error = run_endpoint_err!(
        runner,
        contact_remove,
        json!({ "relation_id": contact.relation_id }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);

    set_actor(&mut runner, Some(alpha));
    assert!(run_endpoint!(
        runner,
        contact_remove,
        json!({ "relation_id": contact.relation_id }),
    ));
    assert!(run_endpoint!(runner, contact_list).contacts.is_empty());
    set_actor(&mut runner, Some(beta));
    assert!(run_endpoint!(runner, contact_list).contacts.is_empty());
}

#[tokio::test]
async fn user_contact_rejects_invalid_targets_and_wrong_relation_roles() {
    let mut runner = TestRunner::setup().await;
    set_actor(&mut runner, Some(ADMIN_USER_ID));
    let fixture_id = cuid();
    let alpha = create_user(&runner, "contact-target-alpha", &fixture_id).await;
    let beta = create_user(&runner, "contact-target-beta", &fixture_id).await;

    set_actor(&mut runner, Some(alpha));
    let error =
        run_endpoint_err!(runner, contact_request_send, json!({ "user_id": alpha }),);
    assert_contains_error!(error, ErrorType::BadRequest);

    let error = run_endpoint_err!(
        runner,
        contact_request_send,
        json!({ "user_id": i64::MAX - 10 }),
    );
    assert_contains_error!(error, ErrorType::UserNotFound);

    let imported_user_id = 1_000_000
        + (fixture_id.bytes().fold(0u32, |hash, byte| {
            hash.wrapping_mul(31).wrapping_add(u32::from(byte))
        }) % 1_000_000) as i32;
    insert_imported_user(&runner, imported_user_id, &fixture_id).await;
    let error = run_endpoint_err!(
        runner,
        contact_request_send,
        json!({ "user_id": imported_user_id }),
    );
    assert_contains_error!(error, ErrorType::UserContactTargetUnavailable);

    let sent = run_endpoint!(runner, contact_request_send, json!({ "user_id": beta }),);
    set_actor(&mut runner, Some(beta));
    let error = run_endpoint_err!(
        runner,
        contact_request_cancel,
        json!({ "relation_id": sent.relation_id }),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);
}
