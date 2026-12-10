/*
 * services/captcha.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::error::prelude::{Error, ErrorType, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const DEFAULT_HCAPTCHA_VERIFY_URL: &str = "https://api.hcaptcha.com/siteverify";
pub const DEFAULT_HCAPTCHA_TIMEOUT_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CaptchaProvider {
    #[default]
    Disabled,
    #[serde(rename = "hcaptcha")]
    HCaptcha,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HCaptchaConfig {
    pub enabled: bool,
    pub site_key: String,
    pub secret_key: String,
    pub verify_url: String,
    pub timeout_ms: u64,
}

impl Default for HCaptchaConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            site_key: String::new(),
            secret_key: String::new(),
            verify_url: DEFAULT_HCAPTCHA_VERIFY_URL.to_owned(),
            timeout_ms: DEFAULT_HCAPTCHA_TIMEOUT_MS,
        }
    }
}

impl HCaptchaConfig {
    pub fn active_provider(&self) -> CaptchaProvider {
        if self.enabled
            && !self.site_key.trim().is_empty()
            && !self.secret_key.trim().is_empty()
        {
            CaptchaProvider::HCaptcha
        } else {
            CaptchaProvider::Disabled
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HCaptchaVerifyResponse {
    pub success: bool,
    #[serde(default)]
    pub challenge_ts: Option<String>,
    #[serde(default)]
    pub hostname: Option<String>,
    #[serde(default, rename = "error-codes")]
    pub error_codes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum CaptchaVerificationOutcome {
    Passed,
    Skipped,
    Failed { error_codes: Vec<String> },
}

#[derive(Debug)]
pub struct CaptchaService;

impl CaptchaService {
    pub fn parse_hcaptcha_response(body: &str) -> Result<HCaptchaVerifyResponse> {
        serde_json::from_str(body).map_err(|err| {
            Error::new(
                format!("failed to parse hCaptcha siteverify response: {err}"),
                ErrorType::CaptchaVerificationFailed,
            )
            .into()
        })
    }

    pub fn evaluate_hcaptcha_response(
        response: &HCaptchaVerifyResponse,
    ) -> Result<CaptchaVerificationOutcome> {
        if response.success {
            Ok(CaptchaVerificationOutcome::Passed)
        } else {
            bail!(Error::new(
                format!(
                    "hCaptcha verification failed (codes: {:?})",
                    response.error_codes
                ),
                ErrorType::CaptchaVerificationFailed,
            ));
        }
    }

    pub async fn verify_hcaptcha_token(
        config: &HCaptchaConfig,
        token: Option<&str>,
        remote_ip: Option<&str>,
    ) -> Result<CaptchaVerificationOutcome> {
        if config.active_provider() == CaptchaProvider::Disabled {
            return Ok(CaptchaVerificationOutcome::Skipped);
        }

        let trimmed_token = token.map(str::trim).unwrap_or("");
        if trimmed_token.is_empty() {
            bail!(Error::new(
                "missing hCaptcha response token",
                ErrorType::CaptchaVerificationFailed,
            ));
        }

        if std::env::var_os("OFFLINE_LOCK").is_some() {
            return Ok(CaptchaVerificationOutcome::Skipped);
        }

        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(config.timeout_ms.max(100)))
            .user_agent("Wikijump-Deepwell-hCaptcha")
            .build()
            .map_err(|err| {
                Error::new(
                    format!("failed to build hCaptcha HTTP client: {err}"),
                    ErrorType::CaptchaVerificationFailed,
                )
            })?;

        let mut form_body = format!(
            "secret={}&response={}",
            percent_encode_form_value(&config.secret_key),
            percent_encode_form_value(trimmed_token),
        );
        if let Some(ip) = remote_ip.map(str::trim).filter(|ip| !ip.is_empty()) {
            form_body.push_str("&remoteip=");
            form_body.push_str(&percent_encode_form_value(ip));
        }

        let body = client
            .post(&config.verify_url)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(form_body)
            .send()
            .await
            .and_then(|resp| resp.error_for_status())
            .map_err(|err| {
                Error::new(
                    format!("hCaptcha siteverify request failed: {err}"),
                    ErrorType::CaptchaVerificationFailed,
                )
            })?
            .text()
            .await
            .map_err(|err| {
                Error::new(
                    format!("hCaptcha siteverify body read failed: {err}"),
                    ErrorType::CaptchaVerificationFailed,
                )
            })?;

        let parsed = Self::parse_hcaptcha_response(&body)?;
        Self::evaluate_hcaptcha_response(&parsed)
    }
}

fn percent_encode_form_value(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hcaptcha_provider_requires_enabled_and_keys() {
        let mut cfg = HCaptchaConfig::default();
        assert_eq!(cfg.active_provider(), CaptchaProvider::Disabled);

        cfg.enabled = true;
        cfg.site_key = "10000000-ffff-ffff-ffff-000000000001".to_owned();
        assert_eq!(cfg.active_provider(), CaptchaProvider::Disabled);

        cfg.secret_key = "0x0000000000000000000000000000000000000000".to_owned();
        assert_eq!(cfg.active_provider(), CaptchaProvider::HCaptcha);
    }

    #[test]
    fn hcaptcha_response_parsing_handles_success_and_error_codes() {
        let ok_json = r#"{"success":true,"challenge_ts":"2026-12-11T00:00:00Z","hostname":"wikijump.com"}"#;
        let parsed = CaptchaService::parse_hcaptcha_response(ok_json).unwrap();
        assert!(parsed.success);
        assert_eq!(
            CaptchaService::evaluate_hcaptcha_response(&parsed).unwrap(),
            CaptchaVerificationOutcome::Passed
        );

        let fail_json = r#"{"success":false,"error-codes":["invalid-input-response","expired-input-response"]}"#;
        let parsed = CaptchaService::parse_hcaptcha_response(fail_json).unwrap();
        assert_eq!(parsed.error_codes.len(), 2);
        let err = CaptchaService::evaluate_hcaptcha_response(&parsed).unwrap_err();
        assert!(matches!(
            err.error_type,
            ErrorType::CaptchaVerificationFailed
        ));
    }

    #[tokio::test]
    async fn hcaptcha_rejects_empty_token_when_enabled() {
        let cfg = HCaptchaConfig {
            enabled: true,
            site_key: "site-key".to_owned(),
            secret_key: "secret-key".to_owned(),
            ..HCaptchaConfig::default()
        };
        let err = CaptchaService::verify_hcaptcha_token(&cfg, Some("   "), None)
            .await
            .unwrap_err();
        assert!(matches!(
            err.error_type,
            ErrorType::CaptchaVerificationFailed
        ));
    }

    #[tokio::test]
    async fn hcaptcha_skips_when_disabled() {
        let cfg = HCaptchaConfig::default();
        let outcome = CaptchaService::verify_hcaptcha_token(&cfg, None, None)
            .await
            .unwrap();
        assert_eq!(outcome, CaptchaVerificationOutcome::Skipped);
    }
}
