use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub struct AuthenticationAttemptService;

impl AuthenticationAttemptService {
    pub async fn reserve(
        ctx: &ServiceContext<'_>,
        bucket_key: &str,
        max_attempts: i64,
        window_seconds: i64,
    ) -> Result<bool> {
        #[derive(Debug, FromQueryResult)]
        struct CounterRow {
            attempts: i64,
        }

        let transaction = ctx.transaction();
        transaction
            .execute_unprepared(
                "DELETE FROM authentication_attempt WHERE window_started_at < NOW() - INTERVAL '1 day'",
            )
            .await
            .or_raise(|| {
                Error::new(
                    "failed to prune expired authentication attempt counters",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let statement = Statement::from_sql_and_values(
            transaction.get_database_backend(),
            r#"
INSERT INTO authentication_attempt (bucket_key, window_started_at, attempts)
VALUES ($1, NOW(), 1)
ON CONFLICT (bucket_key)
DO UPDATE SET
    window_started_at = CASE
        WHEN authentication_attempt.window_started_at <= NOW() - ($2::bigint * INTERVAL '1 second')
            THEN NOW()
        ELSE authentication_attempt.window_started_at
    END,
    attempts = CASE
        WHEN authentication_attempt.window_started_at <= NOW() - ($2::bigint * INTERVAL '1 second')
            THEN 1
        ELSE LEAST(authentication_attempt.attempts + 1, $3::bigint + 1)
    END
RETURNING attempts
            "#,
            [
                Value::from(bucket_key.to_owned()),
                Value::from(window_seconds),
                Value::from(max_attempts),
            ],
        );
        let row = CounterRow::find_by_statement(statement)
            .one(transaction)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to update authentication attempt counter",
                    ErrorType::DatabaseQuery,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    "authentication attempt counter returned no value",
                    ErrorType::DatabaseQuery,
                )
            })?;

        Ok(row.attempts <= max_attempts)
    }

    pub async fn clear(ctx: &ServiceContext<'_>, bucket_keys: &[String]) -> Result<()> {
        if bucket_keys.is_empty() {
            return Ok(());
        }
        let transaction = ctx.transaction();
        for bucket_key in bucket_keys {
            let statement = Statement::from_sql_and_values(
                transaction.get_database_backend(),
                "DELETE FROM authentication_attempt WHERE bucket_key = $1",
                [Value::from(bucket_key.clone())],
            );
            transaction.execute_raw(statement).await.or_raise(|| {
                Error::new(
                    "failed to clear authentication attempt counters",
                    ErrorType::DatabaseQuery,
                )
            })?;
        }
        Ok(())
    }

    pub async fn release(ctx: &ServiceContext<'_>, bucket_key: &str) -> Result<()> {
        let transaction = ctx.transaction();
        let delete = Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "DELETE FROM authentication_attempt WHERE bucket_key = $1 AND attempts = 1",
            [Value::from(bucket_key.to_owned())],
        );
        transaction.execute_raw(delete).await.or_raise(|| {
            Error::new(
                "failed to release authentication attempt counter",
                ErrorType::DatabaseQuery,
            )
        })?;

        let decrement = Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "UPDATE authentication_attempt SET attempts = attempts - 1 WHERE bucket_key = $1 AND attempts > 1",
            [Value::from(bucket_key.to_owned())],
        );
        transaction.execute_raw(decrement).await.or_raise(|| {
            Error::new(
                "failed to release authentication attempt counter",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(())
    }

    pub fn login_ip_bucket(ip_address: &str) -> String {
        format!(
            "login:ip:{}",
            hex::encode(Sha256::digest(ip_address.as_bytes()))
        )
    }

    pub fn login_user_bucket(user_id: i64) -> String {
        format!("login:user:{user_id}")
    }

    pub fn email_issue_user_bucket(user_id: i64) -> String {
        format!("email_issue:user:{user_id}")
    }

    pub fn email_recovery_ip_bucket(ip_address: &str) -> String {
        format!(
            "email_recovery:ip:{}",
            hex::encode(Sha256::digest(ip_address.as_bytes()))
        )
    }

    pub fn login_user_ip_bucket(user_id: i64, ip_address: &str) -> String {
        format!(
            "login:user:{user_id}:ip:{}",
            hex::encode(Sha256::digest(ip_address.as_bytes()))
        )
    }

    pub fn mfa_user_bucket(user_id: i64) -> String {
        format!("mfa:user:{user_id}")
    }

    pub fn contact_request_user_bucket(user_id: i64) -> String {
        format!("contact_request:user:{user_id}")
    }

    pub fn contact_request_target_bucket(user_id: i64) -> String {
        format!("contact_request:target:{user_id}")
    }

    pub fn message_send_user_bucket(user_id: i64) -> String {
        format!("message_send:user:{user_id}")
    }

    pub fn message_send_target_bucket(user_id: i64) -> String {
        format!("message_send:target:{user_id}")
    }

    pub async fn is_saturated(
        ctx: &ServiceContext<'_>,
        bucket_key: &str,
        max_attempts: i64,
        window_seconds: i64,
    ) -> Result<bool> {
        #[derive(Debug, FromQueryResult)]
        struct CounterRow {
            attempts: i64,
            window_active: bool,
        }

        let statement = Statement::from_sql_and_values(
            ctx.transaction().get_database_backend(),
            r#"
SELECT attempts,
       window_started_at > NOW() - ($2::bigint * INTERVAL '1 second') AS window_active
FROM authentication_attempt
WHERE bucket_key = $1
            "#,
            [
                Value::from(bucket_key.to_owned()),
                Value::from(window_seconds),
            ],
        );
        let row = CounterRow::find_by_statement(statement)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to read authentication attempt counter",
                    ErrorType::DatabaseQuery,
                )
            })?;

        Ok(match row {
            Some(row) => row.window_active && row.attempts >= max_attempts,
            None => false,
        })
    }

    pub fn register_ip_bucket(ip_address: &str) -> String {
        format!(
            "register:ip:{}",
            hex::encode(Sha256::digest(ip_address.as_bytes()))
        )
    }

    pub fn register_global_bucket() -> String {
        str!("register:global")
    }

    pub fn register_challenge_ip_bucket(ip_address: &str) -> String {
        format!(
            "register:challenge:ip:{}",
            hex::encode(Sha256::digest(ip_address.as_bytes()))
        )
    }

    pub fn page_create_user_bucket(user_id: i64) -> String {
        format!("page_create:user:{user_id}")
    }

    pub fn page_create_site_bucket(site_id: i64) -> String {
        format!("page_create:site:{site_id}")
    }

    pub fn page_edit_user_bucket(user_id: i64) -> String {
        format!("page_edit:user:{user_id}")
    }
}

#[cfg(test)]
mod tests {
    use super::AuthenticationAttemptService;
    use std::collections::HashSet;

    #[test]
    fn ip_bucket_keys_hash_addresses_without_exposing_raw_ip() {
        type IpBucketBuilder = fn(&str) -> String;
        let ip_a = "203.0.113.10";
        let ip_b = "203.0.113.11";

        let builders: [(&str, IpBucketBuilder); 4] = [
            ("login:ip:", AuthenticationAttemptService::login_ip_bucket),
            (
                "email_recovery:ip:",
                AuthenticationAttemptService::email_recovery_ip_bucket,
            ),
            (
                "register:ip:",
                AuthenticationAttemptService::register_ip_bucket,
            ),
            (
                "register:challenge:ip:",
                AuthenticationAttemptService::register_challenge_ip_bucket,
            ),
        ];

        let mut seen = HashSet::new();
        for (prefix, builder) in builders {
            let key_a = builder(ip_a);
            let key_b = builder(ip_b);
            assert!(key_a.starts_with(prefix));
            assert!(!key_a.contains(ip_a));
            let digest = &key_a[prefix.len()..];
            assert_eq!(digest.len(), 64);
            assert!(digest.chars().all(|c| c.is_ascii_hexdigit()));
            assert_ne!(key_a, key_b);
            assert!(seen.insert(key_a));
        }

        let user_ip = AuthenticationAttemptService::login_user_ip_bucket(42, ip_a);
        assert!(user_ip.starts_with("login:user:42:ip:"));
        assert!(!user_ip.contains(ip_a));
        assert_eq!(user_ip["login:user:42:ip:".len()..].len(), 64);
        assert_ne!(
            user_ip,
            AuthenticationAttemptService::login_user_ip_bucket(43, ip_a)
        );
    }

    #[test]
    fn entity_and_global_bucket_keys_are_distinct_and_namespaced() {
        let keys = [
            AuthenticationAttemptService::login_user_bucket(7),
            AuthenticationAttemptService::email_issue_user_bucket(7),
            AuthenticationAttemptService::mfa_user_bucket(7),
            AuthenticationAttemptService::contact_request_user_bucket(7),
            AuthenticationAttemptService::contact_request_target_bucket(7),
            AuthenticationAttemptService::message_send_user_bucket(7),
            AuthenticationAttemptService::message_send_target_bucket(7),
            AuthenticationAttemptService::page_create_user_bucket(7),
            AuthenticationAttemptService::page_create_site_bucket(7),
            AuthenticationAttemptService::page_edit_user_bucket(7),
            AuthenticationAttemptService::register_global_bucket(),
        ];
        let unique: HashSet<&String> = keys.iter().collect();
        assert_eq!(unique.len(), keys.len());
        assert_eq!(
            AuthenticationAttemptService::register_global_bucket(),
            "register:global"
        );
        assert_eq!(
            AuthenticationAttemptService::page_create_site_bucket(99),
            "page_create:site:99"
        );
    }
}
