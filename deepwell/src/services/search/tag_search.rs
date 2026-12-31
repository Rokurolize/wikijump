/*
 * services/search/tag_search.rs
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

use super::page_access::page_view_decisions;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use crate::services::render::ViewablePageRef;
use crate::services::tag::{TagRelationType, TagService};
use sea_orm::{DatabaseBackend, FromQueryResult, Statement, Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use time::{Date, Month, OffsetDateTime};

pub const DEFAULT_TAG_SEARCH_LIMIT: usize = 50;
pub const MAX_TAG_SEARCH_LIMIT: usize = 200;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TagSearchSort {
    #[default]
    UpdatedDesc,
    UpdatedAsc,
    CreatedDesc,
    CreatedAsc,
    TitleAsc,
    TitleDesc,
}

#[derive(Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AdvancedTagSearchInput {
    pub site_id: i64,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub include_tags: Vec<String>,
    #[serde(default)]
    pub exclude_tags: Vec<String>,
    #[serde(default)]
    pub any_of_tag_groups: Vec<Vec<String>>,
    #[serde(default)]
    pub xor_tag_groups: Vec<Vec<String>>,
    #[serde(default)]
    pub include_related_tags: bool,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub created_after: Option<String>,
    #[serde(default)]
    pub created_before: Option<String>,
    #[serde(default)]
    pub updated_after: Option<String>,
    #[serde(default)]
    pub updated_before: Option<String>,
    #[serde(default)]
    pub text_query: Option<String>,
    #[serde(default)]
    pub sort: TagSearchSort,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RelatedTagSuggestion {
    pub tag: String,
    pub related_to: String,
    pub relation_type: TagRelationType,
    pub note: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdvancedTagSearchPage {
    pub page_id: i64,
    pub slug: String,
    pub title: String,
    pub tags: Vec<String>,
    pub author_slug: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdvancedTagSearchOutput {
    pub total: usize,
    pub pages: Vec<AdvancedTagSearchPage>,
    pub related_tags: Vec<RelatedTagSuggestion>,
    pub expanded_tags: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NormalizedTagSearchSpec {
    pub include_tags: Vec<String>,
    pub exclude_tags: Vec<String>,
    pub any_of_tag_groups: Vec<Vec<String>>,
    pub xor_tag_groups: Vec<Vec<String>>,
    pub authors: Vec<String>,
    pub categories: Vec<String>,
    pub created_after: Option<String>,
    pub created_before: Option<String>,
    pub updated_after: Option<String>,
    pub updated_before: Option<String>,
    pub text_query: Option<String>,
}

fn normalize_list(values: &[String]) -> Vec<String> {
    let set: BTreeSet<String> = values
        .iter()
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty())
        .collect();
    set.into_iter().collect()
}

fn validate_iso_date(raw: &str, field: &str) -> Result<String> {
    let trimmed = raw.trim();
    let parts: Vec<&str> = trimmed.split('-').collect();
    if parts.len() != 3
        || parts[0].len() != 4
        || parts[1].len() != 2
        || parts[2].len() != 2
        || !parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(Error::new(
            format!("{field} must be an ISO date in YYYY-MM-DD format"),
            ErrorType::BadRequest,
        )
        .into());
    }
    let year: i32 = parts[0].parse().unwrap_or(0);
    let month_num: u8 = parts[1].parse().unwrap_or(0);
    let day: u8 = parts[2].parse().unwrap_or(0);
    let invalid_date = || {
        Error::new(
            format!("{field} is not a valid calendar date"),
            ErrorType::BadRequest,
        )
    };
    let month = Month::try_from(month_num).map_err(|_| invalid_date())?;
    Date::from_calendar_date(year, month, day).map_err(|_| invalid_date())?;
    Ok(trimmed.to_owned())
}

/// Parse a unified tag search query string into structured filter fields.
///
/// Supported tokens:
/// - `+tag` (required tag), `-tag` (excluded tag)
/// - `tag1|tag2` (any-of OR group), `tag1^tag2` (exclusive-or XOR group)
/// - `author:slug` / `by:slug`, `category:slug` / `cat:slug`
/// - `created>=YYYY-MM-DD`, `created<=YYYY-MM-DD`, `updated>=YYYY-MM-DD`, `updated<=YYYY-MM-DD`
/// - Any remaining bare words are collected as `text_query`.
pub fn parse_advanced_tag_query(raw: &str) -> Result<NormalizedTagSearchSpec> {
    let mut spec = NormalizedTagSearchSpec::default();
    let mut text_parts = Vec::new();

    for token in raw.split_whitespace() {
        if let Some(val) = token
            .strip_prefix("author:")
            .or_else(|| token.strip_prefix("by:"))
        {
            for item in val.split(',') {
                let clean = item.trim().to_lowercase();
                if !clean.is_empty() && !spec.authors.contains(&clean) {
                    spec.authors.push(clean);
                }
            }
        } else if let Some(val) = token
            .strip_prefix("category:")
            .or_else(|| token.strip_prefix("cat:"))
        {
            for item in val.split(',') {
                let clean = item.trim().to_lowercase();
                if !clean.is_empty() && !spec.categories.contains(&clean) {
                    spec.categories.push(clean);
                }
            }
        } else if let Some(val) = token.strip_prefix("created>=") {
            spec.created_after = Some(validate_iso_date(val, "created_after")?);
        } else if let Some(val) = token.strip_prefix("created<=") {
            spec.created_before = Some(validate_iso_date(val, "created_before")?);
        } else if let Some(val) = token.strip_prefix("updated>=") {
            spec.updated_after = Some(validate_iso_date(val, "updated_after")?);
        } else if let Some(val) = token.strip_prefix("updated<=") {
            spec.updated_before = Some(validate_iso_date(val, "updated_before")?);
        } else if token.contains('^') {
            let group: Vec<String> = token
                .split('^')
                .map(|t| t.trim_start_matches('+').trim().to_lowercase())
                .filter(|t| !t.is_empty())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            if group.len() >= 2 {
                spec.xor_tag_groups.push(group);
            } else if let Some(single) = group.into_iter().next() {
                spec.include_tags.push(single);
            }
        } else if token.contains('|') {
            let group: Vec<String> = token
                .split('|')
                .map(|t| t.trim_start_matches('+').trim().to_lowercase())
                .filter(|t| !t.is_empty())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            if !group.is_empty() {
                spec.any_of_tag_groups.push(group);
            }
        } else if let Some(tag) = token.strip_prefix('+') {
            let clean = tag.trim().to_lowercase();
            if !clean.is_empty() {
                spec.include_tags.push(clean);
            }
        } else if let Some(tag) = token.strip_prefix('-') {
            let clean = tag.trim().to_lowercase();
            if !clean.is_empty() {
                spec.exclude_tags.push(clean);
            }
        } else {
            text_parts.push(token);
        }
    }

    spec.include_tags = normalize_list(&spec.include_tags);
    spec.exclude_tags = normalize_list(&spec.exclude_tags);
    spec.authors = normalize_list(&spec.authors);
    spec.categories = normalize_list(&spec.categories);
    if !text_parts.is_empty() {
        spec.text_query = Some(text_parts.join(" "));
    }
    Ok(spec)
}

pub fn merge_advanced_tag_search_spec(
    input: &AdvancedTagSearchInput,
) -> Result<NormalizedTagSearchSpec> {
    let mut spec = match input
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(q) => parse_advanced_tag_query(q)?,
        None => NormalizedTagSearchSpec::default(),
    };

    spec.include_tags.extend(input.include_tags.iter().cloned());
    spec.include_tags = normalize_list(&spec.include_tags);

    spec.exclude_tags.extend(input.exclude_tags.iter().cloned());
    spec.exclude_tags = normalize_list(&spec.exclude_tags);

    for group in &input.any_of_tag_groups {
        let norm = normalize_list(group);
        if !norm.is_empty() {
            spec.any_of_tag_groups.push(norm);
        }
    }
    for group in &input.xor_tag_groups {
        let norm = normalize_list(group);
        if norm.len() >= 2 {
            spec.xor_tag_groups.push(norm);
        } else if let Some(single) = norm.into_iter().next()
            && !spec.include_tags.contains(&single)
        {
            spec.include_tags.push(single);
            spec.include_tags.sort();
        }
    }

    spec.authors.extend(input.authors.iter().cloned());
    spec.authors = normalize_list(&spec.authors);

    spec.categories.extend(input.categories.iter().cloned());
    spec.categories = normalize_list(&spec.categories);

    if let Some(ref d) = input.created_after {
        spec.created_after = Some(validate_iso_date(d, "created_after")?);
    }
    if let Some(ref d) = input.created_before {
        spec.created_before = Some(validate_iso_date(d, "created_before")?);
    }
    if let Some(ref d) = input.updated_after {
        spec.updated_after = Some(validate_iso_date(d, "updated_after")?);
    }
    if let Some(ref d) = input.updated_before {
        spec.updated_before = Some(validate_iso_date(d, "updated_before")?);
    }
    if let Some(ref text) = input.text_query {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            spec.text_query = Some(trimmed.to_owned());
        }
    }

    Ok(spec)
}

/// Evaluate tag predicates (include, exclude, any-of, exclusive-or) in memory.
pub fn tags_match_spec(
    page_tags: &[String],
    include_tags: &[String],
    exclude_tags: &[String],
    any_of_groups: &[Vec<String>],
    xor_groups: &[Vec<String>],
) -> bool {
    let set: BTreeSet<String> = page_tags
        .iter()
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();

    if !include_tags.iter().all(|t| set.contains(t)) {
        return false;
    }
    if exclude_tags.iter().any(|t| set.contains(t)) {
        return false;
    }
    for group in any_of_groups {
        if !group.is_empty() && !group.iter().any(|t| set.contains(t)) {
            return false;
        }
    }
    for group in xor_groups {
        let count = group.iter().filter(|t| set.contains(*t)).count();
        if count != 1 {
            return false;
        }
    }
    true
}

#[derive(Debug, FromQueryResult)]
struct TagSearchRow {
    page_id: i64,
    site_id: i64,
    page_category_id: i64,
    slug: String,
    title: String,
    tags: Vec<String>,
    author_slug: Option<String>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

fn build_advanced_tag_search_sql(clauses: &[String], order_by: &str) -> String {
    format!(
        "SELECT \
            p.page_id, \
            p.site_id, \
            p.page_category_id, \
            p.slug, \
            pr.title, \
            pr.tags, \
            coalesce(creator_user.slug, creator_wikidot.slug) AS author_slug, \
            p.created_at, \
            coalesce(p.updated_at, pr.created_at) AS updated_at \
         FROM page p \
         JOIN page_revision pr ON pr.revision_id = p.latest_revision_id \
         JOIN page_category pc ON pc.category_id = p.page_category_id \
         LEFT JOIN page_revision creator ON creator.page_id = p.page_id AND creator.revision_number = 0 \
         LEFT JOIN \"user\" creator_user ON creator_user.user_id = creator.user_id \
         LEFT JOIN wikidot_user creator_wikidot ON creator_wikidot.user_id = creator.user_id \
         WHERE {} \
         ORDER BY {order_by} \
         LIMIT 1000",
        clauses.join(" AND ")
    )
}

pub async fn run_advanced_tag_search(
    ctx: &ServiceContext<'_>,
    user_id: Option<i64>,
    input: AdvancedTagSearchInput,
) -> Result<AdvancedTagSearchOutput> {
    let make_error = || {
        Error::new(
            format!(
                "failed to execute advanced tag search on site {}",
                input.site_id
            ),
            ErrorType::Page,
        )
    };

    let mut spec = merge_advanced_tag_search_spec(&input)?;
    let limit = input
        .limit
        .unwrap_or(DEFAULT_TAG_SEARCH_LIMIT)
        .clamp(1, MAX_TAG_SEARCH_LIMIT);
    let offset = input.offset.unwrap_or(0);

    let relations = TagService::list_relations(ctx, input.site_id).await?;
    let mut related_tags = Vec::new();
    let mut expanded_tags = Vec::new();

    let mut queried_tags: BTreeSet<String> = spec.include_tags.iter().cloned().collect();
    for group in &spec.any_of_tag_groups {
        queried_tags.extend(group.iter().cloned());
    }

    let mut related_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for rel in &relations {
        if matches!(
            rel.relation_type,
            TagRelationType::Related | TagRelationType::Suggests
        ) {
            if queried_tags.contains(&rel.source_tag_name)
                && !queried_tags.contains(&rel.target_tag_name)
            {
                related_tags.push(RelatedTagSuggestion {
                    tag: rel.target_tag_name.clone(),
                    related_to: rel.source_tag_name.clone(),
                    relation_type: rel.relation_type,
                    note: rel.note.clone(),
                });
                if rel.relation_type == TagRelationType::Related {
                    related_map
                        .entry(rel.source_tag_name.clone())
                        .or_default()
                        .push(rel.target_tag_name.clone());
                }
            } else if rel.relation_type == TagRelationType::Related
                && queried_tags.contains(&rel.target_tag_name)
                && !queried_tags.contains(&rel.source_tag_name)
            {
                related_tags.push(RelatedTagSuggestion {
                    tag: rel.source_tag_name.clone(),
                    related_to: rel.target_tag_name.clone(),
                    relation_type: rel.relation_type,
                    note: rel.note.clone(),
                });
                related_map
                    .entry(rel.target_tag_name.clone())
                    .or_default()
                    .push(rel.source_tag_name.clone());
            }
        }
    }

    if input.include_related_tags && !related_map.is_empty() {
        let mut remaining_includes = Vec::new();
        for tag in spec.include_tags.drain(..) {
            if let Some(alts) = related_map.get(&tag) {
                let mut group = vec![tag];
                for alt in alts {
                    if !group.contains(alt) {
                        group.push(alt.clone());
                    }
                    if !expanded_tags.contains(alt) {
                        expanded_tags.push(alt.clone());
                    }
                }
                group.sort();
                spec.any_of_tag_groups.push(group);
            } else {
                remaining_includes.push(tag);
            }
        }
        spec.include_tags = remaining_includes;
        expanded_tags.sort();
    }

    let mut values: Vec<Value> = vec![input.site_id.into()];
    let mut clauses = vec![
        "p.site_id = $1".to_owned(),
        "p.deleted_at IS NULL".to_owned(),
        "p.latest_revision_id IS NOT NULL".to_owned(),
    ];

    if !spec.include_tags.is_empty() {
        values.push(Value::from(spec.include_tags.clone()));
        clauses.push(format!("pr.tags @> ${}::TEXT[]", values.len()));
    }
    if !spec.exclude_tags.is_empty() {
        values.push(Value::from(spec.exclude_tags.clone()));
        clauses.push(format!("NOT (pr.tags && ${}::TEXT[])", values.len()));
    }
    for group in &spec.any_of_tag_groups {
        values.push(Value::from(group.clone()));
        clauses.push(format!("(pr.tags && ${}::TEXT[])", values.len()));
    }
    for group in &spec.xor_tag_groups {
        values.push(Value::from(group.clone()));
        let param = values.len();
        clauses.push(format!(
            "(SELECT COUNT(DISTINCT t) FROM unnest(pr.tags) AS t WHERE t = ANY(${param}::TEXT[])) = 1"
        ));
    }
    if !spec.categories.is_empty() {
        values.push(Value::from(spec.categories.clone()));
        clauses.push(format!("lower(pc.slug) = ANY(${}::TEXT[])", values.len()));
    }
    if !spec.authors.is_empty() {
        values.push(Value::from(spec.authors.clone()));
        clauses.push(format!(
            "lower(coalesce(creator_user.slug, creator_wikidot.slug)) = ANY(${}::TEXT[])",
            values.len()
        ));
    }
    if let Some(ref date) = spec.created_after {
        values.push(Value::from(date.clone()));
        clauses.push(format!("p.created_at >= ${}::date", values.len()));
    }
    if let Some(ref date) = spec.created_before {
        values.push(Value::from(date.clone()));
        clauses.push(format!(
            "p.created_at < (${}::date + INTERVAL '1 day')",
            values.len()
        ));
    }
    if let Some(ref date) = spec.updated_after {
        values.push(Value::from(date.clone()));
        clauses.push(format!(
            "coalesce(p.updated_at, pr.created_at) >= ${}::date",
            values.len()
        ));
    }
    if let Some(ref date) = spec.updated_before {
        values.push(Value::from(date.clone()));
        clauses.push(format!(
            "coalesce(p.updated_at, pr.created_at) < (${}::date + INTERVAL '1 day')",
            values.len()
        ));
    }
    if let Some(ref text) = spec.text_query {
        let escaped = text
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        values.push(Value::from(format!("%{escaped}%")));
        let param = values.len();
        clauses.push(format!(
            "(pr.title ILIKE ${param} ESCAPE '\\' OR p.slug ILIKE ${param} ESCAPE '\\' OR coalesce(pr.preview, '') ILIKE ${param} ESCAPE '\\')"
        ));
    }

    let order_by = match input.sort {
        TagSearchSort::UpdatedDesc => {
            "coalesce(p.updated_at, pr.created_at) DESC, p.page_id DESC"
        }
        TagSearchSort::UpdatedAsc => {
            "coalesce(p.updated_at, pr.created_at) ASC, p.page_id ASC"
        }
        TagSearchSort::CreatedDesc => "p.created_at DESC, p.page_id DESC",
        TagSearchSort::CreatedAsc => "p.created_at ASC, p.page_id ASC",
        TagSearchSort::TitleAsc => "lower(pr.title) ASC, p.slug ASC",
        TagSearchSort::TitleDesc => "lower(pr.title) DESC, p.slug DESC",
    };

    let sql = build_advanced_tag_search_sql(&clauses, order_by);

    let stmt = Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values);
    let rows = TagSearchRow::find_by_statement(stmt)
        .all(ctx.transaction())
        .await
        .or_raise(make_error)?;

    let page_refs: Vec<ViewablePageRef> = rows
        .iter()
        .map(|row| ViewablePageRef {
            site_id: row.site_id,
            page_id: row.page_id,
            page_category_id: Some(row.page_category_id),
            slug: Some(row.slug.clone()),
        })
        .collect();
    let decisions = page_view_decisions(ctx, user_id, &page_refs)
        .await
        .or_raise(make_error)?;

    let viewable: Vec<AdvancedTagSearchPage> = rows
        .into_iter()
        .zip(decisions)
        .filter_map(|(row, allowed)| {
            allowed.then_some(AdvancedTagSearchPage {
                page_id: row.page_id,
                slug: row.slug,
                title: row.title,
                tags: row.tags,
                author_slug: row.author_slug,
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
        })
        .collect();

    let total = viewable.len();
    let pages = viewable.into_iter().skip(offset).take(limit).collect();

    Ok(AdvancedTagSearchOutput {
        total,
        pages,
        related_tags,
        expanded_tags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{role_permission, site_tag_relation};
    use crate::services::context::test_state::{sample_site, state_with_database};
    use crate::types::{Action, Permission, Resource};
    use sea_orm::{DbBackend, IntoMockRow, MockDatabase, MockRow, TransactionTrait};
    use std::collections::HashSet;

    #[tokio::test]
    async fn tag_search_returns_the_pages_the_viewer_may_open() {
        let page = BTreeMap::from([
            ("page_id", Value::from(3i64)),
            ("site_id", Value::from(1i64)),
            ("page_category_id", Value::from(5i64)),
            ("slug", Value::from("scp-173")),
            ("title", Value::from("SCP-173")),
            ("tags", Value::from(vec!["euclid".to_owned()])),
            ("author_slug", Value::from(None::<String>)),
            ("created_at", Value::from(OffsetDateTime::UNIX_EPOCH)),
            ("updated_at", Value::from(OffsetDateTime::UNIX_EPOCH)),
        ]);
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([Vec::<site_tag_relation::Model>::new()])
            .append_query_results([[page.into_mock_row()]])
            .append_query_results([Vec::<role_permission::Model>::new()])
            .append_query_results([Vec::<MockRow>::new()])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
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

        let output = run_advanced_tag_search(
            &ctx,
            None,
            AdvancedTagSearchInput {
                site_id: 1,
                include_tags: vec!["euclid".to_owned()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(output.total, 1);
        assert_eq!(output.pages[0].slug, "scp-173");
    }

    #[test]
    fn parses_unified_tag_author_date_and_text_query() {
        let spec = parse_advanced_tag_query(
            "+scp -joke safe^euclid^keter horror|sci-fi author:alice,bob category:scp created>=2025-01-01 updated<=2026-12-10 containment breach",
        )
        .unwrap();

        assert_eq!(spec.include_tags, vec!["scp"]);
        assert_eq!(spec.exclude_tags, vec!["joke"]);
        assert_eq!(spec.xor_tag_groups, vec![vec!["euclid", "keter", "safe"]]);
        assert_eq!(spec.any_of_tag_groups, vec![vec!["horror", "sci-fi"]]);
        assert_eq!(spec.authors, vec!["alice", "bob"]);
        assert_eq!(spec.categories, vec!["scp"]);
        assert_eq!(spec.created_after.as_deref(), Some("2025-01-01"));
        assert_eq!(spec.updated_before.as_deref(), Some("2026-12-10"));
        assert_eq!(spec.text_query.as_deref(), Some("containment breach"));
    }

    #[test]
    fn evaluates_include_exclude_any_of_and_xor_predicates() {
        let include = vec!["scp".to_owned()];
        let exclude = vec!["joke".to_owned()];
        let any_of = vec![vec!["horror".to_owned(), "mystery".to_owned()]];
        let xor = vec![vec![
            "safe".to_owned(),
            "euclid".to_owned(),
            "keter".to_owned(),
        ]];

        assert!(tags_match_spec(
            &["scp".into(), "safe".into(), "horror".into()],
            &include,
            &exclude,
            &any_of,
            &xor,
        ));
        assert!(!tags_match_spec(
            &["scp".into(), "safe".into(), "keter".into(), "horror".into()],
            &include,
            &exclude,
            &any_of,
            &xor,
        ));
        assert!(!tags_match_spec(
            &["scp".into(), "horror".into()],
            &include,
            &exclude,
            &any_of,
            &xor,
        ));
        assert!(!tags_match_spec(
            &["scp".into(), "safe".into(), "horror".into(), "joke".into()],
            &include,
            &exclude,
            &any_of,
            &xor,
        ));
    }

    #[test]
    fn rejects_invalid_iso_dates() {
        assert!(parse_advanced_tag_query("created>=2025-13-01").is_err());
        assert!(parse_advanced_tag_query("updated<=not-a-date").is_err());
    }

    #[test]
    fn rejects_impossible_calendar_dates() {
        assert!(parse_advanced_tag_query("created>=2026-02-31").is_err());
        assert!(parse_advanced_tag_query("created<=2026-04-31").is_err());
        assert!(parse_advanced_tag_query("updated>=2025-02-29").is_err());
        assert!(parse_advanced_tag_query("updated>=2024-02-29").is_ok());
    }

    #[test]
    fn advanced_tag_search_sql_joins_page_revision_on_revision_id() {
        let sql = build_advanced_tag_search_sql(
            &["p.site_id = $1".to_owned()],
            "p.created_at DESC",
        );
        assert!(!sql.contains("pr.page_revision_id"));
        assert!(
            sql.contains(
                "JOIN page_revision pr ON pr.revision_id = p.latest_revision_id"
            )
        );
    }
}
