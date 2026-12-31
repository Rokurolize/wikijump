/*
 * services/user/wikidot_claim/tests.rs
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
use crate::services::context::test_state::sample_user;
use crate::services::user::test_support::Script;
use std::net::Ipv4Addr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const NONCE: &str = "wikijump-verify:abc";

fn alice() -> WikidotUserModel {
    WikidotUserModel {
        user_id: 42,
        created_at: OffsetDateTime::UNIX_EPOCH,
        fetched_at: OffsetDateTime::UNIX_EPOCH,
        is_deleted: false,
        name: Some(str!("Alice Example")),
        slug: Some(str!("alice-example")),
        avatar_s3_hash: None,
        real_name: None,
        gender: None,
        birthday: None,
        location: None,
        biography: None,
        website: None,
        karma: 0,
        is_pro: false,
    }
}

fn stored_token(proof_kind: &str) -> wikidot_claim_token::Model {
    wikidot_claim_token::Model {
        wikidot_claim_token_id: 9,
        wikidot_user_id: 42,
        proof_kind: proof_kind.to_owned(),
        token_hash: WikidotClaimService::hash("token").to_string(),
        challenge_nonce: Some(str!(NONCE)),
        created_at: OffsetDateTime::UNIX_EPOCH,
        expires_at: OffsetDateTime::UNIX_EPOCH,
        verified_at: None,
        consumed_at: None,
        created_ip: IpNetwork::from(IP),
    }
}

#[test]
fn proof_kinds_round_trip_and_reject_unknown_names() {
    for (kind, name, ttl) in [
        (
            WikidotProofKind::StaffIssued,
            "staff_issued",
            Duration::hours(24),
        ),
        (
            WikidotProofKind::WikidotProfileChallenge,
            "wikidot_profile_challenge",
            Duration::hours(1),
        ),
    ] {
        assert_eq!(kind.as_str(), name);
        assert_eq!(name.parse::<WikidotProofKind>(), Ok(kind));
        assert_eq!(kind.ttl(), ttl, "{name}");
    }
    assert_eq!("Staff_Issued".parse::<WikidotProofKind>(), Err(()));
}

/// Answers one HTTP request with `response`, and returns the server's address and the request it got.
async fn serve_once(response: String) -> (String, JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            request.push(socket.read_u8().await.unwrap());
        }
        socket.write_all(response.as_bytes()).await.unwrap();
        String::from_utf8(request).unwrap()
    });
    (url, server)
}

fn page(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len(),
    )
}

async fn check_profile(
    base_url: &str,
    proof_kind: WikidotProofKind,
    slug: Option<&str>,
) -> Result<bool> {
    let user = WikidotUserModel {
        slug: slug.map(str::to_owned),
        ..alice()
    };
    let verifier = WikidotProfileChallengeVerifier::new(base_url);
    let (matched, _) = Script::default()
        .run(async |ctx| verifier.verify(ctx, proof_kind, &user, NONCE).await)
        .await;
    matched
}

#[tokio::test]
async fn profile_page_must_show_the_nonce_within_the_size_limit() {
    let padding = "x".repeat(MAX_PROFILE_RESPONSE_BYTES - NONCE.len());
    for (response, expected) in [
        (page("200 OK", &format!("<p>{NONCE}</p>")), true),
        (page("200 OK", "<p>wikijump-verify:other</p>"), false),
        (page("404 Not Found", NONCE), false),
        (page("200 OK", &format!("{padding}{NONCE}")), true),
        (page("200 OK", &format!("{padding}x{NONCE}")), false),
    ] {
        let (url, server) = serve_once(response).await;
        let matched = check_profile(
            &format!("{url}/"),
            WikidotProofKind::WikidotProfileChallenge,
            Some("alice-example"),
        )
        .await;
        assert_eq!(matched.unwrap(), expected);

        let request = server.await.unwrap();
        assert!(request.starts_with("GET /user:info/alice-example HTTP/1.1\r\n"));
        assert!(request.contains("Wikijump-Account-Claim/1.0"));
    }
}

#[tokio::test]
async fn unreadable_profile_page_is_an_error() {
    let (cut_off, server) =
        serve_once(str!("HTTP/1.1 200 OK\r\ncontent-length: 99\r\n\r\n<p>")).await;
    for (url, message) in [
        (cut_off.as_str(), "failed to read Wikidot profile page body"),
        (
            "http://127.0.0.1:1",
            "failed to fetch Wikidot profile page for verification",
        ),
    ] {
        let error = check_profile(
            url,
            WikidotProofKind::WikidotProfileChallenge,
            Some("alice"),
        )
        .await
        .unwrap_err();
        assert_eq!(error.error_type, ErrorType::Request);
        assert_eq!(error.message, message);
    }
    server.await.unwrap();
}

#[tokio::test]
async fn profile_is_not_fetched_for_other_proof_kinds_or_unusable_slugs() {
    let base_url = WikidotProfileChallengeVerifier::default().base_url;
    assert_eq!(base_url, "https://www.wikidot.com");

    for (proof_kind, slug) in [
        (WikidotProofKind::StaffIssued, "alice"),
        (WikidotProofKind::WikidotProfileChallenge, ""),
        (WikidotProofKind::WikidotProfileChallenge, "../admin"),
        (WikidotProofKind::WikidotProfileChallenge, "a?b"),
    ] {
        let result = check_profile(&base_url, proof_kind, Some(slug)).await;
        assert_eq!(
            result.unwrap_err().error_type,
            ErrorType::BadRequest,
            "{slug}"
        );
    }

    let matched =
        check_profile(&base_url, WikidotProofKind::WikidotProfileChallenge, None).await;
    assert!(!matched.unwrap());
}

/// The answers to issuing a token for the unactivated Wikidot user 42.
fn issuance() -> Script {
    Script::default()
        .no_rows()
        .rows([alice()])
        .affected(1)
        .affected(2)
        .affected(1)
        .rows([stored_token("staff_issued")])
}

async fn issue_staff(ctx: &ServiceContext<'_>) -> Result<IssuedWikidotClaimToken> {
    WikidotClaimService::issue_staff_claim(ctx, 42, IP).await
}

async fn start_profile_challenge(
    ctx: &ServiceContext<'_>,
) -> Result<IssuedWikidotClaimToken> {
    WikidotClaimService::start_challenge(
        ctx,
        42,
        WikidotProofKind::WikidotProfileChallenge,
        IP,
    )
    .await
}

#[tokio::test]
async fn staff_claim_replaces_older_tokens_and_stores_only_a_verified_hash() {
    let before = now();
    let (issued, sql) = issuance().run(issue_staff).await;
    let issued = issued.unwrap();
    assert_eq!(issued.wikidot_user_id, 42);
    assert_eq!(issued.proof_kind, WikidotProofKind::StaffIssued);
    assert_eq!(issued.challenge_nonce, None);
    assert_eq!(issued.token.len(), TOKEN_LENGTH);
    assert!(
        issued
            .token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric())
    );
    assert!(issued.expires_at >= before + STAFF_CLAIM_TTL);
    assert!(issued.expires_at <= now() + STAFF_CLAIM_TTL);

    assert!(sql[2].contains("pg_advisory_xact_lock"));
    assert!(sql[2].contains("'wikidot-claim:' || 42"));
    assert!(sql[3].starts_with(r#"DELETE FROM "wikidot_claim_token""#));
    assert!(sql[3].contains(r#""wikidot_user_id" = 42"#));
    assert!(sql[3].contains(r#""expires_at" <= '"#));
    assert!(sql[3].contains(r#"OR "wikidot_claim_token"."consumed_at" IS NOT NULL"#));
    assert!(sql[4].starts_with(r#"DELETE FROM "wikidot_claim_token""#));
    assert!(sql[4].contains(r#""wikidot_user_id" = 42"#));
    assert!(sql[4].contains(r#""consumed_at" IS NULL"#));

    let hash = WikidotClaimService::hash(&issued.token);
    let stored = format!("(42, 'staff_issued', '{hash}', NULL, '");
    assert!(sql[5].starts_with(r#"INSERT INTO "wikidot_claim_token""#));
    assert!(sql[5].contains(&stored), "{}", sql[5]);
    assert!(!sql.iter().any(|sql| sql.contains(&issued.token)));
}

#[tokio::test]
async fn profile_challenge_starts_unverified_with_a_random_nonce() {
    let before = now();
    let (issued, sql) = issuance().run(start_profile_challenge).await;
    let issued = issued.unwrap();
    assert_eq!(issued.proof_kind, WikidotProofKind::WikidotProfileChallenge);
    assert!(issued.expires_at >= before + CHALLENGE_CLAIM_TTL);
    assert!(issued.expires_at <= now() + CHALLENGE_CLAIM_TTL);

    let nonce = issued.challenge_nonce.unwrap();
    let random = nonce.strip_prefix("wikijump-verify:").unwrap();
    assert_eq!(random.len(), NONCE_LENGTH);
    assert!(sql[5].contains("(42, 'wikidot_profile_challenge', '"));
    assert!(sql[5].contains(&format!("', '{nonce}', '")));
    assert!(sql[5].contains("', NULL, NULL, '127.0.0.1"), "{}", sql[5]);
}

#[tokio::test]
async fn issuing_reports_database_failures() {
    for (index, expected) in [
        ErrorType::User,
        ErrorType::User,
        ErrorType::AuthorizationToken,
        ErrorType::AuthorizationToken,
        ErrorType::AuthorizationToken,
        ErrorType::AuthorizationToken,
    ]
    .into_iter()
    .enumerate()
    {
        let (issued, _) = issuance().failing_at(index).run(issue_staff).await;
        assert_eq!(issued.unwrap_err().error_type, expected, "{index}");
    }
}

#[tokio::test]
async fn staff_proof_cannot_be_started_as_a_challenge() {
    let (issued, _) = Script::default()
        .run(async |ctx| {
            WikidotClaimService::start_challenge(
                ctx,
                42,
                WikidotProofKind::StaffIssued,
                IP,
            )
            .await
        })
        .await;
    assert_eq!(issued.unwrap_err().error_type, ErrorType::BadRequest);
}

#[tokio::test]
async fn unclaimable_wikidot_users_get_no_token() {
    let nameless = WikidotUserModel {
        name: None,
        ..alice()
    };
    let slugless = WikidotUserModel {
        slug: None,
        ..alice()
    };
    let deleted = WikidotUserModel {
        is_deleted: true,
        ..alice()
    };
    for (script, expected) in [
        (
            Script::default().rows([sample_user(42)]),
            ErrorType::UserExists,
        ),
        (
            Script::default().no_rows().rows([nameless]),
            ErrorType::User,
        ),
        (
            Script::default().no_rows().rows([slugless]),
            ErrorType::User,
        ),
        (Script::default().no_rows().rows([deleted]), ErrorType::User),
        (
            Script::default().no_rows().no_rows().no_rows(),
            ErrorType::UserNotFound,
        ),
        (
            Script::default()
                .no_rows()
                .no_rows()
                .no_rows()
                .failing_at(2),
            ErrorType::User,
        ),
    ] {
        let (issued, _) = script.run(issue_staff).await;
        assert_eq!(issued.unwrap_err().error_type, expected);
    }
}

#[tokio::test]
async fn wikidot_user_ids_beyond_32_bits_are_refused_without_a_query() {
    let user_id = i64::from(i32::MAX) + 1;
    Script::default()
        .run(async |ctx| {
            let issued = WikidotClaimService::issue_staff_claim(ctx, user_id, IP).await;
            assert_eq!(issued.unwrap_err().error_type, ErrorType::BadRequest);
            let revoked =
                WikidotClaimService::revoke_for_wikidot_user(ctx, user_id).await;
            assert_eq!(revoked.unwrap_err().error_type, ErrorType::BadRequest);
        })
        .await;
}

struct FixedVerifier {
    matches: bool,
}

impl WikidotOwnershipVerifier for FixedVerifier {
    fn verify<'a>(
        &'a self,
        _ctx: &'a ServiceContext<'_>,
        proof_kind: WikidotProofKind,
        wikidot_user: &'a WikidotUserModel,
        challenge_nonce: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<bool>> + Send + 'a>> {
        assert_eq!(proof_kind, WikidotProofKind::WikidotProfileChallenge);
        assert_eq!(*wikidot_user, alice());
        assert_eq!(challenge_nonce, NONCE);
        Box::pin(async move { Ok(self.matches) })
    }
}

fn verification() -> Script {
    Script::default()
        .rows([stored_token("wikidot_profile_challenge")])
        .no_rows()
        .rows([alice()])
        .affected(1)
}

async fn verify_matching(ctx: &ServiceContext<'_>) -> Result<WikidotProofKind> {
    let verifier = FixedVerifier { matches: true };
    WikidotClaimService::verify_challenge(ctx, "token", &verifier).await
}

#[tokio::test]
async fn proven_challenge_is_marked_verified_once() {
    let (kind, sql) = verification().run(verify_matching).await;
    assert_eq!(kind.unwrap(), WikidotProofKind::WikidotProfileChallenge);
    let hash = WikidotClaimService::hash("token");
    assert!(sql[0].contains(&format!(r#""token_hash" = '{hash}'"#)));
    assert!(sql[0].contains(r#""consumed_at" IS NULL"#));
    assert!(sql[0].contains(r#""expires_at" > '"#));
    assert!(sql[3].starts_with(r#"UPDATE "wikidot_claim_token" SET "verified_at" = '"#));
    assert!(sql[3].contains(r#""wikidot_claim_token_id" = 9"#));
    assert!(sql[3].contains(r#""verified_at" IS NULL"#));
    assert!(sql[3].contains(r#""consumed_at" IS NULL"#));
}

#[tokio::test]
async fn unproven_challenge_stays_unverified() {
    let script = Script::default()
        .rows([stored_token("wikidot_profile_challenge")])
        .no_rows()
        .rows([alice()]);
    let (kind, _) = script
        .run(async |ctx| {
            let verifier = FixedVerifier { matches: false };
            WikidotClaimService::verify_challenge(ctx, "token", &verifier).await
        })
        .await;
    let error = kind.unwrap_err();
    assert_eq!(error.error_type, ErrorType::AuthorizationToken);
    assert_eq!(error.message, "Wikidot ownership proof check did not match");
}

#[tokio::test]
async fn verified_token_is_accepted_without_asking_the_verifier_again() {
    let verified = wikidot_claim_token::Model {
        verified_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..stored_token("staff_issued")
    };
    let (kind, _) = Script::default()
        .rows([verified])
        .run(verify_matching)
        .await;
    assert_eq!(kind.unwrap(), WikidotProofKind::StaffIssued);
}

#[tokio::test]
async fn unusable_challenge_tokens_are_refused_without_an_update() {
    let without_nonce = wikidot_claim_token::Model {
        challenge_nonce: None,
        ..stored_token("wikidot_profile_challenge")
    };
    let script = Script::default();
    for (script, expected) in [
        (script.clone().no_rows(), ErrorType::AuthorizationToken),
        (
            script.clone().rows([stored_token("unknown")]),
            ErrorType::AuthorizationToken,
        ),
        (
            script.clone().rows([without_nonce]),
            ErrorType::AuthorizationToken,
        ),
        (
            script
                .rows([stored_token("wikidot_profile_challenge")])
                .rows([sample_user(42)]),
            ErrorType::UserExists,
        ),
    ] {
        let (kind, _) = script.run(verify_matching).await;
        assert_eq!(kind.unwrap_err().error_type, expected);
    }
}

#[tokio::test]
async fn verification_reports_database_failures() {
    for (index, expected) in [
        ErrorType::AuthorizationToken,
        ErrorType::User,
        ErrorType::User,
        ErrorType::AuthorizationToken,
    ]
    .into_iter()
    .enumerate()
    {
        let (kind, _) = verification().failing_at(index).run(verify_matching).await;
        assert_eq!(kind.unwrap_err().error_type, expected, "{index}");
    }
}

async fn redeem(ctx: &ServiceContext<'_>) -> Result<RedeemedWikidotClaim> {
    WikidotClaimService::redeem(ctx, "token").await
}

#[tokio::test]
async fn redeeming_consumes_a_verified_live_token() {
    let script = Script::default()
        .affected(1)
        .rows([stored_token("staff_issued")]);
    let (claim, sql) = script.run(redeem).await;
    assert_eq!(
        claim.unwrap(),
        RedeemedWikidotClaim {
            wikidot_user_id: 42,
            proof_kind: WikidotProofKind::StaffIssued,
        }
    );
    let hash = WikidotClaimService::hash("token");
    assert!(sql[0].starts_with(r#"UPDATE "wikidot_claim_token" SET "consumed_at" = '"#));
    assert!(sql[0].contains(&format!(r#""token_hash" = '{hash}'"#)));
    assert!(sql[0].contains(r#""verified_at" IS NOT NULL"#));
    assert!(sql[0].contains(r#""consumed_at" IS NULL"#));
    assert!(sql[0].contains(r#""expires_at" > '"#));

    script
        .assert_failures_surface(ErrorType::AuthorizationToken, redeem)
        .await;
}

#[tokio::test]
async fn token_that_cannot_be_consumed_once_is_not_redeemed() {
    for script in [
        Script::default().affected(0),
        Script::default().affected(2),
        Script::default().affected(1).no_rows(),
        Script::default()
            .affected(1)
            .rows([stored_token("unknown")]),
    ] {
        let (claim, _) = script.run(redeem).await;
        assert_eq!(claim.unwrap_err().error_type, ErrorType::AuthorizationToken);
    }
}

#[test]
fn debug_output_of_an_issued_token_hides_the_token() {
    let issued = IssuedWikidotClaimToken {
        wikidot_user_id: 42,
        proof_kind: WikidotProofKind::StaffIssued,
        token: str!("secret-token"),
        challenge_nonce: None,
        expires_at: OffsetDateTime::UNIX_EPOCH,
    };
    let debug = format!("{issued:?}");
    assert!(!debug.contains("secret-token"));
    assert!(debug.contains(r#"token: "..""#));
    assert!(debug.contains("wikidot_user_id: 42, proof_kind: StaffIssued"));
}
