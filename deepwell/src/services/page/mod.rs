/*
 * services/page/mod.rs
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

mod fragments;
mod operations_check;
mod policy;
mod service;
mod structs;

pub use self::fragments::{
    collect_active_fragment_children, fragment_cascade_delete_comment, is_fragment_slug,
    resolve_fragment_cascade,
};
pub use self::operations_check::{
    SiteOperationsSnapshot, WikiOperationCheckResult, WikiOperationKind,
    WikiOperationStatus, WikiOperationsCheckService, WikiOperationsReport,
    evaluate_wiki_operations,
};
pub use self::policy::{
    HttpAssetKind, HttpAssetReference, check_new_category_creation_allowed,
    check_no_insecure_http_assets, deletion_message_recipients,
    find_insecure_http_asset_urls, format_deletion_message_subject,
    format_deletion_message_wikitext, should_show_deletion_message,
    validate_deletion_message,
};
pub use self::service::PageService;
pub(in crate::services) use self::service::foreign_snapshot_exclusion_sql;
pub use self::structs::{
    CreatePage, CreatePageOutput, DeletePage, DeletePageOutput, EditPage, EditPageBody,
    EditPageLease, EditPageOutput, GetDeletedPageOutput, GetPageAnyDetails,
    GetPageBotAccess, GetPageBotAccessOutput, GetPageLicense, GetPageLicenseOutput,
    GetPageMilestones, GetPageMilestonesOutput, GetPageOutput, GetPageReference,
    GetPageReferenceDetails, GetPageScoreOutput, GetPageSlug, MovePage, MovePageOutput,
    PageCreatePermissionOutput, PageDeletePermissionOutput, PageEditPermissionOutput,
    PageLifecycleIdentity, PageMovePermissionOutput, RestorePage, RestorePageOutput,
    RollbackPage, SetPageBotAccess, SetPageLayout, SetPageLicense, SetPageRatingDisabled,
    SetPageRestrictions, SetPageTheme, UndoPage,
};
