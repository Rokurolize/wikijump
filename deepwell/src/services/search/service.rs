/*
 * services/search/service.rs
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

use self::page_access::{ClosedPages, OpenPages};
use super::grammar::{Field, Filter, parse};
use super::structs::{
    ForumSearchResult, SNIPPET_END_SQL, SNIPPET_START_SQL, SearchOrder, SearchResult,
    build_fuzzy_prefix_tsquery, format_forum_post_search_url,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use crate::services::score::ScoreService;
use crate::services::{PermissionService, ServiceContext, SiteService};
use crate::types::Reference;
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value};
use std::collections::BTreeMap;
use time::OffsetDateTime;

mod page_access;

#[derive(Debug)]
pub struct SearchService;

#[derive(Debug, FromQueryResult)]
struct SearchRow {
    page_id: i64,
    site_id: i64,
    page_category_id: i64,
    slug: String,
    title: String,
    wikitext_hash: Vec<u8>,
    rank: f32,
    effective_score: Option<i64>,
    created_at: OffsetDateTime,
    updated_at: Option<OffsetDateTime>,
}

#[derive(Debug, FromQueryResult)]
struct SnippetRow {
    snippet: String,
}

#[derive(Debug, FromQueryResult)]
struct ForumSearchRow {
    forum_post_id: i64,
    forum_thread_id: i64,
    forum_category_id: i64,
    thread_title: String,
    post_title: String,
    snippet: String,
    rank: f32,
    created_at: OffsetDateTime,
}

#[derive(Debug, FromQueryResult)]
struct TermCensus {
    kind: i32,
    ordinal: i64,
    matches: bool,
}

fn push_value(values: &mut Vec<Value>, value: Value) -> String {
    values.push(value);
    format!("${}", values.len())
}

fn filter_condition(filter: &Filter, values: &mut Vec<Value>) -> String {
    match filter {
        Filter::Categories(categories) => {
            let parameter = push_value(values, Value::from(categories.clone()));
            format!(
                "EXISTS (SELECT 1 FROM page_category filter_category \
                 WHERE filter_category.category_id = p.page_category_id \
                 AND lower(filter_category.slug) = ANY({parameter}::TEXT[]))"
            )
        }
        Filter::Since(date) => {
            let parameter = push_value(values, Value::from(date.clone()));
            format!("p.created_at >= {parameter}::date")
        }
        Filter::Till(date) => {
            let parameter = push_value(values, Value::from(date.clone()));
            format!("p.created_at < ({parameter}::date + INTERVAL '1 day')")
        }
        Filter::Users(users) => {
            let parameter = push_value(values, Value::from(users.clone()));
            format!(
                "EXISTS (SELECT 1 FROM page_revision creator \
                 LEFT JOIN \"user\" creator_user ON creator_user.user_id = creator.user_id \
                 LEFT JOIN wikidot_user creator_wikidot ON creator_wikidot.user_id = creator.user_id \
                 WHERE creator.page_id = p.page_id AND creator.revision_number = 0 \
                 AND lower(coalesce(creator_user.slug, creator_wikidot.slug)) = ANY({parameter}::TEXT[]))"
            )
        }
        Filter::Sites(sites) => {
            let parameter = push_value(values, Value::from(sites.clone()));
            format!(
                "EXISTS (SELECT 1 FROM site filter_site \
                 WHERE filter_site.site_id = p.site_id \
                 AND lower(filter_site.slug) = ANY({parameter}::TEXT[]))"
            )
        }
        Filter::Tags(tags) => {
            let parameter = push_value(values, Value::from(tags.clone()));
            format!("pr.tags @> {parameter}::TEXT[]")
        }
    }
}

fn filter_conditions(
    filters: &[Filter],
    excluded_filters: &[Filter],
    values: &mut Vec<Value>,
) -> Vec<String> {
    let mut conditions = Vec::new();
    for filter in filters {
        conditions.push(filter_condition(filter, values));
    }
    for filter in excluded_filters {
        conditions.push(format!("NOT ({})", filter_condition(filter, values)));
    }
    conditions
}

impl SearchService {
    pub const DEFAULT_LIMIT: i64 = 20;
    pub const MAX_LIMIT: i64 = 100;

    const SCAN_MULTIPLIER: i64 = 10;
    const MAX_SCAN_LIMIT: i64 = 1000;

    async fn surviving_terms(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        site_id: i64,
        closed: &ClosedPages,
        optional: &[String],
        excluded: &[String],
    ) -> Result<(Vec<String>, Vec<String>)> {
        if optional.is_empty() && excluded.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }

        let open_pages = OpenPages::on_site(
            ctx,
            user_id,
            site_id,
            [&closed.hidden[..], &closed.source_closed].concat(),
        )
        .await?;
        let mut values = vec![
            Value::from(site_id),
            Value::from(optional.to_vec()),
            Value::from(excluded.to_vec()),
        ];
        let page_is_open = open_pages.page_condition(&mut values);
        let source_closed =
            push_value(&mut values, Value::from(closed.source_closed.clone()));

        let txn = ctx.transaction();
        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            format!("WITH terms(kind, ordinal, expression) AS (
                 SELECT 0::INTEGER, ordinality - 1, expression
                 FROM unnest($2::TEXT[]) WITH ORDINALITY AS t(expression, ordinality)
                 UNION ALL
                 SELECT 1::INTEGER, ordinality - 1, expression
                 FROM unnest($3::TEXT[]) WITH ORDINALITY AS t(expression, ordinality)
             )
             SELECT terms.kind,
                    terms.ordinal,
                    (EXISTS (SELECT 1 FROM page p
                             WHERE p.site_id = $1
                               AND p.deleted_at IS NULL
                               AND {page_is_open}
                               AND p.search_vector @@ to_tsquery('english'::regconfig, terms.expression))
                     OR EXISTS (SELECT 1 FROM page p
                                WHERE p.page_id = ANY({source_closed}::BIGINT[])
                                  AND ts_filter(p.search_vector, '{{a}}') @@ to_tsquery('english'::regconfig, terms.expression))) AS matches
             FROM terms
             ORDER BY terms.kind, terms.ordinal"),
            values,
        );

        let rows = TermCensus::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to census search terms", ErrorType::PageQuery)
            })?;

        let mut optional_matches = vec![false; optional.len()];
        let mut excluded_matches = vec![false; excluded.len()];
        for row in rows {
            let Ok(index) = usize::try_from(row.ordinal) else {
                continue;
            };
            match row.kind {
                0 if row.matches && index < optional_matches.len() => {
                    optional_matches[index] = true;
                }
                1 if row.matches && index < excluded_matches.len() => {
                    excluded_matches[index] = true;
                }
                _ => {}
            }
        }

        let surviving_optional = optional
            .iter()
            .zip(optional_matches)
            .filter(|(_, survives)| *survives)
            .map(|(term, _)| term.clone())
            .collect();
        let surviving_excluded = excluded
            .iter()
            .zip(excluded_matches)
            .filter(|(_, survives)| *survives)
            .map(|(term, _)| term.clone())
            .collect();

        Ok((surviving_optional, surviving_excluded))
    }

    pub async fn search_pages(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        site_id: i64,
        query: &str,
        limit: i64,
    ) -> Result<Vec<SearchResult>> {
        Self::search_pages_with_options(
            ctx,
            user_id,
            site_id,
            query,
            SearchOrder::Relevance,
            limit,
            0,
        )
        .await
    }

    pub async fn search_pages_with_options(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        site_id: i64,
        query: &str,
        order: SearchOrder,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<SearchResult>> {
        let grammar = parse(query)?;
        if grammar.no_results {
            return Ok(Vec::new());
        }

        let site_visible = PermissionService::site_allows_view(ctx, user_id, site_id)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check site search visibility",
                    ErrorType::Permission,
                )
            })?;
        if !site_visible {
            return Ok(Vec::new());
        }

        let closed = ClosedPages::on_site(ctx, user_id, site_id).await?;

        let limit = limit.clamp(1, Self::MAX_LIMIT);
        let offset = offset.max(0);
        let scan_limit = limit
            .saturating_add(offset)
            .saturating_mul(Self::SCAN_MULTIPLIER)
            .min(Self::MAX_SCAN_LIMIT);
        let txn = ctx.transaction();

        let mut conditions = Vec::new();

        let mut values = vec![Value::from(site_id), Value::from(grammar.tsquery.clone())];
        for pattern in &grammar.patterns {
            let parameter = push_value(&mut values, Value::from(pattern.pattern.clone()));
            let columns = if pattern.field == Field::Title {
                format!(
                    "(coalesce(pr.title, '') ~* {parameter} OR p.slug ~* {parameter})"
                )
            } else {
                format!(
                    "(coalesce(t.contents, '') ~* {parameter} OR coalesce(pr.title, '') ~* {parameter} OR p.slug ~* {parameter})"
                )
            };
            conditions.push(columns);
        }
        conditions.extend(filter_conditions(
            &grammar.filters,
            &grammar.excluded_filters,
            &mut values,
        ));

        let has_independent_constraint = !grammar.required_terms.is_empty()
            || !grammar.patterns.is_empty()
            || !grammar.filters.is_empty()
            || !grammar.excluded_filters.is_empty();
        let census_terms = (!grammar.optional_terms.is_empty()
            || !grammar.excluded_terms.is_empty())
            && (grammar.optional_terms.len() > 1
                || !grammar.excluded_terms.is_empty()
                || has_independent_constraint);
        let (surviving_optional, surviving_excluded) = if census_terms {
            Self::surviving_terms(
                ctx,
                user_id,
                site_id,
                &closed,
                &grammar.optional_terms,
                &grammar.excluded_terms,
            )
            .await?
        } else {
            (grammar.optional_terms.clone(), Vec::new())
        };
        let terms_changed = surviving_optional.len() != grammar.optional_terms.len()
            || surviving_excluded.len() != grammar.excluded_terms.len();
        let allows_empty_text_query = has_independent_constraint;
        let narrowed_expression = terms_changed.then(|| {
            grammar.expression_with_terms(&surviving_optional, &surviving_excluded)
        });
        let rank_expression = narrowed_expression.and_then(|expression| {
            (!expression.is_empty() || allows_empty_text_query).then_some(expression)
        });
        let effective_has_tsquery = match &rank_expression {
            Some(expression) => !expression.is_empty(),
            None => grammar.has_tsquery,
        };
        let rank_parameter = rank_expression
            .as_ref()
            .map(|expression| push_value(&mut values, Value::from(expression.clone())));
        let rank_select = match &rank_parameter {
            Some(parameter) => format!(
                ",\n                           to_tsquery('english'::regconfig, {parameter}) AS rank_tsq"
            ),
            None => String::new(),
        };
        let rank_source = if rank_parameter.is_some() {
            "search_query.rank_tsq"
        } else {
            "search_query.tsq"
        };
        let match_condition = if effective_has_tsquery {
            format!("p.search_vector @@ {rank_source}")
        } else {
            String::from("TRUE")
        };
        let hidden_parameter = push_value(&mut values, Value::from(closed.hidden));
        let source_closed_parameter =
            push_value(&mut values, Value::from(closed.source_closed));
        let limit_parameter = push_value(&mut values, Value::from(scan_limit));
        let condition_sql = if conditions.is_empty() {
            String::new()
        } else {
            format!("AND {}", conditions.join("\nAND "))
        };
        let text_join_sql = if grammar
            .patterns
            .iter()
            .any(|pattern| pattern.field != Field::Title)
        {
            format!(
                "LEFT JOIN text t ON t.hash = pr.wikitext_hash \
                 AND p.page_id <> ALL({source_closed_parameter}::BIGINT[])"
            )
        } else {
            String::new()
        };
        let order_sql = order.page_order_sql();
        let (score_select_sql, score_join_sql) = if order.requires_score() {
            let exclusion_sql =
                ScoreService::vote_exclusion_sql_predicate("sv", "score_site");
            (
                "(score_site.initial_score + COALESCE(score_totals.points_sum, 0))::BIGINT AS effective_score"
                    .to_owned(),
                format!(
                    "JOIN site score_site ON score_site.site_id = p.site_id
                   LEFT JOIN (
                       SELECT sv.page_id, COALESCE(SUM(sv.value), 0) AS points_sum
                         FROM page_vote sv
                         JOIN page sv_p ON sv_p.page_id = sv.page_id
                         JOIN site score_site ON score_site.site_id = sv_p.site_id
                        WHERE sv.rating_system = 'points'
                          AND sv.deleted_at IS NULL
                          AND sv.disabled_at IS NULL
                          AND {exclusion_sql}
                        GROUP BY sv.page_id
                   ) score_totals ON score_totals.page_id = p.page_id"
                ),
            )
        } else {
            ("NULL::BIGINT AS effective_score".to_owned(), String::new())
        };

        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            format!(
                "WITH search_query AS (
                    SELECT to_tsquery('english'::regconfig, $2) AS tsq{rank_select}
                 ), site_pages AS MATERIALIZED (
                    SELECT p.page_id,
                           p.site_id,
                           p.page_category_id,
                           p.slug,
                           p.created_at,
                           p.updated_at,
                           CASE WHEN p.page_id = ANY({source_closed_parameter}::BIGINT[])
                                THEN ts_filter(p.search_vector, '{{a}}')
                                ELSE p.search_vector
                           END AS search_vector,
                           p.latest_revision_id
                      FROM page p
                     WHERE p.site_id = $1
                       AND p.deleted_at IS NULL
                       AND p.page_id <> ALL({hidden_parameter}::BIGINT[])
                 )
                 SELECT p.page_id,
                        p.site_id,
                        p.page_category_id,
                        p.slug,
                        coalesce(pr.title, p.slug) AS title,
                        CASE WHEN p.page_id = ANY({source_closed_parameter}::BIGINT[])
                             THEN ''::BYTEA
                             ELSE pr.wikitext_hash
                        END AS wikitext_hash,
                        ts_rank_cd(p.search_vector, {rank_source}) AS rank,
                        {score_select_sql},
                        p.created_at,
                        p.updated_at
                   FROM site_pages p
                   JOIN page_revision pr ON pr.revision_id = p.latest_revision_id
                   {text_join_sql}
                   {score_join_sql}
                   CROSS JOIN search_query
                  WHERE {match_condition}
                    {condition_sql}
                  ORDER BY {order_sql}
                  LIMIT {limit_parameter}"
            ),
            values,
        );

        let rows = SearchRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to search site pages", ErrorType::PageQuery)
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
        let decisions = view_decisions_for_scanned_pages(
            ctx,
            user_id,
            &scanned,
            &mut BTreeMap::new(),
        )
        .await?;

        let (hashes, rows): (Vec<Vec<u8>>, Vec<SearchRow>) = rows
            .into_iter()
            .zip(decisions)
            .filter_map(|(row, can_view)| can_view.then_some(row))
            .skip(offset as usize)
            .take(limit as usize)
            .map(|mut row| (std::mem::take(&mut row.wikitext_hash), row))
            .unzip();
        let rank_tsquery = rank_expression.unwrap_or(grammar.tsquery);
        let snippets = Self::page_snippets(ctx, rank_tsquery, hashes).await?;

        Ok(rows
            .into_iter()
            .zip(snippets)
            .map(|(row, snippet)| SearchResult {
                page_id: row.page_id,
                slug: row.slug,
                title: row.title,
                snippet,
                rank: row.rank,
                score: row.effective_score,
                created_at: Some(row.created_at),
                updated_at: row.updated_at,
            })
            .collect())
    }

    async fn page_snippets(
        ctx: &ServiceContext<'_>,
        tsquery: String,
        wikitext_hashes: Vec<Vec<u8>>,
    ) -> Result<Vec<String>> {
        if wikitext_hashes.is_empty() {
            return Ok(Vec::new());
        }

        let txn = ctx.transaction();
        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            format!(
                "SELECT ts_headline('english'::regconfig,
                                    coalesce(t.contents, ''),
                                    to_tsquery('english'::regconfig, $1),
                                    'StartSel={SNIPPET_START_SQL}, StopSel={SNIPPET_END_SQL}, MaxFragments=1, MaxWords=30, MinWords=10') AS snippet
                   FROM unnest($2::BYTEA[]) WITH ORDINALITY AS source (hash, ordinality)
                   LEFT JOIN text t ON t.hash = source.hash
                  ORDER BY source.ordinality"
            ),
            [Value::from(tsquery), Value::from(wikitext_hashes)],
        );
        Ok(SnippetRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to build search snippets", ErrorType::PageQuery)
            })?
            .into_iter()
            .map(|row| row.snippet)
            .collect())
    }

    pub async fn search_forum_posts(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        site_id: i64,
        query: &str,
        order: SearchOrder,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ForumSearchResult>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        let site_visible = PermissionService::site_allows_view(ctx, user_id, site_id)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check site forum search visibility",
                    ErrorType::Permission,
                )
            })?;
        if !site_visible {
            return Ok(Vec::new());
        }

        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        if !site.forum_enabled {
            return Ok(Vec::new());
        }

        let limit = limit.clamp(1, Self::MAX_LIMIT);
        let offset = offset.max(0);
        let prefix_tsquery = build_fuzzy_prefix_tsquery(trimmed).unwrap_or_default();
        let like_pattern =
            format!("%{}%", trimmed.replace('%', "\\%").replace('_', "\\_"));
        let order_sql = order.forum_order_sql();
        let txn = ctx.transaction();

        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            format!(
                "WITH search_query AS (
                    SELECT websearch_to_tsquery('english'::regconfig, $2) AS tsq,
                           CASE
                               WHEN $3 <> '' THEN to_tsquery('english'::regconfig, $3)
                               ELSE websearch_to_tsquery('english'::regconfig, $2)
                           END AS prefix_tsq
                 )
                 SELECT fp.forum_post_id,
                        fp.forum_thread_id,
                        fp.forum_category_id,
                        ft.title AS thread_title,
                        fpr.title AS post_title,
                        ts_headline('english'::regconfig,
                                    coalesce(t.contents, ''),
                                    search_query.tsq,
                                    'StartSel={start}, StopSel={stop}, MaxFragments=1, MaxWords=30, MinWords=10') AS snippet,
                        (SELECT GREATEST(
                                    ts_rank_cd(document.vector, search_query.tsq),
                                    ts_rank_cd(document.vector, search_query.prefix_tsq) * 0.75
                                )
                           FROM (SELECT to_tsvector('english'::regconfig,
                                            coalesce(ft.title, '') || ' ' || coalesce(fpr.title, '') || ' ' || coalesce(t.contents, '')
                                        ) AS vector
                                 OFFSET 0) document
                        )::REAL AS rank,
                        fp.created_at
                   FROM forum_post fp
                   JOIN forum_thread ft ON ft.forum_thread_id = fp.forum_thread_id
                   JOIN forum_post_revision fpr ON fpr.forum_post_revision_id = fp.latest_revision_id
                   LEFT JOIN text t ON t.hash = fpr.wikitext_hash
                   CROSS JOIN search_query
                  WHERE fp.site_id = $1
                    AND fp.deleted_at IS NULL
                    AND ft.deleted_at IS NULL
                    AND (
                        to_tsvector('english'::regconfig,
                            coalesce(ft.title, '') || ' ' || coalesce(fpr.title, '') || ' ' || coalesce(t.contents, '')
                        ) @@ search_query.tsq
                        OR to_tsvector('english'::regconfig,
                            coalesce(ft.title, '') || ' ' || coalesce(fpr.title, '') || ' ' || coalesce(t.contents, '')
                        ) @@ search_query.prefix_tsq
                        OR fpr.title ILIKE $4
                        OR ft.title ILIKE $4
                        OR coalesce(t.contents, '') ILIKE $4
                    )
                  ORDER BY {order_sql}
                  LIMIT $5
                  OFFSET $6",
                start = SNIPPET_START_SQL,
                stop = SNIPPET_END_SQL,
            ),
            vec![
                Value::from(site_id),
                Value::from(trimmed.to_owned()),
                Value::from(prefix_tsquery),
                Value::from(like_pattern),
                Value::from(limit),
                Value::from(offset),
            ],
        );

        let rows = ForumSearchRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to search site forum posts", ErrorType::PageQuery)
            })?;

        Ok(rows
            .into_iter()
            .map(|row| ForumSearchResult {
                post_url: format_forum_post_search_url(
                    row.forum_thread_id,
                    row.forum_post_id,
                ),
                forum_post_id: row.forum_post_id,
                forum_thread_id: row.forum_thread_id,
                forum_category_id: row.forum_category_id,
                thread_title: row.thread_title,
                post_title: row.post_title,
                snippet: row.snippet,
                rank: row.rank,
                created_at: row.created_at,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{role_permission, site};
    use crate::runtime::ServerState;
    use crate::services::context::test_state::state_with_database;
    use crate::types::{AccessPolicy, Action, License, Permission, Resource};
    use sea_orm::{
        DatabaseTransaction, DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow,
        TransactionTrait,
    };
    use std::collections::BTreeMap;
    use std::collections::HashSet;
    use time::OffsetDateTime;

    fn db_error() -> DbErr {
        DbErr::Custom("offline".to_owned())
    }

    fn row<const N: usize>(cells: [(&'static str, Value); N]) -> MockRow {
        BTreeMap::from(cells).into_mock_row()
    }

    async fn harness(db: MockDatabase) -> (ServerState, DatabaseTransaction) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    async fn statements(
        state: ServerState,
        transaction: DatabaseTransaction,
    ) -> Vec<String> {
        transaction.commit().await.unwrap();
        state
            .database
            .clone()
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql != "BEGIN" && sql != "COMMIT")
            .collect()
    }

    const SITE_ID: i64 = 1;

    fn site_model() -> site::Model {
        site::Model {
            site_id: SITE_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            access_policy: AccessPolicy::Open,
            slug: "test-site".to_owned(),
            name: "Test Site".to_owned(),
            tagline: String::new(),
            description: String::new(),
            locale: "en".to_owned(),
            default_page: "start".to_owned(),
            top_bar_page: "nav:top".to_owned(),
            side_bar_page: "nav:side".to_owned(),
            preferred_domain: None,
            layout: None,
            license: License::CcBySa40,
            forum_max_nest_level: 3,
            favicon_source: None,
            ios_icon_source: None,
            windows_tile_source: None,
            settings_revision: 1,
            welcome_page: "system:welcome".to_owned(),
            google_analytics_enabled: false,
            google_analytics_profile: None,
            show_top_toolbar: true,
            show_bottom_toolbar: true,
            promote_on_other_sites: false,
            membership_by_application: false,
            membership_by_password: false,
            ban_search_enabled: false,
            forum_enabled: true,
            mailto_enabled: false,
            forum_signatures_enabled: false,
            forum_allow_self_delete: false,
            forum_necropost_threshold_days: None,
            forum_necropost_block: false,
            forum_collapsible_word_limit: None,
            block_cross_site_includes: false,
            enable_legacy_includes: true,
            allow_ad_hoc_tags: false,
            enable_section_editing: true,
            enable_append_editing: false,
            enable_data_forms: true,
            page_tags_help_copy: None,
            initial_score: 0,
            require_deletion_message: false,
            restrict_new_category_creation: false,
            exclude_deleted_user_votes: false,
            exclude_banned_user_votes: false,
            exclude_departed_user_votes: false,
            nice_score_easter_egg: false,
            custom_js_enabled: false,
            custom_js: None,
            delete_fragments_with_parent: false,
            hide_individual_votes: false,
            karma_enabled: false,
            max_image_file_size_bytes: None,
            max_image_width: None,
            max_image_height: None,
            forum_summary_wrap_length: None,
            forum_post_wrap_length: None,
            hide_score_before_vote: false,
            self_vote_blocked_values: Vec::new(),
            editor_layout: None,
            deny_empty_pages: false,
            drafts_enabled: true,
            draft_expiry_days: None,
            draft_require_discard_confirm: false,
            membership_password_hash: None,
            membership_application_passcode: None,
            membership_application_decline_message: None,
            membership_minimum_age: None,
            membership_application_cooldown_days: None,
            membership_application_instructions: None,
            membership_required_read_page: None,
            master_admin_user_id: Some(1),
            educational: false,
            educational_organization: None,
            educational_purpose: None,
            watchers_imported_at: None,
        }
    }

    fn anonymous_reader<'a>(
        state: &'a ServerState,
        transaction: &'a DatabaseTransaction,
    ) -> ServiceContext<'a> {
        let ctx = ServiceContext::new(state, transaction);
        ctx.cache_site_by_id(SITE_ID, &site_model());
        ctx.cache_user_permissions_without_page_roles(
            None,
            SITE_ID,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }]),
        );
        ctx
    }

    fn page_row(page_id: i64) -> MockRow {
        row([
            ("page_id", Value::from(page_id)),
            ("site_id", Value::from(SITE_ID)),
            ("page_category_id", Value::from(5i64)),
            ("slug", Value::from(format!("page-{page_id}"))),
            ("title", Value::from(format!("Page {page_id}"))),
            ("wikitext_hash", Value::from(vec![page_id as u8; 16])),
            ("rank", Value::from(0.5f32)),
            ("effective_score", Value::from(None::<i64>)),
            ("created_at", Value::from(OffsetDateTime::UNIX_EPOCH)),
            ("updated_at", Value::from(None::<OffsetDateTime>)),
        ])
    }

    #[test]
    fn category_filter_joins_the_category_table_with_a_bound_array() {
        let mut values = Vec::new();
        let conditions = filter_conditions(
            &[Filter::Categories(vec![String::from("abc")])],
            &[],
            &mut values,
        );
        assert_eq!(conditions.len(), 1);
        assert!(
            conditions[0].contains("filter_category.category_id = p.page_category_id")
        );
        assert!(conditions[0].contains("= ANY($1::TEXT[])"));
        assert!(!conditions[0].contains("abc"));
        assert_eq!(values.len(), 1);
    }

    #[test]
    fn date_filters_bound_inclusive_day_ranges() {
        let mut values = Vec::new();
        let conditions = filter_conditions(
            &[
                Filter::Since(String::from("2024-01-01")),
                Filter::Till(String::from("2024-12-31")),
            ],
            &[],
            &mut values,
        );
        assert_eq!(conditions[0], "p.created_at >= $1::date");
        assert_eq!(
            conditions[1],
            "p.created_at < ($2::date + INTERVAL '1 day')"
        );
        assert_eq!(values.len(), 2);
    }

    #[test]
    fn user_filter_uses_the_creation_revision_author() {
        let mut values = Vec::new();
        let conditions = filter_conditions(
            &[Filter::Users(vec![String::from("jane_doe")])],
            &[],
            &mut values,
        );
        assert!(conditions[0].contains("creator.revision_number = 0"));
        assert!(conditions[0].contains("creator_user.slug"));
        assert!(conditions[0].contains("creator_wikidot.slug"));
        assert_eq!(values.len(), 1);
    }

    #[test]
    fn site_filter_cannot_expand_beyond_the_requested_site() {
        let mut values = Vec::new();
        let conditions = filter_conditions(
            &[Filter::Sites(vec![String::from("elephants")])],
            &[],
            &mut values,
        );
        assert!(conditions[0].contains("filter_site.site_id = p.site_id"));
        assert!(conditions[0].contains("= ANY($1::TEXT[])"));
        assert_eq!(values.len(), 1);
    }

    #[test]
    fn tag_filter_requires_all_values_on_the_latest_revision() {
        let mut values = Vec::new();
        let conditions = filter_conditions(
            &[Filter::Tags(vec![
                String::from("big"),
                String::from("noisy"),
            ])],
            &[],
            &mut values,
        );
        assert_eq!(conditions[0], "pr.tags @> $1::TEXT[]");
        assert_eq!(values.len(), 1);
    }

    #[test]
    fn excluded_filters_negate_the_positive_predicate_shape() {
        let mut values = Vec::new();
        let conditions = filter_conditions(
            &[],
            &[
                Filter::Categories(vec![String::from("abc")]),
                Filter::Tags(vec![String::from("big")]),
            ],
            &mut values,
        );
        assert_eq!(conditions.len(), 2);
        assert!(conditions[0].starts_with("NOT (EXISTS"));
        assert_eq!(conditions[1], "NOT (pr.tags @> $2::TEXT[])");
        assert_eq!(values.len(), 2);
    }

    #[test]
    fn filters_assign_distinct_parameters_in_order() {
        let mut values = Vec::new();
        let conditions = filter_conditions(
            &[
                Filter::Categories(vec![String::from("abc")]),
                Filter::Since(String::from("2024-01-01")),
                Filter::Tags(vec![String::from("big")]),
            ],
            &[],
            &mut values,
        );
        assert!(conditions[0].contains("ANY($1::TEXT[])"));
        assert!(conditions[1].contains("$2::date"));
        assert!(conditions[2].contains("$3::TEXT[]"));
        assert!(
            values
                .iter()
                .all(|value| matches!(value, Value::Array(..) | Value::String(..)))
        );
    }

    #[tokio::test]
    async fn page_search_builds_snippets_only_for_the_returned_pages() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([Vec::<MockRow>::new()])
                .append_query_results([[1, 2, 3].map(page_row)])
                .append_query_results([Vec::<role_permission::Model>::new()])
                .append_query_results([[row([("snippet", Value::from("second"))])]]),
        )
        .await;
        let ctx = anonymous_reader(&state, &transaction);

        let results = SearchService::search_pages_with_options(
            &ctx,
            None,
            SITE_ID,
            "statue",
            SearchOrder::Relevance,
            1,
            1,
        )
        .await
        .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].slug, "page-2");
        assert_eq!(results[0].snippet, "second");

        drop(ctx);
        let statements = statements(state, transaction).await;
        assert!(!statements[1].contains("ts_headline"));
        assert!(!statements[1].contains("JOIN text"));
        assert!(statements[3].contains("ts_headline"));
        assert!(statements[3].contains(&"02".repeat(16)));
        assert!(!statements[3].contains(&"03".repeat(16)));
    }

    #[tokio::test]
    async fn text_patterns_join_the_source_and_empty_results_need_no_snippets() {
        let census =
            [(0i32, 0i64, true), (0, 1, false)].map(|(kind, ordinal, matches)| {
                row([
                    ("kind", Value::from(kind)),
                    ("ordinal", Value::from(ordinal)),
                    ("matches", Value::from(matches)),
                ])
            });
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([Vec::<MockRow>::new()])
                .append_query_results([[row([("category_id", Value::from(5i64))])]])
                .append_query_results([Vec::<role_permission::Model>::new()])
                .append_query_results([[site_model()]])
                .append_query_results([census])
                .append_query_results([Vec::<MockRow>::new()]),
        )
        .await;
        let ctx = anonymous_reader(&state, &transaction);

        let results =
            SearchService::search_pages(&ctx, None, SITE_ID, "statue garden ele*ant", 10)
                .await
                .unwrap();
        assert!(results.is_empty());

        drop(ctx);
        let statements = statements(state, transaction).await;
        let (search, earlier) = statements.split_last().unwrap();
        let census = earlier.last().unwrap();
        assert!(census.contains("p.page_category_id <> ALL"), "{census}");
        assert!(search.contains("LEFT JOIN text"), "{search}");
        assert!(search.contains("AS rank_tsq"), "{search}");
    }

    #[tokio::test]
    async fn snippet_errors_are_reported() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres).append_query_errors([db_error()]),
        )
        .await;
        let ctx = anonymous_reader(&state, &transaction);

        let error =
            SearchService::page_snippets(&ctx, "'statue'".to_owned(), vec![vec![1; 16]])
                .await
                .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to build search snippets")
        );
    }

    #[tokio::test]
    async fn forum_search_ranks_from_one_document_vector() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([Vec::<MockRow>::new()]),
        )
        .await;
        let ctx = anonymous_reader(&state, &transaction);

        let results = SearchService::search_forum_posts(
            &ctx,
            None,
            SITE_ID,
            "statue",
            SearchOrder::Relevance,
            10,
            0,
        )
        .await
        .unwrap();
        assert!(results.is_empty());

        drop(ctx);
        let statements = statements(state, transaction).await;
        assert_eq!(statements[0].matches("to_tsvector(").count(), 3);
    }
}
