/*
 * services/audit/structs.rs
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
use crate::license::License;
use crate::models::filter::Model as FilterModel;
use crate::models::slug_rule::Model as SlugRuleModel;
use crate::services::authorization_token::AuthorizedObject;
use crate::services::filter::FilterSummary;
use crate::types::Maybe;
use crate::types::{AccessPolicy, PageLockType, Permission};
use ftml::layout::Layout;
use sea_orm::prelude::TimeDateTimeWithTimeZone;
use std::borrow::Cow;
use std::net::IpAddr;
use time::Date;

#[derive(Serialize, Debug, Clone)]
pub struct FilterAuditRule {
    pub filter_id: i64,
    pub site_id: Option<i64>,
    pub affects_user: bool,
    pub affects_email: bool,
    pub affects_page: bool,
    pub affects_file: bool,
    pub affects_forum: bool,
    pub affects_message: bool,
    pub match_kind: crate::types::FilterMatchKind,
    pub severity: crate::types::FilterSeverity,
    pub public_reason: Option<String>,
    pub case_sensitive: bool,
    pub regex: String,
    pub description: String,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub deleted_at: Option<String>,
}

impl From<&FilterModel> for FilterAuditRule {
    fn from(filter: &FilterModel) -> Self {
        FilterAuditRule {
            filter_id: filter.filter_id,
            site_id: filter.site_id,
            affects_user: filter.affects_user,
            affects_email: filter.affects_email,
            affects_page: filter.affects_page,
            affects_file: filter.affects_file,
            affects_forum: filter.affects_forum,
            affects_message: filter.affects_message,
            match_kind: filter.match_kind,
            severity: filter.severity,
            public_reason: filter.public_reason.clone(),
            case_sensitive: !filter.regex.starts_with("(?i)"),
            regex: filter.regex.clone(),
            description: filter.description.clone(),
            created_at: filter.created_at.to_string(),
            updated_at: filter.updated_at.map(|value| value.to_string()),
            deleted_at: filter.deleted_at.map(|value| value.to_string()),
        }
    }
}

#[derive(Serialize, Debug)]
struct FilterManagementMetadata<'a> {
    before: Option<&'a FilterAuditRule>,
    after: Option<&'a FilterAuditRule>,
}

#[derive(Serialize, Debug, Clone)]
pub struct SlugRuleAuditRule {
    pub slug_rule_id: i64,
    pub site_id: i64,
    pub kind: crate::types::SlugRuleKind,
    pub pattern: String,
    pub note: Option<String>,
    pub created_by: i64,
    pub created_at: String,
    pub deleted_at: Option<String>,
}

impl From<&SlugRuleModel> for SlugRuleAuditRule {
    fn from(rule: &SlugRuleModel) -> Self {
        SlugRuleAuditRule {
            slug_rule_id: rule.slug_rule_id,
            site_id: rule.site_id,
            kind: rule.kind,
            pattern: rule.pattern.clone(),
            note: rule.note.clone(),
            created_by: rule.created_by,
            created_at: rule.created_at.to_string(),
            deleted_at: rule.deleted_at.map(|value| value.to_string()),
        }
    }
}

#[derive(Serialize, Debug)]
struct SlugRuleManagementMetadata<'a> {
    before: Option<&'a SlugRuleAuditRule>,
    after: Option<&'a SlugRuleAuditRule>,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum PageEditDenialCause {
    Permission,
    PageLock,
    EditLease,
    ReservedAdmin,
}

impl PageEditDenialCause {
    pub fn value(self) -> &'static str {
        match self {
            PageEditDenialCause::Permission => "permission",
            PageEditDenialCause::PageLock => "page-lock",
            PageEditDenialCause::EditLease => "edit-lease",
            PageEditDenialCause::ReservedAdmin => "reserved-admin",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PageEditDeniedMetadata {
    pub action: String,
    pub cause: PageEditDenialCause,
    #[serde(with = "time::serde::rfc3339")]
    pub first_occurred_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339")]
    pub last_occurred_at: TimeDateTimeWithTimeZone,
}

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

impl<'a> AuditEvent<'a> {
    pub fn extract(&self, ip_address: IpAddr) -> Result<RawAuditEvent<'a>> {
        let make_error = || {
            Error::new(
                format!("failed to extract raw audit event from {:#?}", self),
                ErrorType::AuditLog,
            )
        };

        let raw_event = match *self {
            AuditEvent::UserCreate { user_id } => RawAuditEvent {
                event_type: "user.create",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::UserActivateWikidot { user_id } => RawAuditEvent {
                event_type: "user.activate-wikidot",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::UserUpdate {
                user_id,
                ref previous_fields,
                ref changed_fields,
            } => {
                let previous_fields_json =
                    serde_json::to_string(previous_fields).or_raise(make_error)?;

                let changed_fields_json =
                    serde_json::to_string(changed_fields).or_raise(make_error)?;

                RawAuditEvent {
                    event_type: "user.update",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: None,
                    page_id: None,
                    extra_id_1: None,
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(previous_fields_json)),
                    extra_string_2: Some(Cow::Owned(changed_fields_json)),
                    extra_number: None,
                }
            }
            AuditEvent::UserUpdateMfa { user_id, operation } => RawAuditEvent {
                event_type: "user.update_mfa",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(cow!(operation.value())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::UserDelete {
                user_id,
                deleting_user_id,
            } => RawAuditEvent {
                event_type: "user.delete",
                ip_address,
                user_id: Some(deleting_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(user_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::UserPlatformBanUpdate {
                user_id,
                actor_user_id,
                banned,
                reason,
            } => RawAuditEvent {
                event_type: if banned {
                    "user.platform_ban"
                } else {
                    "user.platform_unban"
                },
                ip_address,
                user_id: Some(actor_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(user_id),
                extra_id_2: None,
                extra_string_1: reason.map(Cow::Borrowed),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::UserAnonymize {
                user_id,
                actor_user_id,
                account_deleted,
                reason,
            } => RawAuditEvent {
                event_type: "user.anonymize",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(user_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: Some(Cow::Borrowed(if account_deleted {
                    "deleted"
                } else {
                    "retained"
                })),
                extra_number: None,
            },
            AuditEvent::PagesAnonymize {
                site_id,
                actor_user_id,
                target_user_id,
                page_count,
                reason,
            } => RawAuditEvent {
                event_type: "page.anonymize_batch",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: target_user_id,
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: i32::try_from(page_count).ok(),
            },
            AuditEvent::UserConvertMemorial {
                user_id,
                actor_user_id,
            } => RawAuditEvent {
                event_type: "user.convert_memorial",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(user_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::UserMerge {
                source_user_id,
                target_user_id,
                actor_user_id,
                reason,
            } => RawAuditEvent {
                event_type: "user.merge",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(source_user_id),
                extra_id_2: Some(target_user_id),
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::GdprExport {
                user_id,
                actor_user_id,
            } => RawAuditEvent {
                event_type: "user.gdpr_export",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(user_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::GdprErasure {
                user_id,
                actor_user_id,
                anonymize_revisions,
                reason,
            } => RawAuditEvent {
                event_type: "user.gdpr_erasure",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(user_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: Some(Cow::Borrowed(if anonymize_revisions {
                    "anonymize-revisions"
                } else {
                    "retain-revisions"
                })),
                extra_number: None,
            },
            AuditEvent::PseudonymRevealed {
                site_id,
                pseudonym_id,
                target_user_id,
                actor_user_id,
                reason,
            } => RawAuditEvent {
                event_type: "moderation.pseudonym_revealed",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(pseudonym_id),
                extra_id_2: Some(target_user_id),
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::CheckUserGrantCreated {
                site_id,
                grant_id,
                target_user_id,
                actor_user_id,
                reason,
            } => RawAuditEvent {
                event_type: "checkuser.grant_created",
                ip_address,
                user_id: Some(actor_user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(grant_id),
                extra_id_2: Some(target_user_id),
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::CheckUserGrantRevoked {
                site_id,
                grant_id,
                target_user_id,
                actor_user_id,
            } => RawAuditEvent {
                event_type: "checkuser.grant_revoked",
                ip_address,
                user_id: Some(actor_user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(grant_id),
                extra_id_2: Some(target_user_id),
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::CheckUserUnmask {
                site_id,
                log_id,
                target_user_id,
                actor_user_id,
                public_reason,
            } => RawAuditEvent {
                event_type: "checkuser.unmask",
                ip_address,
                user_id: Some(actor_user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(log_id),
                extra_id_2: target_user_id,
                extra_string_1: Some(Cow::Borrowed(public_reason)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::MassRollbackExecuted {
                site_id,
                batch_id,
                target_user_id,
                actor_user_id,
                reason,
            } => RawAuditEvent {
                event_type: "moderation.mass_rollback_executed",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(batch_id),
                extra_id_2: Some(target_user_id),
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::MassRollbackUndone {
                site_id,
                batch_id,
                target_user_id,
                actor_user_id,
            } => RawAuditEvent {
                event_type: "moderation.mass_rollback_undone",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(batch_id),
                extra_id_2: Some(target_user_id),
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteCreationInviteIssued {
                invite_id,
                intended_for_user_id,
                actor_user_id,
            } => RawAuditEvent {
                event_type: "platform.site_creation_invite_issued",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(invite_id),
                extra_id_2: intended_for_user_id,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteCreationInviteRevoked {
                invite_id,
                actor_user_id,
            } => RawAuditEvent {
                event_type: "platform.site_creation_invite_revoked",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(invite_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ForumThreadHardDeleted {
                site_id,
                forum_thread_id,
                actor_user_id,
                reason,
                deleted_post_count,
            } => RawAuditEvent {
                event_type: "forum.thread_hard_deleted",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(forum_thread_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: Some(i32::try_from(deleted_post_count).unwrap_or(i32::MAX)),
            },
            AuditEvent::IpBanCreated {
                site_id,
                ip_ban_id,
                actor_user_id,
                ban_mode,
                reason,
            } => RawAuditEvent {
                event_type: "moderation.ip_ban_created",
                ip_address,
                user_id: Some(actor_user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(ip_ban_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(ban_mode)),
                extra_string_2: Some(Cow::Borrowed(reason)),
                extra_number: None,
            },
            AuditEvent::IpBanRevoked {
                site_id,
                ip_ban_id,
                actor_user_id,
            } => RawAuditEvent {
                event_type: "moderation.ip_ban_revoked",
                ip_address,
                user_id: Some(actor_user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(ip_ban_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::UserBlockCreated {
                blocking_user_id,
                blocked_user_id,
                reason,
            } => RawAuditEvent {
                event_type: "user.block_created",
                ip_address,
                user_id: Some(blocking_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(blocked_user_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::UserBlockRemoved {
                blocking_user_id,
                blocked_user_id,
            } => RawAuditEvent {
                event_type: "user.block_removed",
                ip_address,
                user_id: Some(blocking_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(blocked_user_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteBanSyncSet {
                target_site_id,
                source_site_id,
                actor_user_id,
            } => RawAuditEvent {
                event_type: "site_ban_sync.set",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(target_site_id),
                page_id: None,
                extra_id_1: Some(source_site_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteBanSyncRemove {
                target_site_id,
                source_site_id,
                actor_user_id,
                keep_mirrored_bans,
            } => RawAuditEvent {
                event_type: "site_ban_sync.remove",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(target_site_id),
                page_id: None,
                extra_id_1: Some(source_site_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(if keep_mirrored_bans {
                    "keep"
                } else {
                    "remove"
                })),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteStaffSyncSet {
                target_site_id,
                source_site_id,
                actor_user_id,
            } => RawAuditEvent {
                event_type: "site_staff_sync.set",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(target_site_id),
                page_id: None,
                extra_id_1: Some(source_site_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteStaffSyncRemove {
                target_site_id,
                source_site_id,
                actor_user_id,
                keep_synced_roles,
            } => RawAuditEvent {
                event_type: "site_staff_sync.remove",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(target_site_id),
                page_id: None,
                extra_id_1: Some(source_site_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(if keep_synced_roles {
                    "keep"
                } else {
                    "remove"
                })),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::RegistrationSpikeFlag {
                user_id,
                review_item_id,
                recent_count,
                baseline_average,
                threshold,
            } => RawAuditEvent {
                event_type: "registration.spike_flag",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(review_item_id),
                extra_id_2: Some(recent_count),
                extra_string_1: Some(Cow::Owned(format!(
                    "baseline={baseline_average:.2};threshold={threshold:.2}"
                ))),
                extra_string_2: None,
                extra_number: i32::try_from(recent_count).ok(),
            },
            AuditEvent::UserCreateSharedIp {
                user_id,
                review_item_id,
                ref other_user_ids,
                total_account_count,
            } => {
                let other_ids_json =
                    serde_json::to_string(other_user_ids).or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "user.create_shared_ip",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: None,
                    page_id: None,
                    extra_id_1: Some(review_item_id),
                    extra_id_2: Some(total_account_count),
                    extra_string_1: Some(Cow::Owned(other_ids_json)),
                    extra_string_2: None,
                    extra_number: i32::try_from(total_account_count).ok(),
                }
            }
            AuditEvent::RepeatedReversionDetected {
                user_id,
                site_id,
                page_id,
                revision_id,
                review_item_id,
                revert_count,
                reverted_staff_edit,
                summary,
            } => RawAuditEvent {
                event_type: "page.repeated_reversion_detected",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(review_item_id),
                extra_id_2: Some(revision_id),
                extra_string_1: Some(Cow::Owned(format!(
                    "reverted_staff_edit={reverted_staff_edit};{summary}"
                ))),
                extra_string_2: None,
                extra_number: i32::try_from(revert_count).ok(),
            },
            AuditEvent::RepeatedTagChangeDetected {
                user_id,
                site_id,
                page_id,
                revision_id,
                review_item_id,
                tag_churn_count,
                ref reapplied_removed_tags,
            } => {
                let tags_json =
                    serde_json::to_string(reapplied_removed_tags).or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "page.repeated_tag_change_detected",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: Some(site_id),
                    page_id: Some(page_id),
                    extra_id_1: Some(review_item_id),
                    extra_id_2: Some(revision_id),
                    extra_string_1: Some(Cow::Owned(tags_json)),
                    extra_string_2: None,
                    extra_number: i32::try_from(tag_churn_count).ok(),
                }
            }
            AuditEvent::SiteUsernameRuleCreate {
                user_id,
                site_id,
                rule_id,
                match_kind,
                pattern,
                reason,
            } => RawAuditEvent {
                event_type: "site_username_rule.create",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(rule_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(format!("{match_kind}:{pattern}"))),
                extra_string_2: Some(Cow::Borrowed(reason)),
                extra_number: None,
            },
            AuditEvent::SiteUsernameRuleDelete {
                user_id,
                site_id,
                rule_id,
            } => RawAuditEvent {
                event_type: "site_username_rule.delete",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(rule_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::VandalismAutoAction {
                user_id,
                site_id,
                page_id,
                action_id,
                review_item_id,
                effective_score,
                actions_summary,
            } => RawAuditEvent {
                event_type: "vandalism.auto_action",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(action_id),
                extra_id_2: Some(review_item_id),
                extra_string_1: Some(Cow::Owned(format!(
                    "score={effective_score:.3};{actions_summary}"
                ))),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::VandalismActionReview {
                actor_user_id,
                site_id,
                page_id,
                action_id,
                review_item_id,
                decision,
                note,
            } => RawAuditEvent {
                event_type: "vandalism.action_review",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(action_id),
                extra_id_2: Some(review_item_id),
                extra_string_1: Some(Cow::Borrowed(decision)),
                extra_string_2: note.map(Cow::Borrowed),
                extra_number: None,
            },
            AuditEvent::SiteCreate { site_id, user_id } => RawAuditEvent {
                event_type: "site.create",
                ip_address,
                user_id,
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteDelete {
                site_id,
                deleting_user_id,
            } => RawAuditEvent {
                event_type: "site.delete",
                ip_address,
                user_id: Some(deleting_user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteUpdate {
                user_id,
                site_id,
                ref previous_fields,
                ref changed_fields,
            } => {
                let previous_fields_json =
                    serde_json::to_string(previous_fields).or_raise(make_error)?;

                let changed_fields_json =
                    serde_json::to_string(changed_fields).or_raise(make_error)?;

                RawAuditEvent {
                    event_type: "site.update",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: Some(site_id),
                    page_id: None,
                    extra_id_1: None,
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(previous_fields_json)),
                    extra_string_2: Some(Cow::Owned(changed_fields_json)),
                    extra_number: None,
                }
            }
            AuditEvent::PageCategoryUpdate {
                site_id,
                category_id,
                user_id,
                ref previous_fields,
                ref changed_fields,
            } => {
                let previous_fields_json =
                    serde_json::to_string(previous_fields).or_raise(make_error)?;
                let changed_fields_json =
                    serde_json::to_string(changed_fields).or_raise(make_error)?;

                RawAuditEvent {
                    event_type: "page_category.update",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: Some(site_id),
                    page_id: None,
                    extra_id_1: Some(category_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(previous_fields_json)),
                    extra_string_2: Some(Cow::Owned(changed_fields_json)),
                    extra_number: None,
                }
            }
            AuditEvent::SiteSettingsExport {
                site_id,
                user_id,
                ref categories,
            } => {
                let categories_json =
                    serde_json::to_string(categories).or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "site_settings.export",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: Some(site_id),
                    page_id: None,
                    extra_id_1: None,
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(categories_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::SiteSettingsImport {
                site_id,
                user_id,
                ref categories,
            } => {
                let categories_json =
                    serde_json::to_string(categories).or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "site_settings.import",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: Some(site_id),
                    page_id: None,
                    extra_id_1: None,
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(categories_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::SiteBanCreate {
                site_id,
                user_id,
                banning_user_id,
                banned_until,
                public_reason,
                private_reason_present,
            } => {
                let metadata = serde_json::to_string(&serde_json::json!({
                    "public_reason": public_reason,
                    "private_reason_present": private_reason_present,
                }))
                .or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "site_ban.create",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: Some(site_id),
                    page_id: None,
                    extra_id_1: Some(banning_user_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(metadata)),
                    extra_string_2: banned_until.map(|date| Cow::Owned(date.to_string())),
                    extra_number: None,
                }
            }
            AuditEvent::BanSearchLookup {
                site_id,
                actor_user_id,
                subject_user_id,
                outcome,
            } => RawAuditEvent {
                event_type: "ban_search.lookup",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: subject_user_id,
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(outcome)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteBanRemove {
                relation_id,
                site_id,
                user_id,
                unbanning_user_id,
                reason,
            } => RawAuditEvent {
                event_type: "site_ban.remove",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(unbanning_user_id),
                extra_id_2: Some(relation_id),
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageCreate {
                user_id,
                site_id,
                page_id,
                revision_id,
                category_id,
            } => RawAuditEvent {
                event_type: "page.create",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(revision_id),
                extra_id_2: Some(category_id),
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageEdit {
                user_id,
                site_id,
                page_id,
                revision_id,
            } => RawAuditEvent {
                event_type: "page.edit",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: revision_id,
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageEditDenied {
                user_id,
                site_id,
                page_id,
                occurrence_count,
                ref metadata,
            } => {
                let metadata_json =
                    serde_json::to_string(metadata).or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "page.edit_denied",
                    ip_address,
                    user_id,
                    site_id: Some(site_id),
                    page_id: Some(page_id),
                    extra_id_1: None,
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: Some(occurrence_count),
                }
            }
            AuditEvent::PageRevisionVisibilityUpdate {
                user_id,
                site_id,
                page_id,
                revision_id,
            } => RawAuditEvent {
                event_type: "page_revision.update_visibility",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(revision_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageRevisionCommentUpdate {
                user_id,
                site_id,
                page_id,
                revision_id,
            } => RawAuditEvent {
                event_type: "page_revision.update_comments",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(revision_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageMove {
                user_id,
                site_id,
                page_id,
                revision_id,
                old_slug,
                new_slug,
            } => RawAuditEvent {
                event_type: "page.move",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(revision_id),
                extra_id_2: None,
                extra_string_1: Some(cow!(old_slug)),
                extra_string_2: Some(cow!(new_slug)),
                extra_number: None,
            },
            AuditEvent::PageDelete {
                user_id,
                site_id,
                page_id,
                revision_id,
                page_slug,
            } => RawAuditEvent {
                event_type: "page.delete",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(revision_id),
                extra_id_2: None,
                extra_string_1: Some(cow!(page_slug)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageUndelete {
                user_id,
                site_id,
                page_id,
                revision_id,
                category_id,
                page_slug,
            } => RawAuditEvent {
                event_type: "page.undelete",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(revision_id),
                extra_id_2: Some(category_id),
                extra_string_1: Some(cow!(page_slug)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageRollback {
                user_id,
                site_id,
                page_id,
                revision_id,
                revision_number,
            } => RawAuditEvent {
                event_type: "page.rollback",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: revision_id,
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: Some(revision_number),
            },
            AuditEvent::PageUndo {
                user_id,
                site_id,
                page_id,
                revision_id,
                revision_number,
            } => RawAuditEvent {
                event_type: "page.undo",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: revision_id,
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: Some(revision_number),
            },
            AuditEvent::PageLayoutUpdate {
                user_id,
                site_id,
                page_id,
                layout,
            } => RawAuditEvent {
                event_type: "page_layout.update",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: layout.map(|l| cow!(l.value())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageRatingUpdate {
                user_id,
                site_id,
                page_id,
                disabled,
            } => RawAuditEvent {
                event_type: "page_rating.update",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(cow!(if disabled { "disabled" } else { "enabled" })),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageRestrictionUpdate {
                user_id,
                site_id,
                page_id,
                source_restricted,
                history_restricted,
            } => RawAuditEvent {
                event_type: "page_restriction.update",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(cow!(if source_restricted {
                    "restricted"
                } else {
                    "visible"
                })),
                extra_string_2: Some(cow!(if history_restricted {
                    "restricted"
                } else {
                    "visible"
                })),
                extra_number: None,
            },
            AuditEvent::PageLicenseUpdate {
                user_id,
                site_id,
                page_id,
                license,
                license_other,
            } => RawAuditEvent {
                event_type: "page_license.update",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: license.map(|s| cow!(s)),
                extra_string_2: license_other.map(|s| cow!(s)),
                extra_number: None,
            },
            AuditEvent::PageBotAccessUpdate {
                user_id,
                site_id,
                page_id,
                bot_access,
            } => RawAuditEvent {
                event_type: "page_bot_access.update",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: bot_access.map(|s| cow!(s)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageLengthExtensionUpdate {
                user_id,
                site_id,
                page_id,
                max_source_length_override,
            } => RawAuditEvent {
                event_type: "page_length_extension.update",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: max_source_length_override,
            },
            AuditEvent::WikidotUsernameCapture {
                actor_user_id,
                beneficiary_user_id,
                captured_wikidot_slug,
            } => RawAuditEvent {
                event_type: "wikidot_username_capture.create",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(beneficiary_user_id),
                extra_id_2: None,
                extra_string_1: Some(cow!(captured_wikidot_slug)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::WikidotUsernameCaptureRelease {
                actor_user_id,
                beneficiary_user_id,
                captured_wikidot_slug,
            } => RawAuditEvent {
                event_type: "wikidot_username_capture.release",
                ip_address,
                user_id: Some(actor_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(beneficiary_user_id),
                extra_id_2: None,
                extra_string_1: Some(cow!(captured_wikidot_slug)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageThemeUpdate {
                user_id,
                site_id,
                page_id,
                ref previous_fields,
                ref changed_fields,
            } => {
                let previous_fields_json =
                    serde_json::to_string(previous_fields).or_raise(make_error)?;
                let changed_fields_json =
                    serde_json::to_string(changed_fields).or_raise(make_error)?;

                RawAuditEvent {
                    event_type: "page_theme.update",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: Some(site_id),
                    page_id: Some(page_id),
                    extra_id_1: None,
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(previous_fields_json)),
                    extra_string_2: Some(Cow::Owned(changed_fields_json)),
                    extra_number: None,
                }
            }
            AuditEvent::FileCreate {
                user_id,
                site_id,
                page_id,
                file_id,
                revision_id,
            } => RawAuditEvent {
                event_type: "file.create",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(file_id),
                extra_id_2: Some(revision_id),
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::FileEdit {
                user_id,
                site_id,
                page_id,
                file_id,
                revision_id,
            } => RawAuditEvent {
                event_type: "file.edit",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(file_id),
                extra_id_2: Some(revision_id),
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::FileSetDescription {
                user_id,
                site_id,
                page_id,
                file_id,
            } => RawAuditEvent {
                event_type: "file.set_description",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(file_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::FileSetLicense {
                user_id,
                site_id,
                page_id,
                file_id,
                license,
            } => RawAuditEvent {
                event_type: "file.set_license",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(file_id),
                extra_id_2: None,
                extra_string_1: license.map(Cow::Borrowed),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageVoteAction {
                acting_user_id,
                target_user_id,
                site_id,
                page_id,
                enable,
                reason,
            } => RawAuditEvent {
                event_type: if enable {
                    "page.vote_enable"
                } else {
                    "page.vote_disable"
                },
                ip_address,
                user_id: Some(acting_user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(target_user_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageVoteBatchAction {
                acting_user_id,
                target_user_id,
                site_id,
                enable,
                affected_votes,
                reason,
            } => RawAuditEvent {
                event_type: if enable {
                    "page.vote_batch_enable"
                } else {
                    "page.vote_batch_disable"
                },
                ip_address,
                user_id: Some(acting_user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(target_user_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: Some(affected_votes),
            },
            AuditEvent::FileSetMetadata {
                user_id,
                site_id,
                page_id,
                file_id,
            } => RawAuditEvent {
                event_type: "file.set_metadata",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(file_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::FileUndelete {
                user_id,
                site_id,
                page_id,
                file_id,
                revision_id,
            } => RawAuditEvent {
                event_type: "file.undelete",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(file_id),
                extra_id_2: Some(revision_id),
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::FileRollback {
                user_id,
                site_id,
                page_id,
                file_id,
                revision_id,
                revision_number,
            } => RawAuditEvent {
                event_type: "file.rollback",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(file_id),
                extra_id_2: Some(revision_id),
                extra_string_1: None,
                extra_string_2: None,
                extra_number: Some(revision_number),
            },
            AuditEvent::FilterViolation {
                object,
                info,
                field,
                value,
            } => {
                #[derive(Serialize, Debug)]
                struct Metadata<'a> {
                    #[serde(flatten)]
                    info: &'a FilterSummary,
                    field: &'a str,
                    value: &'a str,
                }

                let mut user_id = None;
                let mut site_id = None;
                let mut page_id = None;
                let mut extra_id_1 = None;

                match object {
                    ObjectScope::User(id) => user_id = Some(id),
                    ObjectScope::Site(id) => site_id = Some(id),
                    ObjectScope::Page(id) => page_id = Some(id),
                    ObjectScope::File(id) => extra_id_1 = Some(id),
                    ObjectScope::Other => (),
                }

                let metadata_json =
                    serde_json::to_string(&Metadata { info, field, value })
                        .or_raise(make_error)?;

                RawAuditEvent {
                    event_type: "filter.violation",
                    ip_address,
                    user_id,
                    site_id,
                    page_id,
                    extra_id_1,
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::FilterOverride {
                user_id,
                site_id,
                object,
                ref filters,
                field,
                value,
            } => {
                #[derive(Serialize, Debug)]
                struct Metadata<'a> {
                    filters: &'a [FilterSummary],
                    field: &'a str,
                    value: &'a str,
                }

                let mut object_user_id = None;
                let mut object_site_id = None;
                let mut page_id = None;
                let mut extra_id_1 = None;

                match object {
                    ObjectScope::User(id) => object_user_id = Some(id),
                    ObjectScope::Site(id) => object_site_id = Some(id),
                    ObjectScope::Page(id) => page_id = Some(id),
                    ObjectScope::File(id) => extra_id_1 = Some(id),
                    ObjectScope::Other => (),
                }

                let metadata_json = serde_json::to_string(&Metadata {
                    filters,
                    field,
                    value,
                })
                .or_raise(make_error)?;

                RawAuditEvent {
                    event_type: "filter.override",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: site_id.or(object_site_id),
                    page_id,
                    extra_id_1,
                    extra_id_2: object_user_id,
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::FilterFlag {
                user_id,
                site_id,
                review_item_id,
                incidence_id,
                info,
                object_type,
                object_id,
                field,
                value,
            } => {
                #[derive(Serialize, Debug)]
                struct Metadata<'a> {
                    #[serde(flatten)]
                    info: &'a FilterSummary,
                    object_type: &'a str,
                    object_id: &'a str,
                    field: &'a str,
                    value: &'a str,
                }

                let metadata_json = serde_json::to_string(&Metadata {
                    info,
                    object_type,
                    object_id,
                    field,
                    value,
                })
                .or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "filter.flag",
                    ip_address,
                    user_id,
                    site_id,
                    page_id: None,
                    extra_id_1: Some(review_item_id),
                    extra_id_2: Some(incidence_id),
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::ModerationReviewResolve {
                user_id,
                site_id,
                review_item_id,
                outcome,
                note,
            } => RawAuditEvent {
                event_type: "moderation_review.resolve",
                ip_address,
                user_id: Some(user_id),
                site_id,
                page_id: None,
                extra_id_1: Some(review_item_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(outcome)),
                extra_string_2: note.map(Cow::Borrowed),
                extra_number: None,
            },
            AuditEvent::VandalismFlag {
                user_id,
                site_id,
                review_item_id,
                score_id,
                page_id,
                revision_id,
                score,
                model_version,
                heuristic_version,
            } => {
                #[derive(Serialize, Debug)]
                struct Metadata<'a> {
                    revision_id: i64,
                    score: f64,
                    model_version: &'a str,
                    heuristic_version: &'a str,
                }

                let metadata_json = serde_json::to_string(&Metadata {
                    revision_id,
                    score,
                    model_version,
                    heuristic_version,
                })
                .or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "vandalism.flag",
                    ip_address,
                    user_id,
                    site_id: Some(site_id),
                    page_id: Some(page_id),
                    extra_id_1: Some(review_item_id),
                    extra_id_2: Some(score_id),
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::ReportCreate {
                user_id,
                review_item_id,
                object_type,
                object_id,
                reason,
            } => {
                #[derive(Serialize, Debug)]
                struct Metadata<'a> {
                    object_type: &'a str,
                    object_id: &'a str,
                    reason: &'a str,
                }

                let metadata_json = serde_json::to_string(&Metadata {
                    object_type,
                    object_id,
                    reason,
                })
                .or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "report.create",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: None,
                    page_id: None,
                    extra_id_1: Some(review_item_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::FilterCreate {
                user_id,
                site_id,
                filter_id,
                ref after,
            } => {
                let metadata_json = serde_json::to_string(&FilterManagementMetadata {
                    before: None,
                    after: Some(after),
                })
                .or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "filter.create",
                    ip_address,
                    user_id: Some(user_id),
                    site_id,
                    page_id: None,
                    extra_id_1: Some(filter_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::FilterUpdate {
                user_id,
                site_id,
                filter_id,
                ref before,
                ref after,
            } => {
                let metadata_json = serde_json::to_string(&FilterManagementMetadata {
                    before: Some(before),
                    after: Some(after),
                })
                .or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "filter.update",
                    ip_address,
                    user_id: Some(user_id),
                    site_id,
                    page_id: None,
                    extra_id_1: Some(filter_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::FilterDelete {
                user_id,
                site_id,
                filter_id,
                ref before,
                ref after,
            } => {
                let metadata_json = serde_json::to_string(&FilterManagementMetadata {
                    before: Some(before),
                    after: Some(after),
                })
                .or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "filter.delete",
                    ip_address,
                    user_id: Some(user_id),
                    site_id,
                    page_id: None,
                    extra_id_1: Some(filter_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::FilterRestore {
                user_id,
                site_id,
                filter_id,
                ref before,
                ref after,
            } => {
                let metadata_json = serde_json::to_string(&FilterManagementMetadata {
                    before: Some(before),
                    after: Some(after),
                })
                .or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "filter.restore",
                    ip_address,
                    user_id: Some(user_id),
                    site_id,
                    page_id: None,
                    extra_id_1: Some(filter_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::SlugRuleCreate {
                user_id,
                site_id,
                slug_rule_id,
                ref after,
            } => {
                let metadata_json = serde_json::to_string(&SlugRuleManagementMetadata {
                    before: None,
                    after: Some(after),
                })
                .or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "slug_rule.create",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: Some(site_id),
                    page_id: None,
                    extra_id_1: Some(slug_rule_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::SlugRuleDelete {
                user_id,
                site_id,
                slug_rule_id,
                ref before,
                ref after,
            } => {
                let metadata_json = serde_json::to_string(&SlugRuleManagementMetadata {
                    before: Some(before),
                    after: Some(after),
                })
                .or_raise(make_error)?;
                RawAuditEvent {
                    event_type: "slug_rule.delete",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: Some(site_id),
                    page_id: None,
                    extra_id_1: Some(slug_rule_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(metadata_json)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
            AuditEvent::RoleCreate {
                site_id,
                role_id,
                creating_user_id,
            } => RawAuditEvent {
                event_type: "role.create",
                ip_address,
                user_id: Some(creating_user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(role_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::RoleUpdate {
                role_id,
                name,
                description,
                updating_user_id,
            } => RawAuditEvent {
                event_type: "role.update",
                ip_address,
                user_id: Some(updating_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(role_id),
                extra_id_2: None,
                extra_string_1: name.map(Cow::Borrowed),
                extra_string_2: description.map(Cow::Borrowed),
                extra_number: None,
            },
            AuditEvent::RoleDelete {
                role_id,
                deleting_user_id,
            } => RawAuditEvent {
                event_type: "role.delete",
                ip_address,
                user_id: Some(deleting_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(role_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::RoleReparent {
                role_id,
                new_parent_id,
                reparenting_user_id,
            } => RawAuditEvent {
                event_type: "role.reparent",
                ip_address,
                user_id: Some(reparenting_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(role_id),
                extra_id_2: new_parent_id,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::GrantUserRole {
                user_id,
                role_id,
                assigning_user_id,
                expires_at,
            } => RawAuditEvent {
                event_type: "user_role.grant",
                ip_address,
                user_id: Some(assigning_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(user_id),
                extra_id_2: Some(role_id),
                extra_string_1: expires_at.map(|dt| Cow::Owned(dt.to_string())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::RevokeUserRole {
                user_id,
                role_id,
                revoking_user_id,
            } => RawAuditEvent {
                event_type: "user_role.revoke",
                ip_address,
                user_id: Some(revoking_user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(user_id),
                extra_id_2: Some(role_id),
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::JoinSiteMember {
                user_id,
                site_id,
                joining_user_id,
            } => RawAuditEvent {
                event_type: "site_member.join",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(joining_user_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::LeaveSiteMember { user_id, site_id } => RawAuditEvent {
                event_type: "site_member.leave",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(user_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::RemoveSiteMember {
                user_id,
                site_id,
                removing_user_id,
                reason,
            } => RawAuditEvent {
                event_type: "site_member.remove",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(removing_user_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(reason)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteApplicationSubmit {
                site_id,
                user_id,
                outcome,
            } => RawAuditEvent {
                event_type: "site_application.submit",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(outcome)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteApplicationPreviouslyBanned {
                site_id,
                user_id,
                prior_ban_count,
                outcome,
            } => RawAuditEvent {
                event_type: "site_application.previously_banned",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(outcome)),
                extra_string_2: None,
                extra_number: Some(i32::try_from(prior_ban_count).unwrap_or(i32::MAX)),
            },
            AuditEvent::SiteApplicationReview {
                site_id,
                user_id,
                reviewer_user_id,
                decision,
            } => RawAuditEvent {
                event_type: "site_application.review",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(reviewer_user_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(decision)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::SiteApplicationWithdraw { site_id, user_id } => RawAuditEvent {
                event_type: "site_application.withdraw",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ForumPostSetPinnedAuthor {
                site_id,
                forum_thread_id,
                forum_post_id,
                user_id,
            } => RawAuditEvent {
                event_type: "forum_post.set_pinned_author",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(forum_thread_id),
                extra_id_2: forum_post_id,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::UpdatePermissions {
                role_id,
                updating_user_id,
                ref old_permissions,
                ref new_permissions,
            } => {
                let old_perms_json =
                    serde_json::to_string(old_permissions).or_raise(make_error)?;
                let new_perms_json =
                    serde_json::to_string(new_permissions).or_raise(make_error)?;

                RawAuditEvent {
                    event_type: "role.update_permissions",
                    ip_address,
                    user_id: Some(updating_user_id),
                    site_id: None,
                    page_id: None,
                    extra_id_1: Some(role_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Owned(old_perms_json)),
                    extra_string_2: Some(Cow::Owned(new_perms_json)),
                    extra_number: None,
                }
            }
            AuditEvent::PageLockCreate {
                user_id,
                site_id,
                page_id,
                page_lock_id,
                lock_type,
            } => RawAuditEvent {
                event_type: "page_lock.create",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(page_lock_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(str!(lock_type))),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageLockRemove {
                user_id,
                site_id,
                page_id,
                page_lock_id,
                lock_type,
            } => RawAuditEvent {
                event_type: "page_lock.remove",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(page_lock_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(str!(lock_type))),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageLockWhitelistUpdate {
                user_id,
                site_id,
                page_id,
                page_lock_id,
                ref added,
                ref removed,
            } => RawAuditEvent {
                event_type: "page_lock.whitelist_update",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(page_lock_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(
                    serde_json::to_string(added).or_raise(make_error)?,
                )),
                extra_string_2: Some(Cow::Owned(
                    serde_json::to_string(removed).or_raise(make_error)?,
                )),
                extra_number: None,
            },
            AuditEvent::PageLockReleaseGrant {
                user_id,
                site_id,
                page_id,
                page_lock_id,
                page_lock_release_id,
                target_user_id,
                expires_at,
            } => RawAuditEvent {
                event_type: "page_lock.release_grant",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(page_lock_id),
                extra_id_2: Some(page_lock_release_id),
                extra_string_1: Some(Cow::Owned(expires_at.to_string())),
                extra_string_2: Some(Cow::Owned(target_user_id.to_string())),
                extra_number: None,
            },
            AuditEvent::PageLockReleaseRevoke {
                user_id,
                site_id,
                page_id,
                page_lock_id,
                page_lock_release_id,
                target_user_id,
            } => RawAuditEvent {
                event_type: "page_lock.release_revoke",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(page_lock_id),
                extra_id_2: Some(page_lock_release_id),
                extra_string_1: Some(Cow::Owned(target_user_id.to_string())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageLockReleaseExpire {
                user_id,
                site_id,
                page_id,
                page_lock_id,
                page_lock_release_id,
                target_user_id,
            } => RawAuditEvent {
                event_type: "page_lock.release_expire",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(page_lock_id),
                extra_id_2: Some(page_lock_release_id),
                extra_string_1: Some(Cow::Owned(target_user_id.to_string())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageLockReleaseConsume {
                user_id,
                site_id,
                page_id,
                page_lock_id,
                page_lock_release_id,
                revision_id,
            } => RawAuditEvent {
                event_type: "page_lock.release_consume",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(page_lock_id),
                extra_id_2: Some(page_lock_release_id),
                extra_string_1: Some(Cow::Owned(revision_id.to_string())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageHoldCreate {
                user_id,
                site_id,
                page_id,
                page_hold_id,
            } => RawAuditEvent {
                event_type: "page_hold.create",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(page_hold_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PageHoldLift {
                user_id,
                site_id,
                page_id,
                page_hold_id,
            } => RawAuditEvent {
                event_type: "page_hold.lift",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(page_hold_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ForumCategoryLockCreate {
                user_id,
                site_id,
                forum_category_id,
                forum_category_lock_id,
                ref lock_type,
            } => RawAuditEvent {
                event_type: "forum_category_lock.create",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(forum_category_id),
                extra_id_2: Some(forum_category_lock_id),
                extra_string_1: Some(Cow::Owned(lock_type.clone())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ForumCategoryLockRemove {
                user_id,
                site_id,
                forum_category_id,
                forum_category_lock_id,
                ref lock_type,
            } => RawAuditEvent {
                event_type: "forum_category_lock.remove",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(forum_category_id),
                extra_id_2: Some(forum_category_lock_id),
                extra_string_1: Some(Cow::Owned(lock_type.clone())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ForumGroupLockCreate {
                user_id,
                site_id,
                forum_group_id,
                forum_group_lock_id,
                ref lock_type,
            } => RawAuditEvent {
                event_type: "forum_group_lock.create",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(forum_group_id),
                extra_id_2: Some(forum_group_lock_id),
                extra_string_1: Some(Cow::Owned(lock_type.clone())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ForumGroupLockRemove {
                user_id,
                site_id,
                forum_group_id,
                forum_group_lock_id,
                ref lock_type,
            } => RawAuditEvent {
                event_type: "forum_group_lock.remove",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(forum_group_id),
                extra_id_2: Some(forum_group_lock_id),
                extra_string_1: Some(Cow::Owned(lock_type.clone())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ForumPostLockCreate {
                user_id,
                site_id,
                forum_post_id,
                forum_post_lock_id,
                ref lock_type,
            } => RawAuditEvent {
                event_type: "forum_post_lock.create",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(forum_post_id),
                extra_id_2: Some(forum_post_lock_id),
                extra_string_1: Some(Cow::Owned(lock_type.clone())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ForumPostLockRemove {
                user_id,
                site_id,
                forum_post_id,
                forum_post_lock_id,
                ref lock_type,
            } => RawAuditEvent {
                event_type: "forum_post_lock.remove",
                ip_address,
                user_id: Some(user_id),
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: Some(forum_post_id),
                extra_id_2: Some(forum_post_lock_id),
                extra_string_1: Some(Cow::Owned(lock_type.clone())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::MessageWarrantCreate {
                user_id,
                message_warrant_id,
                disciplinary_item_id,
                disciplinary_reference,
            } => RawAuditEvent {
                event_type: "message_warrant.create",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(message_warrant_id),
                extra_id_2: disciplinary_item_id,
                extra_string_1: Some(Cow::Borrowed(disciplinary_reference)),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::MessageWarrantExecute {
                user_id,
                message_warrant_id,
                matched_message_count,
            } => RawAuditEvent {
                event_type: "message_warrant.execute",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(message_warrant_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: Some(
                    i32::try_from(matched_message_count).unwrap_or(i32::MAX),
                ),
            },
            AuditEvent::MessageWarrantRevoke {
                user_id,
                message_warrant_id,
            } => RawAuditEvent {
                event_type: "message_warrant.revoke",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(message_warrant_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::TranslationSourceChanged {
                user_id,
                source_site_id,
                source_page_id,
                target_site_id,
                target_page_id,
                source_revision_id,
                change_kind,
            } => RawAuditEvent {
                event_type: "translation.source_changed",
                ip_address,
                user_id,
                site_id: Some(target_site_id),
                page_id: Some(target_page_id),
                extra_id_1: Some(source_site_id),
                extra_id_2: Some(source_page_id),
                extra_string_1: Some(Cow::Borrowed(change_kind)),
                extra_string_2: None,
                extra_number: source_revision_id
                    .map(|rev| i32::try_from(rev).unwrap_or(i32::MAX)),
            },
            AuditEvent::AuthorizationTokenCreate {
                user_id,
                object_type,
                description,
            } => {
                #[derive(Serialize, Debug)]
                struct Metadata<'a> {
                    description: &'a str,
                }

                let metadata_json = serde_json::to_string(&Metadata { description })
                    .or_raise(make_error)?;

                RawAuditEvent {
                    event_type: "authorization_token.create",
                    ip_address,
                    user_id: Some(user_id),
                    site_id: None,
                    page_id: None,
                    extra_id_1: None,
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Borrowed(object_type.name())),
                    extra_string_2: Some(Cow::Owned(metadata_json)),
                    extra_number: None,
                }
            }
            AuditEvent::AuthorizationTokenVerify {
                token_id,
                object_type,
            } => RawAuditEvent {
                event_type: "authorization_token.verify",
                ip_address,
                user_id: None,
                site_id: None,
                page_id: None,
                extra_id_1: Some(i64::from(token_id)),
                extra_id_2: None,
                extra_string_1: Some(Cow::Borrowed(object_type.name())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::AuthorizationTokenRevoke {
                user_id,
                token_id,
                object_type,
            } => RawAuditEvent {
                event_type: "authorization_token.revoke",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(i64::from(token_id)),
                extra_id_2: None,
                extra_string_1: object_type.map(|obj| Cow::Borrowed(obj.name())),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ImportUser {
                user_id,
                user_slug,
                user_name,
            } => RawAuditEvent {
                event_type: "import.user",
                ip_address,
                user_id: Some(i64::from(user_id)),
                site_id: None,
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: user_slug.map(|s| Cow::Owned(str!(s))),
                extra_string_2: user_name.map(|s| Cow::Owned(str!(s))),
                extra_number: None,
            },
            AuditEvent::ImportSite {
                site_id,
                site_slug,
                site_name,
            } => RawAuditEvent {
                event_type: "import.site",
                ip_address,
                user_id: None,
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(str!(site_slug))),
                extra_string_2: Some(Cow::Owned(str!(site_name))),
                extra_number: None,
            },

            AuditEvent::ImportSiteRoster {
                site_id,
                member_count,
            } => RawAuditEvent {
                event_type: "import.site_roster",
                ip_address,
                user_id: None,
                site_id: Some(site_id),
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: Some(i32::try_from(member_count).unwrap_or(i32::MAX)),
            },
            AuditEvent::ImportPage {
                site_id,
                page_id,
                page_slug,
            } => RawAuditEvent {
                event_type: "import.page",
                ip_address,
                user_id: None,
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(str!(page_slug))),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ImportFile {
                site_id,
                page_id,
                file_id,
                file_name,
            } => RawAuditEvent {
                event_type: "import.file",
                ip_address,
                user_id: None,
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(file_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(str!(file_name))),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::ImportFileDelete {
                site_id,
                page_id,
                file_id,
                file_name,
            } => RawAuditEvent {
                event_type: "import.file-delete",
                ip_address,
                user_id: None,
                site_id: Some(site_id),
                page_id: Some(page_id),
                extra_id_1: Some(file_id),
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(str!(file_name))),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::PlatformSettingUpdate {
                user_id,
                key,
                previous_value,
                new_value,
            } => RawAuditEvent {
                event_type: "platform-setting.update",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(Cow::Owned(format!(
                    "{key}:{}",
                    previous_value.unwrap_or("default")
                ))),
                extra_string_2: Some(Cow::Owned(str!(new_value.unwrap_or("default")))),
                extra_number: None,
            },
            AuditEvent::RegistrationPasscodeIssue {
                user_id,
                passcode_id,
                label,
            } => RawAuditEvent {
                event_type: "registration-passcode.issue",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(passcode_id),
                extra_id_2: None,
                extra_string_1: label.map(|s| Cow::Owned(str!(s))),
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::RegistrationPasscodeRevoke {
                user_id,
                passcode_id,
            } => RawAuditEvent {
                event_type: "registration-passcode.revoke",
                ip_address,
                user_id: Some(user_id),
                site_id: None,
                page_id: None,
                extra_id_1: Some(passcode_id),
                extra_id_2: None,
                extra_string_1: None,
                extra_string_2: None,
                extra_number: None,
            },
            AuditEvent::AuditMonitorCreate {
                user_id,
                monitor_id,
                site_id,
                name,
            }
            | AuditEvent::AuditMonitorUpdate {
                user_id,
                monitor_id,
                site_id,
                name,
            }
            | AuditEvent::AuditMonitorDelete {
                user_id,
                monitor_id,
                site_id,
                name,
            } => {
                let event_type = match self {
                    AuditEvent::AuditMonitorCreate { .. } => "audit_monitor.create",
                    AuditEvent::AuditMonitorUpdate { .. } => "audit_monitor.update",
                    AuditEvent::AuditMonitorDelete { .. } => "audit_monitor.delete",
                    _ => unreachable!(),
                };

                RawAuditEvent {
                    event_type,
                    ip_address,
                    user_id: Some(user_id),
                    site_id,
                    page_id: None,
                    extra_id_1: Some(monitor_id),
                    extra_id_2: None,
                    extra_string_1: Some(Cow::Borrowed(name)),
                    extra_string_2: None,
                    extra_number: None,
                }
            }
        };

        Ok(raw_event)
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

#[derive(Serialize, Debug, Clone, Default)]
#[serde(default)]
pub struct UserFields<'a> {
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub name: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub slug: Maybe<Cow<'a, str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub email: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub password: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub locales: Maybe<&'a [String]>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub color_scheme: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub font_preference: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub no_redirect: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub desktop_notifications_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub notify_forum_replies: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub message_email_forwarding: Maybe<String>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub notification_display_mode: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub avatar: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_signature: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub real_name: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub pronouns: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub birthday: Maybe<Option<Date>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub location: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub biography: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub website: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub user_page: Maybe<Option<&'a str>>,
}

#[derive(Serialize, Debug, Clone, Default)]
#[serde(default)]
pub struct SiteFields<'a> {
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub name: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub slug: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub tagline: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub description: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub license: Maybe<License>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub locale: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub access_policy: Maybe<AccessPolicy>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub default_page: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub welcome_page: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub top_bar_page: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub side_bar_page: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub preferred_domain: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub favicon_source: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub ios_icon_source: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub windows_tile_source: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub layout: Maybe<Option<Layout>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_max_nest_level: Maybe<i16>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub google_analytics_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub google_analytics_profile: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub show_top_toolbar: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub show_bottom_toolbar: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub promote_on_other_sites: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_by_application: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_by_password: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_password_configured: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_application_passcode_configured: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_application_decline_message: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_minimum_age: Maybe<Option<i16>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_application_cooldown_days: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_application_instructions: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub membership_required_read_page: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub ban_search_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub block_cross_site_includes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub enable_legacy_includes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub allow_ad_hoc_tags: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub require_deletion_message: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub restrict_new_category_creation: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub enable_section_editing: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub enable_append_editing: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub enable_data_forms: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub custom_js_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub custom_js: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub page_tags_help_copy: Maybe<Option<String>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub hide_individual_votes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub karma_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub max_image_file_size_bytes: Maybe<Option<i64>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub max_image_width: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub max_image_height: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_summary_wrap_length: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_post_wrap_length: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub hide_score_before_vote: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub self_vote_blocked_values: Maybe<Vec<i16>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub editor_layout_configured: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub mailto_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_signatures_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_allow_self_delete: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_necropost_threshold_days: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_necropost_block: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub forum_collapsible_word_limit: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub educational: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub initial_score: Maybe<i64>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub exclude_deleted_user_votes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub exclude_banned_user_votes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub exclude_departed_user_votes: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub nice_score_easter_egg: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub delete_fragments_with_parent: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub deny_empty_pages: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub drafts_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub draft_expiry_days: Maybe<Option<i32>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub draft_require_discard_confirm: Maybe<bool>,
}

#[derive(Serialize, Debug, Clone, Default)]
#[serde(default)]
pub struct PageCategoryFields<'a> {
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub top_bar_page: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub side_bar_page: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub template_page_id: Maybe<Option<i64>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub license: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub license_other: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub rating_enabled: Maybe<Option<bool>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub rating_permission: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub rating_visibility: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub rating_type: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub rating_hide_duration_seconds: Maybe<Option<i64>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub hide_score_before_vote: Maybe<Option<bool>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub self_vote_blocked_values: Maybe<Option<Vec<i16>>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub per_page_discussion: Maybe<Option<bool>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub theme_kind: Maybe<&'a str>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub theme_builtin_id: Maybe<Option<i64>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub theme_external_url: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub theme_custom_css: Maybe<Option<&'a str>>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub autonumber_enabled: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub is_theme_category: Maybe<bool>,
    #[serde(skip_serializing_if = "Maybe::is_unset")]
    pub pull_requests_enabled: Maybe<bool>,
}

#[derive(Serialize, Debug, Clone)]
pub struct PageThemeFields<'a> {
    pub theme_kind: &'a str,
    pub theme_builtin_id: Option<i64>,
    pub theme_external_url: Option<&'a str>,
    pub theme_custom_css: Option<&'a str>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum UpdateMfaOperation {
    Setup,
    ResetRecoveryCodes,
    Disable,
}

impl UpdateMfaOperation {
    pub fn value(self) -> &'static str {
        match self {
            UpdateMfaOperation::Setup => "setup",
            UpdateMfaOperation::ResetRecoveryCodes => "reset_recovery_codes",
            UpdateMfaOperation::Disable => "disable",
        }
    }
}

pub fn format_site_member_activity_label(event_type: &str) -> Option<&'static str> {
    match event_type {
        "site_member.join" => Some("A new member joined your site"),
        "site_member.leave" => Some("A member left your site"),
        "site_member.remove" => Some("A member was removed from your site"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::filter::FilterSummary;
    use crate::types::{Action, Maybe, Resource};
    use std::net::{IpAddr, Ipv4Addr};
    use time::OffsetDateTime;

    fn test_ip() -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 10))
    }

    fn extract(event: AuditEvent<'_>) -> RawAuditEvent<'_> {
        event.extract(test_ip()).unwrap()
    }

    fn assert_event_type(raw: &RawAuditEvent<'_>, event_type: &'static str) {
        assert_eq!(raw.event_type, event_type);
        assert_eq!(raw.ip_address, test_ip());
    }

    #[test]
    fn extracts_user_and_site_events() {
        let raw = extract(AuditEvent::UserCreate { user_id: 10 });
        assert_event_type(&raw, "user.create");
        assert_eq!(raw.user_id, Some(10));

        let previous_fields = UserFields {
            name: Maybe::Set("Old User"),
            slug: Maybe::Set(Cow::Borrowed("old-user")),
            ..Default::default()
        };
        let changed_fields = UserFields {
            email: Maybe::Set("new@example.com"),
            password: Maybe::Set(true),
            ..Default::default()
        };
        let raw = extract(AuditEvent::UserUpdate {
            user_id: 11,
            previous_fields,
            changed_fields,
        });
        assert_event_type(&raw, "user.update");
        assert_eq!(raw.user_id, Some(11));
        let previous: serde_json::Value =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        let changed: serde_json::Value =
            serde_json::from_str(raw.extra_string_2.as_deref().unwrap()).unwrap();
        assert_eq!(previous["name"], "Old User");
        assert_eq!(previous["slug"], "old-user");
        assert_eq!(changed["email"], "new@example.com");
        assert_eq!(changed["password"], true);

        let raw = extract(AuditEvent::UserDelete {
            user_id: 12,
            deleting_user_id: 13,
        });
        assert_event_type(&raw, "user.delete");
        assert_eq!(raw.user_id, Some(13));
        assert_eq!(raw.extra_id_1, Some(12));

        for (operation, expected) in [
            (UpdateMfaOperation::Setup, "setup"),
            (
                UpdateMfaOperation::ResetRecoveryCodes,
                "reset_recovery_codes",
            ),
            (UpdateMfaOperation::Disable, "disable"),
        ] {
            let raw = extract(AuditEvent::UserUpdateMfa {
                user_id: 12,
                operation,
            });
            assert_event_type(&raw, "user.update_mfa");
            assert_eq!(raw.extra_string_1.as_deref(), Some(expected));
        }

        let raw = extract(AuditEvent::SiteCreate {
            site_id: 20,
            user_id: Some(21),
        });
        assert_event_type(&raw, "site.create");
        assert_eq!(raw.site_id, Some(20));
        assert_eq!(raw.user_id, Some(21));

        let raw = extract(AuditEvent::SiteCreate {
            site_id: 22,
            user_id: None,
        });
        assert_event_type(&raw, "site.create");
        assert_eq!(raw.site_id, Some(22));
        assert_eq!(raw.user_id, None);

        let raw = extract(AuditEvent::SiteDelete {
            site_id: 23,
            deleting_user_id: 24,
        });
        assert_event_type(&raw, "site.delete");
        assert_eq!(raw.site_id, Some(23));
        assert_eq!(raw.user_id, Some(24));

        let previous_fields = SiteFields {
            name: Maybe::Set("Old Site"),
            license: Maybe::Set(License::CcBySa40),
            access_policy: Maybe::Set(AccessPolicy::Open),
            ..Default::default()
        };
        let changed_fields = SiteFields {
            slug: Maybe::Set("new-site"),
            layout: Maybe::Set(Some(Layout::Wikidot)),
            access_policy: Maybe::Set(AccessPolicy::Closed),
            ..Default::default()
        };
        let raw = extract(AuditEvent::SiteUpdate {
            site_id: 21,
            user_id: 22,
            previous_fields,
            changed_fields,
        });
        assert_event_type(&raw, "site.update");
        assert_eq!(raw.site_id, Some(21));
        assert_eq!(raw.user_id, Some(22));
        let previous: serde_json::Value =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        let changed: serde_json::Value =
            serde_json::from_str(raw.extra_string_2.as_deref().unwrap()).unwrap();
        assert_eq!(previous["name"], "Old Site");
        assert_eq!(changed["slug"], "new-site");
        assert_eq!(changed["layout"], "wikidot");
        assert_eq!(changed["access_policy"], "closed");

        let raw = extract(AuditEvent::PageCategoryUpdate {
            site_id: 21,
            category_id: 23,
            user_id: 22,
            previous_fields: PageCategoryFields {
                top_bar_page: Maybe::Set(Some("nav:top")),
                ..Default::default()
            },
            changed_fields: PageCategoryFields {
                top_bar_page: Maybe::Set(Some("nav:alternate")),
                side_bar_page: Maybe::Set(None),
                template_page_id: Maybe::Set(Some(24)),
                license: Maybe::Set(Some("cc-by-3.0")),
                license_other: Maybe::Set(None),
                ..Default::default()
            },
        });
        assert_event_type(&raw, "page_category.update");
        assert_eq!(raw.site_id, Some(21));
        assert_eq!(raw.user_id, Some(22));
        assert_eq!(raw.extra_id_1, Some(23));
        let previous: serde_json::Value =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        let changed: serde_json::Value =
            serde_json::from_str(raw.extra_string_2.as_deref().unwrap()).unwrap();
        assert_eq!(previous["top_bar_page"], "nav:top");
        assert_eq!(changed["top_bar_page"], "nav:alternate");
        assert!(changed["side_bar_page"].is_null());
        assert_eq!(changed["template_page_id"], 24);
        assert_eq!(changed["license"], "cc-by-3.0");
    }

    #[test]
    fn extracts_site_settings_transfer_events() {
        let raw = extract(AuditEvent::SiteSettingsExport {
            site_id: 21,
            user_id: 22,
            categories: vec![String::from("general"), String::from("page_categories")],
        });
        assert_event_type(&raw, "site_settings.export");
        assert_eq!(raw.site_id, Some(21));
        assert_eq!(raw.user_id, Some(22));
        let categories: serde_json::Value =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        assert_eq!(
            categories,
            serde_json::json!(["general", "page_categories"])
        );

        let raw = extract(AuditEvent::SiteSettingsImport {
            site_id: 21,
            user_id: 22,
            categories: vec![String::from("general")],
        });
        assert_event_type(&raw, "site_settings.import");
        assert_eq!(raw.site_id, Some(21));
        assert_eq!(raw.user_id, Some(22));
        let categories: serde_json::Value =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        assert_eq!(categories, serde_json::json!(["general"]));
    }

    #[test]
    fn site_update_icon_fields_serialize_set_clear_and_unset_states() {
        let raw = extract(AuditEvent::SiteUpdate {
            site_id: 21,
            user_id: 22,
            previous_fields: SiteFields {
                favicon_source: Maybe::Set(Some("/local--files/site/favicon.png")),
                ios_icon_source: Maybe::Set(None),
                ..Default::default()
            },
            changed_fields: SiteFields {
                favicon_source: Maybe::Set(None),
                windows_tile_source: Maybe::Set(Some(
                    "/local--files/site/windows-tile.png",
                )),
                ..Default::default()
            },
        });

        let previous: serde_json::Value =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        let changed: serde_json::Value =
            serde_json::from_str(raw.extra_string_2.as_deref().unwrap()).unwrap();

        assert_eq!(
            previous,
            serde_json::json!({
                "favicon_source": "/local--files/site/favicon.png",
                "ios_icon_source": null,
            }),
        );
        assert_eq!(
            changed,
            serde_json::json!({
                "favicon_source": null,
                "windows_tile_source": "/local--files/site/windows-tile.png",
            }),
        );
    }

    #[test]
    fn extracts_page_events() {
        let raw = extract(AuditEvent::PageCreate {
            user_id: 1,
            site_id: 2,
            page_id: 3,
            revision_id: 4,
            category_id: 5,
        });
        assert_event_type(&raw, "page.create");
        assert_eq!(raw.user_id, Some(1));
        assert_eq!(raw.site_id, Some(2));
        assert_eq!(raw.page_id, Some(3));
        assert_eq!(raw.extra_id_1, Some(4));
        assert_eq!(raw.extra_id_2, Some(5));

        let raw = extract(AuditEvent::PageEdit {
            user_id: 6,
            site_id: 7,
            page_id: 8,
            revision_id: None,
        });
        assert_event_type(&raw, "page.edit");
        assert_eq!(raw.extra_id_1, None);

        let occurred_at = time::OffsetDateTime::UNIX_EPOCH;
        let metadata = PageEditDeniedMetadata {
            action: "edit".into(),
            cause: PageEditDenialCause::PageLock,
            first_occurred_at: occurred_at,
            last_occurred_at: occurred_at,
        };
        let raw = extract(AuditEvent::PageEditDenied {
            user_id: Some(60),
            site_id: 70,
            page_id: 80,
            occurrence_count: 3,
            metadata: metadata.clone(),
        });
        assert_event_type(&raw, "page.edit_denied");
        assert_eq!(raw.user_id, Some(60));
        assert_eq!(raw.site_id, Some(70));
        assert_eq!(raw.page_id, Some(80));
        assert_eq!(raw.extra_number, Some(3));
        assert_eq!(raw.extra_id_1, None);
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_2, None);
        let stored: PageEditDeniedMetadata =
            serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
        assert_eq!(stored, metadata);

        let raw = extract(AuditEvent::PageRevisionVisibilityUpdate {
            user_id: 31,
            site_id: 32,
            page_id: 33,
            revision_id: 34,
        });
        assert_event_type(&raw, "page_revision.update_visibility");
        assert_eq!(raw.user_id, Some(31));
        assert_eq!(raw.site_id, Some(32));
        assert_eq!(raw.page_id, Some(33));
        assert_eq!(raw.extra_id_1, Some(34));

        let raw = extract(AuditEvent::PageRevisionCommentUpdate {
            user_id: 41,
            site_id: 42,
            page_id: 43,
            revision_id: 44,
        });
        assert_event_type(&raw, "page_revision.update_comments");
        assert_eq!(raw.user_id, Some(41));
        assert_eq!(raw.site_id, Some(42));
        assert_eq!(raw.page_id, Some(43));
        assert_eq!(raw.extra_id_1, Some(44));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);

        let raw = extract(AuditEvent::PageMove {
            user_id: 9,
            site_id: 10,
            page_id: 11,
            revision_id: 12,
            old_slug: "old",
            new_slug: "new",
        });
        assert_event_type(&raw, "page.move");
        assert_eq!(raw.extra_id_1, Some(12));
        assert_eq!(raw.extra_string_1.as_deref(), Some("old"));
        assert_eq!(raw.extra_string_2.as_deref(), Some("new"));

        let raw = extract(AuditEvent::PageDelete {
            user_id: 13,
            site_id: 14,
            page_id: 15,
            revision_id: 16,
            page_slug: "deleted",
        });
        assert_event_type(&raw, "page.delete");
        assert_eq!(raw.extra_id_1, Some(16));
        assert_eq!(raw.extra_string_1.as_deref(), Some("deleted"));

        let raw = extract(AuditEvent::PageUndelete {
            user_id: 17,
            site_id: 18,
            page_id: 19,
            revision_id: 20,
            category_id: 21,
            page_slug: "restored",
        });
        assert_event_type(&raw, "page.undelete");
        assert_eq!(raw.extra_id_1, Some(20));
        assert_eq!(raw.extra_id_2, Some(21));
        assert_eq!(raw.extra_string_1.as_deref(), Some("restored"));

        let raw = extract(AuditEvent::PageRollback {
            user_id: 22,
            site_id: 23,
            page_id: 24,
            revision_id: Some(25),
            revision_number: 26,
        });
        assert_event_type(&raw, "page.rollback");
        assert_eq!(raw.extra_id_1, Some(25));
        assert_eq!(raw.extra_number, Some(26));

        let raw = extract(AuditEvent::PageLayoutUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            layout: Some(Layout::Wikidot),
        });
        assert_event_type(&raw, "page_layout.update");
        assert_eq!(raw.extra_string_1.as_deref(), Some("wikidot"));

        let raw = extract(AuditEvent::PageRatingUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            disabled: true,
        });
        assert_event_type(&raw, "page_rating.update");
        assert_eq!(raw.extra_string_1.as_deref(), Some("disabled"));

        let raw = extract(AuditEvent::PageRatingUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            disabled: false,
        });
        assert_event_type(&raw, "page_rating.update");
        assert_eq!(raw.extra_string_1.as_deref(), Some("enabled"));

        let raw = extract(AuditEvent::PageLicenseUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            license: Some("cc-by-sa-4.0"),
            license_other: None,
        });
        assert_event_type(&raw, "page_license.update");
        assert_eq!(raw.extra_string_1.as_deref(), Some("cc-by-sa-4.0"));
        assert_eq!(raw.extra_string_2, None);

        let raw = extract(AuditEvent::PageLicenseUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            license: Some("other"),
            license_other: Some("<strong>Custom</strong>"),
        });
        assert_event_type(&raw, "page_license.update");
        assert_eq!(raw.extra_string_1.as_deref(), Some("other"));
        assert_eq!(
            raw.extra_string_2.as_deref(),
            Some("<strong>Custom</strong>")
        );

        let raw = extract(AuditEvent::PageLicenseUpdate {
            user_id: 27,
            site_id: 28,
            page_id: 29,
            license: None,
            license_other: None,
        });
        assert_event_type(&raw, "page_license.update");
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
    }

    #[test]
    fn extracts_file_create_event() {
        let raw = extract(AuditEvent::FileCreate {
            user_id: 31,
            site_id: 32,
            page_id: 33,
            file_id: 34,
            revision_id: 35,
        });
        assert_event_type(&raw, "file.create");
        assert_eq!(raw.user_id, Some(31));
        assert_eq!(raw.site_id, Some(32));
        assert_eq!(raw.page_id, Some(33));
        assert_eq!(raw.extra_id_1, Some(34));
        assert_eq!(raw.extra_id_2, Some(35));
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn extracts_file_edit_event() {
        let raw = extract(AuditEvent::FileEdit {
            user_id: 36,
            site_id: 37,
            page_id: 38,
            file_id: 39,
            revision_id: 40,
        });
        assert_event_type(&raw, "file.edit");
        assert_eq!(raw.user_id, Some(36));
        assert_eq!(raw.site_id, Some(37));
        assert_eq!(raw.page_id, Some(38));
        assert_eq!(raw.extra_id_1, Some(39));
        assert_eq!(raw.extra_id_2, Some(40));
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn extracts_file_set_description_event() {
        let raw = extract(AuditEvent::FileSetDescription {
            user_id: 41,
            site_id: 42,
            page_id: 43,
            file_id: 44,
        });
        assert_event_type(&raw, "file.set_description");
        assert_eq!(raw.user_id, Some(41));
        assert_eq!(raw.site_id, Some(42));
        assert_eq!(raw.page_id, Some(43));
        assert_eq!(raw.extra_id_1, Some(44));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn extracts_import_file_events() {
        let raw = extract(AuditEvent::ImportFile {
            site_id: 51,
            page_id: 52,
            file_id: 53,
            file_name: "theend.jpg",
        });
        assert_event_type(&raw, "import.file");
        assert_eq!(raw.user_id, None);
        assert_eq!(raw.site_id, Some(51));
        assert_eq!(raw.page_id, Some(52));
        assert_eq!(raw.extra_id_1, Some(53));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1.as_deref(), Some("theend.jpg"),);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::ImportFileDelete {
            site_id: 61,
            page_id: 62,
            file_id: 63,
            file_name: "gone.jpg",
        });
        assert_event_type(&raw, "import.file-delete");
        assert_eq!(raw.user_id, None);
        assert_eq!(raw.site_id, Some(61));
        assert_eq!(raw.page_id, Some(62));
        assert_eq!(raw.extra_id_1, Some(63));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1.as_deref(), Some("gone.jpg"));
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn extracts_file_undelete_event() {
        let raw = extract(AuditEvent::FileUndelete {
            user_id: 41,
            site_id: 42,
            page_id: 43,
            file_id: 44,
            revision_id: 45,
        });
        assert_event_type(&raw, "file.undelete");
        assert_eq!(raw.user_id, Some(41));
        assert_eq!(raw.site_id, Some(42));
        assert_eq!(raw.page_id, Some(43));
        assert_eq!(raw.extra_id_1, Some(44));
        assert_eq!(raw.extra_id_2, Some(45));
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn extracts_file_rollback_event() {
        let raw = extract(AuditEvent::FileRollback {
            user_id: 46,
            site_id: 47,
            page_id: 48,
            file_id: 49,
            revision_id: 50,
            revision_number: 3,
        });
        assert_event_type(&raw, "file.rollback");
        assert_eq!(raw.user_id, Some(46));
        assert_eq!(raw.site_id, Some(47));
        assert_eq!(raw.page_id, Some(48));
        assert_eq!(raw.extra_id_1, Some(49));
        assert_eq!(raw.extra_id_2, Some(50));
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, Some(3));
    }

    #[test]
    fn extracts_filter_events_for_each_object_scope() {
        let info = FilterSummary {
            filter_id: 30,
            site_id: None,
            match_kind: crate::types::FilterMatchKind::Regex,
            severity: crate::types::FilterSeverity::Block,
            public_reason: None,
            regex: str!("forbidden"),
            description: str!("blocked word"),
        };

        for (object, ids) in [
            (ObjectScope::User(31), (Some(31), None, None, None)),
            (ObjectScope::Site(32), (None, Some(32), None, None)),
            (ObjectScope::Page(33), (None, None, Some(33), None)),
            (ObjectScope::File(34), (None, None, None, Some(34))),
            (ObjectScope::Other, (None, None, None, None)),
        ] {
            let raw = extract(AuditEvent::FilterViolation {
                object,
                info: &info,
                field: "title",
                value: "forbidden text",
            });
            assert_event_type(&raw, "filter.violation");
            assert_eq!(raw.user_id, ids.0);
            assert_eq!(raw.site_id, ids.1);
            assert_eq!(raw.page_id, ids.2);
            assert_eq!(raw.extra_id_1, ids.3);

            let metadata: serde_json::Value =
                serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
            assert_eq!(metadata["filter_id"], 30);
            assert_eq!(metadata["regex"], "forbidden");
            assert_eq!(metadata["description"], "blocked word");
            assert_eq!(metadata["field"], "title");
            assert_eq!(metadata["value"], "forbidden text");
        }
    }

    #[test]
    fn extracts_role_permission_and_lock_events() {
        let raw = extract(AuditEvent::RoleCreate {
            site_id: 40,
            role_id: 41,
            creating_user_id: 42,
        });
        assert_event_type(&raw, "role.create");
        assert_eq!(raw.site_id, Some(40));
        assert_eq!(raw.extra_id_1, Some(41));
        assert_eq!(raw.user_id, Some(42));

        let raw = extract(AuditEvent::RoleUpdate {
            role_id: 43,
            name: Some("Moderators"),
            description: Some("Can edit pages"),
            updating_user_id: 44,
        });
        assert_event_type(&raw, "role.update");
        assert_eq!(raw.extra_id_1, Some(43));
        assert_eq!(raw.extra_string_1.as_deref(), Some("Moderators"));
        assert_eq!(raw.extra_string_2.as_deref(), Some("Can edit pages"));

        let raw = extract(AuditEvent::RoleDelete {
            role_id: 45,
            deleting_user_id: 46,
        });
        assert_event_type(&raw, "role.delete");
        assert_eq!(raw.extra_id_1, Some(45));
        assert_eq!(raw.user_id, Some(46));

        let raw = extract(AuditEvent::RoleReparent {
            role_id: 47,
            new_parent_id: Some(48),
            reparenting_user_id: 49,
        });
        assert_event_type(&raw, "role.reparent");
        assert_eq!(raw.extra_id_1, Some(47));
        assert_eq!(raw.extra_id_2, Some(48));

        let raw = extract(AuditEvent::GrantUserRole {
            user_id: 50,
            role_id: 51,
            assigning_user_id: 52,
            expires_at: Some(OffsetDateTime::UNIX_EPOCH),
        });
        assert_event_type(&raw, "user_role.grant");
        assert_eq!(raw.user_id, Some(52));
        assert_eq!(raw.extra_id_1, Some(50));
        assert_eq!(raw.extra_id_2, Some(51));
        assert_eq!(
            raw.extra_string_1.as_deref(),
            Some("1970-01-01 0:00:00.0 +00:00:00"),
        );

        let raw = extract(AuditEvent::RevokeUserRole {
            user_id: 53,
            role_id: 54,
            revoking_user_id: 55,
        });
        assert_event_type(&raw, "user_role.revoke");
        assert_eq!(raw.user_id, Some(55));
        assert_eq!(raw.extra_id_1, Some(53));
        assert_eq!(raw.extra_id_2, Some(54));

        let old_permissions =
            vec![Permission::new(Resource::Page, Action::View).unwrap()];
        let new_permissions =
            vec![Permission::new(Resource::Page, Action::Edit).unwrap()];
        let raw = extract(AuditEvent::UpdatePermissions {
            role_id: 56,
            updating_user_id: 57,
            old_permissions,
            new_permissions,
        });
        assert_event_type(&raw, "role.update_permissions");
        assert_eq!(raw.extra_id_1, Some(56));
        assert!(raw.extra_string_1.as_deref().unwrap().contains("view"));
        assert!(raw.extra_string_2.as_deref().unwrap().contains("edit"));

        let raw = extract(AuditEvent::PageLockCreate {
            user_id: 58,
            site_id: 59,
            page_id: 60,
            page_lock_id: 61,
            lock_type: PageLockType::PermissionOnly,
        });
        assert_event_type(&raw, "page_lock.create");
        assert_eq!(raw.site_id, Some(59));
        assert_eq!(raw.extra_id_1, Some(61));
        assert_eq!(raw.extra_string_1.as_deref(), Some("permission-only"));

        let raw = extract(AuditEvent::PageLockRemove {
            user_id: 62,
            site_id: 59,
            page_id: 63,
            page_lock_id: 64,
            lock_type: PageLockType::Wikidot,
        });
        assert_event_type(&raw, "page_lock.remove");
        assert_eq!(raw.site_id, Some(59));
        assert_eq!(raw.page_id, Some(63));
        assert_eq!(raw.extra_id_1, Some(64));
        assert_eq!(raw.extra_string_1.as_deref(), Some("wikidot"));

        let raw = extract(AuditEvent::PageLockWhitelistUpdate {
            user_id: 65,
            site_id: 59,
            page_id: 66,
            page_lock_id: 67,
            added: vec![68],
            removed: vec![69],
        });
        assert_event_type(&raw, "page_lock.whitelist_update");
        assert_eq!(raw.page_id, Some(66));
        assert_eq!(raw.extra_id_1, Some(67));
        assert_eq!(raw.extra_string_1.as_deref(), Some("[68]"));
        assert_eq!(raw.extra_string_2.as_deref(), Some("[69]"));
    }

    #[test]
    fn extracts_page_lock_release_events() {
        let expires_at = OffsetDateTime::UNIX_EPOCH + time::Duration::hours(1);
        let raw = extract(AuditEvent::PageLockReleaseGrant {
            user_id: 70,
            site_id: 59,
            page_id: 66,
            page_lock_id: 67,
            page_lock_release_id: 68,
            target_user_id: 71,
            expires_at,
        });
        assert_event_type(&raw, "page_lock.release_grant");
        assert_eq!(raw.user_id, Some(70));
        assert_eq!(raw.site_id, Some(59));
        assert_eq!(raw.page_id, Some(66));
        assert_eq!(raw.extra_id_1, Some(67));
        assert_eq!(raw.extra_id_2, Some(68));
        assert_eq!(raw.extra_string_2.as_deref(), Some("71"));
        assert!(raw.extra_string_1.is_some());
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::PageLockReleaseRevoke {
            user_id: 70,
            site_id: 59,
            page_id: 66,
            page_lock_id: 67,
            page_lock_release_id: 68,
            target_user_id: 71,
        });
        assert_event_type(&raw, "page_lock.release_revoke");
        assert_eq!(raw.extra_id_2, Some(68));
        assert_eq!(raw.extra_string_1.as_deref(), Some("71"));
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::PageLockReleaseExpire {
            user_id: 70,
            site_id: 59,
            page_id: 66,
            page_lock_id: 67,
            page_lock_release_id: 68,
            target_user_id: 71,
        });
        assert_event_type(&raw, "page_lock.release_expire");
        assert_eq!(raw.extra_id_2, Some(68));
        assert_eq!(raw.extra_string_1.as_deref(), Some("71"));
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::PageLockReleaseConsume {
            user_id: 71,
            site_id: 59,
            page_id: 66,
            page_lock_id: 67,
            page_lock_release_id: 68,
            revision_id: 99,
        });
        assert_event_type(&raw, "page_lock.release_consume");
        assert_eq!(raw.user_id, Some(71));
        assert_eq!(raw.extra_id_2, Some(68));
        assert_eq!(raw.extra_string_1.as_deref(), Some("99"));
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::PageHoldCreate {
            user_id: 71,
            site_id: 59,
            page_id: 66,
            page_hold_id: 77,
        });
        assert_event_type(&raw, "page_hold.create");
        assert_eq!(raw.user_id, Some(71));
        assert_eq!(raw.site_id, Some(59));
        assert_eq!(raw.page_id, Some(66));
        assert_eq!(raw.extra_id_1, Some(77));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);

        let raw = extract(AuditEvent::PageHoldLift {
            user_id: 72,
            site_id: 59,
            page_id: 66,
            page_hold_id: 77,
        });
        assert_event_type(&raw, "page_hold.lift");
        assert_eq!(raw.user_id, Some(72));
        assert_eq!(raw.site_id, Some(59));
        assert_eq!(raw.page_id, Some(66));
        assert_eq!(raw.extra_id_1, Some(77));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
    }

    #[test]
    fn extracts_authorization_token_events() {
        let raw = extract(AuditEvent::AuthorizationTokenCreate {
            user_id: 70,
            object_type: AuthorizedObject::BotUser,
            description: "automation",
        });
        assert_event_type(&raw, "authorization_token.create");
        assert_eq!(raw.user_id, Some(70));
        assert_eq!(raw.extra_string_1.as_deref(), Some("bot-user"));
        let metadata: serde_json::Value =
            serde_json::from_str(raw.extra_string_2.as_deref().unwrap()).unwrap();
        assert_eq!(metadata["description"], "automation");

        let raw = extract(AuditEvent::AuthorizationTokenVerify {
            token_id: 71,
            object_type: AuthorizedObject::Site,
        });
        assert_event_type(&raw, "authorization_token.verify");
        assert_eq!(raw.extra_id_1, Some(71));
        assert_eq!(raw.extra_string_1.as_deref(), Some("site"));
        assert_eq!(raw.extra_string_2, None);
    }

    #[test]
    fn extracts_forum_tier_lock_events() {
        let raw = extract(AuditEvent::ForumCategoryLockCreate {
            user_id: 80,
            site_id: 81,
            forum_category_id: 82,
            forum_category_lock_id: 83,
            lock_type: "permission-only".to_owned(),
        });
        assert_event_type(&raw, "forum_category_lock.create");
        assert_eq!(raw.user_id, Some(80));
        assert_eq!(raw.site_id, Some(81));
        assert_eq!(raw.page_id, None);
        assert_eq!(raw.extra_id_1, Some(82));
        assert_eq!(raw.extra_id_2, Some(83));
        assert_eq!(raw.extra_string_1.as_deref(), Some("permission-only"));
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::ForumCategoryLockRemove {
            user_id: 84,
            site_id: 81,
            forum_category_id: 82,
            forum_category_lock_id: 83,
            lock_type: "permission-only".to_owned(),
        });
        assert_event_type(&raw, "forum_category_lock.remove");
        assert_eq!(raw.user_id, Some(84));
        assert_eq!(raw.site_id, Some(81));
        assert_eq!(raw.page_id, None);
        assert_eq!(raw.extra_id_1, Some(82));
        assert_eq!(raw.extra_id_2, Some(83));
        assert_eq!(raw.extra_string_1.as_deref(), Some("permission-only"));
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::ForumGroupLockCreate {
            user_id: 85,
            site_id: 81,
            forum_group_id: 86,
            forum_group_lock_id: 87,
            lock_type: "wikidot".to_owned(),
        });
        assert_event_type(&raw, "forum_group_lock.create");
        assert_eq!(raw.user_id, Some(85));
        assert_eq!(raw.site_id, Some(81));
        assert_eq!(raw.page_id, None);
        assert_eq!(raw.extra_id_1, Some(86));
        assert_eq!(raw.extra_id_2, Some(87));
        assert_eq!(raw.extra_string_1.as_deref(), Some("wikidot"));
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::ForumGroupLockRemove {
            user_id: 88,
            site_id: 81,
            forum_group_id: 86,
            forum_group_lock_id: 87,
            lock_type: "wikidot".to_owned(),
        });
        assert_event_type(&raw, "forum_group_lock.remove");
        assert_eq!(raw.user_id, Some(88));
        assert_eq!(raw.site_id, Some(81));
        assert_eq!(raw.page_id, None);
        assert_eq!(raw.extra_id_1, Some(86));
        assert_eq!(raw.extra_id_2, Some(87));
        assert_eq!(raw.extra_string_1.as_deref(), Some("wikidot"));
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn safety_auth_sweep_audit_events_extract_expected_fields() {
        let raw = extract(AuditEvent::UserAnonymize {
            user_id: 42,
            actor_user_id: -1,
            account_deleted: true,
            reason: "gdpr request",
        });
        assert_event_type(&raw, "user.anonymize");
        assert_eq!(raw.user_id, Some(-1));
        assert_eq!(raw.extra_id_1, Some(42));
        assert_eq!(raw.extra_string_1.as_deref(), Some("gdpr request"));
        assert_eq!(raw.extra_string_2.as_deref(), Some("deleted"));

        let raw = extract(AuditEvent::PagesAnonymize {
            site_id: 7,
            actor_user_id: 3,
            target_user_id: Some(42),
            page_count: 5,
            reason: "author request",
        });
        assert_event_type(&raw, "page.anonymize_batch");
        assert_eq!(raw.site_id, Some(7));
        assert_eq!(raw.extra_id_1, Some(42));
        assert_eq!(raw.extra_number, Some(5));

        let raw = extract(AuditEvent::UserConvertMemorial {
            user_id: 42,
            actor_user_id: -1,
        });
        assert_event_type(&raw, "user.convert_memorial");
        assert_eq!(raw.extra_id_1, Some(42));

        let raw = extract(AuditEvent::SiteBanSyncSet {
            target_site_id: 2,
            source_site_id: 1,
            actor_user_id: 3,
        });
        assert_event_type(&raw, "site_ban_sync.set");
        assert_eq!(raw.site_id, Some(2));
        assert_eq!(raw.extra_id_1, Some(1));

        let raw = extract(AuditEvent::SiteBanSyncRemove {
            target_site_id: 2,
            source_site_id: 1,
            actor_user_id: 3,
            keep_mirrored_bans: false,
        });
        assert_event_type(&raw, "site_ban_sync.remove");
        assert_eq!(raw.extra_string_1.as_deref(), Some("remove"));

        let raw = extract(AuditEvent::SiteStaffSyncSet {
            target_site_id: 2,
            source_site_id: 1,
            actor_user_id: 3,
        });
        assert_event_type(&raw, "site_staff_sync.set");
        assert_eq!(raw.site_id, Some(2));
        assert_eq!(raw.extra_id_1, Some(1));

        let raw = extract(AuditEvent::SiteStaffSyncRemove {
            target_site_id: 2,
            source_site_id: 1,
            actor_user_id: 3,
            keep_synced_roles: true,
        });
        assert_event_type(&raw, "site_staff_sync.remove");
        assert_eq!(raw.extra_string_1.as_deref(), Some("keep"));

        let raw = extract(AuditEvent::RegistrationSpikeFlag {
            user_id: 99,
            review_item_id: 100,
            recent_count: 35,
            baseline_average: 4.5,
            threshold: 13.5,
        });
        assert_event_type(&raw, "registration.spike_flag");
        assert_eq!(raw.user_id, Some(99));
        assert_eq!(raw.extra_id_1, Some(100));
        assert_eq!(raw.extra_id_2, Some(35));
    }

    #[test]
    fn extracts_forum_post_lock_and_message_warrant_events() {
        let raw = extract(AuditEvent::ForumPostLockCreate {
            user_id: 90,
            site_id: 91,
            forum_post_id: 92,
            forum_post_lock_id: 93,
            lock_type: "staff_only".to_owned(),
        });
        assert_event_type(&raw, "forum_post_lock.create");
        assert_eq!(raw.extra_id_1, Some(92));
        assert_eq!(raw.extra_id_2, Some(93));
        assert_eq!(raw.extra_string_1.as_deref(), Some("staff_only"));

        let raw = extract(AuditEvent::ForumPostLockRemove {
            user_id: 90,
            site_id: 91,
            forum_post_id: 92,
            forum_post_lock_id: 93,
            lock_type: "moderator_only".to_owned(),
        });
        assert_event_type(&raw, "forum_post_lock.remove");
        assert_eq!(raw.extra_string_1.as_deref(), Some("moderator_only"));

        let raw = extract(AuditEvent::MessageWarrantCreate {
            user_id: 1,
            message_warrant_id: 10,
            disciplinary_item_id: Some(44),
            disciplinary_reference: "CASE-44",
        });
        assert_event_type(&raw, "message_warrant.create");
        assert_eq!(raw.extra_id_1, Some(10));
        assert_eq!(raw.extra_id_2, Some(44));
        assert_eq!(raw.extra_string_1.as_deref(), Some("CASE-44"));

        let raw = extract(AuditEvent::MessageWarrantExecute {
            user_id: 1,
            message_warrant_id: 10,
            matched_message_count: 3,
        });
        assert_event_type(&raw, "message_warrant.execute");
        assert_eq!(raw.extra_id_1, Some(10));
        assert_eq!(raw.extra_number, Some(3));

        let raw = extract(AuditEvent::MessageWarrantRevoke {
            user_id: 1,
            message_warrant_id: 10,
        });
        assert_event_type(&raw, "message_warrant.revoke");
        assert_eq!(raw.extra_id_1, Some(10));
    }

    #[test]
    fn site_member_join_leave_and_remove_have_distinct_event_types_and_copy() {
        let join = extract(AuditEvent::JoinSiteMember {
            user_id: 10,
            site_id: 20,
            joining_user_id: 10,
        });
        let leave = extract(AuditEvent::LeaveSiteMember {
            user_id: 10,
            site_id: 20,
        });
        let remove = extract(AuditEvent::RemoveSiteMember {
            user_id: 10,
            site_id: 20,
            removing_user_id: 1,
            reason: "inactive",
        });
        assert_event_type(&join, "site_member.join");
        assert_event_type(&leave, "site_member.leave");
        assert_event_type(&remove, "site_member.remove");

        assert_eq!(
            format_site_member_activity_label(join.event_type),
            Some("A new member joined your site")
        );
        assert_eq!(
            format_site_member_activity_label(leave.event_type),
            Some("A member left your site")
        );
        assert_eq!(
            format_site_member_activity_label(remove.event_type),
            Some("A member was removed from your site")
        );
        assert_eq!(format_site_member_activity_label("page.edit"), None);
    }
}
