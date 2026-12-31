/*
 * services/email/email_token.rs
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

use std::net::IpAddr;

use rand::RngExt;
use rand::distr::{Alphanumeric, SampleString};
use sea_orm::prelude::IpNetwork;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, EntityTrait,
    QueryFilter, QueryOrder, Set, Statement, Value,
};
use serde::{Deserialize, Serialize};
use time::Duration;

use crate::config::Config;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::hash::{TextHexHash, k12_hash, text_hash_to_hex};
use crate::models::email_token::{self, Entity as EmailToken};
use crate::services::AuthenticationAttemptService;
use crate::services::ServiceContext;
use crate::utils::{assert_is_csprng, now};

const VERIFY_EMAIL_TTL: Duration = Duration::hours(24);
const RESET_PASSWORD_TTL: Duration = Duration::hours(1);
const RESET_GRANT_TTL: Duration = Duration::minutes(15);
const DELETE_CONFIRM_TTL: Duration = Duration::hours(1);
const DELETE_GRANT_TTL: Duration = Duration::minutes(15);
const ONE_TIME_CODE_TTL: Duration = Duration::minutes(10);

const RESEND_COOLDOWN: Duration = Duration::seconds(60);

const ISSUE_ACCOUNT_MAX: i64 = 10;
const ISSUE_ACCOUNT_WINDOW_SECONDS: i64 = 900;

const TOKEN_LENGTH: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmailTokenPurpose {
    VerifyEmail,
    ResetPassword,
    ResetGrant,
    DeleteConfirm,
    DeleteGrant,
    OneTimeCode,
}

impl EmailTokenPurpose {
    pub fn as_str(self) -> &'static str {
        match self {
            EmailTokenPurpose::VerifyEmail => "verify_email",
            EmailTokenPurpose::ResetPassword => "reset_password",
            EmailTokenPurpose::ResetGrant => "reset_grant",
            EmailTokenPurpose::DeleteConfirm => "delete_confirm",
            EmailTokenPurpose::DeleteGrant => "delete_grant",
            EmailTokenPurpose::OneTimeCode => "one_time_code",
        }
    }

    pub(crate) fn ttl(self) -> Duration {
        match self {
            EmailTokenPurpose::VerifyEmail => VERIFY_EMAIL_TTL,
            EmailTokenPurpose::ResetPassword => RESET_PASSWORD_TTL,
            EmailTokenPurpose::ResetGrant => RESET_GRANT_TTL,
            EmailTokenPurpose::DeleteConfirm => DELETE_CONFIRM_TTL,
            EmailTokenPurpose::DeleteGrant => DELETE_GRANT_TTL,
            EmailTokenPurpose::OneTimeCode => ONE_TIME_CODE_TTL,
        }
    }

    pub fn ttl_for_config(self, config: &Config) -> Duration {
        match self {
            EmailTokenPurpose::VerifyEmail => config.email_verification_code_expiry,
            EmailTokenPurpose::OneTimeCode => config.email_one_time_code_expiry,
            other => other.ttl(),
        }
    }
}

#[derive(Debug)]
pub struct IssueEmailToken {
    pub user_id: i64,
    pub email: String,
    pub purpose: EmailTokenPurpose,
    pub ip_address: IpAddr,
}

#[derive(PartialEq, Eq)]
pub struct IssuedEmailToken {
    pub token: String,
    pub expires_at: time::OffsetDateTime,
}

impl std::fmt::Debug for IssuedEmailToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedEmailToken")
            .field("token", &"..")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Outcome of an issue request.
///
/// `Suppressed` means a live token is still inside its resend cooldown (or
/// the caller address is over its issue bound): the caller MUST answer
/// exactly as if a token had been issued, so the bound never becomes an
/// existence oracle.
///
/// The issued plaintext token never appears in debug output: `Issued`
/// prints only its redacted form, never the secret it carries.
#[derive(PartialEq, Eq)]
pub enum IssueEmailTokenOutcome {
    Issued(IssuedEmailToken),
    Suppressed,
}

impl std::fmt::Debug for IssueEmailTokenOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IssueEmailTokenOutcome::Issued(issued) => write!(f, "Issued({issued:?})"),
            IssueEmailTokenOutcome::Suppressed => write!(f, "Suppressed"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTokenPurpose {
    VerifyEmail,
    ResetPassword,
    DeleteConfirm,
}

impl LinkTokenPurpose {
    fn token_purpose(self) -> EmailTokenPurpose {
        match self {
            LinkTokenPurpose::VerifyEmail => EmailTokenPurpose::VerifyEmail,
            LinkTokenPurpose::ResetPassword => EmailTokenPurpose::ResetPassword,
            LinkTokenPurpose::DeleteConfirm => EmailTokenPurpose::DeleteConfirm,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantTokenPurpose {
    ResetGrant,
    DeleteGrant,
}

impl GrantTokenPurpose {
    fn token_purpose(self) -> EmailTokenPurpose {
        match self {
            GrantTokenPurpose::ResetGrant => EmailTokenPurpose::ResetGrant,
            GrantTokenPurpose::DeleteGrant => EmailTokenPurpose::DeleteGrant,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkTokenAuthority;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GrantTokenAuthority;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OneTimeCodeAuthority;

#[derive(Debug, PartialEq, Eq)]
pub struct RedeemedEmailToken<A> {
    pub user_id: i64,
    pub email: String,
    authority: std::marker::PhantomData<A>,
}

pub type RedeemedLinkToken = RedeemedEmailToken<LinkTokenAuthority>;
pub type RedeemedGrantToken = RedeemedEmailToken<GrantTokenAuthority>;
pub type RedeemedOneTimeCode = RedeemedEmailToken<OneTimeCodeAuthority>;

#[derive(Debug)]
pub struct EmailTokenService;

impl EmailTokenService {
    pub async fn issue(
        ctx: &ServiceContext<'_>,
        IssueEmailToken {
            user_id,
            email,
            purpose,
            ip_address,
        }: IssueEmailToken,
    ) -> Result<IssueEmailTokenOutcome> {
        let make_error = || {
            Error::new(
                format!("failed to issue {} token", purpose.as_str()),
                ErrorType::Email,
            )
        };
        let transaction = ctx.transaction();
        let now = now();

        Self::lock_issuance(ctx, user_id).await?;
        Self::delete_expired(ctx, user_id, purpose).await?;
        Self::delete_consumed(ctx, user_id, purpose).await?;

        if let Some(newest) = EmailToken::find()
            .filter(email_token::Column::UserId.eq(user_id))
            .filter(email_token::Column::Purpose.eq(purpose.as_str()))
            .filter(email_token::Column::ConsumedAt.is_null())
            .order_by_desc(email_token::Column::CreatedAt)
            .one(transaction)
            .await
            .or_raise(make_error)?
        {
            if now - newest.created_at < RESEND_COOLDOWN {
                return Ok(IssueEmailTokenOutcome::Suppressed);
            }

            EmailToken::delete_many()
                .filter(email_token::Column::UserId.eq(user_id))
                .filter(email_token::Column::Purpose.eq(purpose.as_str()))
                .filter(email_token::Column::ConsumedAt.is_null())
                .exec(transaction)
                .await
                .or_raise(make_error)?;
        }

        if !AuthenticationAttemptService::reserve(
            ctx,
            &AuthenticationAttemptService::email_issue_user_bucket(user_id),
            ISSUE_ACCOUNT_MAX,
            ISSUE_ACCOUNT_WINDOW_SECONDS,
        )
        .await?
        {
            return Ok(IssueEmailTokenOutcome::Suppressed);
        }

        let issued = Self::insert_token(ctx, user_id, email, purpose, ip_address).await?;
        Ok(IssueEmailTokenOutcome::Issued(issued))
    }

    pub async fn issue_grant(
        ctx: &ServiceContext<'_>,
        link: &RedeemedLinkToken,
        grant_purpose: GrantTokenPurpose,
        ip_address: IpAddr,
    ) -> Result<IssuedEmailToken> {
        let grant_purpose = grant_purpose.token_purpose();
        let user_id = link.user_id;
        let make_error = || {
            Error::new(
                format!("failed to issue {} grant", grant_purpose.as_str()),
                ErrorType::Email,
            )
        };
        Self::delete_expired(ctx, user_id, grant_purpose).await?;
        Self::delete_consumed(ctx, user_id, grant_purpose).await?;

        EmailToken::delete_many()
            .filter(email_token::Column::UserId.eq(user_id))
            .filter(email_token::Column::Purpose.eq(grant_purpose.as_str()))
            .filter(email_token::Column::ConsumedAt.is_null())
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Self::insert_token(ctx, user_id, link.email.clone(), grant_purpose, ip_address)
            .await
    }

    pub async fn revoke_all_for_user(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<()> {
        EmailToken::delete_many()
            .filter(email_token::Column::UserId.eq(user_id))
            .filter(email_token::Column::ConsumedAt.is_null())
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to revoke outstanding email tokens",
                    ErrorType::Email,
                )
            })?;
        Ok(())
    }

    pub async fn redeem_link(
        ctx: &ServiceContext<'_>,
        token: &str,
        purpose: LinkTokenPurpose,
    ) -> Result<RedeemedLinkToken> {
        Self::redeem_as(ctx, token, purpose.token_purpose()).await
    }

    pub async fn redeem_grant(
        ctx: &ServiceContext<'_>,
        token: &str,
        purpose: GrantTokenPurpose,
    ) -> Result<RedeemedGrantToken> {
        Self::redeem_as(ctx, token, purpose.token_purpose()).await
    }

    pub async fn redeem_one_time_code(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        code: &str,
    ) -> Result<RedeemedOneTimeCode> {
        let make_error = || {
            Error::new(
                "failed to redeem one-time email code",
                ErrorType::InvalidEmailToken,
            )
        };
        let trimmed = code.trim();
        if trimmed.is_empty() {
            return Err(make_error().into());
        }

        let transaction = ctx.transaction();
        let now = now();
        let code_hash = Self::hash(trimmed);

        let affected = EmailToken::update_many()
            .col_expr(email_token::Column::ConsumedAt, Expr::value(Some(now)))
            .filter(email_token::Column::UserId.eq(user_id))
            .filter(email_token::Column::TokenHash.eq(code_hash.as_str()))
            .filter(
                email_token::Column::Purpose.eq(EmailTokenPurpose::OneTimeCode.as_str()),
            )
            .filter(email_token::Column::ConsumedAt.is_null())
            .filter(email_token::Column::ExpiresAt.gt(now))
            .exec(transaction)
            .await
            .or_raise(make_error)?;
        if affected.rows_affected != 1 {
            return Err(make_error().into());
        }

        let Some(model) = EmailToken::find()
            .filter(email_token::Column::UserId.eq(user_id))
            .filter(email_token::Column::TokenHash.eq(code_hash.as_str()))
            .filter(
                email_token::Column::Purpose.eq(EmailTokenPurpose::OneTimeCode.as_str()),
            )
            .one(transaction)
            .await
            .or_raise(make_error)?
        else {
            return Err(make_error().into());
        };

        Ok(RedeemedEmailToken {
            user_id: model.user_id,
            email: model.email,
            authority: std::marker::PhantomData,
        })
    }

    async fn redeem_as<A>(
        ctx: &ServiceContext<'_>,
        token: &str,
        purpose: EmailTokenPurpose,
    ) -> Result<RedeemedEmailToken<A>> {
        let make_error =
            || Error::new("failed to redeem email token", ErrorType::InvalidEmailToken);
        let transaction = ctx.transaction();
        let now = now();

        let affected = EmailToken::update_many()
            .col_expr(email_token::Column::ConsumedAt, Expr::value(Some(now)))
            .filter(email_token::Column::TokenHash.eq(Self::hash(token).as_str()))
            .filter(email_token::Column::Purpose.eq(purpose.as_str()))
            .filter(email_token::Column::ConsumedAt.is_null())
            .filter(email_token::Column::ExpiresAt.gt(now))
            .exec(transaction)
            .await
            .or_raise(make_error)?;
        if affected.rows_affected != 1 {
            return Err(make_error().into());
        }

        let Some(model) = EmailToken::find()
            .filter(email_token::Column::TokenHash.eq(Self::hash(token).as_str()))
            .filter(email_token::Column::Purpose.eq(purpose.as_str()))
            .one(transaction)
            .await
            .or_raise(make_error)?
        else {
            return Err(make_error().into());
        };

        Ok(RedeemedEmailToken {
            user_id: model.user_id,
            email: model.email,
            authority: std::marker::PhantomData,
        })
    }

    async fn insert_token(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        email: String,
        purpose: EmailTokenPurpose,
        ip_address: IpAddr,
    ) -> Result<IssuedEmailToken> {
        let make_error = || {
            Error::new(
                format!("failed to issue {} token", purpose.as_str()),
                ErrorType::Email,
            )
        };
        let config = ctx.config();
        let token = Self::generate_for_purpose(purpose, config);
        let token_hash = Self::hash(&token);
        let expires_at = now() + purpose.ttl_for_config(config);
        email_token::ActiveModel {
            user_id: Set(user_id),
            email: Set(email),
            purpose: Set(str!(purpose.as_str())),
            token_hash: Set(token_hash.to_string()),
            expires_at: Set(expires_at),
            consumed_at: Set(None),
            created_ip: Set(IpNetwork::from(ip_address)),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(make_error)?;

        Ok(IssuedEmailToken { token, expires_at })
    }

    async fn delete_expired(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        purpose: EmailTokenPurpose,
    ) -> Result<()> {
        EmailToken::delete_many()
            .filter(email_token::Column::UserId.eq(user_id))
            .filter(email_token::Column::Purpose.eq(purpose.as_str()))
            .filter(email_token::Column::ExpiresAt.lte(now()))
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to prune expired {} tokens", purpose.as_str()),
                    ErrorType::Email,
                )
            })?;
        Ok(())
    }

    async fn delete_consumed(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        purpose: EmailTokenPurpose,
    ) -> Result<()> {
        EmailToken::delete_many()
            .filter(email_token::Column::UserId.eq(user_id))
            .filter(email_token::Column::Purpose.eq(purpose.as_str()))
            .filter(email_token::Column::ConsumedAt.is_not_null())
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to purge consumed {} tokens", purpose.as_str()),
                    ErrorType::Email,
                )
            })?;
        Ok(())
    }

    async fn lock_issuance(ctx: &ServiceContext<'_>, user_id: i64) -> Result<()> {
        ctx.transaction()
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT pg_advisory_xact_lock(hashtextextended('email-issue-user:' || $1::TEXT, 0))",
                [Value::from(user_id)],
            ))
            .await
            .or_raise(|| {
                Error::new(
                    "failed to serialize email token issuance",
                    ErrorType::Email,
                )
            })?;
        Ok(())
    }

    pub fn generate_for_purpose(purpose: EmailTokenPurpose, config: &Config) -> String {
        match purpose {
            EmailTokenPurpose::VerifyEmail => {
                Self::generate_alphanumeric(config.email_verification_code_length)
            }
            EmailTokenPurpose::OneTimeCode => {
                Self::generate_numeric_code(config.email_one_time_code_digits)
            }
            _ => Self::generate_alphanumeric(TOKEN_LENGTH),
        }
    }

    pub fn generate_alphanumeric(length: usize) -> String {
        let mut rng = rand::rng();
        assert_is_csprng(&rng);
        Alphanumeric.sample_string(&mut rng, length)
    }

    pub fn generate_numeric_code(digits: usize) -> String {
        let mut rng = rand::rng();
        assert_is_csprng(&rng);
        (0..digits)
            .map(|_| char::from(b'0' + rng.random_range(0u8..10u8)))
            .collect()
    }

    fn hash(token: &str) -> TextHexHash {
        text_hash_to_hex(&k12_hash(token.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::user::test_support::Script;
    use time::OffsetDateTime;

    #[test]
    fn verify_email_generation_uses_configured_length_and_expiry() {
        let mut config = Config::integration_testing();
        assert_eq!(config.email_verification_code_length, 64);
        assert_eq!(
            EmailTokenPurpose::VerifyEmail.ttl_for_config(&config),
            Duration::hours(24),
        );

        let token = EmailTokenService::generate_for_purpose(
            EmailTokenPurpose::VerifyEmail,
            &config,
        );
        assert_eq!(token.len(), 64);
        assert!(token.chars().all(|c| c.is_ascii_alphanumeric()));

        config.email_verification_code_length = 40;
        config.email_verification_code_expiry = Duration::hours(2);
        let custom = EmailTokenService::generate_for_purpose(
            EmailTokenPurpose::VerifyEmail,
            &config,
        );
        assert_eq!(custom.len(), 40);
        assert_eq!(
            EmailTokenPurpose::VerifyEmail.ttl_for_config(&config),
            Duration::hours(2),
        );
    }

    #[test]
    fn one_time_code_generation_uses_csprng_decimal_digits_and_configured_expiry() {
        let mut config = Config::integration_testing();
        assert_eq!(config.email_one_time_code_digits, 6);
        assert_eq!(
            EmailTokenPurpose::OneTimeCode.ttl_for_config(&config),
            Duration::minutes(10),
        );

        let code = EmailTokenService::generate_for_purpose(
            EmailTokenPurpose::OneTimeCode,
            &config,
        );
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_digit()));

        config.email_one_time_code_digits = 8;
        config.email_one_time_code_expiry = Duration::minutes(15);
        let eight_digit = EmailTokenService::generate_for_purpose(
            EmailTokenPurpose::OneTimeCode,
            &config,
        );
        assert_eq!(eight_digit.len(), 8);
        assert!(eight_digit.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(
            EmailTokenPurpose::OneTimeCode.ttl_for_config(&config),
            Duration::minutes(15),
        );
    }

    const IP: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    #[test]
    fn purposes_have_stable_names_and_lifetimes() {
        let config = Config::integration_testing();
        for (purpose, name, lifetime) in [
            (
                EmailTokenPurpose::VerifyEmail,
                "verify_email",
                Duration::hours(24),
            ),
            (
                EmailTokenPurpose::ResetPassword,
                "reset_password",
                Duration::hours(1),
            ),
            (
                EmailTokenPurpose::ResetGrant,
                "reset_grant",
                Duration::minutes(15),
            ),
            (
                EmailTokenPurpose::DeleteConfirm,
                "delete_confirm",
                Duration::hours(1),
            ),
            (
                EmailTokenPurpose::DeleteGrant,
                "delete_grant",
                Duration::minutes(15),
            ),
            (
                EmailTokenPurpose::OneTimeCode,
                "one_time_code",
                Duration::minutes(10),
            ),
        ] {
            assert_eq!(purpose.as_str(), name);
            assert_eq!(serde_json::to_value(purpose).unwrap(), name);
            assert_eq!(purpose.ttl(), lifetime, "{name}");
            assert_eq!(purpose.ttl_for_config(&config), lifetime, "{name}");
        }
    }

    #[test]
    fn debug_output_never_shows_the_token() {
        let issued = IssueEmailTokenOutcome::Issued(IssuedEmailToken {
            token: str!("plaintext-secret"),
            expires_at: OffsetDateTime::UNIX_EPOCH,
        });
        let debug = format!("{issued:?}");
        assert!(debug.starts_with(r#"Issued(IssuedEmailToken { token: "..", "#));
        assert!(debug.contains("expires_at: 1970"));
        assert!(!debug.contains("plaintext-secret"));
        assert_eq!(
            format!("{:?}", IssueEmailTokenOutcome::Suppressed),
            "Suppressed"
        );
    }

    fn stored(created_at: OffsetDateTime) -> email_token::Model {
        email_token::Model {
            email_token_id: 3,
            user_id: 42,
            email: str!("user@example.com"),
            purpose: str!("verify_email"),
            token_hash: str!("stored-hash"),
            created_at,
            expires_at: created_at,
            consumed_at: None,
            created_ip: IpNetwork::from(IP),
        }
    }

    /// The lock, the pruning of expired and consumed tokens, and the newest live token.
    fn issuing(newest_created_at: OffsetDateTime) -> Script {
        Script::default()
            .affected(1)
            .affected(0)
            .affected(0)
            .rows([stored(newest_created_at)])
    }

    fn reissuing(newest_created_at: OffsetDateTime) -> Script {
        issuing(newest_created_at)
            .affected(1)
            .affected(0)
            .value("attempts", ISSUE_ACCOUNT_MAX)
            .rows([stored(OffsetDateTime::UNIX_EPOCH)])
    }

    async fn issue(ctx: &ServiceContext<'_>) -> Result<IssueEmailTokenOutcome> {
        EmailTokenService::issue(
            ctx,
            IssueEmailToken {
                user_id: 42,
                email: str!("user@example.com"),
                purpose: EmailTokenPurpose::VerifyEmail,
                ip_address: IP,
            },
        )
        .await
    }

    #[tokio::test]
    async fn issuing_replaces_the_live_token_and_stores_only_the_hash() {
        let script = reissuing(now() - RESEND_COOLDOWN);
        let (outcome, sql) = script.run(issue).await;

        assert!(sql[0].starts_with("SELECT pg_advisory_xact_lock("));
        assert!(sql[0].contains("'email-issue-user:' || 42::TEXT"));
        for (statement, start, condition) in [
            (&sql[1], "DELETE", r#""email_token"."expires_at" <= '"#),
            (
                &sql[2],
                "DELETE",
                r#""email_token"."consumed_at" IS NOT NULL"#,
            ),
            (&sql[3], "SELECT", r#""email_token"."consumed_at" IS NULL"#),
            (&sql[4], "DELETE", r#""email_token"."consumed_at" IS NULL"#),
        ] {
            assert!(statement.starts_with(start), "{statement}");
            assert!(statement.contains(condition), "{statement}");
            assert!(statement.contains(r#""email_token"."user_id" = 42"#));
            assert!(statement.contains(r#""email_token"."purpose" = 'verify_email'"#));
        }
        assert!(sql[3].contains(r#"ORDER BY "email_token"."created_at" DESC"#));
        assert!(sql[6].contains("'email_issue:user:42'"));
        assert!(sql[6].contains("900::bigint * INTERVAL '1 second'"));
        assert!(sql[6].contains("10::bigint + 1"));

        let insert = &sql[7];
        assert!(insert.starts_with(r#"INSERT INTO "email_token""#));
        assert!(insert.contains("VALUES (42, 'user@example.com', 'verify_email', '"));
        assert!(insert.contains("', NULL, '127.0.0.1/32')"), "{insert}");
        assert!(matches!(
            outcome.unwrap(),
            IssueEmailTokenOutcome::Issued(issued)
                if issued.token.len() == 64
                    && !insert.contains(&issued.token)
                    && insert.contains(EmailTokenService::hash(&issued.token).as_str())
        ));
    }

    #[tokio::test]
    async fn first_token_for_a_user_deletes_no_live_token() {
        let script = Script::default()
            .affected(1)
            .affected(0)
            .affected(0)
            .no_rows()
            .affected(0)
            .value("attempts", 1i64)
            .rows([stored(OffsetDateTime::UNIX_EPOCH)]);
        let (outcome, sql) = script.run(issue).await;
        assert!(matches!(
            outcome.unwrap(),
            IssueEmailTokenOutcome::Issued(_)
        ));
        assert!(sql[4].starts_with("DELETE FROM authentication_attempt "));
        assert!(sql[6].starts_with(r#"INSERT INTO "email_token""#));
    }

    #[tokio::test]
    async fn cooldown_and_issue_limit_suppress_without_a_new_token() {
        let over_the_limit = Script::default()
            .affected(1)
            .affected(0)
            .affected(0)
            .no_rows()
            .affected(0)
            .value("attempts", ISSUE_ACCOUNT_MAX + 1);
        for script in [
            issuing(now()),
            issuing(now() - Duration::seconds(30)),
            over_the_limit,
        ] {
            let (outcome, sql) = script.run(issue).await;
            assert_eq!(outcome.unwrap(), IssueEmailTokenOutcome::Suppressed);
            assert!(!sql.iter().any(|sql| sql.contains(r#"INTO "email_token""#)));
        }
    }

    #[tokio::test]
    async fn issuing_reports_database_failures() {
        let script = reissuing(OffsetDateTime::UNIX_EPOCH);
        for (index, expected) in [
            ErrorType::Email,
            ErrorType::Email,
            ErrorType::Email,
            ErrorType::Email,
            ErrorType::Email,
            ErrorType::DatabaseQuery,
            ErrorType::DatabaseQuery,
            ErrorType::Email,
        ]
        .into_iter()
        .enumerate()
        {
            let (outcome, _) = script.failing_at(index).run(issue).await;
            assert_eq!(outcome.unwrap_err().error_type, expected, "{index}");
        }
    }

    async fn issue_grant(
        ctx: &ServiceContext<'_>,
        purpose: GrantTokenPurpose,
    ) -> Result<IssuedEmailToken> {
        let link = RedeemedLinkToken {
            user_id: 42,
            email: str!("user@example.com"),
            authority: std::marker::PhantomData,
        };
        EmailTokenService::issue_grant(ctx, &link, purpose, IP).await
    }

    #[tokio::test]
    async fn grant_replaces_earlier_grants_for_the_redeemed_user() {
        let script = Script::default()
            .affected(0)
            .affected(0)
            .affected(1)
            .rows([stored(OffsetDateTime::UNIX_EPOCH)]);
        for (purpose, name) in [
            (GrantTokenPurpose::ResetGrant, "'reset_grant'"),
            (GrantTokenPurpose::DeleteGrant, "'delete_grant'"),
        ] {
            let before = now();
            let (issued, sql) = script
                .run(async |ctx| issue_grant(ctx, purpose).await)
                .await;
            let issued = issued.unwrap();
            assert_eq!(issued.token.len(), TOKEN_LENGTH);
            assert!(issued.expires_at >= before + Duration::minutes(15));
            assert!(issued.expires_at <= now() + Duration::minutes(15));
            for (statement, condition) in [
                (&sql[0], r#""email_token"."expires_at" <= '"#),
                (&sql[1], r#""email_token"."consumed_at" IS NOT NULL"#),
                (&sql[2], r#""email_token"."consumed_at" IS NULL"#),
            ] {
                assert!(statement.starts_with(r#"DELETE FROM "email_token""#));
                assert!(statement.contains(condition), "{statement}");
                assert!(statement.contains(r#""email_token"."user_id" = 42"#));
                assert!(statement.contains(name), "{statement}");
            }
            assert!(sql[3].contains(name), "{}", sql[3]);
            assert!(sql[3].contains("'user@example.com'"));
            assert!(sql[3].contains(EmailTokenService::hash(&issued.token).as_str()));
            assert!(!sql[3].contains(&issued.token));

            script
                .assert_failures_surface(ErrorType::Email, async |ctx| {
                    issue_grant(ctx, purpose).await
                })
                .await;
        }
    }

    fn redemption() -> Script {
        Script::default()
            .affected(1)
            .rows([stored(OffsetDateTime::UNIX_EPOCH)])
    }

    /// Checks that only an unused token of `purpose` that expires after the moment of use is taken.
    fn assert_consumes_only_live_token(sql: &[String], token: &str, purpose: &str) {
        let hash = EmailTokenService::hash(token);
        let consumed_at = sql[0].split('\'').nth(1).unwrap();
        assert!(sql[0].starts_with(&format!(
            r#"UPDATE "email_token" SET "consumed_at" = '{consumed_at}' WHERE "#
        )));
        for condition in [
            format!(r#""email_token"."token_hash" = '{hash}'"#),
            format!(r#""email_token"."purpose" = '{purpose}'"#),
            str!(r#""email_token"."consumed_at" IS NULL"#),
            format!(r#""email_token"."expires_at" > '{consumed_at}'"#),
        ] {
            assert!(sql[0].contains(&condition), "{condition}");
        }
        assert!(sql[1].starts_with("SELECT "));
        assert!(sql[1].contains(&format!(r#""email_token"."token_hash" = '{hash}'"#)));
        assert!(sql[1].contains(&format!(r#""email_token"."purpose" = '{purpose}'"#)));
    }

    #[tokio::test]
    async fn link_token_is_consumed_only_for_its_own_purpose() {
        for (purpose, name) in [
            (LinkTokenPurpose::VerifyEmail, "verify_email"),
            (LinkTokenPurpose::ResetPassword, "reset_password"),
            (LinkTokenPurpose::DeleteConfirm, "delete_confirm"),
        ] {
            let (redeemed, sql) = redemption()
                .run(async |ctx| {
                    EmailTokenService::redeem_link(ctx, "link-token", purpose).await
                })
                .await;
            let redeemed = redeemed.unwrap();
            assert_eq!(redeemed.user_id, 42);
            assert_eq!(redeemed.email, "user@example.com");
            assert_consumes_only_live_token(&sql, "link-token", name);
        }
    }

    #[tokio::test]
    async fn grant_token_is_consumed_only_for_its_own_purpose() {
        for (purpose, name) in [
            (GrantTokenPurpose::ResetGrant, "reset_grant"),
            (GrantTokenPurpose::DeleteGrant, "delete_grant"),
        ] {
            let (redeemed, sql) = redemption()
                .run(async |ctx| {
                    EmailTokenService::redeem_grant(ctx, "grant-token", purpose).await
                })
                .await;
            let redeemed = redeemed.unwrap();
            assert_eq!(redeemed.user_id, 42);
            assert_eq!(redeemed.email, "user@example.com");
            assert_consumes_only_live_token(&sql, "grant-token", name);
        }
    }

    async fn redeem_link(ctx: &ServiceContext<'_>) -> Result<RedeemedLinkToken> {
        EmailTokenService::redeem_link(ctx, "token", LinkTokenPurpose::ResetPassword)
            .await
    }

    async fn redeem_code(ctx: &ServiceContext<'_>) -> Result<RedeemedOneTimeCode> {
        EmailTokenService::redeem_one_time_code(ctx, 42, " 123456\n").await
    }

    #[tokio::test]
    async fn one_time_code_is_consumed_only_for_the_user_signing_in() {
        let (redeemed, sql) = redemption().run(redeem_code).await;
        let redeemed = redeemed.unwrap();
        assert_eq!(redeemed.user_id, 42);
        assert_eq!(redeemed.email, "user@example.com");
        assert_consumes_only_live_token(&sql, "123456", "one_time_code");
        for statement in &sql {
            assert!(statement.contains(r#""email_token"."user_id" = 42"#));
        }

        let (redeemed, sql) = Script::default()
            .affected(0)
            .run(async |ctx| {
                EmailTokenService::redeem_one_time_code(ctx, 43, "123456").await
            })
            .await;
        assert_eq!(
            redeemed.unwrap_err().error_type,
            ErrorType::InvalidEmailToken
        );
        assert!(sql[0].contains(r#""email_token"."user_id" = 43"#));
    }

    #[tokio::test]
    async fn blank_one_time_code_is_refused_without_a_lookup() {
        for code in ["", " \t\n"] {
            let (redeemed, _) = Script::default()
                .run(async |ctx| {
                    EmailTokenService::redeem_one_time_code(ctx, 42, code).await
                })
                .await;
            assert_eq!(
                redeemed.unwrap_err().error_type,
                ErrorType::InvalidEmailToken
            );
        }
    }

    #[tokio::test]
    async fn token_that_matches_no_single_live_row_is_refused() {
        for script in [
            Script::default().affected(0),
            Script::default().affected(2),
            Script::default().affected(1).no_rows(),
        ] {
            let (link, _) = script.run(redeem_link).await;
            assert_eq!(link.unwrap_err().error_type, ErrorType::InvalidEmailToken);
            let (code, _) = script.run(redeem_code).await;
            assert_eq!(code.unwrap_err().error_type, ErrorType::InvalidEmailToken);
        }
    }

    #[tokio::test]
    async fn redemption_fails_closed_when_the_database_is_down() {
        redemption()
            .assert_failures_surface(ErrorType::InvalidEmailToken, redeem_link)
            .await;
        redemption()
            .assert_failures_surface(ErrorType::InvalidEmailToken, redeem_code)
            .await;
    }

    #[tokio::test]
    async fn revoking_deletes_every_unused_token_of_the_user() {
        let script = Script::default().affected(3);
        let revoke = async |ctx: &ServiceContext<'_>| {
            EmailTokenService::revoke_all_for_user(ctx, 42).await
        };
        let (revoked, sql) = script.run(revoke).await;
        revoked.unwrap();
        assert_eq!(
            sql[0],
            r#"DELETE FROM "email_token" WHERE "email_token"."user_id" = 42 AND "email_token"."consumed_at" IS NULL"#
        );
        script
            .assert_failures_surface(ErrorType::Email, revoke)
            .await;
    }
}
