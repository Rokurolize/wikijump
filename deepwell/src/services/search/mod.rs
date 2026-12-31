/*
 * services/search/mod.rs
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

mod grammar;
mod page_access;
mod service;
mod structs;
pub mod tag_search;

pub(in crate::services) use self::page_access::page_view_decisions;
pub use self::service::SearchService;
pub use self::structs::{
    ForumSearchResult, SearchOrder, SearchResult, SearchScope,
    build_fuzzy_prefix_tsquery, format_forum_post_search_url,
    render_combined_search_results_html, render_forum_search_results_html,
    render_search_results_html,
};
pub use self::tag_search::{
    AdvancedTagSearchInput, AdvancedTagSearchOutput, AdvancedTagSearchPage,
    RelatedTagSuggestion, TagSearchSort, run_advanced_tag_search,
};
