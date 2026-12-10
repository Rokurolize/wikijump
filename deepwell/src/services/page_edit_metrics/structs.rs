use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageEditDeniedReason {
    PageLocked,
    PermissionDenied,
    CategoryRestricted,
    SiteBlocked,
    Banned,
    Other,
}

impl PageEditDeniedReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PageLocked => "page_locked",
            Self::PermissionDenied => "permission_denied",
            Self::CategoryRestricted => "category_restricted",
            Self::SiteBlocked => "site_blocked",
            Self::Banned => "banned",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordPageEditDeniedInput {
    pub site_id: i64,
    pub page_id: Option<i64>,
    pub slug: String,
    pub user_id: Option<i64>,
    pub reason: PageEditDeniedReason,
    pub source_ip: Option<IpAddr>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageEditTargetMetricsQuery {
    pub site_id: i64,
    #[serde(default)]
    pub lookback_days: Option<u32>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageEditTargetMetric {
    pub slug: String,
    pub page_id: Option<i64>,
    pub total_attempts: u64,
    pub unique_users: u64,
    pub reason_counts: BTreeMap<String, u64>,
    #[serde(with = "time::serde::rfc3339")]
    pub last_attempted_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageEditDeniedAttemptView {
    pub attempt_id: i64,
    pub site_id: i64,
    pub page_id: Option<i64>,
    pub slug: String,
    pub user_id: Option<i64>,
    pub reason: String,
    #[serde(with = "time::serde::rfc3339")]
    pub attempted_at: OffsetDateTime,
}
