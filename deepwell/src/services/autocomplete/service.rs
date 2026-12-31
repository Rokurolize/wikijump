/*
 * services/autocomplete/service.rs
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

use super::structs::{
    AutocompleteKind, AutocompleteQuery, AutocompleteResult, AutocompleteSuggestion,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::render::ViewablePageRef;
use crate::services::search::SearchService;
use crate::services::{PermissionService, ServiceContext};
use sea_orm::{DatabaseBackend, FromQueryResult, Statement, Value};

#[derive(Debug)]
pub struct AutocompleteService;

impl AutocompleteService {
    pub const DEFAULT_LIMIT: usize = 10;
    pub const MAX_LIMIT: usize = 50;
}

#[derive(Debug, FromQueryResult)]
struct PageCandidateRow {
    page_id: i64,
    site_id: i64,
    page_category_id: i64,
    slug: String,
    title: String,
}

#[derive(Debug, FromQueryResult)]
struct UserCandidateRow {
    slug: String,
    name: String,
}

#[derive(Debug, FromQueryResult)]
struct TagCandidateRow {
    tag: String,
}

#[derive(Debug, FromQueryResult)]
struct CategoryCandidateRow {
    slug: String,
}

pub fn normalize_autocomplete_query(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn clamp_autocomplete_limit(limit: Option<usize>) -> usize {
    limit
        .unwrap_or(AutocompleteService::DEFAULT_LIMIT)
        .clamp(1, AutocompleteService::MAX_LIMIT)
}

pub fn escape_like_pattern(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' | '%' | '_' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            other => escaped.push(other),
        }
    }
    escaped
}

fn match_tier(needle_lower: &str, candidate: &str) -> u8 {
    let cand_lower = candidate.to_ascii_lowercase();
    if cand_lower == needle_lower {
        0
    } else if cand_lower.starts_with(needle_lower) {
        1
    } else if cand_lower
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|token| token.starts_with(needle_lower))
    {
        2
    } else if cand_lower.contains(needle_lower) {
        3
    } else {
        4
    }
}

pub fn rank_suggestions(
    query: &str,
    mut suggestions: Vec<AutocompleteSuggestion>,
    limit: usize,
) -> Vec<AutocompleteSuggestion> {
    let needle_lower = query.to_ascii_lowercase();
    suggestions.sort_by(|a, b| {
        let a_tier =
            match_tier(&needle_lower, &a.value).min(match_tier(&needle_lower, &a.label));
        let b_tier =
            match_tier(&needle_lower, &b.value).min(match_tier(&needle_lower, &b.label));
        a_tier
            .cmp(&b_tier)
            .then_with(|| a.value.len().cmp(&b.value.len()))
            .then_with(|| {
                a.value
                    .to_ascii_lowercase()
                    .cmp(&b.value.to_ascii_lowercase())
            })
    });
    suggestions.truncate(limit);
    suggestions
}

impl AutocompleteService {
    pub async fn query(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        AutocompleteQuery {
            site_id,
            kind,
            query,
            limit,
        }: AutocompleteQuery,
    ) -> Result<AutocompleteResult> {
        let normalized = normalize_autocomplete_query(&query);
        let limit = clamp_autocomplete_limit(limit);

        if normalized.is_empty() {
            return Ok(AutocompleteResult {
                query: normalized,
                kind,
                suggestions: Vec::new(),
            });
        }

        if matches!(
            kind,
            AutocompleteKind::Members
                | AutocompleteKind::Tags
                | AutocompleteKind::Categories
        ) && !PermissionService::site_allows_view(ctx, user_id, site_id).await?
        {
            return Ok(AutocompleteResult {
                query: normalized,
                kind,
                suggestions: Vec::new(),
            });
        }

        let fetch_limit = (limit.saturating_mul(4)).min(200) as i64;
        let contains_pattern = format!("%{}%", escape_like_pattern(&normalized));

        let candidates = match kind {
            AutocompleteKind::Pages => {
                Self::query_pages(ctx, user_id, site_id, &contains_pattern, fetch_limit)
                    .await?
            }
            AutocompleteKind::Users => {
                Self::query_users(ctx, &contains_pattern, fetch_limit).await?
            }
            AutocompleteKind::Members => {
                Self::query_members(ctx, site_id, &contains_pattern, fetch_limit).await?
            }
            AutocompleteKind::Tags => {
                Self::query_tags(ctx, user_id, site_id, &contains_pattern, fetch_limit)
                    .await?
            }
            AutocompleteKind::Categories => {
                Self::query_categories(
                    ctx,
                    user_id,
                    site_id,
                    &contains_pattern,
                    fetch_limit,
                )
                .await?
            }
        };

        let suggestions = rank_suggestions(&normalized, candidates, limit);
        Ok(AutocompleteResult {
            query: normalized,
            kind,
            suggestions,
        })
    }

    async fn query_pages(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        site_id: i64,
        pattern: &str,
        fetch_limit: i64,
    ) -> Result<Vec<AutocompleteSuggestion>> {
        let sql = r#"
            SELECT
                p.page_id,
                p.site_id,
                p.page_category_id,
                p.slug,
                COALESCE(pr.title, p.slug) AS title
            FROM page p
            LEFT JOIN page_revision pr
                ON pr.page_id = p.page_id
                AND pr.revision_id = p.latest_revision_id
            WHERE p.site_id = $1
              AND p.deleted_at IS NULL
              AND (
                  p.slug ILIKE $2 ESCAPE '\'
                  OR COALESCE(pr.title, '') ILIKE $2 ESCAPE '\'
              )
            ORDER BY length(p.slug) ASC, p.slug ASC
            LIMIT $3
        "#;

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            sql,
            vec![
                Value::from(site_id),
                Value::from(pattern.to_owned()),
                Value::from(fetch_limit),
            ],
        );

        let rows = PageCandidateRow::find_by_statement(stmt)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to autocomplete site pages", ErrorType::PageQuery)
            })?;

        let scanned = rows
            .iter()
            .map(|row| ViewablePageRef {
                page_id: row.page_id,
                site_id: row.site_id,
                page_category_id: Some(row.page_category_id),
                slug: Some(row.slug.clone()),
            })
            .collect::<Vec<_>>();
        let decisions =
            SearchService::page_view_decisions(ctx, user_id, &scanned).await?;

        Ok(rows
            .into_iter()
            .zip(decisions)
            .filter_map(|(row, can_view)| {
                can_view.then(|| {
                    let subtitle = (row.title != row.slug).then_some(row.slug.clone());
                    AutocompleteSuggestion {
                        value: row.slug,
                        label: row.title,
                        kind: AutocompleteKind::Pages,
                        subtitle,
                    }
                })
            })
            .collect())
    }

    async fn query_users(
        ctx: &ServiceContext<'_>,
        pattern: &str,
        fetch_limit: i64,
    ) -> Result<Vec<AutocompleteSuggestion>> {
        let sql = r#"
            SELECT slug, name
            FROM (
                SELECT slug, name FROM "user" WHERE deleted_at IS NULL
                UNION ALL
                SELECT slug, name FROM wikidot_user WHERE slug IS NOT NULL AND name IS NOT NULL
            ) u
            WHERE u.slug ILIKE $1 ESCAPE '\' OR u.name ILIKE $1 ESCAPE '\'
            GROUP BY slug, name
            ORDER BY length(slug) ASC, slug ASC
            LIMIT $2
        "#;

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            sql,
            vec![Value::from(pattern.to_owned()), Value::from(fetch_limit)],
        );

        let rows = UserCandidateRow::find_by_statement(stmt)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to autocomplete users", ErrorType::PageQuery)
            })?;

        Ok(rows
            .into_iter()
            .map(|row| {
                let subtitle = (row.name != row.slug).then(|| format!("@{}", row.slug));
                AutocompleteSuggestion {
                    value: row.slug,
                    label: row.name,
                    kind: AutocompleteKind::Users,
                    subtitle,
                }
            })
            .collect())
    }

    async fn query_members(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        pattern: &str,
        fetch_limit: i64,
    ) -> Result<Vec<AutocompleteSuggestion>> {
        let sql = r#"
            SELECT u.slug, u.name
            FROM relation membership
            INNER JOIN "user" u
                ON u.user_id = membership.from_id
            WHERE membership.relation_type IN ('member', 'site-member')
              AND membership.dest_type = 'site'
              AND membership.dest_id = $1
              AND membership.from_type = 'user'
              AND membership.overwritten_at IS NULL
              AND membership.deleted_at IS NULL
              AND u.deleted_at IS NULL
              AND (u.slug ILIKE $2 ESCAPE '\' OR u.name ILIKE $2 ESCAPE '\')
            GROUP BY u.slug, u.name
            ORDER BY length(u.slug) ASC, u.slug ASC
            LIMIT $3
        "#;

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            sql,
            vec![
                Value::from(site_id),
                Value::from(pattern.to_owned()),
                Value::from(fetch_limit),
            ],
        );

        let rows = UserCandidateRow::find_by_statement(stmt)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to autocomplete site members", ErrorType::PageQuery)
            })?;

        Ok(rows
            .into_iter()
            .map(|row| {
                let subtitle = (row.name != row.slug).then(|| format!("@{}", row.slug));
                AutocompleteSuggestion {
                    value: row.slug,
                    label: row.name,
                    kind: AutocompleteKind::Members,
                    subtitle,
                }
            })
            .collect())
    }

    async fn query_tags(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        site_id: i64,
        pattern: &str,
        fetch_limit: i64,
    ) -> Result<Vec<AutocompleteSuggestion>> {
        let open_pages = SearchService::open_pages(ctx, user_id, site_id).await?;
        let mut values = vec![
            Value::from(site_id),
            Value::from(pattern.to_owned()),
            Value::from(fetch_limit),
        ];
        let page_is_open = open_pages.page_condition(&mut values);
        let sql = format!(
            r#"
            SELECT tag
            FROM (
                SELECT unnest(pr.tags) AS tag
                FROM page p
                INNER JOIN page_revision pr
                    ON pr.page_id = p.page_id
                    AND pr.revision_id = p.latest_revision_id
                WHERE p.site_id = $1
                  AND p.deleted_at IS NULL
                  AND {page_is_open}
            ) tags
            WHERE tag ILIKE $2 ESCAPE '\'
            GROUP BY tag
            ORDER BY length(tag) ASC, tag ASC
            LIMIT $3
        "#
        );

        let stmt = Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values);

        let rows = TagCandidateRow::find_by_statement(stmt)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to autocomplete tags", ErrorType::PageQuery)
            })?;

        Ok(rows
            .into_iter()
            .map(|row| AutocompleteSuggestion {
                label: row.tag.clone(),
                value: row.tag,
                kind: AutocompleteKind::Tags,
                subtitle: None,
            })
            .collect())
    }

    async fn query_categories(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        site_id: i64,
        pattern: &str,
        fetch_limit: i64,
    ) -> Result<Vec<AutocompleteSuggestion>> {
        let open_pages = SearchService::open_pages(ctx, user_id, site_id).await?;
        let mut values = vec![
            Value::from(site_id),
            Value::from(pattern.to_owned()),
            Value::from(fetch_limit),
        ];
        let page_is_open = open_pages.page_condition(&mut values);
        let closed_categories = open_pages.closed_categories_parameter(&mut values);
        // A category without pages is judged by its own permissions.
        let sql = format!(
            r#"
            SELECT c.slug
            FROM page_category c
            LEFT JOIN page p
                ON p.site_id = c.site_id
                AND p.page_category_id = c.category_id
                AND p.deleted_at IS NULL
            WHERE c.site_id = $1
              AND c.slug ILIKE $2 ESCAPE '\'
            GROUP BY c.category_id, c.slug
            HAVING count(p.page_id) FILTER (WHERE {page_is_open}) > 0
                OR (count(p.page_id) = 0
                    AND c.category_id <> ALL({closed_categories}::BIGINT[]))
            ORDER BY length(c.slug) ASC, c.slug ASC
            LIMIT $3
        "#
        );

        let stmt = Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values);

        let rows = CategoryCandidateRow::find_by_statement(stmt)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to autocomplete categories", ErrorType::PageQuery)
            })?;

        Ok(rows
            .into_iter()
            .map(|row| AutocompleteSuggestion {
                label: row.slug.clone(),
                value: row.slug,
                kind: AutocompleteKind::Categories,
                subtitle: None,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::ServerState;
    use crate::services::context::test_state::{
        inserted_id_row, sample_site, state_with_database,
    };
    use crate::types::{Action, Permission, Resource};
    use sea_orm::{
        DatabaseTransaction, DbBackend, IntoMockRow, MockDatabase, MockRow,
        TransactionTrait,
    };
    use std::collections::{BTreeMap, HashSet};

    fn row<const N: usize>(cells: [(&'static str, Value); N]) -> MockRow {
        BTreeMap::from(cells).into_mock_row()
    }

    async fn harness(db: MockDatabase) -> (ServerState, DatabaseTransaction) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    #[test]
    fn normalizes_and_escapes_autocomplete_queries() {
        assert_eq!(normalize_autocomplete_query("  scp   173 \t "), "scp 173");
        assert_eq!(normalize_autocomplete_query("   "), "");
        assert_eq!(escape_like_pattern("100%_test\\x"), "100\\%\\_test\\\\x");
    }

    #[test]
    fn clamps_autocomplete_limits() {
        assert_eq!(
            clamp_autocomplete_limit(None),
            AutocompleteService::DEFAULT_LIMIT
        );
        assert_eq!(clamp_autocomplete_limit(Some(0)), 1);
        assert_eq!(clamp_autocomplete_limit(Some(25)), 25);
        assert_eq!(
            clamp_autocomplete_limit(Some(500)),
            AutocompleteService::MAX_LIMIT
        );
    }

    #[test]
    fn ranks_exact_prefix_word_and_substring_suggestions() {
        let input = vec![
            AutocompleteSuggestion {
                value: "my-scp-page".to_owned(),
                label: "My SCP Page".to_owned(),
                kind: AutocompleteKind::Pages,
                subtitle: None,
            },
            AutocompleteSuggestion {
                value: "xscp-001".to_owned(),
                label: "XSCP 001".to_owned(),
                kind: AutocompleteKind::Pages,
                subtitle: None,
            },
            AutocompleteSuggestion {
                value: "scp-173".to_owned(),
                label: "SCP-173".to_owned(),
                kind: AutocompleteKind::Pages,
                subtitle: None,
            },
            AutocompleteSuggestion {
                value: "scp".to_owned(),
                label: "SCP".to_owned(),
                kind: AutocompleteKind::Pages,
                subtitle: None,
            },
        ];

        let ranked = rank_suggestions("scp", input, 3);
        let values: Vec<&str> = ranked.iter().map(|s| s.value.as_str()).collect();
        assert_eq!(values, vec!["scp", "scp-173", "my-scp-page"]);
    }

    fn query(kind: AutocompleteKind) -> AutocompleteQuery {
        AutocompleteQuery {
            site_id: 1,
            kind,
            query: "sta".to_owned(),
            limit: None,
        }
    }

    #[tokio::test]
    async fn pages_the_viewer_may_open_are_suggested() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[row([
                    ("page_id", Value::from(3i64)),
                    ("site_id", Value::from(1i64)),
                    ("page_category_id", Value::from(5i64)),
                    ("slug", Value::from("statue")),
                    ("title", Value::from("Statue")),
                ])]])
                .append_query_results([Vec::<MockRow>::new()])
                .append_query_results([Vec::<MockRow>::new()]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_by_id(1, &sample_site());
        ctx.cache_user_permissions_without_page_roles(
            None,
            1,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }]),
        );

        let pages =
            AutocompleteService::query(&ctx, None, query(AutocompleteKind::Pages))
                .await
                .unwrap();
        assert_eq!(pages.suggestions[0].value, "statue");
    }

    #[tokio::test]
    async fn members_tags_and_categories_are_suggested_on_a_viewable_site() {
        let access_checks = || {
            [
                Vec::new(),
                vec![inserted_id_row("category_id", 5)],
                Vec::new(),
            ]
        };
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[row([
                    ("slug", Value::from("stanley")),
                    ("name", Value::from("Stanley")),
                ])]])
                .append_query_results(access_checks())
                .append_query_results([[sample_site()]])
                .append_query_results([[row([("tag", Value::from("statue"))])]])
                .append_query_results(access_checks().into_iter().take(2))
                .append_query_results([[sample_site()]])
                .append_query_results([[row([("slug", Value::from("staff"))])]]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_allows_view(None, 1, true);
        ctx.cache_site_by_id(1, &sample_site());
        ctx.cache_user_permissions_without_page_roles(
            None,
            1,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }]),
        );

        for (kind, expected) in [
            (AutocompleteKind::Members, "stanley"),
            (AutocompleteKind::Tags, "statue"),
            (AutocompleteKind::Categories, "staff"),
        ] {
            let output = AutocompleteService::query(&ctx, None, query(kind))
                .await
                .unwrap();
            assert_eq!(output.suggestions[0].value, expected);
        }
    }

    #[tokio::test]
    async fn site_contents_are_empty_on_a_site_the_viewer_cannot_see() {
        let (state, transaction) = harness(MockDatabase::new(DbBackend::Postgres)).await;
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_allows_view(None, 1, false);

        for kind in [
            AutocompleteKind::Members,
            AutocompleteKind::Tags,
            AutocompleteKind::Categories,
        ] {
            let output = AutocompleteService::query(&ctx, None, query(kind))
                .await
                .unwrap();
            assert!(output.suggestions.is_empty());
        }
    }
}
