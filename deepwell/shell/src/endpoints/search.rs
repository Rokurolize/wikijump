/*
 * endpoints/search.rs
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

use super::prelude::*;
use crate::services::search::{
    AdvancedTagSearchInput, AdvancedTagSearchOutput, ForumSearchResult, SearchOrder,
    SearchResult, SearchScope, SearchService, render_combined_search_results_html,
    render_forum_search_results_html, render_search_results_html,
    run_advanced_tag_search,
};

#[derive(Deserialize, Debug, Clone)]
struct WikidotSearchSiteInput {
    site_id: i64,
    query: String,
    limit: Option<i64>,
    #[serde(default)]
    offset: Option<i64>,
    #[serde(default)]
    order: Option<SearchOrder>,
    #[serde(default)]
    scope: Option<SearchScope>,
}

#[derive(Serialize, Debug, Clone)]
pub struct WikidotSearchSiteOutput {
    pub results: Vec<SearchResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forum_results: Vec<ForumSearchResult>,
    pub body: String,
}

pub async fn wikidot_search_site(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<WikidotSearchSiteOutput> {
    let WikidotSearchSiteInput {
        site_id,
        query,
        limit,
        offset,
        order,
        scope,
    } = parse!(params);

    let limit = limit.unwrap_or(SearchService::DEFAULT_LIMIT);
    let offset = offset.unwrap_or(0);
    let order = order.unwrap_or_default();
    let scope = scope.unwrap_or_default();

    let results = if matches!(scope, SearchScope::Pages | SearchScope::All) {
        SearchService::search_pages_with_options(
            ctx,
            ctx.request().user_id,
            site_id,
            &query,
            order,
            limit,
            offset,
        )
        .await?
    } else {
        Vec::new()
    };

    let forum_results = if matches!(scope, SearchScope::Forum | SearchScope::All) {
        SearchService::search_forum_posts(
            ctx,
            ctx.request().user_id,
            site_id,
            &query,
            order,
            limit,
            offset,
        )
        .await?
    } else {
        Vec::new()
    };

    let body = match scope {
        SearchScope::Pages => render_search_results_html(&query, &results),
        SearchScope::Forum => render_forum_search_results_html(&query, &forum_results),
        SearchScope::All => {
            render_combined_search_results_html(&query, &results, &forum_results)
        }
    };

    Ok(WikidotSearchSiteOutput {
        body,
        results,
        forum_results,
    })
}

#[derive(Deserialize, Debug, Clone)]
struct SearchForumPostsInput {
    site_id: i64,
    query: String,
    limit: Option<i64>,
    #[serde(default)]
    offset: Option<i64>,
    #[serde(default)]
    order: Option<SearchOrder>,
}

#[derive(Serialize, Debug, Clone)]
pub struct SearchForumPostsOutput {
    pub results: Vec<ForumSearchResult>,
    pub body: String,
}

pub async fn search_forum_posts(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SearchForumPostsOutput> {
    let SearchForumPostsInput {
        site_id,
        query,
        limit,
        offset,
        order,
    } = parse!(params);

    let results = SearchService::search_forum_posts(
        ctx,
        ctx.request().user_id,
        site_id,
        &query,
        order.unwrap_or_default(),
        limit.unwrap_or(SearchService::DEFAULT_LIMIT),
        offset.unwrap_or(0),
    )
    .await?;

    Ok(SearchForumPostsOutput {
        body: render_forum_search_results_html(&query, &results),
        results,
    })
}

pub async fn site_tag_search(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<AdvancedTagSearchOutput> {
    let input: AdvancedTagSearchInput = parse!(params);
    run_advanced_tag_search(ctx, ctx.request().user_id, input).await
}
