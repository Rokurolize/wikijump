use crate::services::read_later::ReadLaterEntry;
use crate::services::user::WikijumpUserOutput;
use crate::services::user_contributions::UserContributionItem;
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RevisionErasureMode {
    #[default]
    AnonymizeAuthor,
    RetainPseudonymousHandle,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct GdprRetentionPolicy {
    pub login_history_retention_days: u32,
    pub email_token_retention_days: u32,
    pub revision_erasure_mode: RevisionErasureMode,
}

impl Default for GdprRetentionPolicy {
    fn default() -> Self {
        Self {
            login_history_retention_days: 90,
            email_token_retention_days: 30,
            revision_erasure_mode: RevisionErasureMode::AnonymizeAuthor,
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct ExportUserDataInput {
    pub user_id: i64,
    pub actor_user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct GdprLoginHistoryEntry {
    pub outcome: String,
    pub ip_address: String,
    pub user_agent: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GdprVoteEntry {
    pub page_id: i64,
    pub rating_system: String,
    pub value: i16,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GdprNotificationEntry {
    pub notification_id: i64,
    pub site_id: Option<i64>,
    pub kind: String,
    pub title: String,
    pub body: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub read_at: Option<OffsetDateTime>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct GdprUserExport {
    pub request_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub exported_at: OffsetDateTime,
    pub profile: WikijumpUserOutput,
    pub login_history: Vec<GdprLoginHistoryEntry>,
    pub contributions: Vec<UserContributionItem>,
    pub votes: Vec<GdprVoteEntry>,
    pub read_later: Vec<ReadLaterEntry>,
    pub notifications: Vec<GdprNotificationEntry>,
    pub content_warning_tags: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct EraseUserDataInput {
    pub user_id: i64,
    pub actor_user_id: i64,
    pub ip_address: IpAddr,
    #[serde(default)]
    pub revision_erasure_mode: RevisionErasureMode,
    #[serde(default)]
    pub self_delete: bool,
    pub reason: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct GdprErasureSummary {
    pub sessions_revoked: u64,
    pub page_revisions_anonymized: u64,
    pub file_revisions_anonymized: u64,
    pub forum_post_revisions_anonymized: u64,
    pub votes_anonymized: u64,
    pub attributions_removed: u64,
    pub read_later_deleted: u64,
    pub notifications_deleted: u64,
    pub drafts_deleted: u64,
    pub email_tokens_deleted: u64,
    pub login_history_ips_scrubbed: u64,
    pub account_deleted: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct EraseUserDataOutput {
    pub request_id: i64,
    pub user_id: i64,
    pub revision_erasure_mode: RevisionErasureMode,
    pub summary: GdprErasureSummary,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UpdatePrivacyPreferencesInput {
    pub user_id: i64,
    #[serde(default)]
    pub analytics_opt_out: Option<bool>,
    #[serde(default)]
    pub accept_privacy_policy_version: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PrivacyPreferencesOutput {
    pub user_id: i64,
    pub analytics_opt_out: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub data_processing_consent_at: Option<OffsetDateTime>,
    pub privacy_policy_version: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListGdprRequestsInput {
    pub user_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GdprRequestRecord {
    pub request_id: i64,
    pub user_id: i64,
    pub request_type: String,
    pub status: String,
    pub anonymize_revisions: bool,
    pub reason: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub requested_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub completed_at: Option<OffsetDateTime>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct RetentionPurgeOutput {
    pub login_history_purged: u64,
    pub email_tokens_purged: u64,
}
