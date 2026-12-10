/*
 * services/password.rs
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

use crate::config::Config;
use crate::error::prelude::{Error, ErrorType, Result};
use crate::services::ServiceContext;
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use std::collections::HashSet;
use std::sync::OnceLock;
use tokio::task;
use tokio::time;

#[derive(Debug)]
pub struct PasswordService;

pub const ACCOUNT_PASSWORD_MIN_CODE_POINTS: usize = 15;

const BUILTIN_COMMON_PASSWORDS_RAW: &str = include_str!("common_passwords.txt");

fn builtin_common_passwords() -> &'static HashSet<&'static str> {
    static COMMON_PASSWORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    COMMON_PASSWORDS.get_or_init(|| {
        BUILTIN_COMMON_PASSWORDS_RAW
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect()
    })
}

impl PasswordService {
    pub fn is_common_password(password: &str) -> bool {
        let normalized = password.trim().to_lowercase();
        !normalized.is_empty() && builtin_common_passwords().contains(normalized.as_str())
    }

    pub fn is_blacklisted_password(
        password: &str,
        extra_blacklist: &HashSet<String>,
    ) -> bool {
        let normalized = password.trim().to_lowercase();
        if normalized.is_empty() {
            return false;
        }

        builtin_common_passwords().contains(normalized.as_str())
            || extra_blacklist.contains(normalized.as_str())
    }

    pub fn validate_account_password(password: &str) -> Result<()> {
        Self::validate_account_password_with_blacklist(password, None)
    }

    pub fn validate_account_password_with_config(
        config: &Config,
        password: &str,
    ) -> Result<()> {
        Self::validate_account_password_with_blacklist(
            password,
            Some(&config.password_blacklist),
        )
    }

    fn validate_account_password_with_blacklist(
        password: &str,
        extra_blacklist: Option<&HashSet<String>>,
    ) -> Result<()> {
        let length = password.chars().count();
        if length < ACCOUNT_PASSWORD_MIN_CODE_POINTS {
            bail!(Error::new(
                "account password is too short",
                ErrorType::UserPasswordTooShort {
                    length,
                    minimum: ACCOUNT_PASSWORD_MIN_CODE_POINTS,
                },
            ));
        }

        let is_blacklisted = match extra_blacklist {
            Some(extra) => Self::is_blacklisted_password(password, extra),
            None => Self::is_common_password(password),
        };
        if is_blacklisted {
            bail!(Error::new(
                "account password is too common",
                ErrorType::UserPasswordTooCommon,
            ));
        }

        Ok(())
    }

    pub async fn new_account_hash(password: &str) -> Result<String> {
        Self::validate_account_password(password)?;

        // Argon2 is deliberately expensive, so it runs on a blocking
        // thread rather than on a runtime worker.
        Self::new_hash_async(password.to_owned()).await
    }

    pub async fn new_account_hash_with_config(
        config: &Config,
        password: &str,
    ) -> Result<String> {
        Self::validate_account_password_with_config(config, password)?;

        // Argon2 is deliberately expensive, so it runs on a blocking
        // thread rather than on a runtime worker.
        Self::new_hash_async(password.to_owned()).await
    }

    pub fn new_hash(password: &str) -> Result<String> {
        let argon2 = Argon2::default();
        let hash = argon2
            .hash_password(password.as_bytes())
            .map_err(convert_argon_error)?
            .to_string();

        Ok(hash)
    }

    pub async fn new_hash_async(password: String) -> Result<String> {
        task::spawn_blocking(move || Self::new_hash(&password))
            .await
            .map_err(join_error)?
    }

    pub async fn verify(
        ctx: &ServiceContext<'_>,
        password: &str,
        hash: &str,
    ) -> Result<()> {
        Self::verify_impl(ctx, password, hash, true).await
    }

    pub async fn verify_no_sleep(
        ctx: &ServiceContext<'_>,
        password: &str,
        hash: &str,
    ) -> Result<()> {
        Self::verify_impl(ctx, password, hash, false).await
    }

    pub async fn matches_stored_hash(password: &str, hash: &str) -> Result<bool> {
        let password = password.to_owned();
        let hash = hash.to_owned();
        task::spawn_blocking(move || match Self::verify_internal(&password, &hash) {
            Ok(()) => Ok(true),
            Err(error) if error.error_type == ErrorType::InvalidAuthentication => {
                Ok(false)
            }
            Err(error) => Err(error),
        })
        .await
        .map_err(join_error)?
    }

    async fn verify_impl(
        ctx: &ServiceContext<'_>,
        password: &str,
        hash: &str,
        sleep: bool,
    ) -> Result<()> {
        info!("Attempting to verify password");

        // Argon2 is deliberately expensive, so it runs on a blocking
        // thread rather than on a runtime worker.
        let password = password.to_owned();
        let hash = hash.to_owned();
        let result =
            task::spawn_blocking(move || Self::verify_internal(&password, &hash))
                .await
                .map_err(join_error)?;

        match result {
            Ok(()) => Ok(()),
            Err(error) => {
                match error.error_type {
                    ErrorType::InvalidAuthentication => {
                        warn!("Invalid password entered, verification failed\n{error}");
                    }

                    _ => {
                        error!("Unexpected error while verifying password:\n{error}");
                    }
                }

                if sleep {
                    Self::failure_sleep(ctx.config()).await;
                }

                bail!(Error::new(
                    "failed to verify password",
                    ErrorType::InvalidAuthentication,
                ))
            }
        }
    }

    fn verify_internal(password: &str, hash: &str) -> Result<()> {
        let argon2 = Argon2::default();
        argon2
            .verify_password(password.as_bytes(), hash)
            .map_err(convert_verify_error)?;

        Ok(())
    }

    pub async fn failure_sleep(config: &Config) {
        time::sleep(config.authentication_fail_delay).await;
    }
}

fn join_error(error: task::JoinError) -> Error {
    Error::new(
        format!("failed to run the password operation: {error}"),
        ErrorType::Cryptography(str!(error)),
    )
}

fn convert_argon_error(error: argon2::password_hash::Error) -> Error {
    Error::new(
        "failed to hash password",
        ErrorType::Cryptography(str!(error)),
    )
}

fn convert_verify_error(error: argon2::password_hash::Error) -> Error {
    match error {
        argon2::password_hash::Error::PasswordInvalid => Error::new(
            "password does not match the stored hash",
            ErrorType::InvalidAuthentication,
        ),
        _ => convert_argon_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn password_hashes_verify_original_password_and_reject_wrong_password() {
        let password = Uuid::new_v4().to_string();
        let wrong_password = Uuid::new_v4().to_string();
        let hash = PasswordService::new_hash(&password).unwrap();

        PasswordService::verify_internal(&password, &hash).unwrap();
        assert!(PasswordService::verify_internal(&wrong_password, &hash).is_err());
        assert!(PasswordService::verify_internal(&password, "not phc").is_err());
    }

    #[test]
    fn password_verification_distinguishes_mismatch_from_verifier_failure() {
        let password = Uuid::new_v4().to_string();
        let wrong_password = Uuid::new_v4().to_string();
        let hash = PasswordService::new_hash(&password).unwrap();

        let mismatch =
            PasswordService::verify_internal(&wrong_password, &hash).unwrap_err();
        assert!(
            matches!(mismatch.error_type, ErrorType::InvalidAuthentication),
            "wrong password must classify as InvalidAuthentication, got {:?}",
            mismatch.error_type,
        );

        let malformed =
            PasswordService::verify_internal(&password, "not phc").unwrap_err();
        assert!(
            matches!(malformed.error_type, ErrorType::Cryptography(_)),
            "malformed hash must classify as Cryptography, got {:?}",
            malformed.error_type,
        );
    }

    #[tokio::test]
    async fn account_password_hash_requires_fifteen_unicode_code_points() {
        for (password, expected_length) in
            [("", 0), (" ", 1), ("a", 1), ("fourteen-chars", 14)]
        {
            let error = PasswordService::new_account_hash(password)
                .await
                .unwrap_err();
            assert!(matches!(
                error.error_type,
                ErrorType::UserPasswordTooShort { length, minimum }
                    if length == expected_length && minimum == ACCOUNT_PASSWORD_MIN_CODE_POINTS,
            ));
        }

        let password = "ééééééééééééééé";
        let hash = PasswordService::new_account_hash(password).await.unwrap();
        PasswordService::verify_internal(password, &hash).unwrap();
    }

    #[tokio::test]
    async fn stored_hash_match_distinguishes_match_mismatch_and_hash_failure() {
        let password = Uuid::new_v4().to_string();
        let wrong_password = Uuid::new_v4().to_string();
        let hash = PasswordService::new_hash(&password).unwrap();

        assert!(
            PasswordService::matches_stored_hash(&password, &hash)
                .await
                .unwrap()
        );
        assert!(
            !PasswordService::matches_stored_hash(&wrong_password, &hash)
                .await
                .unwrap()
        );
        assert!(
            PasswordService::matches_stored_hash(&password, "not phc")
                .await
                .is_err()
        );
    }

    #[test]
    fn generic_hash_still_supports_legacy_short_secrets() {
        let hash = PasswordService::new_hash("a").unwrap();
        PasswordService::verify_internal("a", &hash).unwrap();
    }

    #[test]
    fn common_password_blacklist_catches_builtin_entries_case_insensitively() {
        for candidate in [
            "password",
            "letmein",
            "PASSWORD",
            "Password1234567",
            "  QWERTYUIOPASDFG  ",
            "CorrectHorseBatteryStaple",
        ] {
            assert!(
                PasswordService::is_common_password(candidate),
                "expected '{candidate}' to be recognized as a common password",
            );
        }

        // Short common passwords still surface the length error first.
        let short_error =
            PasswordService::validate_account_password("letmein").unwrap_err();
        assert!(matches!(
            short_error.error_type,
            ErrorType::UserPasswordTooShort {
                length: 7,
                minimum: ACCOUNT_PASSWORD_MIN_CODE_POINTS,
            }
        ));

        // Long common passwords are rejected with UserPasswordTooCommon.
        for candidate in [
            "password1234567",
            "Password1234567",
            "  QWERTYUIOPASDFG  ",
            "CorrectHorseBatteryStaple",
        ] {
            let error =
                PasswordService::validate_account_password(candidate).unwrap_err();
            assert!(
                matches!(error.error_type, ErrorType::UserPasswordTooCommon),
                "expected UserPasswordTooCommon for '{candidate}', got {:?}",
                error.error_type,
            );
        }
    }

    #[tokio::test]
    async fn configured_password_blacklist_rejects_custom_entries_and_allows_unlisted() {
        let mut config = Config::integration_testing();
        let blocked = format!("site-blocked-{}", Uuid::new_v4());
        config.password_blacklist.insert(blocked.to_lowercase());

        let upper_blocked = blocked.to_uppercase();
        let error =
            PasswordService::new_account_hash_with_config(&config, &upper_blocked)
                .await
                .unwrap_err();
        assert!(
            matches!(error.error_type, ErrorType::UserPasswordTooCommon),
            "expected UserPasswordTooCommon for configured blacklist entry, got {:?}",
            error.error_type,
        );

        let strong_password = Uuid::new_v4().to_string();
        let hash =
            PasswordService::new_account_hash_with_config(&config, &strong_password)
                .await
                .unwrap();
        PasswordService::verify_internal(&strong_password, &hash).unwrap();
    }
}
