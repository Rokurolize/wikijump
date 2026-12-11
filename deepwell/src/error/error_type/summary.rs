/*
 * error/error_type/summary.rs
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
    pub fn summary(&self) -> &'static str {
        match self {
            ErrorType::ApplicationStart => "Application failed to start",
            ErrorType::Request => "This request returned an error",
            ErrorType::DatabaseSeeder => "Database seeding failed",
            ErrorType::HealthCheck => "Health check failed",
            ErrorType::Login => "Log in failed",
            ErrorType::Logout => "Log out failed",
            ErrorType::Site => "Site operation failed",
            ErrorType::SiteSettings => "Site settings operation failed",
            ErrorType::User => "User operation failed",
            ErrorType::Page => "Page operation failed",
            ErrorType::PageRevision => "Page revision operation failed",
            ErrorType::PageLink => "Fetching or updating page links failed",
            ErrorType::PageOutdater => "Page outdater processing failed",
            ErrorType::PageVote => "Page vote operation failed",
            ErrorType::File => "File operation failed",
            ErrorType::FileRevision => "File revision operation failed",
            ErrorType::GetView(_) => "Getting web view failed",
            ErrorType::Job => "Failed to process job from queue",
            ErrorType::Render => "Wikitext parsing and rendering failed",
            ErrorType::PageLock => "Failed to act on a page lock",

            ErrorType::ServerSetup => "Failed to set up server internal state",
            ErrorType::DatabaseSetup => "Failed to set up the database connection",
            ErrorType::RedisSetup => "Failed to set up the Redis connection",
            ErrorType::ConfigSetup => "Failed to load application configuration",

            ErrorType::DatabaseQuery => "Database query failed",
            ErrorType::RedisQuery => "Redis query failed",
            ErrorType::RateLimited => "An external API has ratelimited us",
            ErrorType::RenderTimeout => "Wikitext parsing and rendering has timed out",
            ErrorType::RenderLockBlocked => {
                "The render transaction could not acquire a database lock before its timeout"
            }
            ErrorType::RenderBusy => "All wikitext render slots are busy",
            ErrorType::EmailVerification => "Email verification failed",
            ErrorType::DatabaseImport => "Database import operation failed",
            ErrorType::Localization => "Localization or translation failed",
            ErrorType::Fluent(_) => "Fluent bundle error",
            ErrorType::FluentParser(_) => "Fluent parser error",
            ErrorType::Cryptography(_) => "Cryptographic operation failed",
            ErrorType::EmailSend => "Sending an email failed",

            ErrorType::Text => "Failed to act on a text entry",
            ErrorType::Blob => "Failed to act on a file blob",
            ErrorType::Message => "Failed to act on a message",
            ErrorType::MessageDraft => "Failed to act on a message draft",
            ErrorType::MessageRecord => "Failed to act on a message record",
            ErrorType::SiteMembership => "Failed to act on a site membership",
            ErrorType::PageAttribution => "Failed to act on a page attribution",
            ErrorType::PageCategory => "Failed to act on a page category",
            ErrorType::PageParent => "Failed to act on a page parent",
            ErrorType::PageQuery => "Failed to perform ListPages query",
            ErrorType::UserBotOwner => "Failed to act on a user / bot owner",
            ErrorType::UserMfa => "Failed to act on a user's MFA settings",
            ErrorType::Caddyfile => "Failed to generate a Caddyfile",
            ErrorType::BasicError => "Failed to generate a basic error message",
            ErrorType::License => "Failed to determine license data",
            ErrorType::TextBlock => "Failed to act on a text block",
            ErrorType::AuditLog => "Failed to generate an audit log entry",
            ErrorType::BlueprintPage => "Failed to get or format a blueprint page",
            ErrorType::Filter => "Failed to act on a filter",
            ErrorType::CustomDomain => "Failed to act on a custom domain",
            ErrorType::Alias => "Failed to act on an object alias",
            ErrorType::AuthorizationToken => {
                "Failed to create or verify an authorization token"
            }
            ErrorType::Forum => "Failed to act on a forum object",
            ErrorType::ForumDisabled => "This site's forums are disabled",
            ErrorType::ForumGroup => "Failed to act on a forum group",
            ErrorType::ForumCategory => "Failed to act on a forum category",
            ErrorType::ForumThread => "Failed to act on a forum thread",
            ErrorType::ForumPost => "Failed to act on a forum post",
            ErrorType::ForumPostRevision => "Failed to act on a forum post revision",
            ErrorType::Permission => "Failed to act on a permission",
            ErrorType::Role => "Failed to act on a role",
            ErrorType::ModerationReview => "Moderation review operation failed",
            ErrorType::Vandalism => "Vandalism scoring operation failed",
            ErrorType::SlugRule => "Slug rule operation failed",
            ErrorType::Notification => "Notification operation failed",
            ErrorType::SiteFamily => "Site family operation failed",
            ErrorType::SlugQuarantine => "Slug quarantine operation failed",
            ErrorType::PagePart => "Page part operation failed",
            ErrorType::ContentRule => "Content rule operation failed",
            ErrorType::OAuth2 => "OAuth2 operation failed",
            ErrorType::Saml => "SAML SSO operation failed",
            ErrorType::WikidotBridge => "Wikidot user bridge operation failed",
            ErrorType::SlotRange => "Slot range operation failed",
            ErrorType::ContentGate => "Content gate operation failed",
            ErrorType::PagePullRequest => "Page pull request operation failed",
            ErrorType::PageSeries => "Page series operation failed",

            ErrorType::AliasNotFound => "Alias does not exist",
            ErrorType::RelationNotFound => "Relation value does not exist",
            ErrorType::UserNotFound => "User does not exist",
            ErrorType::SiteNotFound => "Site does not exist",
            ErrorType::PageNotFound => "Page does not exist",
            ErrorType::PageCategoryNotFound => "Page category does not exist",
            ErrorType::PageParentNotFound => "Page parent does not exist",
            ErrorType::PageRevisionNotFound => "Page revision does not exist",
            ErrorType::FileNotFound => "File does not exist",
            ErrorType::FileRevisionNotFound => "File revision does not exist",
            ErrorType::VoteNotFound => "Vote does not exist",
            ErrorType::FilterNotFound => "Filter does not exist",
            ErrorType::CustomDomainNotFound => "Custom domain does not exist",
            ErrorType::MessageNotFound => "Message does not exist",
            ErrorType::MessageDeleted => "This private message has been deleted",
            ErrorType::MessageDraftNotFound => "Message draft does not exist",
            ErrorType::MessageDraftAlreadySent { .. } => "Message draft was already sent",
            ErrorType::BlobNotFound => "Blob item does not exist",
            ErrorType::TextNotFound => "Text item does not exist",
            ErrorType::ForumGroupNotFound => "Forum group does not exist",
            ErrorType::ForumCategoryNotFound => "Forum category does not exist",
            ErrorType::ForumThreadNotFound => "Forum thread does not exist",
            ErrorType::ForumPostNotFound => "Forum post does not exist",
            ErrorType::ForumPostRevisionNotFound => "Forum post revision does not exist",
            ErrorType::TextBlockNotFound => "Text block does not exist",
            ErrorType::ModerationReviewNotFound => {
                "Moderation review item does not exist"
            }
            ErrorType::SlugRuleNotFound => "Slug rule does not exist",
            ErrorType::NotificationNotFound => "Notification does not exist",
            ErrorType::SiteFamilyNotFound => "Site family does not exist",
            ErrorType::SiteFamilyMemberNotFound => "Site family member does not exist",
            ErrorType::SlugQuarantineNotFound => "Slug quarantine entry does not exist",
            ErrorType::PagePartNotFound => "Page part does not exist",
            ErrorType::ContentRuleNotFound => "Content rule does not exist",
            ErrorType::OAuth2ClientNotFound => "OAuth2 client does not exist",
            ErrorType::SamlProviderNotFound => "SAML identity provider does not exist",
            ErrorType::WikidotBridgeNotFound => "Wikidot user bridge does not exist",
            ErrorType::SlotRangeNotFound => "Slot range does not exist",
            ErrorType::ContentGateNotFound => "Content gate does not exist",
            ErrorType::PagePullRequestNotFound => "Page pull request does not exist",
            ErrorType::PageSeriesNotFound => "Page series does not exist",

            ErrorType::UserExists => "Cannot perform, user already exists",
            ErrorType::UserMfaExists => "Cannot set up user MFA, already set up",
            ErrorType::SiteExists => "Cannot perform, site already exists",
            ErrorType::PageExists => "Cannot perform, page already exists",
            ErrorType::PageSlugExists => "Cannot perform, page slug already exists",
            ErrorType::FileExists => "Cannot perform, file already exists",
            ErrorType::FilterExists => "Cannot perform, filter already exists",
            ErrorType::CustomDomainExists => {
                "Cannot perform, custom domain already exists"
            }
            ErrorType::PageLockExists => "Cannot perform, page lock already exists",
            ErrorType::PageHoldActive { .. } => "Cannot perform, page has an active hold",
            ErrorType::SlugRuleExists => "Cannot perform, slug rule already exists",
            ErrorType::SiteFamilyExists => "Cannot perform, site family already exists",
            ErrorType::SiteFamilyMemberExists => {
                "Cannot perform, site is already a member of a site family"
            }
            ErrorType::PagePartExists => "Cannot perform, page part already exists",
            ErrorType::PageSeriesExists => "Cannot perform, page series already exists",

            ErrorType::InvalidAuthentication => {
                "Invalid username, password, or TOTP code"
            }
            ErrorType::InvalidSessionToken => {
                "Invalid session token, cannot be used for authentication"
            }
            ErrorType::CreateSession => "Unable to create new login session",
            ErrorType::Session => "Unable to perform operation involving a login session",
            ErrorType::SessionUserId { .. } => {
                "User associated with the session does not match the active user"
            }
            ErrorType::EmptyPassword => "A password was required, but not provided",
            ErrorType::InvalidAuthorizationToken => {
                "Provided authorization token was invalid"
            }
            ErrorType::NotAuthenticated => {
                "Not authenticated; the login session is missing or expired"
            }

            ErrorType::AddRolePermission => "Failed to add a permission to a role",
            ErrorType::GrantUserRole => "Failed to grant a role to a user",
            ErrorType::RevokeUserRole => "Failed to revoke a role from a user",
            ErrorType::RoleNotFound => "Role not found",
            ErrorType::PermissionDenied => {
                "User does not have permission to perform this action"
            }
            ErrorType::CyclicRoleViolation { .. } => {
                "Role hierarchy cannot contain cycles"
            }
            ErrorType::RoleHierarchyViolation { .. } => {
                "Role permission set violates hierarchy constraints"
            }
            ErrorType::RoleRevisionConflict { .. } => {
                "The role changed since this edit was loaded"
            }
            ErrorType::DeleteRoleWithChildren => {
                "Cannot delete a role which has child roles, you must reparent or delete the child roles first"
            }
            ErrorType::RoleNameReserved => {
                "Role name is reserved for a system or built-in role"
            }

            ErrorType::BadRequest => "The request is in some way malformed or incorrect",

            ErrorType::UserNameTooShort => "User name is too short",
            ErrorType::UserNameInvalidCharacters => {
                "User name contains invisible format characters"
            }
            ErrorType::UserSlugEmpty => "User slug cannot be empty",
            ErrorType::UserEmailEmpty => "User email cannot be empty",
            ErrorType::UserWrongType => "Wrong user type for this operation",
            ErrorType::InsufficientNameChanges => {
                "The user cannot rename as they do not have enough name change tokens"
            }
            ErrorType::DisallowedEmail => "The user's email is disallowed",
            ErrorType::InvalidEmail => "The user's email is invalid",
            ErrorType::InvalidEmailToken => "The email token is invalid or expired",
            ErrorType::InvalidRegistrationChallenge => {
                "The registration challenge is invalid or expired"
            }
            ErrorType::UserContactTargetUnavailable => {
                "This user cannot receive contact requests because they do not have a local account"
            }
            ErrorType::Email => "Email service error",
            ErrorType::UserPasswordTooShort { .. } => "The user's password is too short",
            ErrorType::UserPasswordTooCommon => "The user's password is too common",
            ErrorType::UserPasswordBreached { .. } => {
                "The user's password has been exposed in a known data breach"
            }
            ErrorType::CaptchaVerificationFailed => "CAPTCHA verification failed",
            ErrorType::UserRevisionConflict { .. } => {
                "The user record changed since this edit was loaded"
            }
            ErrorType::ExpectedWikijumpUser { .. } => "Expected to be a real user",
            ErrorType::ExpectedWikidotUser { .. } => "Expected to be a Wikidot-only user",

            ErrorType::SiteSlugEmpty => "Site slug cannot be empty",

            ErrorType::PageSlugEmpty => "Page slug cannot be empty",
            ErrorType::PageSlugIsUrl => "Page slug cannot be a URL",
            ErrorType::PageNotDeleted => "Cannot restore a non-deleted page",
            ErrorType::CannotHideLatestRevision => {
                "Cannot hide the wikitext for the latest page revision"
            }
            ErrorType::NotLatestRevisionId => {
                "Revision ID passed for this operation is not the latest"
            }
            ErrorType::PageEditLockConflict => {
                "The page is being edited under another user's edit lock"
            }
            ErrorType::PageEditLockMissing => {
                "The page edit was rejected because it does not carry an edit lease"
            }
            ErrorType::PageUndoConflict => {
                "The revision cannot be undone cleanly against the latest page state"
            }
            ErrorType::PageEmptyDenied => {
                "This site does not allow creating or saving empty pages"
            }
            ErrorType::PageEmptyConfirmationRequired => {
                "Saving a blank page requires explicit confirmation"
            }
            ErrorType::PageDraftDisabled => "Page drafts are disabled on this site",
            ErrorType::PageDraftDiscardConfirmationRequired => {
                "Discarding a page draft requires explicit confirmation on this site"
            }
            ErrorType::PagePullRequestsDisabled => {
                "Proposed revisions (pull requests) are not enabled for this category"
            }
            ErrorType::PagePullRequestNotOpen => {
                "This proposed revision is no longer open"
            }

            ErrorType::FileNameEmpty => "File name cannot be empty",
            ErrorType::FileNameTooLong { .. } => "File name too long",
            ErrorType::FileNameInvalidCharacters => {
                "File name contains invalid characters (control chars or slashes)"
            }
            ErrorType::FileMimeEmpty => "File MIME type cannot be empty",
            ErrorType::FileNotDeleted => "Cannot restore a non-deleted file",

            ErrorType::ForumPostNotDeleted => "Cannot restore a non-deleted forum post",

            ErrorType::LocaleInvalid { .. } => "Invalid locale name",
            ErrorType::LocaleMissing { .. } => {
                "No messages are available for this locale"
            }
            ErrorType::LocaleMessageMissing { .. } => {
                "Message key not found for this locale"
            }
            ErrorType::LocaleMessageValueMissing { .. } => {
                "Message key was found, but has no value"
            }
            ErrorType::LocaleMessageAttributeMissing { .. } => {
                "Message key was found, but does not have this attribute"
            }
            ErrorType::NoLocalesSpecified => "No locales were specified in the request",

            ErrorType::FilterViolation { .. } => {
                "The request violates a configured content filter"
            }
            ErrorType::FilterRegexInvalid { .. } => {
                "The proposed filter has invalid regex"
            }
            ErrorType::FilterNotDeleted => "Cannot restore a non-deleted filter",
            ErrorType::SlugRuleRegexInvalid { .. } => {
                "The proposed slug rule has an invalid regular expression"
            }
            ErrorType::PageSlugRuleBlocked => {
                "Cannot perform, page slug is restricted by a site slug rule"
            }
            ErrorType::ForumNecropostBlocked { .. } => {
                "Cannot reply to this thread because it exceeds the site necropost threshold"
            }
            ErrorType::SlugQuarantined => {
                "Cannot perform, slug is quarantined pending manual approval"
            }
            ErrorType::MassOperationLockMismatch => {
                "Mass operation lock mismatch; previewed targets changed before apply"
            }
            ErrorType::PageCategoryCreationRestricted => {
                "Cannot perform, creating pages in new categories is restricted to moderators"
            }
            ErrorType::PageDeletionMessageRequired => {
                "A deletion message to the page author(s) is required by this site"
            }
            ErrorType::ContentRuleRegexInvalid { .. } => {
                "The proposed content rule has an invalid regular expression"
            }
            ErrorType::PageContentRuleViolation { .. } => {
                "Page content does not satisfy required site content rules"
            }
            ErrorType::SiteFeatureDisabled { .. } => {
                "This feature is disabled for this site"
            }
            ErrorType::ForumStaffPostRestricted { .. } => {
                "Replying to this staff post is restricted by its reply policy"
            }
            ErrorType::ForumSelfReplyNotAllowed => {
                "You cannot reply to your own forum post; edit your existing post instead"
            }
            ErrorType::InsecureHttpAssetDisallowed { .. } => {
                "Page content contains insecure http:// asset URLs; use https:// instead"
            }
            ErrorType::ImageSizeLimitExceeded { .. } => {
                "Image exceeds this site's configured image size or dimension limits"
            }
            ErrorType::NoAvailableSlotInRange => {
                "No available slots remain in the selected slot range"
            }
            ErrorType::RedirectRestricted { .. } => {
                "Redirect modules are restricted in this category"
            }
            ErrorType::RedirectConfirmationRequired { .. } => {
                "Explicit confirmation is required before saving a redirect module"
            }
            ErrorType::ContentGateRoleRestricted { .. } => {
                "Your role is not permitted to modify this content gate tag on pages"
            }

            ErrorType::BlobNotUploaded => "Blob not uploaded",
            ErrorType::BlobTooBig => "Uploaded blob is too big for this operation",
            ErrorType::BlobSizeMismatch { .. } => {
                "Uploaded blob does not match expected length"
            }
            ErrorType::BlobBlacklisted(_) => "Uploaded blob content is blacklisted",
            ErrorType::BlobCannotBlacklistExisting => {
                "Cannot blacklist a blob which is already in use, you must do a hard deletion"
            }
            ErrorType::BlobBackend => "S3 operation failed",

            ErrorType::MessageSubjectEmpty => "Message subject cannot be empty",
            ErrorType::MessageSubjectTooLong => "Message subject too long",
            ErrorType::MessageBodyEmpty => "Message body cannot be empty",
            ErrorType::MessageBodyTooLong => "Message body too long",
            ErrorType::MessageNoRecipients => "Message cannot have no recipients",
            ErrorType::MessageTooManyRecipients => "Message has too many recipients",

            ErrorType::CustomDomainSubdomain => {
                "Custom domains may not be subdomains of the Wikijump main or file domains"
            }
            ErrorType::CustomDomainWrongSite => {
                "Cannot use custom domain, as it belongs to a different site"
            }
            ErrorType::CustomDomainUsePunycode { .. } => {
                "Submitted domain values should use punycode"
            }
            ErrorType::InvalidDomainValue { .. } => {
                "Domain value contains unexpected characters"
            }

            ErrorType::Relation => "Cannot perform relation operation",

            ErrorType::UserBlockRelation => "Failed to act on a user block",
            ErrorType::UserBotOwnerRelation => {
                "Failed to act on a bot user's ownership information"
            }
            ErrorType::UserFollowRelation => "Failed to act on a user follow",
            ErrorType::UserCustodianRelation => {
                "Failed to act on a user custodian relation"
            }

            ErrorType::SiteBanRelation => "Failed to act on a site ban",
            ErrorType::SiteMemberRelation => "Failed to act on a site membership",
            ErrorType::SiteUserRelation => "Failed to act on a site user",
            ErrorType::SiteBlockRelation => "Failed to act on a site block",
            ErrorType::SiteWatchRelation => "Failed to act on a site watch",

            ErrorType::PageAttributionRelation => {
                "Failed to act on a page attribution entry"
            }
            ErrorType::PageStarRelation => "Failed to act on a page star",
            ErrorType::PageWatchRelation => "Failed to act on a page watch",
            ErrorType::PageTranslationRelation => {
                "Failed to act on a cross-wiki page translation relation"
            }

            ErrorType::UserBlockedUser => {
                "Cannot perform this action because you are blocked by the user"
            }
            ErrorType::SiteBannedUser => {
                "Cannot perform this action because you are banned by the site"
            }
            ErrorType::SiteBlockMember => {
                "Cannot block a site while you are a member of it"
            }
        }
    }
}
