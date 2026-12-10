/*
 * types/enums/mod.rs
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

#[macro_use]
mod macros;

mod access_policy;
mod alias_type;
mod connection_type;
mod content_rule;
mod file_license;
mod file_revision;
mod filter;
mod forum_critique_stage;
mod license;
mod login_attempt_outcome;
mod message_recipient_type;
mod page_edit_lock;
mod page_lock_type;
mod page_pull_request_status;
mod page_revision;
mod page_visibility_policy;
mod permission;
mod relation;
mod site_family_role;
mod slug_quarantine;
mod slug_rule;
mod text_block_type;
mod user_content_warning;
mod user_display_preferences;
mod user_type;

pub use self::access_policy::AccessPolicy;
pub use self::alias_type::AliasType;
pub use self::connection_type::ConnectionType;
pub use self::content_rule::ContentRuleKind;
pub use self::file_license::{
    FileLicense, MAXIMUM_FILE_LICENSE_NOTE_LENGTH, normalize_file_license_note,
};
pub use self::file_revision::FileRevisionType;
pub use self::filter::{FilterMatchKind, FilterSeverity};
pub use self::forum_critique_stage::ForumCritiqueStage;
pub use self::license::License;
pub use self::login_attempt_outcome::LoginAttemptOutcome;
pub use self::message_recipient_type::MessageRecipientType;
pub use self::page_edit_lock::PageEditLockMode;
pub use self::page_lock_type::PageLockType;
pub use self::page_pull_request_status::PagePullRequestStatus;
pub use self::page_revision::{PageRevisionChange, PageRevisionType};
pub use self::page_visibility_policy::PageVisibilityPolicy;
pub use self::permission::{Action, Resource};
pub use self::relation::{RelationObjectType, RelationType};
pub use self::site_family_role::SiteFamilyRole;
pub use self::slug_quarantine::{SlugQuarantineEntityType, SlugQuarantineStatus};
pub use self::slug_rule::SlugRuleKind;
pub use self::text_block_type::TextBlockType;
pub use self::user_content_warning::UserContentWarningMode;
pub use self::user_display_preferences::{
    UserColorScheme, UserFontPreference, UserNotificationDisplayMode,
};
pub use self::user_type::UserType;
