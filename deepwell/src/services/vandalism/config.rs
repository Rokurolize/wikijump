use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::platform_setting::{self, Entity as PlatformSetting};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::utils::now;
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

pub const VANDALISM_CONFIG_KEY: &str = "vandalism_scoring";

fn default_enabled() -> bool {
    true
}

fn default_flag_threshold() -> f64 {
    0.60
}

fn default_model_version() -> String {
    "cluebot-static-v1".to_owned()
}

fn default_heuristic_version() -> String {
    "heuristic-v1".to_owned()
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct VandalismWeights {
    #[serde(default = "default_account_age_weight")]
    pub account_age: f64,
    #[serde(default = "default_membership_age_weight")]
    pub membership_age: f64,
    #[serde(default = "default_contribution_count_weight")]
    pub contribution_count: f64,
    #[serde(default = "default_recent_edit_velocity_weight")]
    pub recent_edit_velocity: f64,
    #[serde(default = "default_recent_forum_velocity_weight")]
    pub recent_forum_velocity: f64,
    #[serde(default = "default_staff_status_weight")]
    pub staff_status: f64,
    #[serde(default = "default_replacement_ratio_weight")]
    pub replacement_ratio: f64,
    #[serde(default = "default_page_owner_weight")]
    pub page_owner: f64,
    #[serde(default = "default_risky_component_weight")]
    pub risky_component: f64,
    #[serde(default = "default_tiered_word_flag_weight")]
    pub tiered_word_flag: f64,
}

fn default_account_age_weight() -> f64 {
    0.18
}
fn default_membership_age_weight() -> f64 {
    0.08
}
fn default_contribution_count_weight() -> f64 {
    0.10
}
fn default_recent_edit_velocity_weight() -> f64 {
    0.12
}
fn default_recent_forum_velocity_weight() -> f64 {
    0.06
}
fn default_staff_status_weight() -> f64 {
    -0.20
}
fn default_replacement_ratio_weight() -> f64 {
    0.28
}
fn default_page_owner_weight() -> f64 {
    -0.15
}
fn default_risky_component_weight() -> f64 {
    0.06
}
fn default_tiered_word_flag_weight() -> f64 {
    0.10
}

impl Default for VandalismWeights {
    fn default() -> Self {
        Self {
            account_age: default_account_age_weight(),
            membership_age: default_membership_age_weight(),
            contribution_count: default_contribution_count_weight(),
            recent_edit_velocity: default_recent_edit_velocity_weight(),
            recent_forum_velocity: default_recent_forum_velocity_weight(),
            staff_status: default_staff_status_weight(),
            replacement_ratio: default_replacement_ratio_weight(),
            page_owner: default_page_owner_weight(),
            risky_component: default_risky_component_weight(),
            tiered_word_flag: default_tiered_word_flag_weight(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct VandalismConfig {
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub disabled_site_ids: Vec<i64>,
    #[serde(default = "default_flag_threshold")]
    pub flag_threshold: f64,
    #[serde(default)]
    pub weights: VandalismWeights,
    #[serde(default = "default_model_version")]
    pub model_version: String,
    #[serde(default = "default_heuristic_version")]
    pub heuristic_version: String,
    #[serde(default)]
    pub automatic_action_enabled: bool,
}

impl Default for VandalismConfig {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
            disabled_site_ids: Vec::new(),
            flag_threshold: default_flag_threshold(),
            weights: VandalismWeights::default(),
            model_version: default_model_version(),
            heuristic_version: default_heuristic_version(),
            automatic_action_enabled: false,
        }
    }
}

#[derive(Debug)]
pub struct VandalismConfigService;

impl VandalismConfigService {
    pub async fn get(ctx: &ServiceContext<'_>) -> Result<VandalismConfig> {
        let row = PlatformSetting::find_by_id(VANDALISM_CONFIG_KEY)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query vandalism scoring platform configuration",
                    ErrorType::DatabaseQuery,
                )
            })?;

        match row {
            None => Ok(VandalismConfig::default()),
            Some(model) => {
                let config = serde_json::from_value(model.value).or_raise(|| {
                    Error::new(
                        "vandalism scoring platform configuration is malformed",
                        ErrorType::DatabaseQuery,
                    )
                })?;
                Ok(config)
            }
        }
    }

    pub async fn scoring_enabled(ctx: &ServiceContext<'_>, site_id: i64) -> Result<bool> {
        let config = Self::get(ctx).await?;
        Ok(config.enabled && !config.disabled_site_ids.contains(&site_id))
    }

    pub async fn set(
        ctx: &ServiceContext<'_>,
        actor_user_id: i64,
        config: &VandalismConfig,
        ip_address: IpAddr,
    ) -> Result<()> {
        let previous = Self::get(ctx).await?;
        let value = serde_json::to_value(config).or_raise(|| {
            Error::new(
                "failed to serialize vandalism scoring platform configuration",
                ErrorType::BadRequest,
            )
        })?;
        let txn = ctx.transaction();
        let existing = PlatformSetting::find_by_id(VANDALISM_CONFIG_KEY)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query vandalism scoring platform configuration",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let active = platform_setting::ActiveModel {
            key: Set(VANDALISM_CONFIG_KEY.to_owned()),
            value: Set(value),
            updated_at: Set(now()),
            updated_by: Set(Some(actor_user_id)),
        };
        match existing {
            Some(_) => {
                active.update(txn).await.or_raise(|| {
                    Error::new(
                        "failed to update vandalism scoring platform configuration",
                        ErrorType::DatabaseQuery,
                    )
                })?;
            }
            None => {
                active.insert(txn).await.or_raise(|| {
                    Error::new(
                        "failed to insert vandalism scoring platform configuration",
                        ErrorType::DatabaseQuery,
                    )
                })?;
            }
        }

        let previous_json = serde_json::to_string(&previous).unwrap_or_default();
        let new_json = serde_json::to_string(config).unwrap_or_default();
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PlatformSettingUpdate {
                user_id: actor_user_id,
                key: VANDALISM_CONFIG_KEY,
                previous_value: Some(&previous_json),
                new_value: Some(&new_json),
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit vandalism scoring configuration update",
                ErrorType::AuditLog,
            )
        })?;

        Ok(())
    }
}
