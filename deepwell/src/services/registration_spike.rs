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
    use crate::services::user::test_support::Script;
    use serde_json::json;
    use std::net::Ipv4Addr;
    use time::OffsetDateTime;

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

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
    #[test]
    fn missing_baseline_leaves_only_the_minimum_count() {
        let config = RegistrationSpikeConfig {
            baseline_windows: 0,
            ..Default::default()
        };
        let evaluation = evaluate_registration_spike(10, 500, &config);
        assert!(evaluation.is_spike);
        assert_eq!(evaluation.baseline_average, 0.0);
        assert_eq!(evaluation.threshold, 10.0);
    }

    #[test]
    fn config_limits_are_inclusive() {
        let config =
            |window_minutes, baseline_windows, min_window_count, spike_multiplier| {
                RegistrationSpikeConfig {
                    enabled: true,
                    window_minutes,
                    baseline_windows,
                    min_window_count,
                    spike_multiplier,
                }
            };
        for accepted in [config(1, 1, 1, 1.5), config(1440, 168, 1, 100.0)] {
            assert!(accepted.validate().is_ok());
        }
        for (refused, message) in [
            (config(1441, 24, 10, 3.0), "window_minutes"),
            (config(60, 169, 10, 3.0), "baseline_windows"),
            (config(60, 24, 0, 3.0), "min_window_count"),
            (config(60, 24, 10, 1.49), "spike_multiplier"),
            (config(60, 24, 10, f64::NAN), "spike_multiplier"),
            (config(60, 24, 10, f64::INFINITY), "spike_multiplier"),
        ] {
            let error = refused.validate().unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest);
            assert!(error.message.starts_with(message), "{message}");
        }
    }

    fn strict_config() -> RegistrationSpikeConfig {
        RegistrationSpikeConfig {
            window_minutes: 30,
            ..Default::default()
        }
    }

    fn setting(value: serde_json::Value) -> platform_setting::Model {
        platform_setting::Model {
            key: str!(REGISTRATION_SPIKE_SETTING_KEY),
            value,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            updated_by: None,
        }
    }

    fn stored_config() -> platform_setting::Model {
        setting(serde_json::to_value(strict_config()).unwrap())
    }

    #[tokio::test]
    async fn stored_config_replaces_the_defaults() {
        for (stored, expected) in [
            (vec![stored_config()], strict_config()),
            (vec![], RegistrationSpikeConfig::default()),
        ] {
            let (config, sql) = Script::default()
                .rows(stored)
                .run(RegistrationSpikeService::get_config)
                .await;
            assert_eq!(config.unwrap(), expected);
            assert!(sql[0].contains(r#""key" = 'registration_spike_detection'"#));
        }
    }

    #[tokio::test]
    async fn unreadable_stored_config_is_an_error() {
        let (config, _) = Script::default()
            .rows([setting(json!({ "enabled": "yes" }))])
            .run(RegistrationSpikeService::get_config)
            .await;
        let error = config.unwrap_err();
        assert_eq!(error.error_type, ErrorType::DatabaseQuery);
        assert!(error.message.contains("invalid"));
    }

    async fn save_config(ctx: &ServiceContext<'_>) -> Result<RegistrationSpikeConfig> {
        RegistrationSpikeService::set_config(ctx, strict_config(), 7).await
    }

    #[tokio::test]
    async fn saved_config_updates_or_creates_the_setting_with_its_author() {
        let value = stored_config().value;

        let updating = Script::default()
            .rows([setting(json!({}))])
            .rows([stored_config()]);
        let (saved, sql) = updating.run(save_config).await;
        assert_eq!(saved.unwrap(), strict_config());
        assert!(sql[1].starts_with(&format!(
            r#"UPDATE "platform_setting" SET "value" = '{value}', "#
        )));
        assert!(sql[1].contains(r#""updated_by" = 7 WHERE"#));
        assert!(sql[1].contains(r#""key" = 'registration_spike_detection'"#));

        let creating = Script::default().no_rows().rows([stored_config()]);
        let (saved, sql) = creating.run(save_config).await;
        assert_eq!(saved.unwrap(), strict_config());
        assert!(sql[1].starts_with(r#"INSERT INTO "platform_setting""#));
        assert!(
            sql[1].contains(&format!("('registration_spike_detection', '{value}', '"))
        );
        assert!(sql[1].contains("', 7)"));

        for script in [updating, creating] {
            script
                .assert_failures_surface(ErrorType::DatabaseQuery, save_config)
                .await;
        }
    }

    #[tokio::test]
    async fn invalid_config_is_never_saved() {
        let config = RegistrationSpikeConfig {
            min_window_count: 0,
            ..Default::default()
        };
        let (saved, sql) = Script::default()
            .run(async |ctx| RegistrationSpikeService::set_config(ctx, config, 7).await)
            .await;
        assert_eq!(saved.unwrap_err().error_type, ErrorType::BadRequest);
        assert!(sql.is_empty());
    }

    fn review_item() -> moderation_review_item::Model {
        moderation_review_item::Model {
            review_item_id: 11,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            resolved_at: None,
            site_id: None,
            item_type: str!("registration_spike"),
            object_type: str!("user"),
            object_id: str!("42"),
            filter_id: None,
            field: Some(str!("registration_volume")),
            status: str!("open"),
            resolution_outcome: None,
            resolved_by: None,
            resolution_note: None,
            dedupe_key: registration_spike_dedupe_key(42),
            occurrence_count: 1,
            reporter_user_id: None,
            report_reason: None,
            report_body: None,
            resolution_note_visibility: str!("reviewer_only"),
            vandalism_score_id: None,
        }
    }

    async fn check(ctx: &ServiceContext<'_>) -> Result<Option<i64>> {
        RegistrationSpikeService::check_and_flag_registration(ctx, 42, IP).await
    }

    fn registrations(recent: i64, baseline: i64) -> Script {
        Script::default()
            .no_rows()
            .value("num_items", recent)
            .value("num_items", baseline)
    }

    #[tokio::test]
    async fn registration_during_a_spike_opens_a_review_item() {
        let script = registrations(10, 24)
            .no_rows()
            .rows([review_item()])
            .value("event_id", 1i64);
        let (flagged, sql) = script.run(check).await;
        assert_eq!(flagged.unwrap(), Some(11));
        let since = r#""user"."created_at" >= '"#;
        let until = r#""user"."created_at" < '"#;
        assert!(sql[1].contains(since) && !sql[1].contains(until));
        assert!(sql[2].contains(since) && sql[2].contains(until));
        let dedupe_key = registration_spike_dedupe_key(42);
        assert!(sql[3].contains(&format!(r#""dedupe_key" = '{dedupe_key}'"#)));
        assert!(sql[4].starts_with(r#"INSERT INTO "moderation_review_item""#));
        assert!(sql[4].contains(&format!(
            "(NULL, 'registration_spike', 'user', '42', NULL, 'registration_volume', 'open', '{dedupe_key}', 1)"
        )));
        assert!(sql[5].contains("'registration.spike_flag'"));

        for (index, expected) in [
            (0, ErrorType::DatabaseQuery),
            (1, ErrorType::ModerationReview),
            (2, ErrorType::ModerationReview),
            (3, ErrorType::ModerationReview),
            (4, ErrorType::ModerationReview),
            (5, ErrorType::ModerationReview),
        ] {
            let (flagged, _) = script.failing_at(index).run(check).await;
            assert_eq!(flagged.unwrap_err().error_type, expected, "{index}");
        }
    }

    #[tokio::test]
    async fn flagged_registration_is_not_flagged_again() {
        let (flagged, sql) = registrations(10, 0).rows([review_item()]).run(check).await;
        assert_eq!(flagged.unwrap(), Some(11));
        assert!(sql.iter().all(|sql| sql.starts_with("SELECT")));
    }

    #[tokio::test]
    async fn ordinary_registration_volume_flags_nothing() {
        for script in [registrations(9, 0), registrations(29, 240)] {
            let (flagged, sql) = script.run(check).await;
            assert_eq!(flagged.unwrap(), None);
            assert!(sql.iter().all(|sql| sql.starts_with("SELECT")));
        }
    }

    #[tokio::test]
    async fn disabled_detection_does_not_count_registrations() {
        let disabled = RegistrationSpikeConfig {
            enabled: false,
            ..Default::default()
        };
        let (flagged, sql) = Script::default()
            .rows([setting(serde_json::to_value(disabled).unwrap())])
            .run(check)
            .await;
        assert_eq!(flagged.unwrap(), None);
        assert!(sql[0].contains(r#"FROM "platform_setting""#));
    }
}
