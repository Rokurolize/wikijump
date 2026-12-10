use crate::services::moderation_review::{
    ModerationReviewItemListView, ModerationReviewItemView,
};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Deserialize, Debug, Clone)]
pub struct CreateReport {
    pub object_type: String,
    pub object_id: String,
    pub reason: String,
    pub body: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ReportCreateView {
    pub report_id: i64,
    pub created: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListReports {
    pub site_id: Option<i64>,
    pub status: Option<String>,
    pub object_type: Option<String>,
    pub cursor: Option<i64>,
    pub limit: Option<u64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetReport {
    pub report_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ResolveReport {
    pub report_id: i64,
    pub outcome: String,
    pub resolution_note: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetUserReportFlag {
    pub target_user_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserReportFlagView {
    pub flagged: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RetractUserReportFlag {
    pub target_user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserReportFlagRetractView {
    pub retracted: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetMessageReportFlag {
    pub record_id: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageReportFlagView {
    pub flagged: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RetractMessageReportFlag {
    pub record_id: String,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageReportFlagRetractView {
    pub retracted: bool,
}
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ReportUserIdentityView {
    pub user_id: i64,
    pub user_name: Option<String>,
    pub user_slug: Option<String>,
    pub state: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ReportMessageContextView {
    pub record_id: String,
    pub subject: String,
    pub sender: ReportUserIdentityView,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub retracted_at: Option<time::OffsetDateTime>,
    pub body_html: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ReportSubjectView {
    pub object_type: String,
    pub object_id: String,
    pub user: Option<ReportUserIdentityView>,
    pub message: Option<ReportMessageContextView>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ReportAuditEventView {
    pub event_id: i64,
    pub event_type: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    pub actor_user_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip_address: Option<IpAddr>,
    pub object_type: Option<String>,
    pub object_id: Option<String>,
    pub reason: Option<String>,
    pub outcome: Option<String>,
    pub resolution_note: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ReportDetailView {
    pub item: ModerationReviewItemView,
    pub reporter: ReportUserIdentityView,
    pub subject: ReportSubjectView,
    pub audit_events: Vec<ReportAuditEventView>,
    pub prior_resolved_reports: Vec<ModerationReviewItemView>,
}

pub type ReportListView = ModerationReviewItemListView;
pub type ReportView = ModerationReviewItemView;
