/*
 * services/platform_settings.rs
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

use rand::distr::{Alphanumeric, SampleString};
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, EntityTrait, FromQueryResult, QueryOrder, Set,
    Statement, Value,
};
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::hash::{k12_hash, text_hash_to_hex};
use crate::models::platform_setting::{self, Entity as PlatformSetting};
use crate::models::registration_passcode::{self, Entity as RegistrationPasscode};
use crate::services::audit::AuditEvent;
use crate::services::{AuditService, ServiceContext};
use crate::utils::{assert_is_csprng, now};

const ALLOW_REGISTRATION_KEY: &str = "allow_registration";
const REGISTRATION_CHALLENGE_REQUIRED_KEY: &str = "registration_challenge_required";
const ALLOW_WIKIDOT_DB_IMPORT_KEY: &str = "allow_wikidot_db_import";
const ALLOW_WIKIDOT_LIVE_IMPORT_KEY: &str = "allow_wikidot_live_import";
const WIKIDOT_LIVE_IMPORT_CUTOFF_KEY: &str = "wikidot_live_import_cutoff";
const DEFAULT_REGISTRATION_CHALLENGE_REQUIRED: bool = true;
const DEFAULT_ALLOW_WIKIDOT_DB_IMPORT: bool = true;
const DEFAULT_ALLOW_WIKIDOT_LIVE_IMPORT: bool = false;
const DEFAULT_PASSCODE_TTL_SECONDS: i64 = 86_400;
const GENERATED_PASSCODE_LENGTH: usize = 16;
const MAX_PASSCODE_LENGTH: usize = 128;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistrationMode {
    Open,
    Passcode,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformSettingsSnapshot {
    pub allow_registration_config: bool,
    pub allow_registration_override: Option<bool>,
    pub effective_allow_registration: bool,
    pub registration_mode: RegistrationMode,
    pub active_passcode_count: i64,
    pub registration_challenge_required_override: Option<bool>,
    pub effective_registration_challenge_required: bool,
    pub allow_wikidot_db_import_override: Option<bool>,
    pub effective_allow_wikidot_db_import: bool,
    pub allow_wikidot_live_import_override: Option<bool>,
    pub effective_allow_wikidot_live_import: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub wikidot_live_import_cutoff: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistrationPasscodeSummary {
    pub passcode_id: i64,
    pub label: Option<String>,
    pub issuer_user_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    pub max_uses: Option<i32>,
    pub use_count: i32,
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<OffsetDateTime>,
    pub revoked_by: Option<i64>,
    pub is_active: bool,
}

#[derive(Debug, Clone)]
pub struct IssueRegistrationPasscode {
    pub issuer_user_id: i64,
    pub label: Option<String>,
    pub expires_in_seconds: Option<i64>,
    pub max_uses: Option<i32>,
    pub passcode: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Clone, Serialize)]
pub struct IssuedRegistrationPasscode {
    pub passcode_id: i64,
    pub passcode: String,
    pub label: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    pub max_uses: Option<i32>,
}

impl std::fmt::Debug for IssuedRegistrationPasscode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedRegistrationPasscode")
            .field("passcode_id", &self.passcode_id)
            .field("passcode", &"<redacted>")
            .field("label", &self.label)
            .field("created_at", &self.created_at)
            .field("expires_at", &self.expires_at)
            .field("max_uses", &self.max_uses)
            .finish()
    }
}

#[derive(Debug)]
pub struct PlatformSettingsService;

impl PlatformSettingsService {
    fn hash_passcode(passcode: &str) -> String {
        let prefixed = format!("registration_passcode:{passcode}");
        text_hash_to_hex(&k12_hash(prefixed.as_bytes())).to_string()
    }

    pub async fn get_allow_registration_override(
        ctx: &ServiceContext<'_>,
    ) -> Result<Option<bool>> {
        let row = PlatformSetting::find_by_id(ALLOW_REGISTRATION_KEY)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query platform setting allow_registration",
                    ErrorType::DatabaseQuery,
                )
            })?;

        match row {
            None => Ok(None),
            Some(model) => model.value.as_bool().map(Some).ok_or_else(|| {
                Error::new(
                    "platform setting allow_registration has non-boolean value",
                    ErrorType::DatabaseQuery,
                )
                .into()
            }),
        }
    }

    pub async fn effective_allow_registration(ctx: &ServiceContext<'_>) -> Result<bool> {
        let override_val = Self::get_allow_registration_override(ctx).await?;
        Ok(override_val.unwrap_or(ctx.config().allow_registration))
    }

    pub async fn get_registration_challenge_required_override(
        ctx: &ServiceContext<'_>,
    ) -> Result<Option<bool>> {
        let row = PlatformSetting::find_by_id(REGISTRATION_CHALLENGE_REQUIRED_KEY)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query platform setting registration_challenge_required",
                    ErrorType::DatabaseQuery,
                )
            })?;

        match row {
            None => Ok(None),
            Some(model) => model.value.as_bool().map(Some).ok_or_else(|| {
                Error::new(
                    "platform setting registration_challenge_required has non-boolean value",
                    ErrorType::DatabaseQuery,
                )
                .into()
            }),
        }
    }

    pub async fn effective_registration_challenge_required(
        ctx: &ServiceContext<'_>,
    ) -> Result<bool> {
        let override_val =
            Self::get_registration_challenge_required_override(ctx).await?;
        Ok(override_val.unwrap_or(DEFAULT_REGISTRATION_CHALLENGE_REQUIRED))
    }

    async fn get_bool_setting(
        ctx: &ServiceContext<'_>,
        key: &'static str,
    ) -> Result<Option<bool>> {
        let row = PlatformSetting::find_by_id(key)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to query platform setting {key}"),
                    ErrorType::DatabaseQuery,
                )
            })?;

        match row {
            None => Ok(None),
            Some(model) => model.value.as_bool().map(Some).ok_or_else(|| {
                Error::new(
                    format!("platform setting {key} has non-boolean value"),
                    ErrorType::DatabaseQuery,
                )
                .into()
            }),
        }
    }

    async fn set_bool_setting(
        ctx: &ServiceContext<'_>,
        key: &'static str,
        actor_user_id: i64,
        value: Option<bool>,
        ip_address: IpAddr,
    ) -> Result<PlatformSettingsSnapshot> {
        let previous = Self::get_bool_setting(ctx, key).await?;
        let txn = ctx.transaction();
        let current_time = now();

        match value {
            Some(flag) => {
                let json_value = serde_json::Value::Bool(flag);
                let existing =
                    PlatformSetting::find_by_id(key)
                        .one(txn)
                        .await
                        .or_raise(|| {
                            Error::new(
                                format!("failed to query platform setting {key}"),
                                ErrorType::DatabaseQuery,
                            )
                        })?;

                let active = platform_setting::ActiveModel {
                    key: Set(str!(key)),
                    value: Set(json_value),
                    updated_at: Set(current_time),
                    updated_by: Set(Some(actor_user_id)),
                };
                if existing.is_some() {
                    active.update(txn).await.or_raise(|| {
                        Error::new(
                            format!("failed to update platform setting {key}"),
                            ErrorType::DatabaseQuery,
                        )
                    })?;
                } else {
                    active.insert(txn).await.or_raise(|| {
                        Error::new(
                            format!("failed to insert platform setting {key}"),
                            ErrorType::DatabaseQuery,
                        )
                    })?;
                }
            }
            None => {
                PlatformSetting::delete_by_id(key)
                    .exec(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            format!("failed to reset platform setting {key}"),
                            ErrorType::DatabaseQuery,
                        )
                    })?;
            }
        }

        let prev_str = previous.map(|b| if b { "true" } else { "false" });
        let next_str = value.map(|b| if b { "true" } else { "false" });
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PlatformSettingUpdate {
                user_id: actor_user_id,
                key,
                previous_value: prev_str,
                new_value: next_str,
            },
        )
        .await?;

        Self::get_snapshot(ctx).await
    }

    pub async fn get_allow_wikidot_db_import_override(
        ctx: &ServiceContext<'_>,
    ) -> Result<Option<bool>> {
        Self::get_bool_setting(ctx, ALLOW_WIKIDOT_DB_IMPORT_KEY).await
    }

    pub async fn effective_allow_wikidot_db_import(
        ctx: &ServiceContext<'_>,
    ) -> Result<bool> {
        let override_val = Self::get_allow_wikidot_db_import_override(ctx).await?;
        Ok(override_val.unwrap_or(DEFAULT_ALLOW_WIKIDOT_DB_IMPORT))
    }

    pub async fn get_allow_wikidot_live_import_override(
        ctx: &ServiceContext<'_>,
    ) -> Result<Option<bool>> {
        Self::get_bool_setting(ctx, ALLOW_WIKIDOT_LIVE_IMPORT_KEY).await
    }

    pub async fn effective_allow_wikidot_live_import(
        ctx: &ServiceContext<'_>,
    ) -> Result<bool> {
        let override_val = Self::get_allow_wikidot_live_import_override(ctx).await?;
        Ok(override_val.unwrap_or(DEFAULT_ALLOW_WIKIDOT_LIVE_IMPORT))
    }

    pub async fn get_wikidot_live_import_cutoff(
        ctx: &ServiceContext<'_>,
    ) -> Result<Option<OffsetDateTime>> {
        let row = PlatformSetting::find_by_id(WIKIDOT_LIVE_IMPORT_CUTOFF_KEY)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query platform setting wikidot_live_import_cutoff",
                    ErrorType::DatabaseQuery,
                )
            })?;

        match row {
            None => Ok(None),
            Some(model) => {
                let raw = model.value.as_str().ok_or_else(|| {
                    Error::new(
                        "platform setting wikidot_live_import_cutoff has non-string value",
                        ErrorType::DatabaseQuery,
                    )
                })?;
                let parsed = OffsetDateTime::parse(
                    raw,
                    &time::format_description::well_known::Rfc3339,
                )
                .or_raise(|| {
                    Error::new(
                        "platform setting wikidot_live_import_cutoff is not valid RFC3339",
                        ErrorType::DatabaseQuery,
                    )
                })?;
                Ok(Some(parsed))
            }
        }
    }

    pub fn check_wikidot_live_import_allowed(
        allow_live_import: bool,
        cutoff: Option<OffsetDateTime>,
        wikidot_user_created_at: Option<OffsetDateTime>,
    ) -> Result<()> {
        if !allow_live_import {
            return Err(Error::new(
                "importing users from live Wikidot is disabled on this instance",
                ErrorType::PermissionDenied,
            )
            .into());
        }

        if let Some(cutoff) = cutoff {
            match wikidot_user_created_at {
                Some(created_at) if created_at < cutoff => {}
                Some(_) => {
                    return Err(Error::new(
                        "Wikidot account was created on or after the live import cutoff",
                        ErrorType::PermissionDenied,
                    )
                    .into());
                }
                None => {
                    return Err(Error::new(
                        "Wikidot account creation timestamp is required when a live import cutoff is set",
                        ErrorType::PermissionDenied,
                    )
                    .into());
                }
            }
        }

        Ok(())
    }

    pub async fn count_active_passcodes(ctx: &ServiceContext<'_>) -> Result<i64> {
        #[derive(Debug, FromQueryResult)]
        struct CountRow {
            count: i64,
        }

        let txn = ctx.transaction();
        let stmt = Statement::from_string(
            txn.get_database_backend(),
            r#"
SELECT COUNT(*)::bigint AS count
FROM registration_passcode
WHERE revoked_at IS NULL
  AND expires_at > NOW()
  AND (max_uses IS NULL OR use_count < max_uses)
            "#,
        );
        let row = CountRow::find_by_statement(stmt)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to count active registration passcodes",
                    ErrorType::DatabaseQuery,
                )
            })?;

        Ok(row.map_or(0, |r| r.count))
    }

    pub async fn registration_mode(ctx: &ServiceContext<'_>) -> Result<RegistrationMode> {
        if Self::effective_allow_registration(ctx).await? {
            return Ok(RegistrationMode::Open);
        }

        if Self::count_active_passcodes(ctx).await? > 0 {
            Ok(RegistrationMode::Passcode)
        } else {
            Ok(RegistrationMode::Closed)
        }
    }

    pub async fn get_snapshot(
        ctx: &ServiceContext<'_>,
    ) -> Result<PlatformSettingsSnapshot> {
        let allow_registration_config = ctx.config().allow_registration;
        let allow_registration_override =
            Self::get_allow_registration_override(ctx).await?;
        let effective_allow_registration =
            allow_registration_override.unwrap_or(allow_registration_config);
        let active_passcode_count = Self::count_active_passcodes(ctx).await?;
        let registration_mode = if effective_allow_registration {
            RegistrationMode::Open
        } else if active_passcode_count > 0 {
            RegistrationMode::Passcode
        } else {
            RegistrationMode::Closed
        };
        let registration_challenge_required_override =
            Self::get_registration_challenge_required_override(ctx).await?;
        let effective_registration_challenge_required =
            registration_challenge_required_override
                .unwrap_or(DEFAULT_REGISTRATION_CHALLENGE_REQUIRED);
        let allow_wikidot_db_import_override =
            Self::get_allow_wikidot_db_import_override(ctx).await?;
        let effective_allow_wikidot_db_import =
            allow_wikidot_db_import_override.unwrap_or(DEFAULT_ALLOW_WIKIDOT_DB_IMPORT);
        let allow_wikidot_live_import_override =
            Self::get_allow_wikidot_live_import_override(ctx).await?;
        let effective_allow_wikidot_live_import = allow_wikidot_live_import_override
            .unwrap_or(DEFAULT_ALLOW_WIKIDOT_LIVE_IMPORT);
        let wikidot_live_import_cutoff =
            Self::get_wikidot_live_import_cutoff(ctx).await?;

        Ok(PlatformSettingsSnapshot {
            allow_registration_config,
            allow_registration_override,
            effective_allow_registration,
            registration_mode,
            active_passcode_count,
            registration_challenge_required_override,
            effective_registration_challenge_required,
            allow_wikidot_db_import_override,
            effective_allow_wikidot_db_import,
            allow_wikidot_live_import_override,
            effective_allow_wikidot_live_import,
            wikidot_live_import_cutoff,
        })
    }

    pub async fn set_allow_registration(
        ctx: &ServiceContext<'_>,
        actor_user_id: i64,
        value: Option<bool>,
        ip_address: IpAddr,
    ) -> Result<PlatformSettingsSnapshot> {
        let previous = Self::get_allow_registration_override(ctx).await?;
        let txn = ctx.transaction();
        let current_time = now();

        match value {
            Some(flag) => {
                let json_value = serde_json::Value::Bool(flag);
                let existing = PlatformSetting::find_by_id(ALLOW_REGISTRATION_KEY)
                    .one(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to query platform setting allow_registration",
                            ErrorType::DatabaseQuery,
                        )
                    })?;

                if existing.is_some() {
                    let active = platform_setting::ActiveModel {
                        key: Set(str!(ALLOW_REGISTRATION_KEY)),
                        value: Set(json_value),
                        updated_at: Set(current_time),
                        updated_by: Set(Some(actor_user_id)),
                    };
                    active.update(txn).await.or_raise(|| {
                        Error::new(
                            "failed to update platform setting allow_registration",
                            ErrorType::DatabaseQuery,
                        )
                    })?;
                } else {
                    let active = platform_setting::ActiveModel {
                        key: Set(str!(ALLOW_REGISTRATION_KEY)),
                        value: Set(json_value),
                        updated_at: Set(current_time),
                        updated_by: Set(Some(actor_user_id)),
                    };
                    active.insert(txn).await.or_raise(|| {
                        Error::new(
                            "failed to insert platform setting allow_registration",
                            ErrorType::DatabaseQuery,
                        )
                    })?;
                }
            }
            None => {
                PlatformSetting::delete_by_id(ALLOW_REGISTRATION_KEY)
                    .exec(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to reset platform setting allow_registration",
                            ErrorType::DatabaseQuery,
                        )
                    })?;
            }
        }

        let prev_str = previous.map(|b| if b { "true" } else { "false" });
        let next_str = value.map(|b| if b { "true" } else { "false" });
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PlatformSettingUpdate {
                user_id: actor_user_id,
                key: ALLOW_REGISTRATION_KEY,
                previous_value: prev_str,
                new_value: next_str,
            },
        )
        .await?;

        Self::get_snapshot(ctx).await
    }

    pub async fn set_allow_wikidot_db_import(
        ctx: &ServiceContext<'_>,
        actor_user_id: i64,
        value: Option<bool>,
        ip_address: IpAddr,
    ) -> Result<PlatformSettingsSnapshot> {
        Self::set_bool_setting(
            ctx,
            ALLOW_WIKIDOT_DB_IMPORT_KEY,
            actor_user_id,
            value,
            ip_address,
        )
        .await
    }

    pub async fn set_allow_wikidot_live_import(
        ctx: &ServiceContext<'_>,
        actor_user_id: i64,
        value: Option<bool>,
        ip_address: IpAddr,
    ) -> Result<PlatformSettingsSnapshot> {
        Self::set_bool_setting(
            ctx,
            ALLOW_WIKIDOT_LIVE_IMPORT_KEY,
            actor_user_id,
            value,
            ip_address,
        )
        .await
    }

    pub async fn set_wikidot_live_import_cutoff(
        ctx: &ServiceContext<'_>,
        actor_user_id: i64,
        value: Option<OffsetDateTime>,
        ip_address: IpAddr,
    ) -> Result<PlatformSettingsSnapshot> {
        let previous = Self::get_wikidot_live_import_cutoff(ctx).await?;
        let txn = ctx.transaction();
        let current_time = now();

        let next_formatted = match value {
            Some(cutoff) => {
                let formatted = cutoff
                    .format(&time::format_description::well_known::Rfc3339)
                    .or_raise(|| {
                        Error::new(
                            "failed to format wikidot_live_import_cutoff as RFC3339",
                            ErrorType::BadRequest,
                        )
                    })?;
                let existing = PlatformSetting::find_by_id(
                    WIKIDOT_LIVE_IMPORT_CUTOFF_KEY,
                )
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to query platform setting wikidot_live_import_cutoff",
                        ErrorType::DatabaseQuery,
                    )
                })?;
                let active = platform_setting::ActiveModel {
                    key: Set(str!(WIKIDOT_LIVE_IMPORT_CUTOFF_KEY)),
                    value: Set(serde_json::Value::String(formatted.clone())),
                    updated_at: Set(current_time),
                    updated_by: Set(Some(actor_user_id)),
                };
                if existing.is_some() {
                    active.update(txn).await.or_raise(|| {
                        Error::new(
                            "failed to update platform setting wikidot_live_import_cutoff",
                            ErrorType::DatabaseQuery,
                        )
                    })?;
                } else {
                    active.insert(txn).await.or_raise(|| {
                        Error::new(
                            "failed to insert platform setting wikidot_live_import_cutoff",
                            ErrorType::DatabaseQuery,
                        )
                    })?;
                }
                Some(formatted)
            }
            None => {
                PlatformSetting::delete_by_id(WIKIDOT_LIVE_IMPORT_CUTOFF_KEY)
                    .exec(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to reset platform setting wikidot_live_import_cutoff",
                            ErrorType::DatabaseQuery,
                        )
                    })?;
                None
            }
        };

        let prev_formatted = previous.and_then(|dt| {
            dt.format(&time::format_description::well_known::Rfc3339)
                .ok()
        });
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PlatformSettingUpdate {
                user_id: actor_user_id,
                key: WIKIDOT_LIVE_IMPORT_CUTOFF_KEY,
                previous_value: prev_formatted.as_deref(),
                new_value: next_formatted.as_deref(),
            },
        )
        .await?;

        Self::get_snapshot(ctx).await
    }

    pub async fn set_registration_challenge_required(
        ctx: &ServiceContext<'_>,
        actor_user_id: i64,
        value: Option<bool>,
        ip_address: IpAddr,
    ) -> Result<PlatformSettingsSnapshot> {
        let previous = Self::get_registration_challenge_required_override(ctx).await?;
        let txn = ctx.transaction();
        let current_time = now();

        match value {
            Some(flag) => {
                let json_value = serde_json::Value::Bool(flag);
                let existing =
                    PlatformSetting::find_by_id(REGISTRATION_CHALLENGE_REQUIRED_KEY)
                        .one(txn)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to query platform setting registration_challenge_required",
                                ErrorType::DatabaseQuery,
                            )
                        })?;

                let active = platform_setting::ActiveModel {
                    key: Set(str!(REGISTRATION_CHALLENGE_REQUIRED_KEY)),
                    value: Set(json_value),
                    updated_at: Set(current_time),
                    updated_by: Set(Some(actor_user_id)),
                };
                if existing.is_some() {
                    active.update(txn).await.or_raise(|| {
                        Error::new(
                            "failed to update platform setting registration_challenge_required",
                            ErrorType::DatabaseQuery,
                        )
                    })?;
                } else {
                    active.insert(txn).await.or_raise(|| {
                        Error::new(
                            "failed to insert platform setting registration_challenge_required",
                            ErrorType::DatabaseQuery,
                        )
                    })?;
                }
            }
            None => {
                PlatformSetting::delete_by_id(REGISTRATION_CHALLENGE_REQUIRED_KEY)
                    .exec(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to reset platform setting registration_challenge_required",
                            ErrorType::DatabaseQuery,
                        )
                    })?;
            }
        }

        let prev_str = previous.map(|b| if b { "true" } else { "false" });
        let next_str = value.map(|b| if b { "true" } else { "false" });
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PlatformSettingUpdate {
                user_id: actor_user_id,
                key: REGISTRATION_CHALLENGE_REQUIRED_KEY,
                previous_value: prev_str,
                new_value: next_str,
            },
        )
        .await?;

        Self::get_snapshot(ctx).await
    }

    pub async fn issue_passcode(
        ctx: &ServiceContext<'_>,
        input: IssueRegistrationPasscode,
    ) -> Result<IssuedRegistrationPasscode> {
        let ttl_seconds = input
            .expires_in_seconds
            .unwrap_or(DEFAULT_PASSCODE_TTL_SECONDS);
        if ttl_seconds <= 0 {
            return Err(Error::new(
                "passcode expiration must be in the future",
                ErrorType::BadRequest,
            )
            .into());
        }

        if let Some(max_uses) = input.max_uses
            && max_uses <= 0
        {
            return Err(Error::new(
                "passcode max_uses must be positive",
                ErrorType::BadRequest,
            )
            .into());
        }

        let plaintext = match input
            .passcode
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(custom) => {
                if custom.len() > MAX_PASSCODE_LENGTH {
                    return Err(Error::new(
                        "passcode exceeds maximum length",
                        ErrorType::BadRequest,
                    )
                    .into());
                }
                custom.to_owned()
            }
            None => {
                let mut rng = rand::rng();
                assert_is_csprng(&rng);
                Alphanumeric.sample_string(&mut rng, GENERATED_PASSCODE_LENGTH)
            }
        };

        let label = input
            .label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let passcode_hash = Self::hash_passcode(&plaintext);
        let created_at = now();
        let expires_at = created_at
            .checked_add(Duration::seconds(ttl_seconds))
            .ok_or_else(|| {
                Error::new("passcode expiration is out of range", ErrorType::BadRequest)
            })?;

        let active = registration_passcode::ActiveModel {
            passcode_hash: Set(passcode_hash),
            label: Set(label.clone()),
            issuer_user_id: Set(input.issuer_user_id),
            created_at: Set(created_at),
            expires_at: Set(expires_at),
            max_uses: Set(input.max_uses),
            use_count: Set(0),
            revoked_at: Set(None),
            revoked_by: Set(None),
            ..Default::default()
        };

        let inserted = active.insert(ctx.transaction()).await.or_raise(|| {
            Error::new(
                "failed to create registration passcode",
                ErrorType::DatabaseQuery,
            )
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::RegistrationPasscodeIssue {
                user_id: input.issuer_user_id,
                passcode_id: inserted.passcode_id,
                label: label.as_deref(),
            },
        )
        .await?;

        Ok(IssuedRegistrationPasscode {
            passcode_id: inserted.passcode_id,
            passcode: plaintext,
            label,
            created_at: inserted.created_at,
            expires_at: inserted.expires_at,
            max_uses: inserted.max_uses,
        })
    }

    pub async fn list_passcodes(
        ctx: &ServiceContext<'_>,
    ) -> Result<Vec<RegistrationPasscodeSummary>> {
        let rows = RegistrationPasscode::find()
            .order_by_desc(registration_passcode::Column::CreatedAt)
            .order_by_desc(registration_passcode::Column::PasscodeId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list registration passcodes",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let current_time = now();
        Ok(rows
            .into_iter()
            .map(|row| {
                let is_active = row.revoked_at.is_none()
                    && row.expires_at > current_time
                    && row.max_uses.is_none_or(|max| row.use_count < max);

                RegistrationPasscodeSummary {
                    passcode_id: row.passcode_id,
                    label: row.label,
                    issuer_user_id: row.issuer_user_id,
                    created_at: row.created_at,
                    expires_at: row.expires_at,
                    max_uses: row.max_uses,
                    use_count: row.use_count,
                    revoked_at: row.revoked_at,
                    revoked_by: row.revoked_by,
                    is_active,
                }
            })
            .collect())
    }

    pub async fn revoke_passcode(
        ctx: &ServiceContext<'_>,
        passcode_id: i64,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let existing = RegistrationPasscode::find_by_id(passcode_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query registration passcode",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let Some(model) = existing else {
            return Err(Error::new(
                format!("registration passcode {passcode_id} not found"),
                ErrorType::BadRequest,
            )
            .into());
        };

        if model.revoked_at.is_some() {
            return Ok(());
        }

        let mut active: registration_passcode::ActiveModel = model.into();
        active.revoked_at = Set(Some(now()));
        active.revoked_by = Set(Some(actor_user_id));
        active.update(txn).await.or_raise(|| {
            Error::new(
                "failed to revoke registration passcode",
                ErrorType::DatabaseQuery,
            )
        })?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::RegistrationPasscodeRevoke {
                user_id: actor_user_id,
                passcode_id,
            },
        )
        .await?;

        Ok(())
    }

    pub async fn consume_passcode(
        ctx: &ServiceContext<'_>,
        passcode: &str,
    ) -> Result<Option<i64>> {
        #[derive(Debug, FromQueryResult)]
        struct ConsumedRow {
            passcode_id: i64,
        }

        let trimmed = passcode.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }

        let passcode_hash = Self::hash_passcode(trimmed);
        let txn = ctx.transaction();
        let stmt = Statement::from_sql_and_values(
            txn.get_database_backend(),
            r#"
UPDATE registration_passcode
SET use_count = use_count + 1
WHERE passcode_hash = $1
  AND revoked_at IS NULL
  AND expires_at > NOW()
  AND (max_uses IS NULL OR use_count < max_uses)
RETURNING passcode_id
            "#,
            [Value::from(passcode_hash)],
        );

        let row = ConsumedRow::find_by_statement(stmt)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to verify registration passcode",
                    ErrorType::DatabaseQuery,
                )
            })?;

        Ok(row.map(|r| r.passcode_id))
    }
}

#[cfg(test)]
mod tests {
    use super::PlatformSettingsService as Settings;
    use super::*;
    use crate::services::user::test_support::Script;
    use serde_json::{Value as JsonValue, json};
    use std::net::Ipv4Addr;
    use time::macros::{datetime, format_description};

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn setting(value: JsonValue) -> platform_setting::Model {
        platform_setting::Model {
            key: str!("setting"),
            value,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            updated_by: None,
        }
    }

    async fn assert_failures<T: std::fmt::Debug>(
        script: &Script,
        audit_statement: usize,
        call: impl AsyncFn(&ServiceContext<'_>) -> Result<T>,
    ) {
        let (_, sql) = script.run(&call).await;
        assert!(sql[audit_statement].starts_with(r#"INSERT INTO "audit_log""#));
        for index in 0..sql.len() {
            let (output, _) = script.failing_at(index).run(&call).await;
            let expected = if index == audit_statement {
                ErrorType::AuditLog
            } else {
                ErrorType::DatabaseQuery
            };
            assert_eq!(output.unwrap_err().error_type, expected, "{index}");
        }
    }

    async fn effective_settings(ctx: &ServiceContext<'_>) -> Result<[bool; 4]> {
        Ok([
            Settings::effective_allow_registration(ctx).await?,
            Settings::effective_registration_challenge_required(ctx).await?,
            Settings::effective_allow_wikidot_db_import(ctx).await?,
            Settings::effective_allow_wikidot_live_import(ctx).await?,
        ])
    }

    #[tokio::test]
    async fn unset_settings_use_their_defaults_and_stored_ones_override_them() {
        let unset = Script::default().no_rows().no_rows().no_rows().no_rows();
        let (effective, sql) = unset.run(effective_settings).await;
        assert_eq!(effective.unwrap(), [true, true, true, false]);
        for (sql, (_, key)) in sql.iter().zip(TOGGLES) {
            assert!(sql.contains(&format!(r#""platform_setting"."key" = '{key}'"#)));
        }

        let closed_config = unset
            .clone()
            .configure(|server| server.config.allow_registration = false);
        let (effective, _) = closed_config.run(effective_settings).await;
        assert_eq!(effective.unwrap(), [false, true, true, false]);

        let stored = Script::default()
            .rows([setting(json!(false))])
            .rows([setting(json!(false))])
            .rows([setting(json!(false))])
            .rows([setting(json!(true))]);
        let (effective, _) = stored.run(effective_settings).await;
        assert_eq!(effective.unwrap(), [false, false, false, true]);

        unset
            .assert_failures_surface(ErrorType::DatabaseQuery, effective_settings)
            .await;
    }

    #[tokio::test]
    async fn a_setting_that_is_not_a_boolean_is_an_error_instead_of_its_default() {
        for (position, (_, key)) in TOGGLES.into_iter().enumerate() {
            let script = (0..position)
                .fold(Script::default(), |script, _| script.no_rows())
                .rows([setting(json!("true"))]);
            let (effective, _) = script.run(effective_settings).await;
            let error = effective.unwrap_err();
            assert_eq!(error.error_type, ErrorType::DatabaseQuery);
            assert!(error.message.contains(key), "{key}");
            assert!(error.message.ends_with("has non-boolean value"), "{key}");
        }
    }

    #[tokio::test]
    async fn the_live_import_cutoff_must_be_stored_as_an_rfc3339_string() {
        let read = Settings::get_wikidot_live_import_cutoff;
        let stored = setting(json!("2026-01-01T09:00:00+09:00"));
        let stored = Script::default().rows([stored]);
        let (cutoff, _) = stored.run(async |ctx| read(ctx).await).await;
        assert_eq!(cutoff.unwrap(), Some(datetime!(2026-01-01 00:00:00 UTC)));
        let (cutoff, _) = Script::default()
            .no_rows()
            .run(async |ctx| read(ctx).await)
            .await;
        assert_eq!(cutoff.unwrap(), None);

        for value in [json!(20260101), json!("2026-01-01")] {
            let (cutoff, _) = Script::default()
                .rows([setting(value)])
                .run(async |ctx| read(ctx).await)
                .await;
            assert_eq!(cutoff.unwrap_err().error_type, ErrorType::DatabaseQuery);
        }
    }

    #[tokio::test]
    async fn closed_registration_still_admits_holders_of_active_passcodes() {
        let overridden =
            |allowed: bool| Script::default().rows([setting(json!(allowed))]);
        for (script, expected) in [
            (overridden(true), RegistrationMode::Open),
            (
                overridden(false).value("count", 1i64),
                RegistrationMode::Passcode,
            ),
            (
                overridden(false).value("count", 0i64),
                RegistrationMode::Closed,
            ),
            (overridden(false).no_rows(), RegistrationMode::Closed),
        ] {
            let (mode, _) = script
                .run(async |ctx| Settings::registration_mode(ctx).await)
                .await;
            assert_eq!(mode.unwrap(), expected);
        }

        let script = overridden(false).value("count", 1i64);
        let (_, sql) = script
            .run(async |ctx| Settings::registration_mode(ctx).await)
            .await;
        assert!(sql[1].contains("WHERE revoked_at IS NULL"));
        assert!(sql[1].contains("AND expires_at > NOW()"));
        assert!(sql[1].contains("AND (max_uses IS NULL OR use_count < max_uses)"));
        script
            .assert_failures_surface(ErrorType::DatabaseQuery, async |ctx| {
                Settings::registration_mode(ctx).await
            })
            .await;
    }

    fn snapshot(script: Script, active_passcodes: i64) -> Script {
        script
            .no_rows()
            .value("count", active_passcodes)
            .no_rows()
            .no_rows()
            .no_rows()
            .no_rows()
    }

    #[tokio::test]
    async fn a_snapshot_reports_overrides_next_to_their_effective_values() {
        let script = Script::default()
            .rows([setting(json!(false))])
            .value("count", 3i64)
            .rows([setting(json!(false))])
            .rows([setting(json!(false))])
            .rows([setting(json!(true))])
            .rows([setting(json!("2026-01-01T00:00:00Z"))]);
        let (output, _) = script
            .run(async |ctx| Settings::get_snapshot(ctx).await)
            .await;
        assert_eq!(
            output.unwrap(),
            PlatformSettingsSnapshot {
                allow_registration_config: true,
                allow_registration_override: Some(false),
                effective_allow_registration: false,
                registration_mode: RegistrationMode::Passcode,
                active_passcode_count: 3,
                registration_challenge_required_override: Some(false),
                effective_registration_challenge_required: false,
                allow_wikidot_db_import_override: Some(false),
                effective_allow_wikidot_db_import: false,
                allow_wikidot_live_import_override: Some(true),
                effective_allow_wikidot_live_import: true,
                wikidot_live_import_cutoff: Some(datetime!(2026-01-01 00:00:00 UTC)),
            },
        );

        for (script, allow_registration, expected) in [
            (Script::default(), true, RegistrationMode::Open),
            (
                Script::default()
                    .configure(|server| server.config.allow_registration = false),
                false,
                RegistrationMode::Closed,
            ),
        ] {
            let (output, _) = snapshot(script, 0)
                .run(async |ctx| Settings::get_snapshot(ctx).await)
                .await;
            let output = output.unwrap();
            assert_eq!(output.effective_allow_registration, allow_registration);
            assert_eq!(output.registration_mode, expected);
            assert!(output.effective_registration_challenge_required);
            assert!(output.effective_allow_wikidot_db_import);
            assert!(!output.effective_allow_wikidot_live_import);
            assert_eq!(output.wikidot_live_import_cutoff, None);
        }
    }

    #[derive(Clone, Copy)]
    enum Toggle {
        Registration,
        Challenge,
        DatabaseImport,
        LiveImport,
    }

    const TOGGLES: [(Toggle, &str); 4] = [
        (Toggle::Registration, ALLOW_REGISTRATION_KEY),
        (Toggle::Challenge, REGISTRATION_CHALLENGE_REQUIRED_KEY),
        (Toggle::DatabaseImport, ALLOW_WIKIDOT_DB_IMPORT_KEY),
        (Toggle::LiveImport, ALLOW_WIKIDOT_LIVE_IMPORT_KEY),
    ];

    async fn set_toggle(
        ctx: &ServiceContext<'_>,
        toggle: Toggle,
        value: Option<bool>,
    ) -> Result<PlatformSettingsSnapshot> {
        match toggle {
            Toggle::Registration => {
                Settings::set_allow_registration(ctx, 7, value, IP).await
            }
            Toggle::Challenge => {
                Settings::set_registration_challenge_required(ctx, 7, value, IP).await
            }
            Toggle::DatabaseImport => {
                Settings::set_allow_wikidot_db_import(ctx, 7, value, IP).await
            }
            Toggle::LiveImport => {
                Settings::set_allow_wikidot_live_import(ctx, 7, value, IP).await
            }
        }
    }

    #[tokio::test]
    async fn setting_a_toggle_stores_it_and_audits_both_values() {
        let unset = Script::default()
            .no_rows()
            .no_rows()
            .rows([setting(json!(false))])
            .value("event_id", 1i64);
        let stored = Script::default()
            .rows([setting(json!(false))])
            .rows([setting(json!(false))])
            .rows([setting(json!(true))])
            .value("event_id", 1i64);
        for (toggle, key) in TOGGLES {
            for (script, value, statement, previous) in [
                (
                    &unset,
                    false,
                    r#"INSERT INTO "platform_setting""#,
                    "default",
                ),
                (&stored, true, r#"UPDATE "platform_setting""#, "false"),
            ] {
                let script = snapshot(script.clone(), 2);
                let (output, sql) = script
                    .run(async |ctx| set_toggle(ctx, toggle, Some(value)).await)
                    .await;
                assert_eq!(output.unwrap().active_passcode_count, 2);
                assert!(sql[2].starts_with(statement), "{key}");
                assert!(sql[2].contains(&format!("'{key}'")), "{key}");
                assert!(sql[2].contains(&format!("'{value}'")), "{key}");
                assert!(sql[3].contains("'platform-setting.update'"), "{key}");
                assert!(sql[3].contains(&format!("'{key}:{previous}', '{value}'")));
                assert_failures(&script, 3, async |ctx| {
                    set_toggle(ctx, toggle, Some(value)).await
                })
                .await;
            }
        }
    }

    #[tokio::test]
    async fn resetting_a_toggle_deletes_only_its_own_row() {
        let script = Script::default()
            .rows([setting(json!(true))])
            .affected(1)
            .value("event_id", 1i64);
        let script = snapshot(script, 0);
        for (toggle, key) in TOGGLES {
            let (output, sql) = script
                .run(async |ctx| set_toggle(ctx, toggle, None).await)
                .await;
            output.unwrap();
            let row = format!(r#"WHERE "platform_setting"."key" = '{key}'"#);
            assert_eq!(sql[1], format!(r#"DELETE FROM "platform_setting" {row}"#));
            assert!(sql[2].contains(&format!("'{key}:true', 'default'")));
            assert_failures(&script, 2, async |ctx| set_toggle(ctx, toggle, None).await)
                .await;
        }
    }

    async fn set_cutoff(
        ctx: &ServiceContext<'_>,
        cutoff: Option<OffsetDateTime>,
    ) -> Result<PlatformSettingsSnapshot> {
        Settings::set_wikidot_live_import_cutoff(ctx, 7, cutoff, IP).await
    }

    #[tokio::test]
    async fn setting_the_live_import_cutoff_stores_and_audits_rfc3339_values() {
        let old = setting(json!("2025-01-01T00:00:00Z"));
        let inserted = Script::default().no_rows().no_rows().rows([old.clone()]);
        let updated = Script::default()
            .rows([old.clone()])
            .rows([old.clone()])
            .rows([old.clone()]);
        let cutoff = Some(datetime!(2026-01-01 00:00:00 UTC));
        for (script, statement, previous) in [
            (inserted, r#"INSERT INTO "platform_setting""#, "default"),
            (
                updated,
                r#"UPDATE "platform_setting""#,
                "2025-01-01T00:00:00Z",
            ),
        ] {
            let script = snapshot(script.value("event_id", 1i64), 0);
            let (output, sql) =
                script.run(async |ctx| set_cutoff(ctx, cutoff).await).await;
            output.unwrap();
            assert!(sql[2].starts_with(statement));
            assert!(sql[2].contains(r#"'"2026-01-01T00:00:00Z"'"#));
            assert!(sql[3].contains(&format!(
                "'wikidot_live_import_cutoff:{previous}', '2026-01-01T00:00:00Z'"
            )));
            assert_failures(&script, 3, async |ctx| set_cutoff(ctx, cutoff).await).await;
        }

        let reset = Script::default()
            .rows([old])
            .affected(1)
            .value("event_id", 1i64);
        let reset = snapshot(reset, 0);
        let (output, sql) = reset.run(async |ctx| set_cutoff(ctx, None).await).await;
        output.unwrap();
        assert!(sql[1].starts_with(r#"DELETE FROM "platform_setting""#));
        assert!(sql[1].ends_with(r#""key" = 'wikidot_live_import_cutoff'"#));
        assert!(sql[2].contains("cutoff:2025-01-01T00:00:00Z', 'default'"));
        assert_failures(&reset, 2, async |ctx| set_cutoff(ctx, None).await).await;
    }

    #[tokio::test]
    async fn a_cutoff_that_rfc3339_cannot_express_is_refused_before_any_write() {
        let cutoff = datetime!(2026-01-01 00:00:00 +00:00:01);
        let (output, sql) = Script::default()
            .no_rows()
            .run(async |ctx| set_cutoff(ctx, Some(cutoff)).await)
            .await;
        assert_eq!(output.unwrap_err().error_type, ErrorType::BadRequest);
        assert!(sql[0].starts_with("SELECT"));
    }

    fn passcode() -> registration_passcode::Model {
        registration_passcode::Model {
            passcode_id: 9,
            passcode_hash: str!("stored-hash"),
            label: Some(str!("friends")),
            issuer_user_id: 7,
            created_at: OffsetDateTime::UNIX_EPOCH,
            expires_at: now() + Duration::HOUR,
            max_uses: Some(3),
            use_count: 0,
            revoked_at: None,
            revoked_by: None,
        }
    }

    fn issue(passcode: Option<&str>) -> IssueRegistrationPasscode {
        IssueRegistrationPasscode {
            issuer_user_id: 7,
            label: None,
            expires_in_seconds: None,
            max_uses: None,
            passcode: passcode.map(str::to_owned),
            ip_address: IP,
        }
    }

    fn stored_lifetime(insert: &str) -> Duration {
        let format = format_description!(
            "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:6] [offset_hour sign:mandatory]:[offset_minute]"
        );
        let times: Vec<OffsetDateTime> = insert
            .split('\'')
            .filter_map(|text| OffsetDateTime::parse(text, format).ok())
            .collect();
        assert_eq!(times.len(), 2);
        times[1] - times[0]
    }

    #[tokio::test]
    async fn an_issued_passcode_is_stored_only_as_a_hash() {
        let script = Script::default().rows([passcode()]).value("event_id", 1i64);
        let longest = "x".repeat(MAX_PASSCODE_LENGTH);
        for (input, plaintext) in [
            (issue(Some(" open sesame ")), "open sesame"),
            (issue(Some(&longest)), longest.as_str()),
        ] {
            let input = IssueRegistrationPasscode {
                label: Some(str!(" friends ")),
                expires_in_seconds: Some(1),
                max_uses: Some(1),
                ..input
            };
            let (issued, sql) = script
                .run(async |ctx| Settings::issue_passcode(ctx, input).await)
                .await;
            let issued = issued.unwrap();
            assert_eq!(issued.passcode, plaintext);
            assert_eq!(issued.passcode_id, 9);
            assert_eq!(issued.label.as_deref(), Some("friends"));
            let hash = Settings::hash_passcode(plaintext);
            assert!(sql[0].contains(&format!("('{hash}', 'friends', 7, ")));
            assert!(sql[0].contains(", 1, 0, NULL, NULL)"));
            assert_eq!(stored_lifetime(&sql[0]), Duration::SECOND);
            assert!(sql[1].contains("'registration-passcode.issue'"));
            assert!(!sql.iter().any(|sql| sql.contains(plaintext)));
            assert!(!format!("{issued:?}").contains(plaintext));
        }
        assert_failures(&script, 1, async |ctx| {
            Settings::issue_passcode(ctx, issue(None)).await
        })
        .await;
    }

    #[tokio::test]
    async fn a_blank_passcode_is_replaced_by_a_generated_one_valid_for_a_day() {
        let script = Script::default().rows([passcode()]).value("event_id", 1i64);
        for blank in [None, Some("  ")] {
            let input = IssueRegistrationPasscode {
                label: blank.map(str::to_owned),
                ..issue(blank)
            };
            let (issued, sql) = script
                .run(async |ctx| Settings::issue_passcode(ctx, input).await)
                .await;
            let issued = issued.unwrap();
            assert_eq!(issued.passcode.len(), GENERATED_PASSCODE_LENGTH);
            assert!(issued.passcode.chars().all(|c| c.is_ascii_alphanumeric()));
            assert_eq!(issued.label, None);
            let hash = Settings::hash_passcode(&issued.passcode);
            assert!(sql[0].contains(&format!("('{hash}', NULL, 7, ")));
            assert_eq!(stored_lifetime(&sql[0]), Duration::DAY);
        }
    }

    #[tokio::test]
    async fn invalid_passcode_requests_are_refused_without_a_query() {
        let too_long = "x".repeat(MAX_PASSCODE_LENGTH + 1);
        let expiring_in = |seconds| IssueRegistrationPasscode {
            expires_in_seconds: Some(seconds),
            ..issue(None)
        };
        let usable = |max_uses| IssueRegistrationPasscode {
            max_uses: Some(max_uses),
            ..issue(None)
        };
        for (input, message) in [
            (expiring_in(0), "passcode expiration must be in the future"),
            (expiring_in(-1), "passcode expiration must be in the future"),
            (expiring_in(i64::MAX), "passcode expiration is out of range"),
            (usable(0), "passcode max_uses must be positive"),
            (usable(-1), "passcode max_uses must be positive"),
            (issue(Some(&too_long)), "passcode exceeds maximum length"),
        ] {
            let (issued, _) = Script::default()
                .run(async |ctx| Settings::issue_passcode(ctx, input).await)
                .await;
            let error = issued.unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest);
            assert_eq!(error.message, message);
        }
    }

    #[tokio::test]
    async fn listed_passcodes_are_active_only_while_they_could_be_used() {
        let past = now() - Duration::SECOND;
        let cases = [
            (passcode(), true),
            (
                registration_passcode::Model {
                    use_count: 2,
                    ..passcode()
                },
                true,
            ),
            (
                registration_passcode::Model {
                    use_count: 3,
                    ..passcode()
                },
                false,
            ),
            (
                registration_passcode::Model {
                    max_uses: None,
                    use_count: 1000,
                    ..passcode()
                },
                true,
            ),
            (
                registration_passcode::Model {
                    expires_at: past,
                    ..passcode()
                },
                false,
            ),
            (
                registration_passcode::Model {
                    revoked_at: Some(past),
                    revoked_by: Some(8),
                    ..passcode()
                },
                false,
            ),
        ];
        let script = Script::default().rows(cases.clone().map(|(row, _)| row));
        let (listed, sql) = script
            .run(async |ctx| Settings::list_passcodes(ctx).await)
            .await;
        let expected = cases.map(|(row, is_active)| RegistrationPasscodeSummary {
            passcode_id: 9,
            label: Some(str!("friends")),
            issuer_user_id: 7,
            created_at: row.created_at,
            expires_at: row.expires_at,
            max_uses: row.max_uses,
            use_count: row.use_count,
            revoked_at: row.revoked_at,
            revoked_by: row.revoked_by,
            is_active,
        });
        assert_eq!(listed.unwrap(), expected);
        assert!(sql[0].ends_with(concat!(
            r#"ORDER BY "registration_passcode"."created_at" DESC, "#,
            r#""registration_passcode"."passcode_id" DESC"#,
        )));
        script
            .assert_failures_surface(ErrorType::DatabaseQuery, async |ctx| {
                Settings::list_passcodes(ctx).await
            })
            .await;
    }

    #[tokio::test]
    async fn revoking_a_passcode_records_who_did_it_once() {
        let script = Script::default()
            .rows([passcode()])
            .rows([passcode()])
            .value("event_id", 1i64);
        let (output, sql) = script
            .run(async |ctx| Settings::revoke_passcode(ctx, 9, 8, IP).await)
            .await;
        output.unwrap();
        assert!(sql[1].starts_with(r#"UPDATE "registration_passcode" SET "#));
        assert!(sql[1].contains(r#""revoked_at" = '"#));
        assert!(sql[1].contains(r#""revoked_by" = 8 WHERE "#));
        assert!(sql[1].contains(r#""registration_passcode"."passcode_id" = 9"#));
        assert!(sql[2].contains("'registration-passcode.revoke'"));
        assert_failures(&script, 2, async |ctx| {
            Settings::revoke_passcode(ctx, 9, 8, IP).await
        })
        .await;

        let revoked = registration_passcode::Model {
            revoked_at: Some(OffsetDateTime::UNIX_EPOCH),
            revoked_by: Some(7),
            ..passcode()
        };
        let (output, _) = Script::default()
            .rows([revoked])
            .run(async |ctx| Settings::revoke_passcode(ctx, 9, 8, IP).await)
            .await;
        output.unwrap();

        let (output, _) = Script::default()
            .no_rows()
            .run(async |ctx| Settings::revoke_passcode(ctx, 9, 8, IP).await)
            .await;
        assert_eq!(output.unwrap_err().error_type, ErrorType::BadRequest);
    }

    #[tokio::test]
    async fn consuming_a_passcode_counts_a_use_only_while_it_is_active() {
        let accepted = Script::default().value("passcode_id", 9i64);
        for (script, expected) in
            [(&accepted, Some(9)), (&Script::default().no_rows(), None)]
        {
            let (consumed, sql) = script
                .run(async |ctx| Settings::consume_passcode(ctx, " open sesame ").await)
                .await;
            assert_eq!(consumed.unwrap(), expected);
            let hash = Settings::hash_passcode("open sesame");
            assert!(sql[0].contains("SET use_count = use_count + 1"));
            assert!(sql[0].contains(&format!("WHERE passcode_hash = '{hash}'")));
            assert!(sql[0].contains("AND revoked_at IS NULL"));
            assert!(sql[0].contains("AND expires_at > NOW()"));
            assert!(sql[0].contains("AND (max_uses IS NULL OR use_count < max_uses)"));
        }
        accepted
            .assert_failures_surface(ErrorType::DatabaseQuery, async |ctx| {
                Settings::consume_passcode(ctx, "open sesame").await
            })
            .await;

        let (blank, _) = Script::default()
            .run(async |ctx| Settings::consume_passcode(ctx, " \t").await)
            .await;
        assert_eq!(blank.unwrap(), None);
    }

    #[test]
    fn live_import_check_denies_when_disabled() {
        let err = PlatformSettingsService::check_wikidot_live_import_allowed(
            false,
            None,
            Some(datetime!(2020-01-01 00:00:00 UTC)),
        )
        .expect_err("live import disabled should deny");
        assert_eq!(err.error_type, ErrorType::PermissionDenied);
    }

    #[test]
    fn live_import_check_allows_without_cutoff_when_enabled() {
        PlatformSettingsService::check_wikidot_live_import_allowed(true, None, None)
            .expect("live import enabled without cutoff should allow");
    }

    #[test]
    fn live_import_check_enforces_creation_cutoff() {
        let cutoff = datetime!(2026-01-01 00:00:00 UTC);
        PlatformSettingsService::check_wikidot_live_import_allowed(
            true,
            Some(cutoff),
            Some(datetime!(2025-12-31 23:59:59 UTC)),
        )
        .expect("account created before cutoff should be allowed");

        let at_cutoff = PlatformSettingsService::check_wikidot_live_import_allowed(
            true,
            Some(cutoff),
            Some(cutoff),
        )
        .expect_err("account created at cutoff should be denied");
        assert_eq!(at_cutoff.error_type, ErrorType::PermissionDenied);

        let missing_ts = PlatformSettingsService::check_wikidot_live_import_allowed(
            true,
            Some(cutoff),
            None,
        )
        .expect_err("missing created_at with cutoff set should be denied");
        assert_eq!(missing_ts.error_type, ErrorType::PermissionDenied);
    }
}
