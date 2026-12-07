/*
 * tests/registration_challenge.rs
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
use deepwell::hash::{k12_hash, text_hash_to_hex};
use deepwell::services::RequestContext;
use deepwell::services::registration_challenge::{
    IssuedRegistrationChallenge, RegistrationChallengeOperation,
};
use sea_orm::{ConnectionTrait, Statement, Value};
use serde_json::json;

fn staff_context() -> RequestContext {
    RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    }
}

fn solve(challenge: &IssuedRegistrationChallenge) -> String {
    match challenge.operation {
        RegistrationChallengeOperation::Add => {
            (challenge.left_operand + challenge.right_operand).to_string()
        }
        RegistrationChallengeOperation::Subtract => {
            (challenge.left_operand - challenge.right_operand).to_string()
        }
        RegistrationChallengeOperation::Multiply => {
            (challenge.left_operand * challenge.right_operand).to_string()
        }
    }
}

fn create_user_payload(
    suffix: &str,
    proof: Option<&str>,
    ip_address: &str,
) -> serde_json::Value {
    let mut payload = json!({
        "user_type": "regular",
        "name": format!("Challenge User {suffix}"),
        "email": format!("challenge-{suffix}@example.com"),
        "locales": ["en"],
        "password": "test-password-1234",
        "ip_address": ip_address,
    });
    if let Some(proof) = proof {
        payload["registration_proof"] = json!(proof);
    }
    payload
}

fn issue_payload(ip_address: &str) -> serde_json::Value {
    json!({ "ip_address": ip_address })
}

fn verify_payload(token: &str, response: &str, ip_address: &str) -> serde_json::Value {
    json!({
        "token": token,
        "response": response,
        "ip_address": ip_address,
    })
}

#[tokio::test]
async fn challenge_verify_create_replay_and_ip_binding_are_enforced() {
    let runner = TestRunner::setup().await;

    let missing_proof = run_endpoint_err!(
        runner,
        user_create,
        create_user_payload(&cuid()[..8], None, "127.0.0.42")
    );
    assert_contains_error!(missing_proof, ErrorType::InvalidRegistrationChallenge);

    let challenge = run_endpoint!(
        runner,
        registration_challenge_issue,
        issue_payload("127.0.0.42")
    );
    let wrong_verify = run_endpoint_err!(
        runner,
        registration_challenge_verify,
        verify_payload(&challenge.token, "-999", "127.0.0.42")
    );
    assert_contains_error!(wrong_verify, ErrorType::InvalidRegistrationChallenge);

    let wrong_ip_verify = run_endpoint_err!(
        runner,
        registration_challenge_verify,
        verify_payload(&challenge.token, &solve(&challenge), "127.0.0.43")
    );
    assert_contains_error!(wrong_ip_verify, ErrorType::InvalidRegistrationChallenge);

    let verified = run_endpoint!(
        runner,
        registration_challenge_verify,
        verify_payload(&challenge.token, &solve(&challenge), "127.0.0.42")
    );

    let replayed_challenge = run_endpoint_err!(
        runner,
        registration_challenge_verify,
        verify_payload(&challenge.token, &solve(&challenge), "127.0.0.42")
    );
    assert_contains_error!(replayed_challenge, ErrorType::InvalidRegistrationChallenge);

    let wrong_ip_create = run_endpoint_err!(
        runner,
        user_create,
        create_user_payload(&cuid()[..8], Some(&verified.proof_token), "127.0.0.43")
    );
    assert_contains_error!(wrong_ip_create, ErrorType::InvalidRegistrationChallenge);

    let created = run_endpoint!(
        runner,
        user_create,
        create_user_payload(&cuid()[..8], Some(&verified.proof_token), "127.0.0.42")
    );
    assert!(created.user_id > 0);

    let replayed_proof = run_endpoint_err!(
        runner,
        user_create,
        create_user_payload(&cuid()[..8], Some(&verified.proof_token), "127.0.0.42")
    );
    assert_contains_error!(replayed_proof, ErrorType::InvalidRegistrationChallenge);
}

#[tokio::test]
async fn expired_challenge_and_expired_proof_are_rejected() {
    let runner = TestRunner::setup().await;

    let expired_challenge = run_endpoint!(
        runner,
        registration_challenge_issue,
        issue_payload("127.0.0.44")
    );
    runner
        .context()
        .transaction()
        .execute_raw(Statement::from_sql_and_values(
            runner.context().transaction().get_database_backend(),
            "UPDATE registration_challenge SET expires_at = NOW() - INTERVAL '1 minute' WHERE challenge_hash = $1",
            [Value::from(text_hash_to_hex(&k12_hash(
                format!("registration_challenge:token:{}", expired_challenge.token).as_bytes(),
            ))
            .to_string())],
        ))
        .await
        .expect("backdating challenge expiry should succeed");

    let expired_verify = run_endpoint_err!(
        runner,
        registration_challenge_verify,
        verify_payload(
            &expired_challenge.token,
            &solve(&expired_challenge),
            "127.0.0.44"
        )
    );
    assert_contains_error!(expired_verify, ErrorType::InvalidRegistrationChallenge);

    let challenge = run_endpoint!(
        runner,
        registration_challenge_issue,
        issue_payload("127.0.0.44")
    );
    let verified = run_endpoint!(
        runner,
        registration_challenge_verify,
        verify_payload(&challenge.token, &solve(&challenge), "127.0.0.44")
    );
    runner
        .context()
        .transaction()
        .execute_raw(Statement::from_sql_and_values(
            runner.context().transaction().get_database_backend(),
            "UPDATE registration_challenge SET proof_expires_at = NOW() - INTERVAL '1 minute' WHERE challenge_hash = $1",
            [Value::from(text_hash_to_hex(&k12_hash(
                format!("registration_challenge:token:{}", challenge.token).as_bytes(),
            ))
            .to_string())],
        ))
        .await
        .expect("backdating proof expiry should succeed");

    let expired_proof = run_endpoint_err!(
        runner,
        user_create,
        create_user_payload(&cuid()[..8], Some(&verified.proof_token), "127.0.0.44")
    );
    assert_contains_error!(expired_proof, ErrorType::InvalidRegistrationChallenge);
}

#[tokio::test]
async fn disabled_policy_preserves_legacy_create_and_stops_issuance() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(staff_context());
    let settings = run_endpoint!(
        runner,
        platform_setting_update,
        json!({
            "registration_challenge_required": false,
            "ip_address": "127.0.0.1",
        })
    );
    assert!(!settings.effective_registration_challenge_required);

    runner.set_request_context(RequestContext::default());
    let issue_err = run_endpoint_err!(
        runner,
        registration_challenge_issue,
        issue_payload("127.0.0.45")
    );
    assert_contains_error!(issue_err, ErrorType::BadRequest);

    let created = run_endpoint!(
        runner,
        user_create,
        create_user_payload(&cuid()[..8], None, "127.0.0.45")
    );
    assert!(created.user_id > 0);
}
