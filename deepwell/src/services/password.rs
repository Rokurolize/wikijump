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
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::task;
use tokio::time;

pub const DEFAULT_HIBP_RANGE_API_URL: &str = "https://api.pwnedpasswords.com/range/";
pub const DEFAULT_HIBP_TIMEOUT_MS: u64 = 3_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HibpEnforcementMode {
    #[default]
    Deny,
    Warn,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HibpConfig {
    pub enabled: bool,
    pub mode: HibpEnforcementMode,
    pub api_base_url: String,
    pub timeout_ms: u64,
    pub min_breach_count: u64,
    pub fail_open: bool,
}

impl Default for HibpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: HibpEnforcementMode::Deny,
            api_base_url: DEFAULT_HIBP_RANGE_API_URL.to_owned(),
            timeout_ms: DEFAULT_HIBP_TIMEOUT_MS,
            min_breach_count: 1,
            fail_open: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum HibpCheckOutcome {
    Clean,
    Breached { count: u64 },
    Skipped,
    Unavailable { reason: String },
}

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
    pub fn hibp_sha1_prefix_and_suffix(password: &str) -> (String, String) {
        let mut hasher = Sha1::new();
        hasher.update(password.as_bytes());
        let digest = hex::encode_upper(hasher.finalize());
        let (prefix, suffix) = digest.split_at(5);
        (prefix.to_owned(), suffix.to_owned())
    }

    pub fn parse_hibp_range_response(response_body: &str, suffix: &str) -> Option<u64> {
        let target = suffix.trim();
        if target.is_empty() {
            return None;
        }

        for line in response_body.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some((candidate_suffix, count_str)) = trimmed.split_once(':') else {
                continue;
            };
            if candidate_suffix.trim().eq_ignore_ascii_case(target)
                && let Ok(count) = count_str.trim().parse::<u64>()
            {
                return if count > 0 { Some(count) } else { None };
            }
        }

        None
    }

    pub fn evaluate_hibp_response(
        config: &HibpConfig,
        password: &str,
        range_body: &str,
    ) -> Result<HibpCheckOutcome> {
        if !config.enabled {
            return Ok(HibpCheckOutcome::Skipped);
        }

        let (_prefix, suffix) = Self::hibp_sha1_prefix_and_suffix(password);
        let Some(count) = Self::parse_hibp_range_response(range_body, &suffix) else {
            return Ok(HibpCheckOutcome::Clean);
        };

        if count < config.min_breach_count.max(1) {
            return Ok(HibpCheckOutcome::Clean);
        }

        match config.mode {
            HibpEnforcementMode::Deny => {
                bail!(Error::new(
                    format!(
                        "account password has appeared in {count} known data breaches"
                    ),
                    ErrorType::UserPasswordBreached {
                        breach_count: count,
                    },
                ));
            }
            HibpEnforcementMode::Warn => {
                warn!(
                    "account password matched HIBP breach corpus (count={count}); allowing in warn mode"
                );
                Ok(HibpCheckOutcome::Breached { count })
            }
        }
    }

    pub async fn check_hibp_breach(
        config: &HibpConfig,
        password: &str,
    ) -> Result<HibpCheckOutcome> {
        if !config.enabled || std::env::var_os("OFFLINE_LOCK").is_some() {
            return Ok(HibpCheckOutcome::Skipped);
        }

        let (prefix, _suffix) = Self::hibp_sha1_prefix_and_suffix(password);
        let base = config.api_base_url.trim_end_matches('/');
        let url = format!("{base}/{prefix}");
        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(config.timeout_ms.max(100)))
            .user_agent("Wikijump-Deepwell-HIBP-Check")
            .build()
            .map_err(|err| {
                Error::new(
                    format!("failed to build HIBP client: {err}"),
                    ErrorType::User,
                )
            })?;

        let response = match client
            .get(&url)
            .header("Add-Padding", "true")
            .send()
            .await
            .and_then(|resp| resp.error_for_status())
        {
            Ok(resp) => match resp.text().await {
                Ok(body) => body,
                Err(err) if config.fail_open => {
                    warn!("HIBP response body read failed (fail-open): {err}");
                    return Ok(HibpCheckOutcome::Unavailable {
                        reason: err.to_string(),
                    });
                }
                Err(err) => {
                    bail!(Error::new(
                        format!("HIBP response body read failed: {err}"),
                        ErrorType::User,
                    ));
                }
            },
            Err(err) if config.fail_open => {
                warn!("HIBP range lookup failed (fail-open): {err}");
                return Ok(HibpCheckOutcome::Unavailable {
                    reason: err.to_string(),
                });
            }
            Err(err) => {
                bail!(Error::new(
                    format!("HIBP range lookup failed: {err}"),
                    ErrorType::User,
                ));
            }
        };

        Self::evaluate_hibp_response(config, password, &response)
    }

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
        Self::check_hibp_breach(&config.hibp, password).await?;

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
    use crate::services::user::test_support::Script;
    use argon2::Params;
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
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

    #[test]
    fn hibp_sha1_k_anonymity_splits_prefix_and_suffix() {
        let (prefix, suffix) = PasswordService::hibp_sha1_prefix_and_suffix("password");
        assert_eq!(prefix, "5BAA6");
        assert_eq!(suffix, "1E4C9B93F3F0682250B6CF8331B7EE68FD8");
        assert_eq!(prefix.len(), 5);
        assert_eq!(suffix.len(), 35);
    }

    #[test]
    fn hibp_range_parser_handles_matches_padding_and_missing_entries() {
        let (_prefix, suffix) =
            PasswordService::hibp_sha1_prefix_and_suffix("correct-horse-hibp-test");
        let body = format!(
            "00000000000000000000000000000000000:0\r\n{}:1337\r\nAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA:4\n",
            suffix.to_lowercase()
        );
        assert_eq!(
            PasswordService::parse_hibp_range_response(&body, &suffix),
            Some(1337)
        );

        let padded_only = format!("{suffix}:0\n");
        assert_eq!(
            PasswordService::parse_hibp_range_response(&padded_only, &suffix),
            None
        );
    }

    #[test]
    fn hibp_evaluate_response_enforces_deny_and_warn_modes() {
        let candidate = "uncommon-breached-passphrase-2026";
        let (_prefix, suffix) = PasswordService::hibp_sha1_prefix_and_suffix(candidate);
        let body = format!("{suffix}:25\n");

        let deny_cfg = HibpConfig {
            enabled: true,
            mode: HibpEnforcementMode::Deny,
            min_breach_count: 1,
            ..HibpConfig::default()
        };
        let err = PasswordService::evaluate_hibp_response(&deny_cfg, candidate, &body)
            .unwrap_err();
        assert!(matches!(
            err.error_type,
            ErrorType::UserPasswordBreached { breach_count: 25 }
        ));

        let warn_cfg = HibpConfig {
            mode: HibpEnforcementMode::Warn,
            ..deny_cfg.clone()
        };
        log::set_max_level(log::LevelFilter::Trace);
        let outcome =
            PasswordService::evaluate_hibp_response(&warn_cfg, candidate, &body).unwrap();
        assert_eq!(outcome, HibpCheckOutcome::Breached { count: 25 });

        let high_threshold = HibpConfig {
            min_breach_count: 50,
            ..deny_cfg
        };
        let outcome =
            PasswordService::evaluate_hibp_response(&high_threshold, candidate, &body)
                .unwrap();
        assert_eq!(outcome, HibpCheckOutcome::Clean);
    }

    #[test]
    fn hibp_range_parser_skips_lines_without_a_usable_count() {
        let body = "\r\n  \r\nno separator\r\nABC:many\r\nabc: 7 \r\nABC:9\r\n";
        for (suffix, expected) in [(" ABC ", Some(7)), ("DEF", None), ("  ", None)] {
            assert_eq!(
                PasswordService::parse_hibp_range_response(body, suffix),
                expected,
                "{suffix}"
            );
        }
    }

    #[test]
    fn hibp_response_is_judged_by_config_presence_and_exact_threshold() {
        let candidate = "uncommon-breached-passphrase-2026";
        let (_prefix, suffix) = PasswordService::hibp_sha1_prefix_and_suffix(candidate);
        let breached = format!("{suffix}:25\n");
        let config = |enabled, min_breach_count| HibpConfig {
            enabled,
            min_breach_count,
            ..HibpConfig::default()
        };
        for (config, body, expected) in [
            (
                config(false, 1),
                breached.as_str(),
                HibpCheckOutcome::Skipped,
            ),
            (config(true, 1), "ABC:25\n", HibpCheckOutcome::Clean),
            (config(true, 26), breached.as_str(), HibpCheckOutcome::Clean),
        ] {
            assert_eq!(
                PasswordService::evaluate_hibp_response(&config, candidate, body)
                    .unwrap(),
                expected
            );
        }

        let error = PasswordService::evaluate_hibp_response(
            &config(true, 25),
            candidate,
            &breached,
        )
        .unwrap_err();
        assert_eq!(
            error.error_type,
            ErrorType::UserPasswordBreached { breach_count: 25 }
        );
    }

    /// Answers one HTTP request with `response`, and returns the server's address and the request it got.
    async fn serve_once(response: String) -> (String, task::JoinHandle<String>) {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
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

    #[tokio::test]
    async fn breached_account_password_is_refused_and_only_its_hash_prefix_is_sent() {
        let password = "correct-horse-hibp-test";
        let (prefix, suffix) = PasswordService::hibp_sha1_prefix_and_suffix(password);
        let body = format!("{suffix}:3");
        let (url, server) = serve_once(format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}",
            body.len(),
        ))
        .await;
        let mut config = Config::integration_testing();
        config.hibp = HibpConfig {
            enabled: true,
            api_base_url: format!("{url}/range/"),
            ..HibpConfig::default()
        };

        let error = PasswordService::new_account_hash_with_config(&config, password)
            .await
            .unwrap_err();
        assert_eq!(
            error.error_type,
            ErrorType::UserPasswordBreached { breach_count: 3 }
        );
        let request = server.await.unwrap();
        assert!(request.starts_with(&format!("GET /range/{prefix} HTTP/1.1\r\n")));
        assert!(request.to_lowercase().contains("\r\nadd-padding: true\r\n"));
        assert!(!request.contains(&suffix));
        assert!(!request.contains(password));
    }

    #[tokio::test]
    async fn hibp_outage_lets_the_password_pass_only_when_failing_open() {
        for (response, message) in [
            (
                "HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\n\r\n",
                "HIBP range lookup failed",
            ),
            (
                "HTTP/1.1 200 OK\r\ncontent-length: 100\r\nconnection: close\r\n\r\ncut",
                "HIBP response body read failed",
            ),
        ] {
            let (url, server) = serve_once(response.to_owned()).await;
            let open = HibpConfig {
                enabled: true,
                api_base_url: url,
                ..HibpConfig::default()
            };
            let outcome = PasswordService::check_hibp_breach(&open, "password")
                .await
                .unwrap();
            assert!(matches!(outcome, HibpCheckOutcome::Unavailable { .. }));
            server.await.unwrap();

            let (url, server) = serve_once(response.to_owned()).await;
            let closed = HibpConfig {
                api_base_url: url,
                fail_open: false,
                ..open
            };
            let error = PasswordService::check_hibp_breach(&closed, "password")
                .await
                .unwrap_err();
            assert_eq!(error.error_type, ErrorType::User);
            assert!(error.message.starts_with(message), "{}", error.message);
            server.await.unwrap();
        }
    }

    #[test]
    fn blank_password_is_never_blacklisted() {
        let extra = HashSet::from([String::new(), str!("site-word")]);
        assert!(!PasswordService::is_blacklisted_password("  ", &extra));
        assert!(PasswordService::is_blacklisted_password(
            " Site-Word ",
            &extra
        ));
    }

    /// Hashes with the cheapest parameters, which verification reads back from the hash.
    fn cheap_hash(password: &str) -> String {
        Argon2::from(Params::new(8, 1, 1, None).unwrap())
            .hash_password(password.as_bytes())
            .unwrap()
            .to_string()
    }

    #[tokio::test]
    async fn verification_reports_every_refusal_as_invalid_authentication() {
        let hash = cheap_hash("right");
        Script::default()
            .run(async |ctx| {
                PasswordService::verify(ctx, "right", &hash).await.unwrap();
                PasswordService::verify_no_sleep(ctx, "right", &hash)
                    .await
                    .unwrap();
                for (password, hash) in [
                    ("wrong", hash.as_str()),
                    ("right", "not phc"),
                    ("right", "!"),
                ] {
                    for result in [
                        PasswordService::verify(ctx, password, hash).await,
                        PasswordService::verify_no_sleep(ctx, password, hash).await,
                    ] {
                        assert_eq!(
                            result.unwrap_err().error_type,
                            ErrorType::InvalidAuthentication,
                            "{password}"
                        );
                    }
                }
            })
            .await;
    }

    #[tokio::test]
    async fn only_verify_delays_a_refusal() {
        let hash = cheap_hash("right");
        let start = Instant::now();
        let (result, _) = Script::default()
            .configure(|server| {
                server.config.authentication_fail_delay = Duration::from_millis(100);
            })
            .run(async |ctx| PasswordService::verify(ctx, "wrong", &hash).await)
            .await;
        assert!(result.is_err());
        assert!(start.elapsed() >= Duration::from_millis(100));

        let (result, _) = Script::default()
            .configure(|server| {
                server.config.authentication_fail_delay = Duration::from_secs(3600);
            })
            .run(async |ctx| {
                let refusal = PasswordService::verify_no_sleep(ctx, "wrong", &hash);
                time::timeout(Duration::from_secs(60), refusal).await
            })
            .await;
        assert!(result.expect("refused without the delay").is_err());
    }

    #[tokio::test]
    async fn interrupted_hashing_task_is_a_cryptography_error() {
        let task = tokio::spawn(std::future::pending::<()>());
        task.abort();
        let error = join_error(task.await.unwrap_err());
        assert!(matches!(error.error_type, ErrorType::Cryptography(_)));
        assert!(
            error
                .message
                .starts_with("failed to run the password operation: ")
        );
    }
}
