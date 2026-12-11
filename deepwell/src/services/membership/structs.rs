/*
 * services/membership/structs.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MembershipJoinOutcome {
    Joined,
    AlreadyMember,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MembershipPasswordOutcome {
    Joined,
    AlreadyMember,
    WrongPassword,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MembershipApplicationOutcome {
    Submitted,
    Declined,
    UnderageTempBanned,
    CooldownActive,
    RequiredPageNotRead,
    AlreadyApplied,
    AlreadyMember,
    NoText,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum MembershipEmailInvitationOutcome {
    Accepted {
        site_name: String,
        site_slug: String,
    },
    AlreadyMember,
    Unavailable,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MembershipEmailInvitationView {
    pub invitation_id: i64,
    pub site_id: i64,
    pub site_name: String,
    pub site_slug: String,
    pub sender_user_id: i64,
    pub sender_user_name: String,
    pub sender_profile_url: String,
    pub recipient_name: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MembershipEmailInvitationCreation {
    pub invitation_id: i64,
    pub hash: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MembershipEmailInvitationListView {
    pub invitation_id: i64,
    pub site_id: i64,
    pub email: String,
    pub recipient_name: String,
    pub sender_user_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateMembershipEmailInvitation<'a> {
    pub site_id: i64,
    pub sender_user_id: i64,
    pub email: &'a str,
    pub recipient_name: &'a str,
    pub message: &'a str,
    pub to_contacts: bool,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AcceptMembershipEmailInvitation {
    pub page_id: i64,
    pub last_revision_id: i64,
    pub action_index: usize,
    pub action_fingerprint: String,
    pub hash: String,
    pub ip_address: std::net::IpAddr,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MembershipApplicationStatus {
    Pending,
    Accepted,
    Declined,
    Withdrawn,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ListSiteMembers {
    pub site_id: i64,
    pub user_id: Option<i64>,
    pub search: Option<String>,
    pub offset: Option<u64>,
    pub limit: Option<u64>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteMemberRoleView {
    pub role_id: i64,
    pub name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub assigned_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<time::OffsetDateTime>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteMemberView {
    pub user_id: i64,
    pub user_name: Option<String>,
    pub user_slug: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub joined_at: time::OffsetDateTime,
    pub accepted: crate::services::relation::SiteMemberAccepted,
    pub roles: Vec<SiteMemberRoleView>,
    pub is_staff: bool,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PromoteSiteMember {
    pub site_id: i64,
    pub user_id: Option<i64>,
    pub member_query: Option<String>,
    pub role_name: String,
    pub ip_address: std::net::IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PromoteSiteMemberOutput {
    pub user_id: i64,
    pub user_name: Option<String>,
    pub role_id: i64,
    pub role_name: String,
    pub already_held: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteMemberListView {
    pub members: Vec<SiteMemberView>,
    pub total: u64,
    pub offset: u64,
    pub limit: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ApplicationPreviousAttemptView {
    pub relation_id: i64,
    pub status: MembershipApplicationStatus,
    pub comment: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub submitted_at: time::OffsetDateTime,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ApplicationRevocationView {
    pub relation_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub revoked_at: time::OffsetDateTime,
    pub revoked_by_user_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ApplicationSiteBanView {
    pub relation_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub lifted_at: Option<time::OffsetDateTime>,
    pub expiration: Option<time::Date>,
    pub public_reason: String,
    pub private_reason: String,
    pub is_active: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ApplicationPreviousUsernameView {
    pub previous_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub changed_at: time::OffsetDateTime,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct MembershipApplicationUserHistory {
    pub previous_applications: Vec<ApplicationPreviousAttemptView>,
    pub previous_revocations: Vec<ApplicationRevocationView>,
    pub previous_site_bans: Vec<ApplicationSiteBanView>,
    pub previous_usernames: Vec<ApplicationPreviousUsernameView>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MembershipApplicationView {
    pub user_id: i64,
    pub user_name: String,
    pub status: MembershipApplicationStatus,
    pub comment: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    #[serde(
        default,
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub submitted_at: Option<time::OffsetDateTime>,
    #[serde(
        default,
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub reviewed_at: Option<time::OffsetDateTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed_by: Option<i64>,
    #[serde(default)]
    pub previously_banned: bool,
    #[serde(default)]
    pub prior_ban_count: u64,
    pub history: MembershipApplicationUserHistory,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListMembershipApplications {
    pub site_id: i64,
    #[serde(default)]
    pub status: Option<MembershipApplicationStatus>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MembershipApplicationData {
    pub status: MembershipApplicationStatus,
    pub comment: String,
    pub reply: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub submitted_at: Option<time::OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub reviewed_at: Option<time::OffsetDateTime>,
    #[serde(default)]
    pub reviewed_by: Option<i64>,
    #[serde(default)]
    pub previously_banned: bool,
    #[serde(default)]
    pub prior_ban_count: u64,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SubmitMembershipApplication {
    pub page_id: i64,
    pub last_revision_id: i64,
    pub action_index: usize,
    pub action_fingerprint: String,
    pub comment: String,
    #[serde(default)]
    pub ip_address: Option<std::net::IpAddr>,
    #[serde(default)]
    pub required_page_read: bool,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct WithdrawMembershipApplication {
    pub site_id: i64,
    pub ip_address: std::net::IpAddr,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetMyMembershipApplication {
    pub site_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct AgeRequirementBanView {
    pub user_id: i64,
    pub user_name: String,
    pub banned_until: Option<time::Date>,
    pub public_reason: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct AgeRequirementBanUpdate {
    pub user_id: i64,
    pub previous_banned_until: Option<time::Date>,
    pub new_banned_until: time::Date,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct AgeRequirementBanReevaluationResult {
    pub site_id: i64,
    pub minimum_age: Option<i16>,
    pub lifted_user_ids: Vec<i64>,
    pub updated_bans: Vec<AgeRequirementBanUpdate>,
    pub unchanged_user_ids: Vec<i64>,
    pub missing_birthday_user_ids: Vec<i64>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SubmitMembershipPassword {
    pub page_id: i64,
    pub last_revision_id: i64,
    pub action_index: usize,
    pub action_fingerprint: String,
    pub password: String,
    pub ip_address: std::net::IpAddr,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MembershipApplicationReviewDecision {
    Accept,
    Decline,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ReviewMembershipApplication {
    pub site_id: i64,
    pub user_id: i64,
    pub decision: MembershipApplicationReviewDecision,
    pub reply: String,
    pub ip_address: std::net::IpAddr,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct JoinMembership {
    pub page_id: i64,
    pub last_revision_id: i64,
    pub action_index: usize,
    pub action_fingerprint: String,
    pub ip_address: std::net::IpAddr,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case", tag = "type")]
pub enum MembershipBrowserAction {
    Join {
        page_id: i64,
        revision_id: i64,
        index: usize,
        fingerprint: String,
    },
    Application {
        page_id: i64,
        revision_id: i64,
        index: usize,
        fingerprint: String,
    },
    Password {
        page_id: i64,
        revision_id: i64,
        index: usize,
        fingerprint: String,
    },
    Invitation {
        page_id: i64,
        revision_id: i64,
        index: usize,
        fingerprint: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MembershipPolicy {
    Open,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinActorState {
    Anonymous,
    Eligible,
    Pending,
    Invited,
    Member,
    Banned,
    Admin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinModuleState {
    Show,
    Hidden,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct GetMembershipHistory {
    pub user_id: i64,
    #[serde(default)]
    pub site_id: Option<i64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MembershipHistoryEntry {
    pub relation_id: i64,
    pub site_id: i64,
    pub site_slug: String,
    pub site_name: String,
    pub user_id: i64,
    pub accepted: crate::services::relation::SiteMemberAccepted,
    pub admitted_by_user_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub joined_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub ended_at: Option<time::OffsetDateTime>,
    pub ended_by_user_id: Option<i64>,
    pub ended_kind: Option<crate::services::relation::SiteMemberRemovalKind>,
    pub ended_reason: Option<String>,
    pub is_active: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MembershipHistoryView {
    pub user_id: i64,
    pub site_id: Option<i64>,
    pub entries: Vec<MembershipHistoryEntry>,
}
