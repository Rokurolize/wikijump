/*
 * services/search/structs.rs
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

use sea_orm::FromQueryResult;
use time::OffsetDateTime;

const SNIPPET_START: &str = "[[WJ_SEARCH_HL]]";
const SNIPPET_END: &str = "[[/WJ_SEARCH_HL]]";

pub const SNIPPET_START_SQL: &str = "[[WJ_SEARCH_HL]]";
pub const SNIPPET_END_SQL: &str = "[[/WJ_SEARCH_HL]]";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchOrder {
    #[default]
    Relevance,
    RatingDesc,
    RatingAsc,
    CreatedDesc,
    CreatedAsc,
    UpdatedDesc,
    UpdatedAsc,
}

impl SearchOrder {
    pub fn page_order_sql(self) -> &'static str {
        match self {
            Self::Relevance => "rank DESC, p.page_id DESC",
            Self::RatingDesc => "effective_score DESC, rank DESC, p.page_id DESC",
            Self::RatingAsc => "effective_score ASC, rank DESC, p.page_id DESC",
            Self::CreatedDesc => "p.created_at DESC, p.page_id DESC",
            Self::CreatedAsc => "p.created_at ASC, p.page_id ASC",
            Self::UpdatedDesc => {
                "COALESCE(p.updated_at, p.created_at) DESC, p.page_id DESC"
            }
            Self::UpdatedAsc => "COALESCE(p.updated_at, p.created_at) ASC, p.page_id ASC",
        }
    }

    pub fn forum_order_sql(self) -> &'static str {
        match self {
            Self::Relevance | Self::RatingDesc | Self::RatingAsc => {
                "rank DESC, fp.forum_post_id DESC"
            }
            Self::CreatedDesc => "fp.created_at DESC, fp.forum_post_id DESC",
            Self::CreatedAsc => "fp.created_at ASC, fp.forum_post_id ASC",
            Self::UpdatedDesc => {
                "COALESCE(fp.updated_at, fp.created_at) DESC, fp.forum_post_id DESC"
            }
            Self::UpdatedAsc => {
                "COALESCE(fp.updated_at, fp.created_at) ASC, fp.forum_post_id ASC"
            }
        }
    }

    pub fn requires_score(self) -> bool {
        matches!(self, Self::RatingDesc | Self::RatingAsc)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    #[default]
    Pages,
    Forum,
    All,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, FromQueryResult)]
pub struct SearchResult {
    pub page_id: i64,
    pub slug: String,
    pub title: String,
    pub snippet: String,
    pub rank: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<i64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "time::serde::rfc3339::option"
    )]
    pub created_at: Option<OffsetDateTime>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "time::serde::rfc3339::option"
    )]
    pub updated_at: Option<OffsetDateTime>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ForumSearchResult {
    pub forum_post_id: i64,
    pub forum_thread_id: i64,
    pub forum_category_id: i64,
    pub thread_title: String,
    pub post_title: String,
    pub post_url: String,
    pub snippet: String,
    pub rank: f32,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub fn format_forum_post_search_url(forum_thread_id: i64, forum_post_id: i64) -> String {
    format!("/forum/t-{forum_thread_id}/#post-{forum_post_id}")
}

pub fn build_fuzzy_prefix_tsquery(query: &str) -> Option<String> {
    let tokens = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| format!("{}:*", token.to_ascii_lowercase()))
        .collect::<Vec<_>>();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" & "))
    }
}

fn escape_html(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            character => escaped.push(character),
        }
    }
    escaped
}

fn render_snippet(snippet: &str) -> String {
    let escaped = escape_html(snippet);
    escaped
        .replace(SNIPPET_START, "<mark>")
        .replace(SNIPPET_END, "</mark>")
}

pub fn render_search_results_html(query: &str, results: &[SearchResult]) -> String {
    let mut html = String::from("<div class=\"search-results\">");

    if results.is_empty() {
        html.push_str(&format!(
            "<div class=\"error-block\">No pages found matching \"{}\".</div>",
            escape_html(query),
        ));
    } else {
        for result in results {
            let title = if result.title.is_empty() {
                &result.slug
            } else {
                &result.title
            };
            html.push_str("<div class=\"search-result\">");
            html.push_str(&format!(
                "<div class=\"search-result-title\"><a href=\"/{}\">{}</a></div>",
                escape_html(&result.slug),
                escape_html(title),
            ));
            html.push_str(&format!(
                "<div class=\"search-result-snippet\">{}</div>",
                render_snippet(&result.snippet),
            ));
            html.push_str("</div>");
        }
    }

    html.push_str("</div>");
    html
}

pub fn render_forum_search_results_html(
    query: &str,
    results: &[ForumSearchResult],
) -> String {
    let mut html = String::from("<div class=\"search-results forum-search-results\">");

    if results.is_empty() {
        html.push_str(&format!(
            "<div class=\"error-block\">No forum posts found matching \"{}\".</div>",
            escape_html(query),
        ));
    } else {
        for result in results {
            let heading = if result.post_title.is_empty() {
                &result.thread_title
            } else {
                &result.post_title
            };
            html.push_str("<div class=\"search-result forum-search-result\">");
            html.push_str(&format!(
                "<div class=\"search-result-title\"><a href=\"{}\">{}</a></div>",
                escape_html(&result.post_url),
                escape_html(heading),
            ));
            if !result.thread_title.is_empty() && result.thread_title != *heading {
                html.push_str(&format!(
                    "<div class=\"search-result-thread\">{}</div>",
                    escape_html(&result.thread_title),
                ));
            }
            html.push_str(&format!(
                "<div class=\"search-result-snippet\">{}</div>",
                render_snippet(&result.snippet),
            ));
            html.push_str("</div>");
        }
    }

    html.push_str("</div>");
    html
}

pub fn render_combined_search_results_html(
    query: &str,
    pages: &[SearchResult],
    forum_posts: &[ForumSearchResult],
) -> String {
    if pages.is_empty() && forum_posts.is_empty() {
        return format!(
            "<div class=\"search-results\"><div class=\"error-block\">No results found matching \"{}\".</div></div>",
            escape_html(query),
        );
    }
    let mut html = String::new();
    if !pages.is_empty() {
        html.push_str(&render_search_results_html(query, pages));
    }
    if !forum_posts.is_empty() {
        html.push_str(&render_forum_search_results_html(query, forum_posts));
    }
    html
}

#[cfg(test)]
mod tests {
    use super::{
        ForumSearchResult, SearchOrder, SearchResult, build_fuzzy_prefix_tsquery,
        format_forum_post_search_url, render_forum_search_results_html,
        render_search_results_html,
    };
    use time::OffsetDateTime;

    fn result(title: &str, slug: &str) -> SearchResult {
        SearchResult {
            page_id: 1,
            slug: slug.to_owned(),
            title: title.to_owned(),
            snippet: format!("about [[WJ_SEARCH_HL]]{title}[[/WJ_SEARCH_HL]] here"),
            rank: 1.0,
            score: None,
            created_at: None,
            updated_at: None,
        }
    }

    #[test]
    fn renders_found_pages_with_escaped_titles_and_highlight_markers() {
        let html = render_search_results_html(
            "elephant",
            &[result("Grey Elephants & Co", "grey-elephants")],
        );
        assert!(
            html.contains(r#"<a href="/grey-elephants">Grey Elephants &amp; Co</a>"#),
            "{html}",
        );
        assert!(
            html.contains("<mark>Grey Elephants &amp; Co</mark>"),
            "{html}"
        );
        assert!(html.contains(r#"class="search-result""#), "{html}");
    }

    #[test]
    fn renders_empty_state_with_escaped_query() {
        let html = render_search_results_html("<script>", &[]);
        assert!(
            html.contains(r#"No pages found matching "&lt;script&gt;"."#),
            "{html}",
        );
        assert!(!html.contains("<script>"), "{html}");
    }

    #[test]
    fn forum_search_results_link_directly_to_matching_post() {
        let post_url = format_forum_post_search_url(42, 9001);
        assert_eq!(post_url, "/forum/t-42/#post-9001");

        let html = render_forum_search_results_html(
            "containment",
            &[ForumSearchResult {
                forum_post_id: 9001,
                forum_thread_id: 42,
                forum_category_id: 3,
                thread_title: "SCP-173 Discussion".to_owned(),
                post_title: "Re: Containment".to_owned(),
                post_url,
                snippet: "about [[WJ_SEARCH_HL]]containment[[/WJ_SEARCH_HL]]".to_owned(),
                rank: 0.9,
                created_at: OffsetDateTime::UNIX_EPOCH,
            }],
        );
        assert!(
            html.contains(r#"<a href="/forum/t-42/#post-9001">Re: Containment</a>"#),
            "{html}",
        );
        assert!(html.contains("<mark>containment</mark>"), "{html}");
    }

    #[test]
    fn search_order_maps_to_expected_sql_clauses() {
        assert!(
            SearchOrder::Relevance
                .page_order_sql()
                .starts_with("rank DESC")
        );
        assert!(
            SearchOrder::RatingDesc
                .page_order_sql()
                .starts_with("effective_score DESC")
        );
        assert!(
            SearchOrder::RatingAsc
                .page_order_sql()
                .starts_with("effective_score ASC")
        );
        assert!(
            SearchOrder::CreatedDesc
                .page_order_sql()
                .starts_with("p.created_at DESC")
        );
        assert!(
            SearchOrder::UpdatedDesc
                .page_order_sql()
                .contains("p.updated_at")
        );
        assert!(SearchOrder::RatingDesc.requires_score());
        assert!(!SearchOrder::Relevance.requires_score());
    }

    #[test]
    fn fuzzy_prefix_tsquery_builds_prefix_tokens() {
        assert_eq!(
            build_fuzzy_prefix_tsquery("Containment Brea"),
            Some("containment:* & brea:*".to_owned())
        );
        assert_eq!(build_fuzzy_prefix_tsquery("   !!! "), None);
    }
}
