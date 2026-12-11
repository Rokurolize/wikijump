/*
 * error/error_type/code.rs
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

use super::ErrorType;

impl ErrorType {
    /// Returns a unique integer code for this type of error.
    ///
    /// Errors are divided into groups:
    /// * 1000 - High-level
    ///   * 1000 - Common
    ///   * 1100 - Intermediate Setup
    ///   * 1200 - Intermediate Operations
    ///   * 1300 - Other / Uncommon
    /// * 2000 - Data-consistency
    ///   * 2000 - Not Found
    ///   * 2100 - Already Exists
    /// * 3000 - Client / Protocol Errors
    ///   * 3000 - Authentication
    ///   * 3100 - Permissions
    /// * 4000 - Client / Request Errors / Core Data Objects
    ///   * 4000 - General
    ///   * 4100 - User
    ///   * 4200 - Site
    ///   * 4300 - Page
    ///   * 4400 - File
    /// * 5000 - Client / Request Errors / Ancillary Data Objects
    ///   * 5000 - Locale
    ///   * 5100 - Filter
    ///   * 5200 - Blob
    ///   * 5300 - Message
    ///   * 5400 - Domains
    /// * 6000 - Client / Request Errors / Composite Data
    ///   * 6000 - Relation Types
    ///   * 6100 - Relation Conflicts
    pub fn code(&self) -> i32 {
        match self {
            ErrorType::ApplicationStart => 1000,
            ErrorType::Request => 1001,
            ErrorType::DatabaseSeeder => 1002,
            ErrorType::HealthCheck => 1003,
            ErrorType::Login => 1004,
            ErrorType::Logout => 1005,
            ErrorType::Site => 1006,
            ErrorType::SiteSettings => 1007,
            ErrorType::User => 1008,
            ErrorType::Page => 1009,
            ErrorType::PageRevision => 1010,
            ErrorType::PageLink => 1011,
            ErrorType::PageOutdater => 1012,
            ErrorType::PageVote => 1013,
            ErrorType::File => 1014,
            ErrorType::FileRevision => 1015,
            ErrorType::GetView(_) => 1016,
            ErrorType::Job => 1017,
            ErrorType::Render => 1018,
            ErrorType::PageLock => 1019,

            ErrorType::ServerSetup => 1100,
            ErrorType::DatabaseSetup => 1101,
            ErrorType::RedisSetup => 1102,
            ErrorType::ConfigSetup => 1103,

            ErrorType::DatabaseQuery => 1200,
            ErrorType::RedisQuery => 1201,
            ErrorType::RenderTimeout => 1202,
            ErrorType::RenderLockBlocked => 1211,
            ErrorType::RenderBusy => 1210,
            ErrorType::RateLimited => 1203,
            ErrorType::EmailVerification => 1204,
            ErrorType::DatabaseImport => 1205,
            ErrorType::Localization => 1206,
            ErrorType::Fluent(_) => 1207,
            ErrorType::FluentParser(_) => 1208,
            ErrorType::Cryptography(_) => 1209,
            ErrorType::EmailSend => 1210,

            ErrorType::Text => 1300,
            ErrorType::Blob => 1301,
            ErrorType::Message => 1302,
            ErrorType::MessageDraft => 1303,
            ErrorType::MessageRecord => 1304,
            ErrorType::SiteMembership => 1305,
            ErrorType::PageAttribution => 1306,
            ErrorType::PageCategory => 1307,
            ErrorType::PageParent => 1308,
            ErrorType::PageQuery => 1309,
            ErrorType::UserBotOwner => 1310,
            ErrorType::UserMfa => 1311,
            ErrorType::Caddyfile => 1312,
            ErrorType::BasicError => 1313,
            ErrorType::License => 1314,
            ErrorType::TextBlock => 1315,
            ErrorType::AuditLog => 1316,
            ErrorType::BlueprintPage => 1317,
            ErrorType::Filter => 1318,
            ErrorType::CustomDomain => 1319,
            ErrorType::Alias => 1320,
            ErrorType::AuthorizationToken => 1321,
            ErrorType::Forum => 1322,
            ErrorType::ForumDisabled => 1328,
            ErrorType::ForumGroup => 1323,
            ErrorType::ForumCategory => 1324,
            ErrorType::ForumThread => 1325,
            ErrorType::ForumPost => 1326,
            ErrorType::ForumPostRevision => 1327,
            ErrorType::Permission => 1328,
            ErrorType::Role => 1329,
            ErrorType::ModerationReview => 1330,
            ErrorType::Vandalism => 1331,
            ErrorType::SlugRule => 1332,
            ErrorType::Notification => 1333,
            ErrorType::SiteFamily => 1334,
            ErrorType::SlugQuarantine => 1335,
            ErrorType::PagePart => 1336,
            ErrorType::ContentRule => 1337,
            ErrorType::OAuth2 => 1338,
            ErrorType::Saml => 1339,
            ErrorType::WikidotBridge => 1340,
            ErrorType::SlotRange => 1341,
            ErrorType::ContentGate => 1342,
            ErrorType::PagePullRequest => 1343,
            ErrorType::PageSeries => 1344,

            ErrorType::AliasNotFound => 2001,
            ErrorType::RelationNotFound => 2002,
            ErrorType::UserNotFound => 2003,
            ErrorType::SiteNotFound => 2004,
            ErrorType::PageNotFound => 2005,
            ErrorType::PageCategoryNotFound => 2006,
            ErrorType::PageParentNotFound => 2007,
            ErrorType::PageRevisionNotFound => 2008,
            ErrorType::FileNotFound => 2009,
            ErrorType::FileRevisionNotFound => 2010,
            ErrorType::VoteNotFound => 2011,
            ErrorType::FilterNotFound => 2012,
            ErrorType::CustomDomainNotFound => 2013,
            ErrorType::MessageNotFound => 2014,
            ErrorType::MessageDeleted => 2033,
            ErrorType::MessageDraftNotFound => 2015,
            ErrorType::MessageDraftAlreadySent { .. } => 2030,
            ErrorType::BlobNotFound => 2016,
            ErrorType::TextNotFound => 2017,
            ErrorType::ForumGroupNotFound => 2018,
            ErrorType::ForumCategoryNotFound => 2019,
            ErrorType::ForumThreadNotFound => 2020,
            ErrorType::ForumPostNotFound => 2021,
            ErrorType::ForumPostRevisionNotFound => 2022,
            ErrorType::TextBlockNotFound => 2023,
            ErrorType::ModerationReviewNotFound => 2024,
            ErrorType::SlugRuleNotFound => 2025,
            ErrorType::NotificationNotFound => 2026,
            ErrorType::SiteFamilyNotFound => 2027,
            ErrorType::SiteFamilyMemberNotFound => 2028,
            ErrorType::SlugQuarantineNotFound => 2029,
            ErrorType::PagePartNotFound => 2031,
            ErrorType::ContentRuleNotFound => 2032,
            ErrorType::OAuth2ClientNotFound => 2033,
            ErrorType::SamlProviderNotFound => 2034,
            ErrorType::WikidotBridgeNotFound => 2035,
            ErrorType::SlotRangeNotFound => 2036,
            ErrorType::ContentGateNotFound => 2037,
            ErrorType::PagePullRequestNotFound => 2038,
            ErrorType::PageSeriesNotFound => 2039,

            ErrorType::UserExists => 2100,
            ErrorType::UserMfaExists => 2101,
            ErrorType::SiteExists => 2102,
            ErrorType::PageExists => 2103,
            ErrorType::PageSlugExists => 2104,
            ErrorType::FileExists => 2105,
            ErrorType::FilterExists => 2106,
            ErrorType::CustomDomainExists => 2107,
            ErrorType::PageLockExists => 2108,
            ErrorType::PageHoldActive { .. } => 2109,
            ErrorType::SlugRuleExists => 2110,
            ErrorType::SiteFamilyExists => 2111,
            ErrorType::SiteFamilyMemberExists => 2112,
            ErrorType::PagePartExists => 2113,
            ErrorType::PageSeriesExists => 2114,

            ErrorType::InvalidAuthentication => 3000,
            ErrorType::InvalidSessionToken => 3001,
            ErrorType::CreateSession => 3002,
            ErrorType::Session => 3003,
            ErrorType::SessionUserId { .. } => 3004,
            ErrorType::EmptyPassword => 3005,
            ErrorType::InvalidAuthorizationToken => 3006,
            ErrorType::NotAuthenticated => 3007,

            ErrorType::AddRolePermission => 3100,
            ErrorType::GrantUserRole => 3102,
            ErrorType::RevokeUserRole => 3103,
            ErrorType::RoleNotFound => 3105,
            ErrorType::PermissionDenied => 3106,
            ErrorType::CyclicRoleViolation { .. } => 3107,
            ErrorType::RoleHierarchyViolation { .. } => 3108,
            ErrorType::DeleteRoleWithChildren => 3109,
            ErrorType::RoleRevisionConflict { .. } => 3110,
            ErrorType::RoleNameReserved => 3111,

            ErrorType::BadRequest => 4000,

            ErrorType::UserNameTooShort => 4100,
            ErrorType::UserNameInvalidCharacters => 4113,
            ErrorType::UserSlugEmpty => 4101,
            ErrorType::UserEmailEmpty => 4102,
            ErrorType::UserWrongType => 4103,
            ErrorType::InsufficientNameChanges => 4104,
            ErrorType::InvalidEmail => 4105,
            ErrorType::DisallowedEmail => 4106,
            ErrorType::InvalidEmailToken => 4110,
            ErrorType::InvalidRegistrationChallenge => 4114,
            ErrorType::UserContactTargetUnavailable => 4115,
            ErrorType::Email => 4111,
            ErrorType::ExpectedWikijumpUser { .. } => 4107,
            ErrorType::ExpectedWikidotUser { .. } => 4108,
            ErrorType::UserPasswordTooShort { .. } => 4109,
            ErrorType::UserPasswordTooCommon => 4116,
            ErrorType::UserPasswordBreached { .. } => 4117,
            ErrorType::CaptchaVerificationFailed => 4118,
            ErrorType::UserRevisionConflict { .. } => 4112,

            ErrorType::SiteSlugEmpty => 4200,

            ErrorType::PageSlugEmpty => 4300,
            ErrorType::PageSlugIsUrl => 4306,
            ErrorType::PageNotDeleted => 4301,
            ErrorType::CannotHideLatestRevision => 4302,
            ErrorType::NotLatestRevisionId => 4303,
            ErrorType::PageEditLockConflict => 4304,
            ErrorType::PageEditLockMissing => 4305,
            ErrorType::PageUndoConflict => 4306,
            ErrorType::PageEmptyDenied => 4307,
            ErrorType::PageEmptyConfirmationRequired => 4308,
            ErrorType::PageDraftDisabled => 4309,
            ErrorType::PageDraftDiscardConfirmationRequired => 4310,
            ErrorType::PagePullRequestsDisabled => 4311,
            ErrorType::PagePullRequestNotOpen => 4312,

            ErrorType::FileNameEmpty => 4400,
            ErrorType::FileNameTooLong { .. } => 4401,
            ErrorType::FileNameInvalidCharacters => 4402,
            ErrorType::FileMimeEmpty => 4403,
            ErrorType::FileNotDeleted => 4404,

            ErrorType::ForumPostNotDeleted => 4500,

            ErrorType::LocaleInvalid { .. } => 5000,
            ErrorType::LocaleMissing { .. } => 5001,
            ErrorType::LocaleMessageMissing { .. } => 5002,
            ErrorType::LocaleMessageValueMissing { .. } => 5003,
            ErrorType::LocaleMessageAttributeMissing { .. } => 5004,
            ErrorType::NoLocalesSpecified => 5005,

            ErrorType::FilterViolation { .. } => 5100,
            ErrorType::FilterRegexInvalid { .. } => 5101,
            ErrorType::FilterNotDeleted => 5102,
            ErrorType::SlugRuleRegexInvalid { .. } => 5103,
            ErrorType::PageSlugRuleBlocked => 5104,
            ErrorType::ForumNecropostBlocked { .. } => 5105,
            ErrorType::SlugQuarantined => 5106,
            ErrorType::MassOperationLockMismatch => 5107,
            ErrorType::PageCategoryCreationRestricted => 5108,
            ErrorType::PageDeletionMessageRequired => 5109,
            ErrorType::ContentRuleRegexInvalid { .. } => 5110,
            ErrorType::PageContentRuleViolation { .. } => 5111,
            ErrorType::SiteFeatureDisabled { .. } => 5112,
            ErrorType::ForumStaffPostRestricted { .. } => 5114,
            ErrorType::ForumSelfReplyNotAllowed => 5114,
            ErrorType::InsecureHttpAssetDisallowed { .. } => 5115,
            ErrorType::ImageSizeLimitExceeded { .. } => 5116,
            ErrorType::NoAvailableSlotInRange => 5117,
            ErrorType::RedirectRestricted { .. } => 5118,
            ErrorType::RedirectConfirmationRequired { .. } => 5119,
            ErrorType::ContentGateRoleRestricted { .. } => 5120,

            ErrorType::BlobNotUploaded => 5200,
            ErrorType::BlobTooBig => 5202,
            ErrorType::BlobSizeMismatch { .. } => 5204,
            ErrorType::BlobBlacklisted(_) => 5205,
            ErrorType::BlobCannotBlacklistExisting => 5206,
            ErrorType::BlobBackend => 5207,

            ErrorType::MessageSubjectEmpty => 5300,
            ErrorType::MessageSubjectTooLong => 5301,
            ErrorType::MessageBodyEmpty => 5302,
            ErrorType::MessageBodyTooLong => 5303,
            ErrorType::MessageNoRecipients => 5304,
            ErrorType::MessageTooManyRecipients => 5305,

            ErrorType::CustomDomainWrongSite => 5400,
            ErrorType::CustomDomainSubdomain => 5401,
            ErrorType::CustomDomainUsePunycode { .. } => 5402,
            ErrorType::InvalidDomainValue { .. } => 5403,

            ErrorType::Relation => 6000,

            ErrorType::UserBlockRelation => 6010,
            ErrorType::UserBotOwnerRelation => 6011,
            ErrorType::UserFollowRelation => 6012,
            ErrorType::UserCustodianRelation => 6013,

            ErrorType::SiteBanRelation => 6020,
            ErrorType::SiteMemberRelation => 6021,
            ErrorType::SiteUserRelation => 6022,
            ErrorType::SiteBlockRelation => 6023,
            ErrorType::SiteWatchRelation => 6024,

            ErrorType::PageAttributionRelation => 6030,
            ErrorType::PageStarRelation => 6031,
            ErrorType::PageWatchRelation => 6032,
            ErrorType::PageTranslationRelation => 6033,

            ErrorType::UserBlockedUser => 6100,
            ErrorType::SiteBannedUser => 6101,
            ErrorType::SiteBlockMember => 6102,
        }
    }
}
