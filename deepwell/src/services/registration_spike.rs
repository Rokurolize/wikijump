/*
 * services/registration_spike.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::moderation_review_item::{
    self, ActiveModel as ItemActiveModel, Entity as ModerationReviewItem,
};
use crate::models::platform_setting::{self, Entity as PlatformSetting};
use crate::models::user::{self, Entity as User};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::types::UserType;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    Set,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::net::IpAddr;
use time::Duration;

pub const REGISTRATION_SPIKE_SETTING_KEY: &str = "registration_spike_detection";

fn registration_spike_dedupe_key(user_id: i64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("registration_spike:user:{user_id}").as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct RegistrationSpikeConfig {
    pub enabled: bool,
    pub window_minutes: i64,
    pub baseline_windows: i64,
    pub min_window_count: u64,
    pub spike_multiplier: f64,
}

impl Default for RegistrationSpikeConfig {
    fn default() -> Self {
        RegistrationSpikeConfig {
            enabled: true,
            window_minutes: 60,
            baseline_windows: 24,
            min_window_count: 10,
            spike_multiplier: 3.0,
        }
    }
}

impl RegistrationSpikeConfig {
    pub fn validate(&self) -> Result<()> {
        if !(1..=1440).contains(&self.window_minutes) {
            bail!(Error::new(
                "window_minutes must be between 1 and 1440",
                ErrorType::BadRequest,
            ));
        }
        if !(1..=168).contains(&self.baseline_windows) {
            bail!(Error::new(
                "baseline_windows must be between 1 and 168",
                ErrorType::BadRequest,
            ));
        }
        if self.min_window_count == 0 {
            bail!(Error::new(
                "min_window_count must be at least 1",
                ErrorType::BadRequest,
            ));
        }
        if !self.spike_multiplier.is_finite() || self.spike_multiplier < 1.5 {
            bail!(Error::new(
                "spike_multiplier must be finite and at least 1.5",
                ErrorType::BadRequest,
            ));
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct RegistrationSpikeEvaluation {
    pub is_spike: bool,
    pub recent_count: u64,
    pub baseline_average: f64,
    pub threshold: f64,
}

pub fn evaluate_registration_spike(
    recent_count: u64,
    baseline_total: u64,
    config: &RegistrationSpikeConfig,
) -> RegistrationSpikeEvaluation {
    let baseline_average = if config.baseline_windows > 0 {
        baseline_total as f64 / config.baseline_windows as f64
    } else {
        0.0
    };
    let scaled_baseline = baseline_average * config.spike_multiplier;
    let threshold = scaled_baseline.max(config.min_window_count as f64);
    let is_spike = config.enabled
        && recent_count >= config.min_window_count
        && (recent_count as f64) >= threshold;
    RegistrationSpikeEvaluation {
        is_spike,
        recent_count,
        baseline_average,
        threshold,
    }
}

#[derive(Debug)]
pub struct RegistrationSpikeService;

impl RegistrationSpikeService {
    pub async fn get_config(ctx: &ServiceContext<'_>) -> Result<RegistrationSpikeConfig> {
        let row = PlatformSetting::find_by_id(REGISTRATION_SPIKE_SETTING_KEY)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query registration spike configuration",
                    ErrorType::DatabaseQuery,
                )
            })?;
        match row {
            Some(model) => serde_json::from_value(model.value).or_raise(|| {
                Error::new(
                    "invalid registration spike configuration JSON",
                    ErrorType::DatabaseQuery,
                )
            }),
            None => Ok(RegistrationSpikeConfig::default()),
        }
    }

    pub async fn set_config(
        ctx: &ServiceContext<'_>,
        config: RegistrationSpikeConfig,
        actor_user_id: i64,
    ) -> Result<RegistrationSpikeConfig> {
        config.validate()?;
        let value = serde_json::to_value(&config).or_raise(|| {
            Error::new(
                "failed to serialize registration spike configuration",
                ErrorType::DatabaseQuery,
            )
        })?;
        let ts = now();
        let existing = PlatformSetting::find_by_id(REGISTRATION_SPIKE_SETTING_KEY)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load registration spike configuration",
                    ErrorType::DatabaseQuery,
                )
            })?;
        match existing {
            Some(_) => {
                platform_setting::ActiveModel {
                    key: Set(str!(REGISTRATION_SPIKE_SETTING_KEY)),
                    value: Set(value),
                    updated_at: Set(ts),
                    updated_by: Set(Some(actor_user_id)),
                }
                .update(ctx.transaction())
                .await
            }
            None => {
                platform_setting::ActiveModel {
                    key: Set(str!(REGISTRATION_SPIKE_SETTING_KEY)),
                    value: Set(value),
                    updated_at: Set(ts),
                    updated_by: Set(Some(actor_user_id)),
                }
                .insert(ctx.transaction())
                .await
            }
        }
        .or_raise(|| {
            Error::new(
                "failed to save registration spike configuration",
                ErrorType::DatabaseQuery,
            )
        })?;
        Ok(config)
    }

    pub async fn check_and_flag_registration(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        ip_address: IpAddr,
    ) -> Result<Option<i64>> {
        let config = Self::get_config(ctx).await?;
        if !config.enabled {
            return Ok(None);
        }

        let make_error = || {
            Error::new(
                "failed to evaluate registration spike",
                ErrorType::ModerationReview,
            )
        };

        let current_time = now();
        let window_start = current_time - Duration::minutes(config.window_minutes);
        let baseline_start = window_start
            - Duration::minutes(config.window_minutes * config.baseline_windows);

        let recent_count = User::find()
            .filter(
                Condition::all()
                    .add(user::Column::UserType.eq(UserType::Regular))
                    .add(user::Column::CreatedAt.gte(window_start)),
            )
            .count(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let baseline_total = User::find()
            .filter(
                Condition::all()
                    .add(user::Column::UserType.eq(UserType::Regular))
                    .add(user::Column::CreatedAt.gte(baseline_start))
                    .add(user::Column::CreatedAt.lt(window_start)),
            )
            .count(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let evaluation =
            evaluate_registration_spike(recent_count, baseline_total, &config);
        if !evaluation.is_spike {
            return Ok(None);
        }

        let dedupe_key = registration_spike_dedupe_key(user_id);
        let existing = ModerationReviewItem::find()
            .filter(moderation_review_item::Column::DedupeKey.eq(dedupe_key.clone()))
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;
        if let Some(item) = existing {
            return Ok(Some(item.review_item_id));
        }

        let item = ItemActiveModel {
            site_id: Set(None),
            item_type: Set(str!("registration_spike")),
            object_type: Set(str!("user")),
            object_id: Set(user_id.to_string()),
            filter_id: Set(None),
            field: Set(Some(str!("registration_volume"))),
            status: Set(str!("open")),
            dedupe_key: Set(dedupe_key),
            occurrence_count: Set(1),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::RegistrationSpikeFlag {
                user_id,
                review_item_id: item.review_item_id,
                recent_count: evaluation.recent_count as i64,
                baseline_average: evaluation.baseline_average,
                threshold: evaluation.threshold,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(Some(item.review_item_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluate_registration_spike_respects_floor_and_multiplier() {
        let config = RegistrationSpikeConfig {
            enabled: true,
            window_minutes: 60,
            baseline_windows: 24,
            min_window_count: 10,
            spike_multiplier: 3.0,
        };

        // Below minimum count floor even with zero baseline.
        let below_floor = evaluate_registration_spike(9, 0, &config);
        assert!(!below_floor.is_spike);
        assert_eq!(below_floor.threshold, 10.0);

        // Meets minimum floor with quiet baseline -> spike.
        let quiet_spike = evaluate_registration_spike(10, 24, &config);
        assert!(quiet_spike.is_spike);
        assert_eq!(quiet_spike.baseline_average, 1.0);
        assert_eq!(quiet_spike.threshold, 10.0);

        // Busy baseline (avg 10/hr -> threshold 30/hr).
        let normal_busy = evaluate_registration_spike(25, 240, &config);
        assert!(!normal_busy.is_spike);
        assert_eq!(normal_busy.baseline_average, 10.0);
        assert_eq!(normal_busy.threshold, 30.0);

        let busy_spike = evaluate_registration_spike(30, 240, &config);
        assert!(busy_spike.is_spike);

        // Disabled config never triggers.
        let disabled = RegistrationSpikeConfig {
            enabled: false,
            ..config
        };
        assert!(!evaluate_registration_spike(500, 0, &disabled).is_spike);
    }

    #[test]
    fn config_validation_rejects_out_of_bounds_values() {
        assert!(RegistrationSpikeConfig::default().validate().is_ok());
        assert!(
            RegistrationSpikeConfig {
                window_minutes: 0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            RegistrationSpikeConfig {
                baseline_windows: 0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            RegistrationSpikeConfig {
                min_window_count: 0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            RegistrationSpikeConfig {
                spike_multiplier: 1.0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn registration_spike_dedupe_key_is_64_hex_chars_and_deterministic() {
        let key1 = registration_spike_dedupe_key(42);
        let key2 = registration_spike_dedupe_key(42);
        let other = registration_spike_dedupe_key(43);
        assert_eq!(key1.len(), 64);
        assert!(key1.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(key1, key2);
        assert_ne!(key1, other);
    }
}
