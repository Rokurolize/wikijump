/*
 * error/error_type/mod.rs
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

mod code;
mod data;
mod summary;

#[cfg(test)]
mod tests;

use crate::hash::BlobHash;
use crate::models::user::Model as WikijumpUserModel;
use crate::models::wikidot_user::Model as WikidotUserModel;
use crate::services::filter::FilterSummary;
use crate::services::view::ViewType;
use fluent::FluentError;
use fluent_syntax::parser::ParserError as FluentParserError;

#[derive(Debug, Clone, PartialEq)]
pub enum ErrorType {
    ApplicationStart,
    Request,
    DatabaseSeeder,
    HealthCheck,
    Login,
    Logout,
    Site,
    SiteSettings,
    User,
    Page,
    PageRevision,
    PageLink,
    PageOutdater,
    PageVote,
    File,
    FileRevision,
    GetView(ViewType),
    Job,
    Render,
    PageLock,

    ServerSetup,
    DatabaseSetup,
    RedisSetup,
    ConfigSetup,

    DatabaseQuery,
    RedisQuery,
    RenderTimeout,
    RenderLockBlocked,
    RenderBusy,
    RateLimited,
    EmailVerification,
    DatabaseImport,
    Localization,
    Fluent(Vec<FluentError>),
    FluentParser(Vec<FluentParserError>),
    Cryptography(String),
    EmailSend,

    Text,
    Blob,
    Message,
    MessageDraft,
    MessageRecord,
    SiteMembership,
    PageAttribution,
    PageCategory,
    PageParent,
    PageQuery,
    UserBotOwner,
    UserMfa,
    Caddyfile,
    BasicError,
    License,
    TextBlock,
    AuditLog,
    BlueprintPage,
    Filter,
    CustomDomain,
    Alias,
    AuthorizationToken,
    Forum,
    ForumDisabled,
    ForumGroup,
    ForumCategory,
    ForumThread,
    ForumPost,
    ForumPostRevision,
    ModerationReview,
    Vandalism,
    SlugRule,
    Notification,
    SiteFamily,
    SlugQuarantine,
    PagePart,
    ContentRule,
    OAuth2,
    Saml,
    WikidotBridge,
    SlotRange,
    ContentGate,
    PagePullRequest,
    PageSeries,

    AliasNotFound,
    RelationNotFound,
    UserNotFound,
    SiteNotFound,
    PageNotFound,
    PageCategoryNotFound,
    PageParentNotFound,
    PageRevisionNotFound,
    FileNotFound,
    FileRevisionNotFound,
    VoteNotFound,
    FilterNotFound,
    CustomDomainNotFound,
    MessageNotFound,
    MessageDeleted,
    MessageDraftNotFound,
    MessageDraftAlreadySent {
        record_id: String,
    },
    BlobNotFound,
    TextNotFound,
    ForumGroupNotFound,
    ForumCategoryNotFound,
    ForumThreadNotFound,
    ForumPostNotFound,
    ForumPostRevisionNotFound,
    TextBlockNotFound,
    ModerationReviewNotFound,
    SlugRuleNotFound,
    NotificationNotFound,
    SiteFamilyNotFound,
    SiteFamilyMemberNotFound,
    SlugQuarantineNotFound,
    PagePartNotFound,
    ContentRuleNotFound,
    OAuth2ClientNotFound,
    SamlProviderNotFound,
    WikidotBridgeNotFound,
    SlotRangeNotFound,
    ContentGateNotFound,
    PagePullRequestNotFound,
    PageSeriesNotFound,

    UserExists,
    UserMfaExists,
    SiteExists,
    PageExists,
    PageSlugExists,
    FileExists,
    FilterExists,
    CustomDomainExists,
    PageLockExists,
    PageHoldActive {
        page_hold_id: i64,
        user_id: i64,
        created_at: String,
        reason: String,
    },
    SlugRuleExists,
    SiteFamilyExists,
    SiteFamilyMemberExists,
    PagePartExists,
    PageSeriesExists,

    InvalidAuthentication,
    InvalidSessionToken,
    CreateSession,
    Session,
    SessionUserId {
        active_user_id: i64,
        session_user_id: i64,
    },
    EmptyPassword,
    InvalidAuthorizationToken,
    NotAuthenticated,

    Permission,
    Role,
    AddRolePermission,
    GrantUserRole,
    RevokeUserRole,
    RoleNotFound,
    PermissionDenied,
    CyclicRoleViolation {
        role_id: i64,
        parent_role_id: i64,
    },
    RoleHierarchyViolation {
        role_id: i64,
        parent_role_id: i64,
    },
    RoleRevisionConflict {
        expected_revision: i64,
        current_revision: i64,
    },
    DeleteRoleWithChildren,
    RoleNameReserved,

    BadRequest,

    UserNameTooShort,
    UserNameInvalidCharacters,
    UserSlugEmpty,
    UserEmailEmpty,
    UserWrongType,
    InsufficientNameChanges,
    DisallowedEmail,
    InvalidEmail,
    InvalidEmailToken,
    InvalidRegistrationChallenge,
    UserContactTargetUnavailable,
    Email,
    UserPasswordTooShort {
        length: usize,
        minimum: usize,
    },
    UserPasswordTooCommon,
    UserPasswordBreached {
        breach_count: u64,
    },
    CaptchaVerificationFailed,
    UserRevisionConflict {
        expected_revision: i64,
        current_revision: i64,
    },
    ExpectedWikijumpUser {
        was_user: Box<WikidotUserModel>,
    },
    ExpectedWikidotUser {
        was_user: Box<WikijumpUserModel>,
    },

    SiteSlugEmpty,

    PageSlugEmpty,
    PageSlugIsUrl,
    PageNotDeleted,
    CannotHideLatestRevision,
    NotLatestRevisionId,
    PageEditLockConflict,
    PageEditLockMissing,
    PageUndoConflict,
    PageEmptyDenied,
    PageEmptyConfirmationRequired,
    PageDraftDisabled,
    PageDraftDiscardConfirmationRequired,
    PagePullRequestsDisabled,
    PagePullRequestNotOpen,

    FileNameEmpty,
    FileNameTooLong {
        length: usize,
        maximum: usize,
    },
    FileNameInvalidCharacters,
    FileMimeEmpty,
    FileNotDeleted,

    ForumPostNotDeleted,

    LocaleInvalid {
        locale: String,
    },
    LocaleMissing {
        locale: String,
    },
    LocaleMessageMissing {
        message_key: String,
    },
    LocaleMessageValueMissing {
        message_key: String,
    },
    LocaleMessageAttributeMissing {
        message_key: String,
        attribute: String,
    },
    NoLocalesSpecified,

    FilterViolation {
        field: String,
        value: String,
        failed: Vec<FilterSummary>,
    },
    FilterRegexInvalid {
        regex: String,
    },
    FilterNotDeleted,
    SlugRuleRegexInvalid {
        regex: String,
    },
    PageSlugRuleBlocked,
    ForumNecropostBlocked {
        threshold_days: i32,
        days_since_last_post: i64,
    },
    SlugQuarantined,
    MassOperationLockMismatch,
    PageCategoryCreationRestricted,
    PageDeletionMessageRequired,
    ContentRuleRegexInvalid {
        regex: String,
    },
    PageContentRuleViolation {
        missing: Vec<String>,
    },
    SiteFeatureDisabled {
        feature: String,
    },
    ForumStaffPostRestricted {
        staff_reply_status: String,
    },
    ForumSelfReplyNotAllowed,
    InsecureHttpAssetDisallowed {
        urls: Vec<String>,
    },
    ImageSizeLimitExceeded {
        reasons: Vec<String>,
    },
    NoAvailableSlotInRange,
    RedirectRestricted {
        is_offsite: bool,
    },
    RedirectConfirmationRequired {
        destination: String,
        is_offsite: bool,
    },
    ContentGateRoleRestricted {
        tag: String,
    },

    BlobNotUploaded,
    BlobTooBig,
    BlobSizeMismatch {
        expected: usize,
        actual: usize,
    },
    BlobBlacklisted(BlobHash),
    BlobCannotBlacklistExisting,
    BlobBackend,

    MessageSubjectEmpty,
    MessageSubjectTooLong,
    MessageBodyEmpty,
    MessageBodyTooLong,
    MessageNoRecipients,
    MessageTooManyRecipients,

    CustomDomainSubdomain,
    CustomDomainWrongSite,
    CustomDomainUsePunycode {
        domain: String,
    },
    InvalidDomainValue {
        domain: String,
    },

    Relation,
    UserBlockRelation,
    UserBotOwnerRelation,
    UserFollowRelation,
    UserCustodianRelation,
    SiteBanRelation,
    SiteMemberRelation,
    SiteUserRelation,
    SiteBlockRelation,
    SiteWatchRelation,
    PageAttributionRelation,
    PageStarRelation,
    PageWatchRelation,
    PageTranslationRelation,

    UserBlockedUser,
    SiteBannedUser,
    SiteBlockMember,
}

impl ErrorType {
    pub fn is_high_level(&self) -> bool {
        matches!(self.code(), 1000..2000)
    }
}
