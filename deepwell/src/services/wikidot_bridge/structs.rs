use crate::models::wikidot_user_bridge::Model as WikidotUserBridgeModel;
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use time::{Date, OffsetDateTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WikidotBridgeSyncStatus {
    Pending,
    Synced,
    Error,
    Paused,
}

impl WikidotBridgeSyncStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Synced => "synced",
            Self::Error => "error",
            Self::Paused => "paused",
        }
    }
}

impl FromStr for WikidotBridgeSyncStatus {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "pending" => Ok(Self::Pending),
            "synced" => Ok(Self::Synced),
            "error" => Ok(Self::Error),
            "paused" => Ok(Self::Paused),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WikidotBridgeVerificationMethod {
    ClaimToken,
    StaffLink,
    PostBackfillSync,
}

impl WikidotBridgeVerificationMethod {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClaimToken => "claim_token",
            Self::StaffLink => "staff_link",
            Self::PostBackfillSync => "post_backfill_sync",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikidotUserSnapshot {
    pub wikidot_user_id: i32,
    pub name: String,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub real_name: Option<String>,
    #[serde(default)]
    pub gender: Option<String>,
    #[serde(default)]
    pub birthday: Option<Date>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub biography: Option<String>,
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub karma: i16,
    #[serde(default)]
    pub is_pro: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LinkWikidotBridgeInput {
    pub wikijump_user_id: i64,
    pub snapshot: WikidotUserSnapshot,
    #[serde(default = "default_sync_profile_fields")]
    pub sync_profile_fields: bool,
    #[serde(default = "default_verified_via")]
    pub verified_via: WikidotBridgeVerificationMethod,
}

const fn default_sync_profile_fields() -> bool {
    true
}

const fn default_verified_via() -> WikidotBridgeVerificationMethod {
    WikidotBridgeVerificationMethod::PostBackfillSync
}

#[derive(Debug, Clone, Deserialize)]
pub struct SyncWikidotBridgeInput {
    pub wikijump_user_id: i64,
    pub snapshot: WikidotUserSnapshot,
    #[serde(default)]
    pub overwrite_existing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikidotBridgeView {
    pub bridge_id: i64,
    pub wikijump_user_id: i64,
    pub wikidot_user_id: i32,
    pub wikidot_username: String,
    pub wikidot_slug: String,
    pub sync_profile_fields: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_synced_at: Option<OffsetDateTime>,
    pub last_sync_status: String,
    pub last_sync_error: Option<String>,
    pub verified_via: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
}

impl From<WikidotUserBridgeModel> for WikidotBridgeView {
    fn from(model: WikidotUserBridgeModel) -> Self {
        Self {
            bridge_id: model.bridge_id,
            wikijump_user_id: model.wikijump_user_id,
            wikidot_user_id: model.wikidot_user_id,
            wikidot_username: model.wikidot_username,
            wikidot_slug: model.wikidot_slug,
            sync_profile_fields: model.sync_profile_fields,
            last_synced_at: model.last_synced_at,
            last_sync_status: model.last_sync_status,
            last_sync_error: model.last_sync_error,
            verified_via: model.verified_via,
            created_at: model.created_at,
            updated_at: model.updated_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileSyncPlan {
    pub real_name: Option<String>,
    pub gender: Option<String>,
    pub birthday: Option<Date>,
    pub location: Option<String>,
    pub biography: Option<String>,
    pub website: Option<String>,
    pub updated_fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikidotBridgeSyncResult {
    pub bridge: WikidotBridgeView,
    pub created_post_backfill_record: bool,
    pub updated_fields: Vec<String>,
}
