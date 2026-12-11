/*
 * services/audit/structs/mod.rs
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

mod file;
mod forum;
mod membership;
mod moderation;
mod page;
mod settings;
mod site;
mod user;

#[cfg(test)]
mod tests;

pub use self::membership::format_site_member_activity_label;
pub use self::moderation::FilterAuditRule;
pub use self::page::{
    PageCategoryFields, PageEditDenialCause, PageEditDeniedMetadata, PageThemeFields,
    SlugRuleAuditRule,
};
pub use self::site::SiteFields;
pub use self::user::{UpdateMfaOperation, UserFields};

use crate::error::prelude::{Error, ErrorType, Result};
use crate::services::authorization_token::AuthorizedObject;
use crate::services::filter::FilterSummary;
use crate::types::{PageLockType, Permission};
use ftml::layout::Layout;
use sea_orm::prelude::TimeDateTimeWithTimeZone;
use std::borrow::Cow;
use std::net::IpAddr;
use time::Date;

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum AuditEvent<'a> {
    UserCreate {
        user_id: i64,
    },
    UserActivateWikidot {
        user_id: i64,
    },
    UserUpdate {
        user_id: i64,
        previous_fields: UserFields<'a>,
        changed_fields: UserFields<'a>,
    },
    UserUpdateMfa {
        user_id: i64,
        operation: UpdateMfaOperation,
    },
    UserDelete {
        user_id: i64,
        deleting_user_id: i64,
    },
    UserPlatformBanUpdate {
        user_id: i64,
        actor_user_id: i64,
        banned: bool,
        reason: Option<&'a str>,
    },
    UserAnonymize {
        user_id: i64,
        actor_user_id: i64,
        account_deleted: bool,
        reason: &'a str,
    },
    PagesAnonymize {
        site_id: i64,
        actor_user_id: i64,
        target_user_id: Option<i64>,
        page_count: i64,
        reason: &'a str,
    },
    UserConvertMemorial {
        user_id: i64,
        actor_user_id: i64,
    },
    UserMerge {
        source_user_id: i64,
        target_user_id: i64,
        actor_user_id: i64,
        reason: &'a str,
    },
    GdprExport {
        user_id: i64,
        actor_user_id: i64,
    },
    GdprErasure {
        user_id: i64,
        actor_user_id: i64,
        anonymize_revisions: bool,
        reason: &'a str,
    },
    PseudonymRevealed {
        site_id: i64,
        pseudonym_id: i64,
        target_user_id: i64,
        actor_user_id: i64,
        reason: &'a str,
    },
    CheckUserGrantCreated {
        site_id: Option<i64>,
        grant_id: i64,
        target_user_id: i64,
        actor_user_id: i64,
        reason: &'a str,
    },
    CheckUserGrantRevoked {
        site_id: Option<i64>,
        grant_id: i64,
        target_user_id: i64,
        actor_user_id: i64,
    },
    CheckUserUnmask {
        site_id: Option<i64>,
        log_id: i64,
        target_user_id: Option<i64>,
        actor_user_id: i64,
        public_reason: &'a str,
    },
    MassRollbackExecuted {
        site_id: i64,
        batch_id: i64,
        target_user_id: i64,
        actor_user_id: i64,
        reason: &'a str,
    },
    MassRollbackUndone {
        site_id: i64,
        batch_id: i64,
        target_user_id: i64,
        actor_user_id: i64,
    },
    SiteCreationInviteIssued {
        invite_id: i64,
        intended_for_user_id: Option<i64>,
        actor_user_id: i64,
    },
    SiteCreationInviteRevoked {
        invite_id: i64,
        actor_user_id: i64,
    },
    ForumThreadHardDeleted {
        site_id: i64,
        forum_thread_id: i64,
        actor_user_id: i64,
        reason: &'a str,
        deleted_post_count: i64,
    },
    IpBanCreated {
        site_id: Option<i64>,
        ip_ban_id: i64,
        actor_user_id: i64,
        ban_mode: &'a str,
        reason: &'a str,
    },
    IpBanRevoked {
        site_id: Option<i64>,
        ip_ban_id: i64,
        actor_user_id: i64,
    },
    UserBlockCreated {
        blocking_user_id: i64,
        blocked_user_id: i64,
        reason: &'a str,
    },
    UserBlockRemoved {
        blocking_user_id: i64,
        blocked_user_id: i64,
    },
    SiteBanSyncSet {
        target_site_id: i64,
        source_site_id: i64,
        actor_user_id: i64,
    },
    SiteBanSyncRemove {
        target_site_id: i64,
        source_site_id: i64,
        actor_user_id: i64,
        keep_mirrored_bans: bool,
    },
    SiteStaffSyncSet {
        target_site_id: i64,
        source_site_id: i64,
        actor_user_id: i64,
    },
    SiteStaffSyncRemove {
        target_site_id: i64,
        source_site_id: i64,
        actor_user_id: i64,
        keep_synced_roles: bool,
    },
    RegistrationSpikeFlag {
        user_id: i64,
        review_item_id: i64,
        recent_count: i64,
        baseline_average: f64,
        threshold: f64,
    },
    UserCreateSharedIp {
        user_id: i64,
        review_item_id: i64,
        other_user_ids: Vec<i64>,
        total_account_count: i64,
    },
    RepeatedReversionDetected {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        review_item_id: i64,
        revert_count: i64,
        reverted_staff_edit: bool,
        summary: &'a str,
    },
    RepeatedTagChangeDetected {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        review_item_id: i64,
        tag_churn_count: i64,
        reapplied_removed_tags: Vec<String>,
    },
    SiteUsernameRuleCreate {
        user_id: i64,
        site_id: i64,
        rule_id: i64,
        match_kind: &'a str,
        pattern: &'a str,
        reason: &'a str,
    },
    SiteUsernameRuleDelete {
        user_id: i64,
        site_id: i64,
        rule_id: i64,
    },
    VandalismAutoAction {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        action_id: i64,
        review_item_id: i64,
        effective_score: f64,
        actions_summary: &'a str,
    },
    VandalismActionReview {
        actor_user_id: i64,
        site_id: i64,
        page_id: i64,
        action_id: i64,
        review_item_id: i64,
        decision: &'a str,
        note: Option<&'a str>,
    },
    SiteCreate {
        site_id: i64,
        user_id: Option<i64>,
    },
    SiteDelete {
        site_id: i64,
        deleting_user_id: i64,
    },
    SiteUpdate {
        site_id: i64,
        user_id: i64,
        previous_fields: SiteFields<'a>,
        changed_fields: SiteFields<'a>,
    },
    PageCategoryUpdate {
        site_id: i64,
        category_id: i64,
        user_id: i64,
        previous_fields: PageCategoryFields<'a>,
        changed_fields: PageCategoryFields<'a>,
    },
    SiteSettingsExport {
        site_id: i64,
        user_id: i64,
        categories: Vec<String>,
    },
    SiteSettingsImport {
        site_id: i64,
        user_id: i64,
        categories: Vec<String>,
    },
    SiteBanCreate {
        site_id: i64,
        user_id: i64,
        banning_user_id: i64,
        banned_until: Option<Date>,
        public_reason: &'a str,
        private_reason_present: bool,
    },
    BanSearchLookup {
        site_id: i64,
        actor_user_id: i64,
        subject_user_id: Option<i64>,
        outcome: &'a str,
    },
    SiteBanRemove {
        relation_id: i64,
        site_id: i64,
        user_id: i64,
        unbanning_user_id: i64,
        reason: &'a str,
    },
    PageCreate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        category_id: i64,
    },
    PageEdit {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: Option<i64>,
    },
    PageEditDenied {
        user_id: Option<i64>,
        site_id: i64,
        page_id: i64,
        occurrence_count: i32,
        metadata: PageEditDeniedMetadata,
    },
    PageRevisionVisibilityUpdate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
    },
    PageRevisionCommentUpdate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
    },
    PageMove {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        old_slug: &'a str,
        new_slug: &'a str,
    },
    PageDelete {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        page_slug: &'a str,
    },
    PageUndelete {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        category_id: i64,
        page_slug: &'a str,
    },
    PageRollback {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: Option<i64>,
        revision_number: i32,
    },
    PageUndo {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        revision_id: Option<i64>,
        revision_number: i32,
    },
    PageLayoutUpdate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        layout: Option<Layout>,
    },
    PageRatingUpdate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        disabled: bool,
    },
    PageRestrictionUpdate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        source_restricted: bool,
        history_restricted: bool,
    },
    PageLicenseUpdate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        license: Option<&'a str>,
        license_other: Option<&'a str>,
    },
    PageBotAccessUpdate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        bot_access: Option<&'a str>,
    },
    PageLengthExtensionUpdate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        max_source_length_override: Option<i32>,
    },
    WikidotUsernameCapture {
        actor_user_id: i64,
        beneficiary_user_id: i64,
        captured_wikidot_slug: &'a str,
    },
    WikidotUsernameCaptureRelease {
        actor_user_id: i64,
        beneficiary_user_id: i64,
        captured_wikidot_slug: &'a str,
    },
    PageThemeUpdate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        previous_fields: PageThemeFields<'a>,
        changed_fields: PageThemeFields<'a>,
    },
    FileCreate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        file_id: i64,
        revision_id: i64,
    },
    FileEdit {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        file_id: i64,
        revision_id: i64,
    },
    FileSetDescription {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        file_id: i64,
    },
    FileSetLicense {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        file_id: i64,
        license: Option<&'static str>,
    },
    PageVoteAction {
        acting_user_id: i64,
        target_user_id: i64,
        site_id: i64,
        page_id: i64,
        enable: bool,
        reason: &'a str,
    },
    PageVoteBatchAction {
        acting_user_id: i64,
        target_user_id: i64,
        site_id: i64,
        enable: bool,
        affected_votes: i32,
        reason: &'a str,
    },
    FileSetMetadata {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        file_id: i64,
    },
    FileUndelete {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        file_id: i64,
        revision_id: i64,
    },
    FileRollback {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        file_id: i64,
        revision_id: i64,
        revision_number: i32,
    },
    FilterViolation {
        object: ObjectScope,
        info: &'a FilterSummary,
        field: &'a str,
        value: &'a str,
    },
    FilterOverride {
        user_id: i64,
        site_id: Option<i64>,
        object: ObjectScope,
        filters: Vec<FilterSummary>,
        field: &'a str,
        value: &'a str,
    },
    FilterFlag {
        user_id: Option<i64>,
        site_id: Option<i64>,
        review_item_id: i64,
        incidence_id: i64,
        info: &'a FilterSummary,
        object_type: &'a str,
        object_id: &'a str,
        field: &'a str,
        value: &'a str,
    },
    ModerationReviewResolve {
        user_id: i64,
        site_id: Option<i64>,
        review_item_id: i64,
        outcome: &'a str,
        note: Option<&'a str>,
    },
    VandalismFlag {
        user_id: Option<i64>,
        site_id: i64,
        review_item_id: i64,
        score_id: i64,
        page_id: i64,
        revision_id: i64,
        score: f64,
        model_version: &'a str,
        heuristic_version: &'a str,
    },
    ReportCreate {
        user_id: i64,
        review_item_id: i64,
        object_type: &'a str,
        object_id: &'a str,
        reason: &'a str,
    },
    FilterCreate {
        user_id: i64,
        site_id: Option<i64>,
        filter_id: i64,
        after: FilterAuditRule,
    },
    FilterUpdate {
        user_id: i64,
        site_id: Option<i64>,
        filter_id: i64,
        before: FilterAuditRule,
        after: FilterAuditRule,
    },
    FilterDelete {
        user_id: i64,
        site_id: Option<i64>,
        filter_id: i64,
        before: FilterAuditRule,
        after: FilterAuditRule,
    },
    FilterRestore {
        user_id: i64,
        site_id: Option<i64>,
        filter_id: i64,
        before: FilterAuditRule,
        after: FilterAuditRule,
    },
    SlugRuleCreate {
        user_id: i64,
        site_id: i64,
        slug_rule_id: i64,
        after: SlugRuleAuditRule,
    },
    SlugRuleDelete {
        user_id: i64,
        site_id: i64,
        slug_rule_id: i64,
        before: SlugRuleAuditRule,
        after: SlugRuleAuditRule,
    },
    RoleCreate {
        site_id: i64,
        role_id: i64,
        creating_user_id: i64,
    },
    RoleUpdate {
        role_id: i64,
        name: Option<&'a str>,
        description: Option<&'a str>,
        updating_user_id: i64,
    },
    RoleDelete {
        role_id: i64,
        deleting_user_id: i64,
    },
    RoleReparent {
        role_id: i64,
        new_parent_id: Option<i64>,
        reparenting_user_id: i64,
    },
    GrantUserRole {
        user_id: i64,
        role_id: i64,
        assigning_user_id: i64,
        expires_at: Option<TimeDateTimeWithTimeZone>,
    },
    RevokeUserRole {
        user_id: i64,
        role_id: i64,
        revoking_user_id: i64,
    },
    JoinSiteMember {
        user_id: i64,
        site_id: i64,
        joining_user_id: i64,
    },
    LeaveSiteMember {
        user_id: i64,
        site_id: i64,
    },
    RemoveSiteMember {
        user_id: i64,
        site_id: i64,
        removing_user_id: i64,
        reason: &'a str,
    },
    SiteApplicationSubmit {
        site_id: i64,
        user_id: i64,
        outcome: &'a str,
    },
    SiteApplicationPreviouslyBanned {
        site_id: i64,
        user_id: i64,
        prior_ban_count: u64,
        outcome: &'a str,
    },
    SiteApplicationReview {
        site_id: i64,
        user_id: i64,
        reviewer_user_id: i64,
        decision: &'a str,
    },
    SiteApplicationWithdraw {
        site_id: i64,
        user_id: i64,
    },
    ForumPostSetPinnedAuthor {
        site_id: i64,
        forum_thread_id: i64,
        forum_post_id: Option<i64>,
        user_id: i64,
    },
    UpdatePermissions {
        role_id: i64,
        updating_user_id: i64,
        old_permissions: Vec<Permission<'static>>,
        new_permissions: Vec<Permission<'static>>,
    },
    PageLockCreate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        page_lock_id: i64,
        lock_type: PageLockType,
    },
    PageLockRemove {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        page_lock_id: i64,
        lock_type: PageLockType,
    },
    PageLockWhitelistUpdate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        page_lock_id: i64,
        added: Vec<i64>,
        removed: Vec<i64>,
    },
    PageLockReleaseGrant {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        page_lock_id: i64,
        page_lock_release_id: i64,
        target_user_id: i64,
        expires_at: TimeDateTimeWithTimeZone,
    },
    PageLockReleaseRevoke {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        page_lock_id: i64,
        page_lock_release_id: i64,
        target_user_id: i64,
    },
    PageLockReleaseExpire {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        page_lock_id: i64,
        page_lock_release_id: i64,
        target_user_id: i64,
    },
    PageLockReleaseConsume {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        page_lock_id: i64,
        page_lock_release_id: i64,
        revision_id: i64,
    },
    PageHoldCreate {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        page_hold_id: i64,
    },
    PageHoldLift {
        user_id: i64,
        site_id: i64,
        page_id: i64,
        page_hold_id: i64,
    },
    ForumCategoryLockCreate {
        user_id: i64,
        site_id: i64,
        forum_category_id: i64,
        forum_category_lock_id: i64,
        lock_type: String,
    },
    ForumCategoryLockRemove {
        user_id: i64,
        site_id: i64,
        forum_category_id: i64,
        forum_category_lock_id: i64,
        lock_type: String,
    },
    ForumGroupLockCreate {
        user_id: i64,
        site_id: i64,
        forum_group_id: i64,
        forum_group_lock_id: i64,
        lock_type: String,
    },
    ForumGroupLockRemove {
        user_id: i64,
        site_id: i64,
        forum_group_id: i64,
        forum_group_lock_id: i64,
        lock_type: String,
    },
    ForumPostLockCreate {
        user_id: i64,
        site_id: i64,
        forum_post_id: i64,
        forum_post_lock_id: i64,
        lock_type: String,
    },
    ForumPostLockRemove {
        user_id: i64,
        site_id: i64,
        forum_post_id: i64,
        forum_post_lock_id: i64,
        lock_type: String,
    },
    MessageWarrantCreate {
        user_id: i64,
        message_warrant_id: i64,
        disciplinary_item_id: Option<i64>,
        disciplinary_reference: &'a str,
    },
    MessageWarrantExecute {
        user_id: i64,
        message_warrant_id: i64,
        matched_message_count: i64,
    },
    MessageWarrantRevoke {
        user_id: i64,
        message_warrant_id: i64,
    },
    TranslationSourceChanged {
        user_id: Option<i64>,
        source_site_id: i64,
        source_page_id: i64,
        target_site_id: i64,
        target_page_id: i64,
        source_revision_id: Option<i64>,
        change_kind: &'a str,
    },
    AuthorizationTokenCreate {
        user_id: i64,
        object_type: AuthorizedObject,
        description: &'a str,
    },
    AuthorizationTokenVerify {
        token_id: i32,
        object_type: AuthorizedObject,
    },
    AuthorizationTokenRevoke {
        user_id: i64,
        token_id: i32,
        object_type: Option<AuthorizedObject>,
    },
    ImportUser {
        user_id: i32,
        user_slug: Option<&'a str>,
        user_name: Option<&'a str>,
    },
    ImportSite {
        site_id: i64,
        site_slug: &'a str,
        site_name: &'a str,
    },
    ImportSiteRoster {
        site_id: i64,
        member_count: usize,
    },
    ImportPage {
        site_id: i64,
        page_id: i64,
        page_slug: &'a str,
    },
    ImportFile {
        site_id: i64,
        page_id: i64,
        file_id: i64,
        file_name: &'a str,
    },
    ImportFileDelete {
        site_id: i64,
        page_id: i64,
        file_id: i64,
        file_name: &'a str,
    },
    PlatformSettingUpdate {
        user_id: i64,
        key: &'a str,
        previous_value: Option<&'a str>,
        new_value: Option<&'a str>,
    },
    RegistrationPasscodeIssue {
        user_id: i64,
        passcode_id: i64,
        label: Option<&'a str>,
    },
    RegistrationPasscodeRevoke {
        user_id: i64,
        passcode_id: i64,
    },
    AuditMonitorCreate {
        user_id: i64,
        monitor_id: i64,
        site_id: Option<i64>,
        name: &'a str,
    },
    AuditMonitorUpdate {
        user_id: i64,
        monitor_id: i64,
        site_id: Option<i64>,
        name: &'a str,
    },
    AuditMonitorDelete {
        user_id: i64,
        monitor_id: i64,
        site_id: Option<i64>,
        name: &'a str,
    },
}

pub(super) fn make_extract_error(event: &AuditEvent<'_>) -> Error {
    Error::new(
        format!("failed to extract raw audit event from {:#?}", event),
        ErrorType::AuditLog,
    )
}

impl<'a> AuditEvent<'a> {
    pub fn extract(&self, ip_address: IpAddr) -> Result<RawAuditEvent<'a>> {
        match self {
            AuditEvent::UserCreate { .. }
            | AuditEvent::UserActivateWikidot { .. }
            | AuditEvent::UserUpdate { .. }
            | AuditEvent::UserUpdateMfa { .. }
            | AuditEvent::UserDelete { .. }
            | AuditEvent::UserPlatformBanUpdate { .. }
            | AuditEvent::UserAnonymize { .. }
            | AuditEvent::UserConvertMemorial { .. }
            | AuditEvent::UserMerge { .. }
            | AuditEvent::GdprExport { .. }
            | AuditEvent::GdprErasure { .. }
            | AuditEvent::PseudonymRevealed { .. }
            | AuditEvent::UserBlockCreated { .. }
            | AuditEvent::UserBlockRemoved { .. }
            | AuditEvent::UserCreateSharedIp { .. }
            | AuditEvent::WikidotUsernameCapture { .. }
            | AuditEvent::WikidotUsernameCaptureRelease { .. }
            | AuditEvent::AuthorizationTokenCreate { .. }
            | AuditEvent::AuthorizationTokenVerify { .. }
            | AuditEvent::AuthorizationTokenRevoke { .. }
            | AuditEvent::ImportUser { .. } => user::extract(self, ip_address),
            AuditEvent::SiteCreate { .. }
            | AuditEvent::SiteDelete { .. }
            | AuditEvent::SiteUpdate { .. }
            | AuditEvent::SiteCreationInviteIssued { .. }
            | AuditEvent::SiteCreationInviteRevoked { .. }
            | AuditEvent::SiteBanSyncSet { .. }
            | AuditEvent::SiteBanSyncRemove { .. }
            | AuditEvent::SiteStaffSyncSet { .. }
            | AuditEvent::SiteStaffSyncRemove { .. }
            | AuditEvent::SiteUsernameRuleCreate { .. }
            | AuditEvent::SiteUsernameRuleDelete { .. }
            | AuditEvent::SiteBanCreate { .. }
            | AuditEvent::BanSearchLookup { .. }
            | AuditEvent::SiteBanRemove { .. }
            | AuditEvent::ImportSite { .. }
            | AuditEvent::ImportSiteRoster { .. } => site::extract(self, ip_address),
            AuditEvent::SiteSettingsExport { .. }
            | AuditEvent::SiteSettingsImport { .. }
            | AuditEvent::PlatformSettingUpdate { .. }
            | AuditEvent::RegistrationPasscodeIssue { .. }
            | AuditEvent::RegistrationPasscodeRevoke { .. }
            | AuditEvent::AuditMonitorCreate { .. }
            | AuditEvent::AuditMonitorUpdate { .. }
            | AuditEvent::AuditMonitorDelete { .. } => {
                settings::extract(self, ip_address)
            }
            AuditEvent::PagesAnonymize { .. }
            | AuditEvent::PageCategoryUpdate { .. }
            | AuditEvent::PageCreate { .. }
            | AuditEvent::PageEdit { .. }
            | AuditEvent::PageEditDenied { .. }
            | AuditEvent::PageRevisionVisibilityUpdate { .. }
            | AuditEvent::PageRevisionCommentUpdate { .. }
            | AuditEvent::PageMove { .. }
            | AuditEvent::PageDelete { .. }
            | AuditEvent::PageUndelete { .. }
            | AuditEvent::PageRollback { .. }
            | AuditEvent::PageUndo { .. }
            | AuditEvent::PageLayoutUpdate { .. }
            | AuditEvent::PageRatingUpdate { .. }
            | AuditEvent::PageRestrictionUpdate { .. }
            | AuditEvent::PageLicenseUpdate { .. }
            | AuditEvent::PageBotAccessUpdate { .. }
            | AuditEvent::PageLengthExtensionUpdate { .. }
            | AuditEvent::PageThemeUpdate { .. }
            | AuditEvent::PageVoteAction { .. }
            | AuditEvent::PageVoteBatchAction { .. }
            | AuditEvent::SlugRuleCreate { .. }
            | AuditEvent::SlugRuleDelete { .. }
            | AuditEvent::PageLockCreate { .. }
            | AuditEvent::PageLockRemove { .. }
            | AuditEvent::PageLockWhitelistUpdate { .. }
            | AuditEvent::PageLockReleaseGrant { .. }
            | AuditEvent::PageLockReleaseRevoke { .. }
            | AuditEvent::PageLockReleaseExpire { .. }
            | AuditEvent::PageLockReleaseConsume { .. }
            | AuditEvent::PageHoldCreate { .. }
            | AuditEvent::PageHoldLift { .. }
            | AuditEvent::TranslationSourceChanged { .. }
            | AuditEvent::ImportPage { .. }
            | AuditEvent::MassRollbackExecuted { .. }
            | AuditEvent::MassRollbackUndone { .. }
            | AuditEvent::RepeatedReversionDetected { .. }
            | AuditEvent::RepeatedTagChangeDetected { .. } => {
                page::extract(self, ip_address)
            }
            AuditEvent::FileCreate { .. }
            | AuditEvent::FileEdit { .. }
            | AuditEvent::FileSetDescription { .. }
            | AuditEvent::FileSetLicense { .. }
            | AuditEvent::FileSetMetadata { .. }
            | AuditEvent::FileUndelete { .. }
            | AuditEvent::FileRollback { .. }
            | AuditEvent::ImportFile { .. }
            | AuditEvent::ImportFileDelete { .. } => file::extract(self, ip_address),
            AuditEvent::ForumThreadHardDeleted { .. }
            | AuditEvent::ForumPostSetPinnedAuthor { .. }
            | AuditEvent::ForumCategoryLockCreate { .. }
            | AuditEvent::ForumCategoryLockRemove { .. }
            | AuditEvent::ForumGroupLockCreate { .. }
            | AuditEvent::ForumGroupLockRemove { .. }
            | AuditEvent::ForumPostLockCreate { .. }
            | AuditEvent::ForumPostLockRemove { .. } => forum::extract(self, ip_address),
            AuditEvent::RoleCreate { .. }
            | AuditEvent::RoleUpdate { .. }
            | AuditEvent::RoleDelete { .. }
            | AuditEvent::RoleReparent { .. }
            | AuditEvent::GrantUserRole { .. }
            | AuditEvent::RevokeUserRole { .. }
            | AuditEvent::JoinSiteMember { .. }
            | AuditEvent::LeaveSiteMember { .. }
            | AuditEvent::RemoveSiteMember { .. }
            | AuditEvent::SiteApplicationSubmit { .. }
            | AuditEvent::SiteApplicationPreviouslyBanned { .. }
            | AuditEvent::SiteApplicationReview { .. }
            | AuditEvent::SiteApplicationWithdraw { .. }
            | AuditEvent::UpdatePermissions { .. } => {
                membership::extract(self, ip_address)
            }
            AuditEvent::CheckUserGrantCreated { .. }
            | AuditEvent::CheckUserGrantRevoked { .. }
            | AuditEvent::CheckUserUnmask { .. }
            | AuditEvent::IpBanCreated { .. }
            | AuditEvent::IpBanRevoked { .. }
            | AuditEvent::RegistrationSpikeFlag { .. }
            | AuditEvent::VandalismAutoAction { .. }
            | AuditEvent::VandalismActionReview { .. }
            | AuditEvent::FilterViolation { .. }
            | AuditEvent::FilterOverride { .. }
            | AuditEvent::FilterFlag { .. }
            | AuditEvent::ModerationReviewResolve { .. }
            | AuditEvent::VandalismFlag { .. }
            | AuditEvent::ReportCreate { .. }
            | AuditEvent::FilterCreate { .. }
            | AuditEvent::FilterUpdate { .. }
            | AuditEvent::FilterDelete { .. }
            | AuditEvent::FilterRestore { .. }
            | AuditEvent::MessageWarrantCreate { .. }
            | AuditEvent::MessageWarrantExecute { .. }
            | AuditEvent::MessageWarrantRevoke { .. } => {
                moderation::extract(self, ip_address)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct RawAuditEvent<'a> {
    pub event_type: &'static str,
    pub ip_address: IpAddr,
    pub user_id: Option<i64>,
    pub site_id: Option<i64>,
    pub page_id: Option<i64>,
    pub extra_id_1: Option<i64>,
    pub extra_id_2: Option<i64>,
    pub extra_string_1: Option<Cow<'a, str>>,
    pub extra_string_2: Option<Cow<'a, str>>,
    pub extra_number: Option<i32>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ObjectScope {
    User(i64),
    Site(i64),
    Page(i64),
    File(i64),
    Other,
}

#[cfg(test)]
pub(super) mod test_helpers {
    use super::{AuditEvent, RawAuditEvent};
    use std::net::{IpAddr, Ipv4Addr};

    pub(super) fn test_ip() -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 10))
    }

    pub(super) fn extract(event: AuditEvent<'_>) -> RawAuditEvent<'_> {
        event.extract(test_ip()).unwrap()
    }

    pub(super) fn assert_event_type(raw: &RawAuditEvent<'_>, event_type: &'static str) {
        assert_eq!(raw.event_type, event_type);
        assert_eq!(raw.ip_address, test_ip());
    }
}
