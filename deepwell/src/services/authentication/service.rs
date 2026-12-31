/*
 * services/authentication/service.rs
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

use super::structs::{
    AuthenticateUser, AuthenticateUserOutput, MultiFactorAuthenticateOutput,
    MultiFactorAuthenticateUser, UserAuthInfo,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::user::{self, Entity as User};
use crate::services::ServiceContext;
use crate::services::{
    AuthenticationAttemptService, MfaService, PasswordService, SessionService,
};
use crate::types::UserType;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, Condition, EntityTrait, ExprTrait, QueryFilter, QueryOrder};
use std::net::IpAddr;

#[derive(Debug)]
pub struct AuthenticationService;

const LOGIN_IP_MAX_ATTEMPTS: i64 = 30;
const LOGIN_IP_WINDOW_SECONDS: i64 = 60;
const LOGIN_ACCOUNT_IP_MAX_ATTEMPTS: i64 = 10;
const LOGIN_ACCOUNT_IP_WINDOW_SECONDS: i64 = 600;
const LOGIN_ACCOUNT_MAX_ATTEMPTS: i64 = 100;
const LOGIN_ACCOUNT_WINDOW_SECONDS: i64 = 600;

#[derive(Debug)]
struct LoginAttemptBuckets {
    ip_bucket: String,
    account_ip_bucket: Option<String>,
    account_bucket: Option<String>,
}

impl LoginAttemptBuckets {
    fn for_auth(auth: &UserAuthInfo, ip_address: &IpAddr) -> Self {
        let ip_address = ip_address.to_string();

        LoginAttemptBuckets {
            ip_bucket: AuthenticationAttemptService::login_ip_bucket(&ip_address),
            account_ip_bucket: auth.valid.then(|| {
                AuthenticationAttemptService::login_user_ip_bucket(
                    auth.user_id,
                    &ip_address,
                )
            }),
            account_bucket: auth
                .valid
                .then(|| AuthenticationAttemptService::login_user_bucket(auth.user_id)),
        }
    }

    #[cfg(test)]
    fn all_buckets(&self) -> Vec<String> {
        let mut buckets = vec![self.ip_bucket.clone()];
        if let Some(account_ip_bucket) = &self.account_ip_bucket {
            buckets.push(account_ip_bucket.clone());
        }
        if let Some(account_bucket) = &self.account_bucket {
            buckets.push(account_bucket.clone());
        }

        buckets
    }

    async fn reserve_account_buckets(&self, ctx: &ServiceContext<'_>) -> Result<bool> {
        if let Some(account_ip_bucket) = &self.account_ip_bucket {
            let allowed = AuthenticationAttemptService::reserve(
                ctx,
                account_ip_bucket,
                LOGIN_ACCOUNT_IP_MAX_ATTEMPTS,
                LOGIN_ACCOUNT_IP_WINDOW_SECONDS,
            )
            .await?;
            if !allowed {
                return Ok(false);
            }
        }

        if let Some(account_bucket) = &self.account_bucket {
            let allowed = AuthenticationAttemptService::reserve(
                ctx,
                account_bucket,
                LOGIN_ACCOUNT_MAX_ATTEMPTS,
                LOGIN_ACCOUNT_WINDOW_SECONDS,
            )
            .await?;
            if !allowed {
                return Ok(false);
            }
        }

        Ok(true)
    }

    async fn settle_after_verified_password(
        &self,
        ctx: &ServiceContext<'_>,
    ) -> Result<()> {
        if let Some(account_ip_bucket) = &self.account_ip_bucket {
            AuthenticationAttemptService::clear(
                ctx,
                std::slice::from_ref(account_ip_bucket),
            )
            .await?;
        }

        if let Some(account_bucket) = &self.account_bucket {
            AuthenticationAttemptService::release(ctx, account_bucket).await?;
        }
        AuthenticationAttemptService::release(ctx, &self.ip_bucket).await
    }
}

impl AuthenticationService {
    pub async fn auth_password(
        ctx: &ServiceContext<'_>,
        AuthenticateUser {
            name_or_email,
            password,
        }: AuthenticateUser,
        ip_address: IpAddr,
    ) -> Result<AuthenticateUserOutput> {
        let make_error = || {
            Error::new(
                "failed to authenticate user",
                ErrorType::InvalidAuthentication,
            )
        };

        let auth = Self::get_user_auth(ctx, &name_or_email)
            .await
            .or_raise(make_error)?;
        let buckets = LoginAttemptBuckets::for_auth(&auth, &ip_address);

        if !AuthenticationAttemptService::reserve(
            ctx,
            &buckets.ip_bucket,
            LOGIN_IP_MAX_ATTEMPTS,
            LOGIN_IP_WINDOW_SECONDS,
        )
        .await?
        {
            ctx.commit_expected_authentication_rejection();
            bail!(make_error());
        }

        if !buckets.reserve_account_buckets(ctx).await? {
            ctx.commit_expected_authentication_rejection();
            bail!(make_error());
        }

        if let Err(error) =
            Self::verify_password_before_account_bucket(ctx, &password, &auth).await
        {
            if error.error_type == ErrorType::InvalidAuthentication {
                ctx.commit_expected_authentication_rejection();
            }
            return Err(error.raise(make_error()));
        }

        if !auth.valid {
            ctx.commit_expected_authentication_rejection();
            bail!(make_error());
        }

        buckets.settle_after_verified_password(ctx).await?;

        Ok(AuthenticateUserOutput {
            needs_mfa: auth.multi_factor_secret.is_some(),
            user_id: auth.user_id,
        })
    }

    async fn verify_password_before_account_bucket(
        ctx: &ServiceContext<'_>,
        password: &str,
        auth: &UserAuthInfo,
    ) -> Result<()> {
        PasswordService::verify_no_sleep(ctx, password, &auth.password_hash).await
    }

    pub async fn auth_mfa(
        ctx: &ServiceContext<'_>,
        MultiFactorAuthenticateUser {
            session_token,
            totp_or_code,
        }: MultiFactorAuthenticateUser<'_>,
    ) -> Result<MultiFactorAuthenticateOutput> {
        let make_error =
            || Error::new("failed to authenticate MFA code", ErrorType::UserMfa);

        let user = SessionService::get_user_for_mfa_attempt(ctx, session_token)
            .await
            .or_raise(make_error)?;
        let Some(user) = user else {
            return Ok(MultiFactorAuthenticateOutput::Rejected);
        };

        let mfa_bucket = AuthenticationAttemptService::mfa_user_bucket(user.user_id);
        if !AuthenticationAttemptService::reserve(ctx, &mfa_bucket, 5, 600).await? {
            return Ok(MultiFactorAuthenticateOutput::Rejected);
        }

        let verification = match totp_or_code.parse() {
            Ok(totp) => MfaService::verify(ctx, &user, totp).await,

            Err(_) => MfaService::verify_recovery(ctx, &user, totp_or_code).await,
        };

        match verification {
            Ok(()) => {
                AuthenticationAttemptService::clear(ctx, &[mfa_bucket]).await?;
                Ok(MultiFactorAuthenticateOutput::Authenticated(Box::new(user)))
            }
            Err(error) if error.error_type == ErrorType::InvalidAuthentication => {
                SessionService::record_failed_mfa_attempt(ctx, session_token)
                    .await
                    .or_raise(make_error)?;
                Ok(MultiFactorAuthenticateOutput::Rejected)
            }
            Err(error) => Err(error.raise(make_error())),
        }
    }

    async fn get_user_auth(
        ctx: &ServiceContext<'_>,
        name_or_email: &str,
    ) -> Result<UserAuthInfo> {
        let txn = ctx.transaction();
        let verified_email_match = Expr::col(user::Column::Email)
            .eq(name_or_email)
            .and(Expr::col(user::Column::EmailVerifiedAt).is_not_null());
        let result = User::find()
            .filter(
                Condition::all()
                    .add(user::Column::UserType.eq(UserType::Regular))
                    .add(user::Column::DeletedAt.is_null())
                    .add(user::Column::PlatformBannedAt.is_null())
                    .add(
                        Condition::any()
                            .add(user::Column::Name.eq(name_or_email))
                            .add(user::Column::Slug.eq(name_or_email))
                            .add(verified_email_match.clone()),
                    ),
            )
            .order_by_desc(verified_email_match)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "unable to get user auth information",
                    ErrorType::DatabaseQuery,
                )
            })?;

        match result {
            Some(user) => Ok(UserAuthInfo::valid(user)),

            None => Ok(UserAuthInfo::invalid()),
        }
    }

    pub async fn resolve_user_id_for_login_history(
        ctx: &ServiceContext<'_>,
        name_or_email: &str,
    ) -> Result<Option<i64>> {
        let auth = Self::get_user_auth(ctx, name_or_email).await?;
        Ok(auth.valid.then_some(auth.user_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::session::Model as SessionModel;
    use crate::models::user::Model as UserModel;
    use crate::services::context::test_state::sample_user;
    use crate::services::user::test_support::Script;
    use data_encoding::BASE32_NOPAD;
    use rust_otp::{Algorithm, TOTP};
    use sea_orm::prelude::IpNetwork;
    use std::net::Ipv4Addr;
    use std::sync::LazyLock;
    use time::{Duration, OffsetDateTime};

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const TOKEN: &str = "wj:restricted";
    const PASSWORD: &str = "account password";
    const RECOVERY_CODE: &str = "abcd-efgh";
    const SECRET: &[u8] = b"12345678901234567890";

    static PASSWORD_HASH: LazyLock<String> =
        LazyLock::new(|| PasswordService::new_hash(PASSWORD).unwrap());
    static RECOVERY_HASH: LazyLock<String> =
        LazyLock::new(|| PasswordService::new_hash(RECOVERY_CODE).unwrap());

    fn auth(valid: bool) -> UserAuthInfo {
        UserAuthInfo {
            user_id: 42,
            password_hash: str!("hash"),
            multi_factor_secret: None,
            valid,
        }
    }

    #[test]
    fn login_buckets_include_account_bucket_only_for_valid_auth() {
        let ip_address = IpAddr::from([127, 0, 0, 1]);

        let buckets = LoginAttemptBuckets::for_auth(&auth(true), &ip_address);
        assert_eq!(
            buckets.all_buckets(),
            vec![
                AuthenticationAttemptService::login_ip_bucket("127.0.0.1"),
                AuthenticationAttemptService::login_user_ip_bucket(42, "127.0.0.1"),
                AuthenticationAttemptService::login_user_bucket(42),
            ],
        );

        let buckets = LoginAttemptBuckets::for_auth(&auth(false), &ip_address);
        assert_eq!(
            buckets.all_buckets(),
            vec![AuthenticationAttemptService::login_ip_bucket("127.0.0.1")],
        );
        assert!(buckets.account_ip_bucket.is_none());
        assert!(buckets.account_bucket.is_none());
    }

    fn user_with_password() -> UserModel {
        UserModel {
            password: PASSWORD_HASH.clone(),
            ..sample_user(42)
        }
    }

    fn user_with_mfa() -> UserModel {
        UserModel {
            multi_factor_secret: Some(BASE32_NOPAD.encode(SECRET)),
            multi_factor_recovery_codes: Some(vec![RECOVERY_HASH.clone()]),
            ..user_with_password()
        }
    }

    fn reserve(script: Script, attempts: i64) -> Script {
        script.affected(0).value("attempts", attempts)
    }

    fn password_login(user: UserModel) -> Script {
        [
            LOGIN_IP_MAX_ATTEMPTS,
            LOGIN_ACCOUNT_IP_MAX_ATTEMPTS,
            LOGIN_ACCOUNT_MAX_ATTEMPTS,
        ]
        .into_iter()
        .fold(Script::default().rows([user]), reserve)
        .affected(1)
        .affected(0)
        .affected(1)
        .affected(0)
        .affected(1)
    }

    fn credentials(password: &str) -> AuthenticateUser {
        AuthenticateUser {
            name_or_email: str!("user@example.com"),
            password: password.to_owned(),
        }
    }

    /// Also returns whether the rejection must be committed to keep the attempt counted.
    async fn log_in(
        ctx: &ServiceContext<'_>,
        password: &str,
    ) -> (Result<AuthenticateUserOutput>, bool) {
        let output =
            AuthenticationService::auth_password(ctx, credentials(password), IP).await;
        (output, ctx.should_commit_authentication_rejection())
    }

    #[tokio::test]
    async fn correct_password_at_every_attempt_limit_logs_in_and_settles_the_buckets() {
        for (user, needs_mfa) in [(user_with_password(), false), (user_with_mfa(), true)]
        {
            let ((output, commits), sql) = password_login(user)
                .run(async |ctx| log_in(ctx, PASSWORD).await)
                .await;
            let output = output.unwrap();
            assert_eq!(output.user_id, 42);
            assert_eq!(output.needs_mfa, needs_mfa);
            assert!(!commits);

            let ip = AuthenticationAttemptService::login_ip_bucket("127.0.0.1");
            let account_ip =
                AuthenticationAttemptService::login_user_ip_bucket(42, "127.0.0.1");
            for (statement, bucket, limit, window) in [
                (2, ip.as_str(), 30, 60),
                (4, account_ip.as_str(), 10, 600),
                (6, "login:user:42", 100, 600),
            ] {
                let sql = &sql[statement];
                assert!(sql.contains(&format!("VALUES ('{bucket}', NOW(), 1)")));
                assert!(sql.contains(&format!("attempts + 1, {limit}::bigint + 1")));
                assert!(sql.contains(&format!("({window}::bigint * INTERVAL")));
            }
            let delete = "DELETE FROM authentication_attempt WHERE bucket_key =";
            let update = "UPDATE authentication_attempt SET attempts = attempts - 1 WHERE bucket_key =";
            assert_eq!(
                sql[7..],
                [
                    format!("{delete} '{account_ip}'"),
                    format!("{delete} 'login:user:42' AND attempts = 1"),
                    format!("{update} 'login:user:42' AND attempts > 1"),
                    format!("{delete} '{ip}' AND attempts = 1"),
                    format!("{update} '{ip}' AND attempts > 1"),
                ]
            );
        }
    }

    #[tokio::test]
    async fn login_reports_database_failures_without_committing_a_rejection() {
        let script = password_login(user_with_password());
        for index in 0..12 {
            let expected = match index {
                0 => ErrorType::InvalidAuthentication,
                _ => ErrorType::DatabaseQuery,
            };
            let ((output, commits), _) = script
                .failing_at(index)
                .run(async |ctx| log_in(ctx, PASSWORD).await)
                .await;
            assert_eq!(output.unwrap_err().error_type, expected, "{index}");
            assert!(!commits, "{index}");
        }
    }

    #[tokio::test]
    async fn correct_password_past_any_attempt_limit_is_rejected() {
        for attempts in [vec![31], vec![30, 11], vec![30, 10, 101]] {
            let script = attempts
                .into_iter()
                .fold(Script::default().rows([user_with_password()]), reserve);
            let ((output, commits), _) =
                script.run(async |ctx| log_in(ctx, PASSWORD).await).await;
            assert_eq!(
                output.unwrap_err().error_type,
                ErrorType::InvalidAuthentication
            );
            assert!(commits);
        }
    }

    #[tokio::test]
    async fn wrong_password_keeps_every_attempt_counted() {
        let script = [1, 1, 1]
            .into_iter()
            .fold(Script::default().rows([user_with_password()]), reserve);
        let ((output, commits), _) = script
            .run(async |ctx| log_in(ctx, "wrong password").await)
            .await;
        assert_eq!(
            output.unwrap_err().error_type,
            ErrorType::InvalidAuthentication
        );
        assert!(commits);
    }

    #[tokio::test]
    async fn unusable_accounts_cannot_log_in_and_count_only_against_the_address() {
        let banned = UserModel {
            platform_banned_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..user_with_password()
        };
        let deleted = UserModel {
            deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..user_with_password()
        };
        for found in [
            Script::default().no_rows(),
            Script::default().rows([banned]),
            Script::default().rows([deleted]),
        ] {
            let script = reserve(found, 1);
            // The dummy password matches the dummy hash, and must still not log anyone in.
            for password in [PASSWORD, "wikijump-invalid-account-password-dummy"] {
                let ((output, commits), sql) =
                    script.run(async |ctx| log_in(ctx, password).await).await;
                assert_eq!(
                    output.unwrap_err().error_type,
                    ErrorType::InvalidAuthentication
                );
                assert!(commits);
                assert!(sql[2].contains("'login:ip:"));
            }
        }
    }

    #[tokio::test]
    async fn login_history_resolves_only_active_regular_users() {
        let resolve = async |ctx: &ServiceContext<'_>| {
            AuthenticationService::resolve_user_id_for_login_history(
                ctx,
                "user@example.com",
            )
            .await
        };
        let script = Script::default().rows([sample_user(42)]);
        let (user_id, sql) = script.run(resolve).await;
        assert_eq!(user_id.unwrap(), Some(42));
        for predicate in [
            r#""user"."user_type" = 'regular'"#,
            r#""user"."deleted_at" IS NULL"#,
            r#""user"."platform_banned_at" IS NULL"#,
            r#""user"."name" = 'user@example.com'"#,
            r#""user"."slug" = 'user@example.com'"#,
            r#""email_verified_at" IS NOT NULL"#,
        ] {
            assert!(sql[0].contains(predicate), "{predicate}");
        }
        script
            .assert_failures_surface(ErrorType::DatabaseQuery, resolve)
            .await;

        let (user_id, _) = Script::default().no_rows().run(resolve).await;
        assert_eq!(user_id.unwrap(), None);
    }

    fn mfa_login(attempts: i64) -> Script {
        let session = SessionModel {
            session_token: TOKEN.to_owned(),
            user_id: 42,
            created_at: OffsetDateTime::UNIX_EPOCH,
            expires_at: OffsetDateTime::now_utc() + Duration::minutes(5),
            ip_address: IpNetwork::from(IP),
            user_agent: str!("mfa-test"),
            restricted: true,
            mfa_failed_attempts: 0,
        };
        // One step lasts until long after any test run, so the current code is that of step 0.
        let found = Script::default()
            .configure(|server| server.config.totp_time_step = 1 << 40)
            .rows([session])
            .rows([user_with_mfa()]);
        reserve(found, attempts)
    }

    fn current_code() -> u32 {
        TOTP::new(SECRET.to_vec(), Algorithm::SHA256, 6, 30).generate_at(0)
    }

    async fn enter_code(
        ctx: &ServiceContext<'_>,
        code: &str,
    ) -> Result<MultiFactorAuthenticateOutput> {
        AuthenticationService::auth_mfa(
            ctx,
            MultiFactorAuthenticateUser {
                session_token: TOKEN,
                totp_or_code: code,
            },
        )
        .await
    }

    #[tokio::test]
    async fn mfa_accepts_totp_and_recovery_codes_up_to_the_attempt_limit() {
        let totp = format!("{:06}", current_code());
        for (code, script) in [
            (totp.as_str(), mfa_login(5).affected(1)),
            (RECOVERY_CODE, mfa_login(5).rows([user_with_mfa()])),
        ] {
            let script = script.affected(1);
            let (output, sql) = script.run(async |ctx| enter_code(ctx, code).await).await;
            assert!(matches!(
                output.unwrap(),
                MultiFactorAuthenticateOutput::Authenticated(user) if user.user_id == 42
            ));
            assert!(sql[3].contains("VALUES ('mfa:user:42', NOW(), 1)"));
            assert!(sql[3].contains("attempts + 1, 5::bigint + 1"));
            assert!(sql[4].starts_with(r#"UPDATE "user""#));
            assert_eq!(
                sql[5],
                "DELETE FROM authentication_attempt WHERE bucket_key = 'mfa:user:42'"
            );
        }
    }

    #[tokio::test]
    async fn mfa_reports_database_failures() {
        let code = format!("{:06}", current_code());
        let script = mfa_login(1).affected(1).affected(1);
        for (index, expected) in [
            ErrorType::UserMfa,
            ErrorType::UserMfa,
            ErrorType::DatabaseQuery,
            ErrorType::DatabaseQuery,
            ErrorType::UserMfa,
            ErrorType::DatabaseQuery,
        ]
        .into_iter()
        .enumerate()
        {
            let (output, _) = script
                .failing_at(index)
                .run(async |ctx| enter_code(ctx, &code).await)
                .await;
            assert_eq!(output.unwrap_err().error_type, expected, "{index}");
        }
    }

    #[tokio::test]
    async fn mfa_is_rejected_without_a_session_or_past_the_attempt_limit() {
        let code = format!("{:06}", current_code());
        for script in [Script::default().no_rows(), mfa_login(6)] {
            let (output, _) = script.run(async |ctx| enter_code(ctx, &code).await).await;
            assert!(matches!(
                output.unwrap(),
                MultiFactorAuthenticateOutput::Rejected
            ));
        }
    }

    #[tokio::test]
    async fn wrong_and_replayed_mfa_codes_count_against_the_session() {
        let wrong = format!("{:06}", (current_code() + 1) % 1_000_000);
        let replayed = format!("{:06}", current_code());
        for (code, script) in [
            (wrong.as_str(), mfa_login(1)),
            (replayed.as_str(), mfa_login(1).affected(0)),
            ("used-code", mfa_login(1)),
        ] {
            let (output, sql) = script
                .clone()
                .affected(1)
                .run(async |ctx| enter_code(ctx, code).await)
                .await;
            assert!(matches!(
                output.unwrap(),
                MultiFactorAuthenticateOutput::Rejected
            ));
            let recorded = sql.last().unwrap();
            assert!(
                recorded.starts_with(r#"UPDATE "session" SET "mfa_failed_attempts" = "#)
            );
            assert!(recorded.contains(r#""session"."session_token" = 'wj:restricted'"#));

            let (output, _) = script
                .affected(0)
                .run(async |ctx| enter_code(ctx, code).await)
                .await;
            assert_eq!(output.unwrap_err().error_type, ErrorType::UserMfa);
        }
    }
}
