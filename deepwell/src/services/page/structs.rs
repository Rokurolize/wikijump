/*
 * services/page/struct.rs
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

use crate::services::moderation_review::ContentFlagWarning;
use crate::services::page_lock::PageLockStatus;
use crate::services::page_revision::CreatePageRevisionOutput;
use crate::services::render::ContentLintDiagnostic;
use crate::services::score::ScoreValue;
use crate::services::settings::ThemeSetting;
use crate::types::{
    BotAccessPolicy, Maybe, PageEditLockMode, PageVisibilityPolicy, Reference,
};
use crate::types::{PageDetails, PageMilestoneSort, PageRevisionType};
use ftml::layout::Layout;
use ftml::parsing::ParseError;
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone)]
pub struct CreatePage {
    pub site_id: i64,
    pub wikitext: String,
    pub title: String,
    pub alt_title: Option<String>,
    #[serde(default)]
    pub secondary_title: Option<String>,

    #[serde(default)]
    pub tags: Vec<String>,

    pub slug: String,
    pub layout: Option<Layout>,
    pub revision_comments: String,
    pub user_id: i64,

    #[serde(default)]
    pub bypass_filter: bool,

    #[serde(default)]
    pub confirm_redirect: bool,

    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct CreatePageOutput {
    pub site_id: i64,
    pub page_id: i64,
    pub slug: String,
    pub revision_id: i64,
    pub parser_errors: Vec<ParseError>,
    pub content_flags: Vec<ContentFlagWarning>,
    #[serde(default)]
    pub lint_diagnostics: Vec<ContentLintDiagnostic>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageReference<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageReferenceDetails<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,

    #[serde(default)]
    pub details: PageDetails,

    #[serde(default)]
    pub session_token: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageSlug {
    pub site_id: i64,
    pub slug: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageMilestones {
    pub site_id: i64,
    pub slug: String,

    #[serde(default)]
    pub sort: PageMilestoneSort,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GetPageMilestonesOutput {
    pub page_id: i64,
    pub site_id: i64,

    #[serde(with = "time::serde::rfc3339")]
    pub page_created_at: OffsetDateTime,

    #[serde(with = "time::serde::rfc3339::option")]
    pub page_updated_at: Option<OffsetDateTime>,

    #[serde(with = "time::serde::rfc3339::option")]
    pub page_deleted_at: Option<OffsetDateTime>,

    pub latest_revision_id: Option<i64>,
    pub title: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageAnyDetails {
    pub site_id: i64,
    pub page_id: i64,

    #[serde(default)]
    pub allow_deleted: bool,

    #[serde(default)]
    pub details: PageDetails,
}

#[derive(Serialize, Debug, Clone)]
pub struct GetPageOutput {
    pub page_id: i64,

    #[serde(with = "time::serde::rfc3339")]
    pub page_created_at: OffsetDateTime,

    #[serde(with = "time::serde::rfc3339::option")]
    pub page_updated_at: Option<OffsetDateTime>,

    #[serde(with = "time::serde::rfc3339::option")]
    pub page_deleted_at: Option<OffsetDateTime>,
    pub page_revision_count: i32,
    pub site_id: i64,
    pub page_category_id: i64,
    pub page_category_slug: String,
    pub discussion_thread_id: Option<i64>,
    pub revision_id: i64,
    pub revision_type: PageRevisionType,

    #[serde(with = "time::serde::rfc3339")]
    pub revision_created_at: OffsetDateTime,
    pub revision_number: i32,
    pub revision_user_id: i64,
    pub wikitext: Option<String>,
    pub compiled_body_html: Option<String>,
    pub compiled_body_styles: Option<Vec<String>>,

    #[serde(with = "time::serde::rfc3339")]
    pub compiled_at: OffsetDateTime,
    pub compiled_generator: String,
    pub revision_comments: String,
    pub hidden_fields: Vec<String>,
    pub title: String,
    pub alt_title: Option<String>,
    pub secondary_title: Option<String>,
    pub slug: String,
    pub tags: Vec<String>,
    pub rating: ScoreValue,
    pub layout: Layout,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageLifecycleIdentity {
    pub created_by: Option<String>,
    pub updated_by: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct GetDeletedPageOutput {
    pub page_id: i64,

    #[serde(with = "time::serde::rfc3339")]
    pub page_created_at: OffsetDateTime,

    #[serde(with = "time::serde::rfc3339::option")]
    pub page_updated_at: Option<OffsetDateTime>,

    #[serde(with = "time::serde::rfc3339")]
    pub page_deleted_at: OffsetDateTime,
    pub page_revision_count: i32,
    pub site_id: i64,
    pub discussion_thread_id: Option<i64>,
    pub hidden_fields: Vec<String>,
    pub title: String,
    pub alt_title: Option<String>,
    pub secondary_title: Option<String>,
    pub slug: String,
    pub tags: Vec<String>,
    pub rating: ScoreValue,
}

#[derive(Serialize, Debug, Clone)]
pub struct GetPageScoreOutput {
    pub page_id: i64,
    pub score: Option<ScoreValue>,
    pub score_hidden: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "time::serde::rfc3339::option"
    )]
    pub score_hidden_until: Option<OffsetDateTime>,
    #[serde(default)]
    pub hide_score_hint: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct EditPage<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
    pub last_revision_id: i64,
    pub revision_comments: String,
    pub user_id: i64,

    #[serde(flatten)]
    pub body: EditPageBody,
    pub ip_address: IpAddr,

    #[serde(default)]
    pub bypass_filter: bool,

    #[serde(default)]
    pub confirm_redirect: bool,

    #[serde(default)]
    pub lease: Option<EditPageLease>,

    #[serde(skip)]
    pub system_writer: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct EditPageLease {
    pub lock_id: i64,
    pub lock_secret: String,
    pub mode: PageEditLockMode,
    #[serde(default)]
    pub section_index: Option<i32>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(default)]
pub struct EditPageBody {
    pub wikitext: Maybe<String>,
    pub title: Maybe<String>,
    pub alt_title: Maybe<Option<String>>,
    pub secondary_title: Maybe<Option<String>>,
    pub tags: Maybe<Vec<String>>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct MovePage<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
    pub last_revision_id: i64,
    pub new_slug: String,
    pub revision_comments: String,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct MovePageOutput {
    pub old_slug: String,
    pub new_slug: String,
    pub revision_id: i64,
    pub revision_number: i32,
    pub parser_errors: Option<Vec<ParseError>>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct DeletePage<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
    pub last_revision_id: i64,
    pub revision_comments: String,
    pub user_id: i64,
    pub ip_address: IpAddr,
    #[serde(default)]
    pub deletion_message: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct DeletePageOutput {
    page_id: i64,
    revision_id: i64,
    pub revision_number: i32,
    pub deletion_message_sent: bool,
    #[serde(default)]
    pub deleted_fragment_page_ids: Vec<i64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RestorePage {
    pub site_id: i64,
    pub page_id: i64,
    pub revision_comments: String,
    pub user_id: i64,
    pub slug: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct RestorePageOutput {
    slug: String,
    revision_id: i64,
    revision_number: i32,
    parser_errors: Vec<ParseError>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RollbackPage<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
    pub last_revision_id: i64,
    pub revision_number: i32,
    pub revision_comments: String,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UndoPage<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
    pub last_revision_id: i64,
    pub revision_number: i32,
    pub revision_comments: String,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct SetPageLayout {
    pub site_id: i64,
    pub page_id: i64,
    pub layout: Option<Layout>,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct SetPageRatingDisabled {
    pub site_id: i64,
    pub page_id: i64,
    pub rating_disabled: bool,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct SetPageRestrictions {
    pub site_id: i64,
    pub page_id: i64,
    pub source_restricted: bool,
    pub history_restricted: bool,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct SetPageVisibilityPolicy {
    pub site_id: i64,
    pub page_id: i64,
    pub visibility_policy: PageVisibilityPolicy,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListUserPageHistory {
    pub user_id: i64,
    #[serde(default)]
    pub site_id: Option<i64>,
    #[serde(default = "default_include_deleted")]
    pub include_deleted: bool,
    #[serde(default)]
    pub limit: Option<u64>,
    #[serde(default)]
    pub offset: Option<u64>,
}

const fn default_include_deleted() -> bool {
    true
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserPageHistoryEntry {
    pub page_id: i64,
    pub site_id: i64,
    pub slug: String,
    pub title: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub deleted_at: Option<OffsetDateTime>,
    pub is_deleted: bool,
    pub link_valid: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserPageHistoryOutput {
    pub user_id: i64,
    pub total_count: u64,
    pub entries: Vec<UserPageHistoryEntry>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SetPageLicense {
    pub site_id: i64,
    pub page_id: i64,
    pub license: Option<String>,
    pub license_other: Option<String>,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct GetPageLicense {
    pub site_id: i64,
    pub page_id: i64,
}

#[derive(Serialize, Debug, Clone)]
pub struct GetPageLicenseOutput {
    pub page_id: i64,
    pub license: Option<String>,
    pub license_other: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SetPageBotAccess {
    pub site_id: i64,
    pub page_id: i64,
    pub bot_access: Option<String>,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct GetPageBotAccess {
    pub site_id: i64,
    pub page_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GetPageBotAccessOutput {
    pub page_id: i64,
    pub bot_access: Option<String>,
    pub policy: Option<BotAccessPolicy>,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct GetPageLengthExtension {
    pub site_id: i64,
    pub page_id: i64,
}

#[derive(Deserialize, Debug, Copy, Clone)]
pub struct SetPageLengthExtension {
    pub site_id: i64,
    pub page_id: i64,
    pub max_source_length_override: Option<i32>,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Copy, Clone, PartialEq, Eq)]
pub struct PageLengthExtensionOutput {
    pub page_id: i64,
    pub default_max_source_length: usize,
    pub max_source_length_override: Option<i32>,
    pub effective_max_source_length: usize,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SetPageTheme {
    pub site_id: i64,
    pub page_id: i64,
    pub theme: ThemeSetting,
    pub user_id: i64,
    pub ip_address: IpAddr,
}

pub type EditPageOutput = CreatePageRevisionOutput;

impl From<(CreatePageRevisionOutput, i64)> for DeletePageOutput {
    #[inline]
    fn from(
        (
            CreatePageRevisionOutput {
                revision_id,
                revision_number,
                parser_errors,
                ..
            },
            page_id,
        ): (CreatePageRevisionOutput, i64),
    ) -> DeletePageOutput {
        debug_assert!(
            parser_errors.is_none(),
            "Parser errors from deleted page revision",
        );

        DeletePageOutput {
            page_id,
            revision_id,
            revision_number,
            deletion_message_sent: false,
            deleted_fragment_page_ids: Vec::new(),
        }
    }
}

impl From<(CreatePageRevisionOutput, String)> for RestorePageOutput {
    #[inline]
    fn from(
        (
            CreatePageRevisionOutput {
                revision_id,
                revision_number,
                parser_errors,
                ..
            },
            slug,
        ): (CreatePageRevisionOutput, String),
    ) -> RestorePageOutput {
        let parser_errors =
            parser_errors.expect("No parser warnings from deleted page revision");

        RestorePageOutput {
            slug,
            revision_id,
            revision_number,
            parser_errors,
        }
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct PageEditPermissionOutput {
    pub can_edit: bool,
    pub lock_status: PageLockStatus,
}

#[derive(Serialize, Debug, Clone)]
pub struct PageCreatePermissionOutput {
    pub can_create: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct PageMovePermissionOutput {
    pub can_move: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct PageDeletePermissionOutput {
    pub can_delete: bool,
    pub consensus: Option<super::DeletionConsensus>,
    pub staff_override: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_page_output_uses_tombstone_revision_metadata() {
        let output = DeletePageOutput::from((
            CreatePageRevisionOutput {
                revision_id: 50,
                revision_number: 4,
                parser_errors: None,
                lock_recreated: false,
                content_flags: Vec::new(),
                lint_diagnostics: Vec::new(),
            },
            20,
        ));

        assert_eq!(output.page_id, 20);
        assert_eq!(output.revision_id, 50);
        assert_eq!(output.revision_number, 4);
    }

    #[test]
    fn restore_page_output_requires_rerender_parser_errors() {
        let output = RestorePageOutput::from((
            CreatePageRevisionOutput {
                revision_id: 51,
                revision_number: 5,
                parser_errors: Some(Vec::new()),
                lock_recreated: false,
                content_flags: Vec::new(),
                lint_diagnostics: Vec::new(),
            },
            str!("restored-page"),
        ));

        assert_eq!(output.slug, "restored-page");
        assert_eq!(output.revision_id, 51);
        assert_eq!(output.revision_number, 5);
        assert!(output.parser_errors.is_empty());
    }

    #[test]
    #[should_panic(expected = "No parser warnings from deleted page revision")]
    fn restore_page_output_rejects_missing_rerender_parser_errors() {
        let _ = RestorePageOutput::from((
            CreatePageRevisionOutput {
                revision_id: 51,
                revision_number: 5,
                parser_errors: None,
                lock_recreated: false,
                content_flags: Vec::new(),
                lint_diagnostics: Vec::new(),
            },
            str!("restored-page"),
        ));
    }
}
