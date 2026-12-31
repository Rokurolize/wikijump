use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserGrantInput {
    #[serde(default)]
    pub site_id: Option<i64>,
    pub user_id: i64,
    pub acknowledgment_text: String,
    pub reason: String,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserRevokeGrantInput {
    pub grant_id: i64,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserGrantView {
    pub grant_id: i64,
    pub site_id: Option<i64>,
    pub user_id: i64,
    pub granted_by: i64,
    pub acknowledgment_text: String,
    pub reason: String,
    #[serde(with = "time::serde::rfc3339")]
    pub granted_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<OffsetDateTime>,
    pub revoked_by: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserUnmaskUserInput {
    #[serde(default)]
    pub site_id: Option<i64>,
    pub target_user_id: i64,
    pub public_reason: String,
    #[serde(default)]
    pub lookback_days: Option<u32>,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserUserIpActivity {
    pub ip_address: String,
    pub user_agent: String,
    pub event_count: u64,
    #[serde(with = "time::serde::rfc3339")]
    pub first_seen_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub last_seen_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserIpMatch {
    pub user_id: i64,
    pub ip_address: String,
    pub event_count: u64,
    #[serde(with = "time::serde::rfc3339")]
    pub last_seen_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserUnmaskUserOutput {
    pub log_id: i64,
    pub target_user_id: i64,
    pub public_reason: String,
    pub ip_activity: Vec<CheckUserUserIpActivity>,
    pub correlated_users: Vec<CheckUserIpMatch>,
    pub notice: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserUnmaskIpInput {
    #[serde(default)]
    pub site_id: Option<i64>,
    pub target_ip: IpAddr,
    pub public_reason: String,
    #[serde(default)]
    pub lookback_days: Option<u32>,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserUnmaskIpOutput {
    pub log_id: i64,
    pub target_ip: String,
    pub public_reason: String,
    pub matched_users: Vec<CheckUserIpMatch>,
    pub notice: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserLogQuery {
    #[serde(default)]
    pub site_id: Option<i64>,
    #[serde(default)]
    pub limit: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckUserLogEntry {
    pub log_id: i64,
    pub site_id: Option<i64>,
    pub investigator_id: i64,
    pub target_type: String,
    pub target_user_id: Option<i64>,
    pub target_ip_label: Option<String>,
    pub public_reason: String,
    pub result_count: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

fn default_loopback() -> IpAddr {
    IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
}

#[cfg(test)]
mod tests;
