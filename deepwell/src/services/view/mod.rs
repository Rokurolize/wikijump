/*
 * services/view/mod.rs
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

mod article_cache;
mod authorship;
mod backlinks;
mod children_tree;
mod iframe_sandbox;
mod module_arguments;
mod module_render;
mod options;
pub(crate) mod random_helper;
mod reading_time;
pub(crate) mod redirect;
mod service;
mod site_tools;
mod structs;

pub use self::authorship::{
    GetPageAuthorshipView, PageAuthorRoleEntry, PageAuthorshipView, PageCreatorInfo,
    ResolvedUserIdentity, build_page_authorship_view,
};
pub use self::backlinks::{GetPageBacklinksView, PageBacklinkView};
pub use self::children_tree::{
    GetPageChildrenTreeView, PageChildrenTreeNode, PageChildrenTreeView,
};
pub(crate) use self::module_render::{
    VIEWER_SAFE_TIMEOUT_FALLBACK_HTML, viewer_safe_compiled_body,
    viewer_safe_compiled_body_with_budget,
};
pub use self::reading_time::{
    DEFAULT_CJK_CHARS_PER_MINUTE, DEFAULT_WORDS_PER_MINUTE, GetPageReadingTime,
    PageReadingTime, ReadingTimeOptions, UnmeasuredMediaKind,
    estimate_reading_time_from_html_segments,
    estimate_reading_time_from_wikitext_segments,
};
pub use self::redirect::{
    CategoryRedirectPolicy, RedirectModuleInfo, RedirectPolicy, RedirectPolicyDecision,
    evaluate_redirect_policy, inspect_redirect_module,
    wikidot_redirect_restricted_body_html,
};
pub use self::service::ViewService;
#[cfg(test)]
pub(crate) use self::service::page_text_batch_tests::{sample_page, sample_revision};
pub use self::site_tools::{
    GetSiteToolsPages, SiteToolsPageView, SiteToolsWantedPageView,
};
pub use self::structs::{
    GetAdminView, GetAdminViewOutput, GetArticleViewCacheMetadataOutput,
    GetArticleViewOutput, GetPagePreviewView, GetPageRedirectStatus, GetPageView,
    GetPageViewOutput, GetPreloadView, GetPreloadViewOutput, GetUserView,
    GetUserViewOutput, PagePreviewHtmlOutput, PageRedirectKind, PageRedirectStatusOutput,
    PageRoute, PageTemplateSummary, UserSiteBanView, UserSiteMembershipView, ViewType,
    ViewerLicenseKind,
};
