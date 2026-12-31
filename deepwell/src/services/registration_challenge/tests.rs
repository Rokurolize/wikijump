/*
 * services/registration_challenge/tests.rs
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

use super::*;
use crate::models::platform_setting;
use crate::services::user::test_support::Script;
use std::net::Ipv4Addr;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5));

fn solve(operation: RegistrationChallengeOperation, left: i32, right: i32) -> i32 {
    match operation {
        RegistrationChallengeOperation::Add => left + right,
        RegistrationChallengeOperation::Subtract => left - right,
        RegistrationChallengeOperation::Multiply => left * right,
    }
}

fn setting(required: bool) -> platform_setting::Model {
    platform_setting::Model {
        key: str!("registration_challenge_required"),
        value: required.into(),
        updated_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
    }
}

fn stored_challenge() -> registration_challenge::Model {
    registration_challenge::Model {
        registration_challenge_id: 5,
        challenge_hash: str!("challenge-hash"),
        answer_hash: str!("answer-hash"),
        proof_hash: None,
        failed_attempts: 0,
        created_at: OffsetDateTime::UNIX_EPOCH,
        expires_at: OffsetDateTime::UNIX_EPOCH,
        consumed_at: None,
        proof_expires_at: None,
        proof_consumed_at: None,
        created_ip: IpNetwork::from(IP),
    }
}

fn issuing(attempts: i64) -> Script {
    Script::default()
        .no_rows()
        .affected(0)
        .value("attempts", attempts)
        .affected(0)
        .rows([stored_challenge()])
}

async fn issue(ctx: &ServiceContext<'_>) -> Result<IssuedRegistrationChallenge> {
    RegistrationChallengeService::issue(ctx, IP).await
}

#[tokio::test]
async fn issued_challenge_is_stored_only_as_hashes_for_ten_minutes() {
    let before = now();
    let (challenge, sql) = issuing(ISSUE_MAX_PER_IP).run(issue).await;
    let challenge = challenge.unwrap();
    assert_eq!(challenge.token.len(), TOKEN_LENGTH);
    assert!(challenge.expires_at >= before + Duration::minutes(10));
    assert!(challenge.expires_at <= now() + Duration::minutes(10));

    let bucket =
        AuthenticationAttemptService::register_challenge_ip_bucket("203.0.113.5");
    assert!(sql[2].contains(&bucket));
    assert!(sql[3].starts_with("DELETE FROM registration_challenge WHERE expires_at <"));

    let answer = solve(
        challenge.operation,
        challenge.left_operand,
        challenge.right_operand,
    );
    let token = challenge.token;
    let token_hash = RegistrationChallengeService::hash_token(&token);
    let answer_hash =
        RegistrationChallengeService::hash_answer(&token, &answer.to_string());
    assert!(sql[4].starts_with(r#"INSERT INTO "registration_challenge""#));
    assert!(sql[4].contains(&format!("'{token_hash}', '{answer_hash}'")));
    assert!(sql[4].contains("203.0.113.5"));
    assert!(!sql[4].contains(&token));
}

#[tokio::test]
async fn issuing_past_the_address_limit_is_refused_and_still_counted() {
    let script = Script::default()
        .rows([setting(true)])
        .affected(0)
        .value("attempts", ISSUE_MAX_PER_IP + 1);
    let ((challenge, commits), _) = script
        .run(async |ctx| {
            let challenge = issue(ctx).await;
            (challenge, ctx.should_commit_authentication_rejection())
        })
        .await;
    assert_eq!(challenge.unwrap_err().error_type, ErrorType::RateLimited);
    assert!(commits);
}

#[tokio::test]
async fn issuing_is_refused_without_a_write_when_challenges_are_disabled() {
    let script = Script::default().rows([setting(false)]);
    let (challenge, sql) = script.run(issue).await;
    assert_eq!(challenge.unwrap_err().error_type, ErrorType::BadRequest);
    assert!(sql[0].starts_with("SELECT"));
}

#[tokio::test]
async fn issuing_reports_database_failures() {
    issuing(1)
        .assert_failures_surface(ErrorType::DatabaseQuery, issue)
        .await;
}

async fn verify(ctx: &ServiceContext<'_>) -> Result<VerifiedRegistrationChallenge> {
    RegistrationChallengeService::verify(ctx, "challenge-token", " 042 ", IP).await
}

#[tokio::test]
async fn correct_answer_consumes_the_challenge_and_returns_a_two_minute_proof() {
    let before = now();
    let script = Script::default().value("registration_challenge_id", 5i64);
    let (verified, sql) = script.run(verify).await;
    let verified = verified.unwrap();
    assert_eq!(verified.proof_token.len(), TOKEN_LENGTH);
    assert!(verified.expires_at >= before + Duration::minutes(2));
    assert!(verified.expires_at <= now() + Duration::minutes(2));

    let token_hash = RegistrationChallengeService::hash_token("challenge-token");
    let answer_hash = RegistrationChallengeService::hash_answer("challenge-token", "42");
    let proof_hash = RegistrationChallengeService::hash_proof(&verified.proof_token);
    for clause in [
        format!("proof_hash = '{proof_hash}'").as_str(),
        format!("challenge_hash = '{token_hash}'").as_str(),
        format!("answer_hash = '{answer_hash}'").as_str(),
        "created_ip = '203.0.113.5'::inet",
        "consumed_at IS NULL",
        "expires_at > NOW()",
        "failed_attempts < 5::integer",
    ] {
        assert!(sql[0].contains(clause), "{clause}");
    }
    assert!(!sql[0].contains(&verified.proof_token));
}

fn failing_verification() -> Script {
    Script::default().no_rows().affected(1)
}

#[tokio::test]
async fn wrong_answer_counts_against_the_challenge_and_the_count_is_committed() {
    let ((verified, commits), sql) = failing_verification()
        .run(async |ctx| {
            let verified = verify(ctx).await;
            (verified, ctx.should_commit_authentication_rejection())
        })
        .await;
    assert_eq!(
        verified.unwrap_err().error_type,
        ErrorType::InvalidRegistrationChallenge
    );
    assert!(commits);

    let token_hash = RegistrationChallengeService::hash_token("challenge-token");
    for clause in [
        "SET failed_attempts = failed_attempts + 1",
        "WHEN failed_attempts + 1 >= 5::integer THEN NOW()",
        format!("challenge_hash = '{token_hash}'").as_str(),
        "created_ip = '203.0.113.5'::inet",
        "consumed_at IS NULL",
    ] {
        assert!(sql[1].contains(clause), "{clause}");
    }
}

#[tokio::test]
async fn unparseable_answers_are_refused_before_any_statement() {
    let (verified, _) = Script::default()
        .run(async |ctx| {
            RegistrationChallengeService::verify(ctx, "challenge-token", "many", IP).await
        })
        .await;
    assert_eq!(
        verified.unwrap_err().error_type,
        ErrorType::InvalidRegistrationChallenge
    );
}

#[tokio::test]
async fn verification_reports_which_statement_failed() {
    for (index, expected) in [
        (0, ErrorType::InvalidRegistrationChallenge),
        (1, ErrorType::DatabaseQuery),
    ] {
        let ((verified, commits), _) = failing_verification()
            .failing_at(index)
            .run(async |ctx| {
                let verified = verify(ctx).await;
                (verified, ctx.should_commit_authentication_rejection())
            })
            .await;
        assert_eq!(verified.unwrap_err().error_type, expected);
        assert!(!commits);
    }
}

async fn consume(ctx: &ServiceContext<'_>) -> Result<()> {
    RegistrationChallengeService::consume_proof(ctx, Some(" proof-token "), IP).await
}

#[tokio::test]
async fn proof_is_consumed_once_for_the_address_that_earned_it() {
    let script = Script::default().value("registration_challenge_id", 5i64);
    let (consumed, sql) = script.run(consume).await;
    consumed.unwrap();
    let proof_hash = RegistrationChallengeService::hash_proof("proof-token");
    for clause in [
        "SET proof_consumed_at = NOW()",
        format!("proof_hash = '{proof_hash}'").as_str(),
        "created_ip = '203.0.113.5'::inet",
        "consumed_at IS NOT NULL",
        "proof_expires_at > NOW()",
        "proof_consumed_at IS NULL",
    ] {
        assert!(sql[0].contains(clause), "{clause}");
    }
}

#[tokio::test]
async fn missing_unknown_or_unreadable_proofs_are_refused() {
    for proof in [None, Some(""), Some(" \n")] {
        let (consumed, _) = Script::default()
            .run(async |ctx| {
                RegistrationChallengeService::consume_proof(ctx, proof, IP).await
            })
            .await;
        assert_eq!(
            consumed.unwrap_err().error_type,
            ErrorType::InvalidRegistrationChallenge
        );
    }

    let unknown = Script::default().no_rows();
    for script in [unknown.failing_at(0), unknown] {
        let (consumed, _) = script.run(consume).await;
        assert_eq!(
            consumed.unwrap_err().error_type,
            ErrorType::InvalidRegistrationChallenge
        );
    }
}

#[test]
fn generated_questions_carry_their_own_correct_answer() {
    let mut operations = Vec::new();
    for _ in 0..300 {
        let question = RegistrationChallengeService::generate_question();
        let answer = solve(
            question.operation,
            question.left_operand,
            question.right_operand,
        );
        assert_eq!(question.answer, answer.to_string());
        assert!(answer > 0);
        operations.push(question.operation);
    }
    for operation in [
        RegistrationChallengeOperation::Add,
        RegistrationChallengeOperation::Subtract,
        RegistrationChallengeOperation::Multiply,
    ] {
        assert!(operations.contains(&operation), "{operation:?}");
    }
}

#[test]
fn answers_are_normalized_as_short_integers() {
    for (response, expected) in [
        (" 7 ", Some("7")),
        ("007", Some("7")),
        ("-3", Some("-3")),
        ("0000000000000042", Some("42")),
        ("00000000000000042", None),
        ("99999999999", None),
        ("", None),
        ("  ", None),
        ("4.5", None),
    ] {
        assert_eq!(
            normalize_answer(response).as_deref(),
            expected,
            "{response:?}"
        );
    }
}

#[test]
fn debug_output_hides_both_tokens() {
    let issued = IssuedRegistrationChallenge {
        token: str!("top-secret"),
        operation: RegistrationChallengeOperation::Add,
        left_operand: 12,
        right_operand: 30,
        expires_at: OffsetDateTime::UNIX_EPOCH,
    };
    assert_eq!(
        format!("{issued:?}"),
        concat!(
            r#"IssuedRegistrationChallenge { token: "..", operation: Add, "#,
            "left_operand: 12, right_operand: 30, ",
            "expires_at: 1970-01-01 0:00:00.0 +00:00:00 }",
        )
    );
    let verified = VerifiedRegistrationChallenge {
        proof_token: str!("top-secret"),
        expires_at: OffsetDateTime::UNIX_EPOCH,
    };
    assert_eq!(
        format!("{verified:?}"),
        concat!(
            r#"VerifiedRegistrationChallenge { proof_token: "..", "#,
            "expires_at: 1970-01-01 0:00:00.0 +00:00:00 }",
        )
    );
}
