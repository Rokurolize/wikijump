/*
 * services/user/service/auth/tests.rs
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
use crate::constants::ADMIN_USER_ID;
use crate::models::session;
use crate::services::context::test_state::sample_user;
use crate::services::user::test_support::Script;
use argon2::{Argon2, Params, PasswordHasher};
use sea_orm::prelude::IpNetwork;
use std::net::Ipv4Addr;
use time::Duration;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const CURRENT: &str = "the current passphrase";
const NEW: &str = "a brand new passphrase";

/// User 42 with the current passphrase, hashed with the cheapest parameters.
fn account() -> WikijumpUserModel {
    let password = Argon2::from(Params::new(8, 1, 1, None).unwrap())
        .hash_password(CURRENT.as_bytes())
        .unwrap()
        .to_string();
    WikijumpUserModel {
        password,
        ..sample_user(42)
    }
}

fn session_of(user_id: i64) -> session::Model {
    session::Model {
        session_token: str!("this-session"),
        user_id,
        created_at: now(),
        expires_at: now() + Duration::days(30),
        ip_address: IpNetwork::from(IP),
        user_agent: String::new(),
        restricted: false,
        mfa_failed_attempts: 0,
    }
}

/// The answers to storing a new password for user 42.
fn password_update() -> Script {
    Script::default()
        .rows([account()])
        .rows([account()])
        .rows([account()])
        .value("event_id", 1i64)
        .rows([account()])
}

fn password_change() -> Script {
    password_update()
        .rows([session_of(42)])
        .rows([account()])
        .affected(3)
}

async fn change(
    ctx: &ServiceContext<'_>,
    current: &str,
    new: &str,
) -> Result<PasswordChangeOutcome> {
    let new = new.to_owned();
    UserService::change_password(ctx, 42, current, "this-session", new, IP).await
}

#[tokio::test]
async fn password_change_stores_a_new_hash_and_ends_the_other_sessions() {
    let (outcome, sql) = password_change()
        .run(async |ctx| change(ctx, CURRENT, NEW).await)
        .await;
    let outcome = outcome.unwrap();
    assert!(outcome.password_changed);
    assert_eq!(outcome.other_sessions_revoked, 3);

    assert!(sql[0].ends_with("FOR UPDATE"));
    assert!(sql[3].contains(r#"'{"password":true}'"#));
    assert!(sql[4].starts_with(r#"UPDATE "user" SET "#));
    assert!(sql[4].contains(r#""password" = '$argon2id$"#), "{}", sql[4]);
    assert!(sql[4].contains(r#""user"."user_id" = 42"#));
    assert!(!sql.iter().any(|sql| sql.contains(NEW)));
    assert!(sql[7].starts_with(r#"DELETE FROM "session""#));
    assert!(sql[7].contains(r#""session"."session_token" <> 'this-session'"#));
    assert!(sql[7].contains(r#""session"."user_id" = 42"#));
}

#[tokio::test]
async fn password_change_reports_database_failures() {
    password_change()
        .assert_failures_surface(ErrorType::User, async |ctx| {
            change(ctx, CURRENT, NEW).await
        })
        .await;
}

#[tokio::test]
async fn password_change_needs_the_current_password() {
    let (outcome, _) = Script::default()
        .rows([account()])
        .run(async |ctx| change(ctx, "a wrong passphrase", NEW).await)
        .await;
    assert_eq!(
        outcome.unwrap_err().error_type,
        ErrorType::InvalidAuthentication
    );

    let (outcome, _) = Script::default()
        .rows([sample_user(42)])
        .run(async |ctx| change(ctx, CURRENT, NEW).await)
        .await;
    assert!(matches!(
        outcome.unwrap_err().error_type,
        ErrorType::Cryptography(_)
    ));
}

#[tokio::test]
async fn weak_new_password_is_refused_without_a_query() {
    let (outcomes, _) = Script::default()
        .run(async |ctx| {
            [
                change(ctx, CURRENT, "fourteen chars").await.err(),
                reset(ctx, ADMIN_USER_ID, "fourteen chars").await.err(),
            ]
        })
        .await;
    for error in outcomes {
        assert_eq!(
            error.unwrap().error_type,
            ErrorType::UserPasswordTooShort {
                length: 14,
                minimum: 15
            }
        );
    }
}

#[tokio::test]
async fn changing_to_the_same_password_keeps_the_other_sessions() {
    let (outcome, _) = Script::default()
        .rows([account()])
        .run(async |ctx| change(ctx, CURRENT, CURRENT).await)
        .await;
    let outcome = outcome.unwrap();
    assert!(!outcome.password_changed);
    assert_eq!(outcome.other_sessions_revoked, 0);
}

#[tokio::test]
async fn password_change_fails_with_the_session_of_another_user() {
    let (outcome, sql) = password_update()
        .rows([session_of(77)])
        .rows([sample_user(77)])
        .run(async |ctx| change(ctx, CURRENT, NEW).await)
        .await;
    let error = outcome.unwrap_err();
    assert_eq!(error.error_type, ErrorType::User);
    assert_eq!(
        error.message,
        "failed to revoke the account's other sessions"
    );
    assert!(!sql.iter().any(|sql| sql.starts_with("DELETE")));
}

async fn reset(
    ctx: &ServiceContext<'_>,
    actor_user_id: i64,
    new: &str,
) -> Result<AdminResetPasswordOutcome> {
    let new = new.to_owned();
    UserService::admin_reset_password(ctx, actor_user_id, Reference::Id(42), new, IP)
        .await
}

#[tokio::test]
async fn platform_admin_reset_stores_a_hash_and_ends_every_session() {
    let script = password_update().affected(2);
    let (outcome, sql) = script
        .run(async |ctx| reset(ctx, ADMIN_USER_ID, NEW).await)
        .await;
    assert_eq!(
        outcome.unwrap(),
        AdminResetPasswordOutcome {
            user_id: 42,
            sessions_revoked: 2,
        }
    );
    assert!(sql[4].contains(r#""password" = '$argon2id$"#), "{}", sql[4]);
    assert!(!sql.iter().any(|sql| sql.contains(NEW)));
    assert_eq!(
        sql[5],
        r#"DELETE FROM "session" WHERE "session"."user_id" = 42"#
    );

    script
        .assert_failures_surface(ErrorType::User, async |ctx| {
            reset(ctx, ADMIN_USER_ID, NEW).await
        })
        .await;
}

#[tokio::test]
async fn only_the_platform_admin_resets_passwords() {
    for actor_user_id in [42, 7] {
        let (outcome, _) = Script::default()
            .run(async |ctx| reset(ctx, actor_user_id, NEW).await)
            .await;
        assert_eq!(outcome.unwrap_err().error_type, ErrorType::PermissionDenied);
    }
}

async fn set_secrets(ctx: &ServiceContext<'_>) -> Result<()> {
    UserService::set_mfa_secrets(
        ctx,
        42,
        Set(Some(str!("totp-secret"))),
        Set(Some(vec![str!("code-1"), str!("code-2")])),
    )
    .await
}

async fn enroll(ctx: &ServiceContext<'_>) -> Result<bool> {
    let codes = Some(vec![str!("code-1")]);
    UserService::set_mfa_secrets_if_unset(ctx, 42, Some(str!("totp-secret")), codes).await
}

async fn reset_step(ctx: &ServiceContext<'_>) -> Result<()> {
    UserService::set_mfa_last_totp_step(ctx, 42, Set(None)).await
}

async fn advance_step(ctx: &ServiceContext<'_>) -> Result<bool> {
    UserService::advance_mfa_last_totp_step(ctx, 42, 9).await
}

/// Checks what every MFA update has in common: one row, and a new revision.
fn assert_updates_one_user(sql: &[String]) {
    assert!(sql[0].starts_with(r#"UPDATE "user" SET "#), "{}", sql[0]);
    assert!(sql[0].contains(r#""revision" = "revision" + 1"#));
    assert!(sql[0].contains(r#"WHERE "user"."user_id" = 42"#));
}

#[tokio::test]
async fn mfa_secrets_are_replaced_for_one_user() {
    let script = Script::default().affected(1);
    let (result, sql) = script.run(set_secrets).await;
    result.unwrap();
    assert_updates_one_user(&sql);
    assert!(sql[0].contains(r#""multi_factor_secret" = 'totp-secret'"#));
    assert!(sql[0].contains("['code-1','code-2']"));

    let (result, sql) = script
        .run(async |ctx| {
            let codes = Set(Some(vec![str!("code-3")]));
            UserService::set_mfa_secrets(ctx, 42, ActiveValue::NotSet, codes).await
        })
        .await;
    result.unwrap();
    assert!(!sql[0].contains("multi_factor_secret"));
    assert!(sql[0].contains("['code-3']"));
}

#[tokio::test]
async fn mfa_enrollment_never_replaces_existing_secrets() {
    for (affected, enrolled) in [(1, true), (0, false)] {
        let (result, sql) = Script::default().affected(affected).run(enroll).await;
        assert_eq!(result.unwrap(), enrolled);
        assert_updates_one_user(&sql);
        assert!(sql[0].contains(r#""user"."multi_factor_secret" IS NULL"#));
        assert!(sql[0].contains(r#""user"."multi_factor_recovery_codes" IS NULL"#));
    }
}

#[tokio::test]
async fn totp_step_only_moves_forward() {
    for (affected, advanced) in [(1, true), (0, false)] {
        let (result, sql) = Script::default().affected(affected).run(advance_step).await;
        assert_eq!(result.unwrap(), advanced);
        assert_updates_one_user(&sql);
        assert!(sql[0].contains(r#""multi_factor_last_totp_step" = 9"#));
        assert!(sql[0].contains(r#""user"."multi_factor_last_totp_step" IS NULL OR "#));
        assert!(sql[0].contains(r#""user"."multi_factor_last_totp_step" < 9"#));
    }

    let (result, sql) = Script::default().affected(1).run(reset_step).await;
    result.unwrap();
    assert_updates_one_user(&sql);
    assert!(sql[0].contains(r#""multi_factor_last_totp_step" = NULL"#));
}

#[tokio::test]
async fn mfa_updates_report_database_failures() {
    let script = Script::default().affected(1);
    let expected = ErrorType::UserMfa;
    script
        .assert_failures_surface(expected.clone(), set_secrets)
        .await;
    script
        .assert_failures_surface(expected.clone(), enroll)
        .await;
    script
        .assert_failures_surface(expected.clone(), reset_step)
        .await;
    script.assert_failures_surface(expected, advance_step).await;
}

async fn use_recovery_code(ctx: &ServiceContext<'_>) -> Result<()> {
    let user = WikijumpUserModel {
        revision: 4,
        multi_factor_recovery_codes: Some(vec![
            str!("code-1"),
            str!("code-2"),
            str!("code-3"),
        ]),
        ..sample_user(42)
    };
    UserService::remove_recovery_code(ctx, &user, "code-2").await
}

#[tokio::test]
async fn used_recovery_code_is_removed_and_the_others_kept() {
    let script = Script::default().rows([sample_user(42)]);
    let (result, sql) = script.run(use_recovery_code).await;
    result.unwrap();
    assert!(sql[0].contains("['code-1','code-3']"));
    assert!(sql[0].contains(r#""revision" = 5"#));
    assert!(sql[0].contains(r#""user"."user_id" = 42"#));

    script
        .assert_failures_surface(ErrorType::UserMfa, use_recovery_code)
        .await;
}

#[tokio::test]
async fn account_without_recovery_codes_is_left_alone() {
    let (result, _) = Script::default()
        .run(async |ctx| {
            UserService::remove_recovery_code(ctx, &sample_user(42), "code-1").await
        })
        .await;
    result.unwrap();
}
