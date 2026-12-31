/*
 * services/authorization_token/service/tests.rs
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
use crate::services::context::RequestContext;
use crate::services::user::test_support::Script;
use std::net::Ipv4Addr;
use time::Duration;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const TOKEN: &str = "S-01234567-89AB-CDEF-0123-456789ABCDEF";

fn acting_as(user_id: Option<i64>) -> Script {
    Script::default().request(RequestContext {
        user_id,
        ..Default::default()
    })
}

fn as_admin() -> Script {
    acting_as(Some(ADMIN_USER_ID))
}

fn stored_token() -> AuthorizationTokenModel {
    AuthorizationTokenModel {
        token_id: 7,
        token_value: TOKEN.to_owned(),
        created_by: ADMIN_USER_ID,
        created_at: OffsetDateTime::UNIX_EPOCH,
        description: str!("onboarding"),
        expires_at: None,
    }
}

fn creation(description: &str) -> CreateAuthorizationToken {
    CreateAuthorizationToken {
        r#type: AuthorizedObject::Site,
        description: description.to_owned(),
        ip_address: IP,
        expires_at: None,
    }
}

const REVOCATION: RevokeAuthorizationToken = RevokeAuthorizationToken {
    token_id: 7,
    ip_address: IP,
};

const PURGE: PurgeExpiredAuthorizationTokens =
    PurgeExpiredAuthorizationTokens { ip_address: IP };

async fn create(ctx: &ServiceContext<'_>) -> Result<String> {
    AuthorizationTokenService::create(ctx, creation("  onboarding ")).await
}

async fn revoke(ctx: &ServiceContext<'_>) -> Result<bool> {
    AuthorizationTokenService::revoke(ctx, REVOCATION).await
}

async fn purge(ctx: &ServiceContext<'_>) -> Result<u64> {
    AuthorizationTokenService::purge_expired(ctx, PURGE).await
}

async fn verify(ctx: &ServiceContext<'_>) -> Result<()> {
    AuthorizationTokenService::verify(ctx, TOKEN, AuthorizedObject::Site, IP).await
}

#[tokio::test]
async fn management_is_refused_to_everyone_but_the_platform_admin() {
    for (user_id, expected) in [
        (None, ErrorType::NotAuthenticated),
        (Some(42), ErrorType::PermissionDenied),
    ] {
        let (errors, _) = acting_as(user_id)
            .run(async |ctx| {
                let list = ListAuthorizationTokens::default();
                [
                    create(ctx).await.unwrap_err(),
                    AuthorizationTokenService::list(ctx, list)
                        .await
                        .unwrap_err(),
                    revoke(ctx).await.unwrap_err(),
                    purge(ctx).await.unwrap_err(),
                ]
            })
            .await;
        for error in errors {
            assert_eq!(error.error_type, expected);
        }
    }
}

#[tokio::test]
async fn creation_stores_the_token_and_audits_it_without_revealing_it() {
    let script = as_admin().value("event_id", 1i64).value("token_id", 7i32);
    let (token, sql) = script.run(create).await;
    let token = token.unwrap();
    assert!(token.starts_with("S-"));
    assert!(sql[0].contains("'authorization_token.create'"));
    assert!(!sql[0].contains(&token));
    assert!(sql[1].starts_with(r#"INSERT INTO "authorization_token""#));
    assert!(sql[1].contains(&format!("('{token}', -1, 'onboarding', NULL)")));
    script
        .assert_failures_surface(ErrorType::AuthorizationToken, create)
        .await;
}

#[tokio::test]
async fn creation_with_invalid_input_stores_nothing() {
    let (token, _) = as_admin()
        .run(async |ctx| AuthorizationTokenService::create(ctx, creation("  ")).await)
        .await;
    assert_eq!(token.unwrap_err().error_type, ErrorType::BadRequest);
}

#[tokio::test]
async fn listing_hides_expired_tokens_unless_asked() {
    let expired = AuthorizationTokenModel {
        expires_at: Some(OffsetDateTime::now_utc() - Duration::hours(1)),
        ..stored_token()
    };
    let script = as_admin().rows([stored_token(), expired]);
    let list_live = async |ctx: &ServiceContext<'_>| {
        AuthorizationTokenService::list(ctx, ListAuthorizationTokens::default()).await
    };
    let live = r#""authorization_token"."expires_at" IS NULL OR "authorization_token"."expires_at" > "#;

    let (tokens, sql) = script.run(list_live).await;
    let expiry: Vec<bool> = tokens.unwrap().iter().map(|token| token.expired).collect();
    assert_eq!(expiry, [false, true]);
    assert!(sql[0].contains(live));
    assert!(!sql[0].contains("LIKE"));
    script
        .assert_failures_surface(ErrorType::AuthorizationToken, list_live)
        .await;

    let (tokens, sql) = script
        .run(async |ctx| {
            let everything = ListAuthorizationTokens {
                r#type: Some(AuthorizedObject::BotUser),
                include_expired: true,
            };
            AuthorizationTokenService::list(ctx, everything).await
        })
        .await;
    assert_eq!(tokens.unwrap().len(), 2);
    assert!(!sql[0].contains(live));
    assert!(sql[0].contains(r#""authorization_token"."token_value" LIKE 'B-%'"#));
}

#[tokio::test]
async fn revocation_deletes_the_token_and_records_who_revoked_it() {
    let script = as_admin().rows([stored_token()]).value("event_id", 1i64);
    let (revoked, sql) = script.run(revoke).await;
    assert!(revoked.unwrap());
    assert!(sql[0].starts_with(
        r#"DELETE FROM "authorization_token" WHERE "authorization_token"."token_id" = 7"#
    ));
    assert!(sql[1].contains("'authorization_token.revoke'"));
    assert!(sql[1].contains("'site'"));
    assert!(!sql[1].contains(TOKEN));
    script
        .assert_failures_surface(ErrorType::AuthorizationToken, revoke)
        .await;

    let (revoked, sql) = as_admin().no_rows().run(revoke).await;
    assert!(!revoked.unwrap());
    assert_eq!(sql.len(), 1);
}

#[tokio::test]
async fn purging_deletes_only_expired_tokens() {
    let script = as_admin().affected(3);
    let (purged, sql) = script.run(purge).await;
    assert_eq!(purged.unwrap(), 3);
    assert!(sql[0].starts_with(
        r#"DELETE FROM "authorization_token" WHERE "authorization_token"."expires_at" <= "#
    ));
    script
        .assert_failures_surface(ErrorType::AuthorizationToken, purge)
        .await;
}

#[tokio::test]
async fn verification_consumes_a_live_token_and_audits_its_use() {
    let script = Script::default()
        .rows([stored_token()])
        .value("event_id", 1i64);
    let (verified, sql) = script.run(verify).await;
    verified.unwrap();
    assert!(sql[0].starts_with(r#"DELETE FROM "authorization_token" WHERE "#));
    assert!(sql[0].contains(&format!(
        r#""authorization_token"."token_value" = '{TOKEN}'"#
    )));
    assert!(sql[0].contains(
        r#""authorization_token"."expires_at" IS NULL OR "authorization_token"."expires_at" > "#
    ));
    assert!(sql[1].contains("'authorization_token.verify'"));
    assert!(!sql[1].contains(TOKEN));
    script
        .assert_failures_surface(ErrorType::InvalidAuthorizationToken, verify)
        .await;
}

#[tokio::test]
async fn used_unknown_and_ambiguous_tokens_are_rejected_without_an_audit_event() {
    log::set_max_level(log::LevelFilter::Trace);
    for script in [
        Script::default().no_rows(),
        Script::default().rows([stored_token(), stored_token()]),
    ] {
        let (verified, sql) = script.run(verify).await;
        assert_eq!(
            verified.unwrap_err().error_type,
            ErrorType::InvalidAuthorizationToken
        );
        assert_eq!(sql.len(), 1);
    }
}

#[tokio::test]
async fn malformed_and_out_of_scope_tokens_are_rejected_before_any_statement() {
    log::set_max_level(log::LevelFilter::Trace);
    let too_long = format!("{TOKEN}0");
    for (token, object_type, expected) in [
        ("", AuthorizedObject::Site, ErrorType::BadRequest),
        (&TOKEN[..37], AuthorizedObject::Site, ErrorType::BadRequest),
        (
            too_long.as_str(),
            AuthorizedObject::Site,
            ErrorType::BadRequest,
        ),
        (
            TOKEN,
            AuthorizedObject::User,
            ErrorType::InvalidAuthorizationToken,
        ),
    ] {
        let (verified, _) = Script::default()
            .run(async |ctx| {
                AuthorizationTokenService::verify(ctx, token, object_type, IP).await
            })
            .await;
        assert_eq!(verified.unwrap_err().error_type, expected);
    }
}
