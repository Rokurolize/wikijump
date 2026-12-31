use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use time::OffsetDateTime;

/// Privacy-preserving IP ban modes:
/// - `HashedExact`: keyed hash of a single normalized IP (safe for site admins without exposing raw IPs).
/// - `HashedSubnetV4_24`: keyed hash of an IPv4 `/24` bucket (site-admin range ban without raw IPs).
/// - `HashedSubnetV6_48`: keyed hash of an IPv6 `/48` bucket (site-admin range ban without raw IPs).
/// - `CidrRange`: explicit IPv4/IPv6 CIDR range ban (platform-admin / CheckUser scope only, with prefix floors).
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IpBanMode {
    HashedExact,
    HashedSubnetV4_24,
    HashedSubnetV6_48,
    CidrRange,
}

impl IpBanMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HashedExact => "hashed_exact",
            Self::HashedSubnetV4_24 => "hashed_subnet_v4_24",
            Self::HashedSubnetV6_48 => "hashed_subnet_v6_48",
            Self::CidrRange => "cidr_range",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "hashed_exact" => Some(Self::HashedExact),
            "hashed_subnet_v4_24" => Some(Self::HashedSubnetV4_24),
            "hashed_subnet_v6_48" => Some(Self::HashedSubnetV6_48),
            "cidr_range" => Some(Self::CidrRange),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateHashedIpBanInput {
    pub site_id: Option<i64>,
    pub target_ip: IpAddr,
    /// When true, bans the `/24` (IPv4) or `/48` (IPv6) hashed bucket instead of just the single IP.
    #[serde(default)]
    pub subnet_bucket: bool,
    pub reason: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateCidrIpBanInput {
    pub site_id: Option<i64>,
    pub cidr: String,
    pub reason: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevokeIpBanInput {
    pub ip_ban_id: i64,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListIpBansInput {
    #[serde(default)]
    pub site_id: Option<i64>,
    #[serde(default)]
    pub include_revoked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckIpBanInput {
    pub site_id: Option<i64>,
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckIpBanOutput {
    pub banned: bool,
    pub matched_ban: Option<IpBanView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpBanView {
    pub ip_ban_id: i64,
    pub site_id: Option<i64>,
    pub ban_mode: IpBanMode,
    pub display_label: String,
    pub reason: String,
    pub created_by: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<OffsetDateTime>,
    pub revoked_by: Option<i64>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

fn default_loopback() -> IpAddr {
    IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
}

#[cfg(test)]
mod tests;
