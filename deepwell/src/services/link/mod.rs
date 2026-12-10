/*
 * services/link/mod.rs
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

mod broken_links;
mod external_backlinks;
mod missing_files;
mod resolver;
mod same_site_links;
mod service;
mod structs;
mod usage_warnings;

pub use self::broken_links::{
    BrokenLinkEntry, BrokenLinkReason, DeletedPageTarget, GetBrokenLinks,
    GetBrokenLinksOutput, MoveHistoryTarget, classify_missing_target,
    finalize_broken_links, resolve_move_chain_target,
};
pub use self::external_backlinks::{
    ParsedExternalWikiUrl, SiteDomainTarget, parse_wiki_page_url,
    resolve_external_links_to_page_refs,
};
pub use self::missing_files::extract_local_file_references;
pub(crate) use self::resolver::PageExistenceSnapshot;
pub use self::same_site_links::{
    extract_anchor_hrefs_from_html, extract_same_site_page_slug,
    promote_same_site_backlinks,
};
pub use self::service::LinkService;
pub use self::structs::{
    ForumThreadBacklinkEntry, GetForumThreadBacklinksOutput, GetLinksExternalFrom,
    GetLinksExternalFromOutput, GetLinksExternalTo, GetLinksExternalToOutput,
    GetLinksFrom, GetLinksFromOutput, GetLinksTo, GetLinksToMissing,
    GetLinksToMissingOutput, GetLinksToOutput, GetMissingFilesFrom,
    GetMissingFilesFromOutput, GetMissingFilesTo, GetMissingFilesToOutput,
    GetSiteMissingFiles, GetSiteMissingFilesOutput,
};
pub use self::usage_warnings::{
    DEFAULT_AUTO_LOCK_DESCENDANT_THRESHOLD, DEFAULT_COMPONENT_BANNER_THRESHOLD,
    DEFAULT_EDIT_INCLUSION_THRESHOLD, DEFAULT_MOVE_DELETE_INCLUSION_THRESHOLD,
    GetPageUsageWarnings, PageUsageAction, PageUsageAssessment, PageUsageMetrics,
    PageUsageWarning, PageUsageWarningKind, PageUsageWarningThresholds,
    evaluate_page_usage_warnings, is_component_or_template_slug,
};
