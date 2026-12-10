/*
 * services/page_query/test.rs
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

use super::select::{SelectedFields, SelectedPages};
use super::service::PageQueryService;
use super::structs::{
    ComparisonOperation, DataFormSelector, DateTimeResolution, FoundPageRow, FoundPages,
    normalize_wikidot_author_name, parse_static_wikidot_data_form_values,
    static_wikidot_data_form_matches,
};
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

#[derive(Deserialize, Debug)]
struct PageQueryFixtureFile {
    description: String,
    #[serde(default)]
    current_page_id: Option<i64>,
    pages: Vec<FixturePage>,
    cases: Vec<FixtureCase>,
}

#[derive(Deserialize, Debug, Clone)]
struct FixturePage {
    page_id: i64,
    #[serde(default = "default_site_id")]
    site_id: i64,
    slug: String,
    #[serde(default = "default_category")]
    category: String,
    #[serde(default = "default_category_id")]
    page_category_id: i64,
    #[serde(default)]
    hidden: bool,
    title: String,
    #[serde(default)]
    alt_title: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    preview: Option<String>,
    #[serde(default)]
    wikitext: String,
    created_at: String,
    #[serde(default)]
    created_by: Option<i64>,
    #[serde(default)]
    author_name: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    updated_by: Option<i64>,
    #[serde(default)]
    score: f32,
    #[serde(default)]
    votes: i64,
    #[serde(default = "default_revisions")]
    revisions: Vec<FixtureRevision>,
    #[serde(default)]
    parents: Vec<i64>,
    #[serde(default)]
    outgoing_links: Vec<i64>,
}

#[derive(Deserialize, Debug, Clone)]
struct FixtureRevision {
    revision_id: i64,
}

fn default_site_id() -> i64 {
    1
}

fn default_category() -> String {
    "_default".to_owned()
}

fn default_category_id() -> i64 {
    1
}

fn default_revisions() -> Vec<FixtureRevision> {
    vec![FixtureRevision { revision_id: 1 }]
}

#[derive(Deserialize, Debug)]
struct FixtureCase {
    name: String,
    #[serde(default)]
    current_page_id: Option<i64>,
    #[serde(default)]
    query: FixtureQuery,
    #[serde(default)]
    select: SelectedFields,
    expected: Value,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
struct FixtureQuery {
    page_type: Option<String>,
    categories_included: Option<Vec<String>>,
    categories_excluded: Vec<String>,
    tags_any: Vec<String>,
    tags_all: Vec<String>,
    tags_none: Vec<String>,
    untagged: bool,
    parent: Option<FixtureParentSelector>,
    outgoing_links: Vec<i64>,
    creation_date: Option<FixtureDateFilter>,
    update_date: Option<FixtureDateFilter>,
    author: Option<FixtureAuthorFilter>,
    score: Vec<FixtureNumericFilter>,
    votes: Vec<FixtureNumericFilter>,
    name: Option<String>,
    slug: Option<String>,
    slugs: Vec<String>,
    data_form_fields: Vec<FixtureDataFormFilter>,
    order_by: Option<String>,
    ascending: bool,
    offset: usize,
    limit: Option<usize>,
    reversed: bool,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum FixtureParentSelector {
    All,
    NoParent,
    SameParents,
    DifferentParents,
    ChildOf,
    HasParents { page_ids: Vec<i64> },
}

#[derive(Deserialize, Debug)]
struct FixtureDateFilter {
    timestamp: String,
    resolution: String,
    op: String,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum FixtureAuthorFilter {
    All,
    None,
    Any {
        #[serde(default)]
        user_ids: Vec<i64>,
        #[serde(default)]
        names: Vec<String>,
    },
    NotAny {
        #[serde(default)]
        user_ids: Vec<i64>,
        #[serde(default)]
        names: Vec<String>,
    },
}

#[derive(Deserialize, Debug)]
struct FixtureNumericFilter {
    op: String,
    value: f32,
}

#[derive(Deserialize, Debug)]
struct FixtureDataFormFilter {
    field: String,
    value: String,
    #[serde(default)]
    negated: bool,
}

fn parse_rfc3339(value: &str) -> OffsetDateTime {
    OffsetDateTime::parse(value, &Rfc3339)
        .unwrap_or_else(|err| panic!("invalid RFC3339 timestamp '{value}': {err}"))
}

fn parse_op(op: &str) -> ComparisonOperation {
    match op {
        ">" | "gt" => ComparisonOperation::GreaterThan,
        "<" | "lt" => ComparisonOperation::LessThan,
        ">=" | "gte" => ComparisonOperation::GreaterOrEqualThan,
        "<=" | "lte" => ComparisonOperation::LessOrEqualThan,
        "=" | "==" | "eq" => ComparisonOperation::Equal,
        "!=" | "ne" => ComparisonOperation::NotEqual,
        other => panic!("unknown comparison operator '{other}'"),
    }
}

fn parse_resolution(res: &str) -> DateTimeResolution {
    match res {
        "second" => DateTimeResolution::Second,
        "minute" => DateTimeResolution::Minute,
        "hour" => DateTimeResolution::Hour,
        "day" => DateTimeResolution::Day,
        "month" => DateTimeResolution::Month,
        "year" => DateTimeResolution::Year,
        other => panic!("unknown date resolution '{other}'"),
    }
}

fn compare_f32(actual: f32, op: ComparisonOperation, target: f32) -> bool {
    match op {
        ComparisonOperation::GreaterThan => actual > target,
        ComparisonOperation::LessThan => actual < target,
        ComparisonOperation::GreaterOrEqualThan => actual >= target,
        ComparisonOperation::LessOrEqualThan => actual <= target,
        ComparisonOperation::Equal => (actual - target).abs() < f32::EPSILON,
        ComparisonOperation::NotEqual => (actual - target).abs() >= f32::EPSILON,
    }
}

fn truncate_to_resolution(
    dt: OffsetDateTime,
    resolution: DateTimeResolution,
) -> (i32, u8, u8, u8, u8, u8) {
    match resolution {
        DateTimeResolution::Year => (dt.year(), 1, 1, 0, 0, 0),
        DateTimeResolution::Month => (dt.year(), dt.month() as u8, 1, 0, 0, 0),
        DateTimeResolution::Day => (dt.year(), dt.month() as u8, dt.day(), 0, 0, 0),
        DateTimeResolution::Hour => {
            (dt.year(), dt.month() as u8, dt.day(), dt.hour(), 0, 0)
        }
        DateTimeResolution::Minute => (
            dt.year(),
            dt.month() as u8,
            dt.day(),
            dt.hour(),
            dt.minute(),
            0,
        ),
        DateTimeResolution::Second => (
            dt.year(),
            dt.month() as u8,
            dt.day(),
            dt.hour(),
            dt.minute(),
            dt.second(),
        ),
    }
}

fn matches_date_filter(actual: OffsetDateTime, filter: &FixtureDateFilter) -> bool {
    let res = parse_resolution(&filter.resolution);
    let op = parse_op(&filter.op);
    let lhs = truncate_to_resolution(actual, res);
    let rhs = truncate_to_resolution(parse_rfc3339(&filter.timestamp), res);
    match op {
        ComparisonOperation::GreaterThan => lhs > rhs,
        ComparisonOperation::LessThan => lhs < rhs,
        ComparisonOperation::GreaterOrEqualThan => lhs >= rhs,
        ComparisonOperation::LessOrEqualThan => lhs <= rhs,
        ComparisonOperation::Equal => lhs == rhs,
        ComparisonOperation::NotEqual => lhs != rhs,
    }
}

fn matches_name_wildcard(slug: &str, pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return slug.starts_with(prefix);
    }
    if let Some(suffix) = pattern.strip_prefix('*') {
        return slug.ends_with(suffix);
    }
    slug == pattern
}

fn evaluate_fixture_case(
    fixture: &PageQueryFixtureFile,
    case: &FixtureCase,
) -> SelectedPages {
    let current_page_id = case.current_page_id.or(fixture.current_page_id);
    let current_parents: HashSet<i64> = current_page_id
        .and_then(|id| fixture.pages.iter().find(|p| p.page_id == id))
        .map(|p| p.parents.iter().copied().collect())
        .unwrap_or_default();

    let q = &case.query;
    let mut matched: Vec<&FixturePage> = fixture
        .pages
        .iter()
        .filter(|page| {
            // PageTypeSelector
            if let Some(page_type) = q.page_type.as_deref() {
                match page_type {
                    "all" => {}
                    "normal" if page.hidden => return false,
                    "hidden" if !page.hidden => return false,
                    "normal" | "hidden" => {}
                    other => panic!("unknown page_type '{other}'"),
                }
            }

            // CategoriesSelector
            if let Some(included) = &q.categories_included
                && !included.iter().any(|c| c == &page.category)
            {
                return false;
            }
            if q.categories_excluded.iter().any(|c| c == &page.category) {
                return false;
            }

            // TagCondition
            if q.untagged && !page.tags.is_empty() {
                return false;
            }
            if !q.tags_any.is_empty() && !q.tags_any.iter().any(|t| page.tags.contains(t))
            {
                return false;
            }
            if !q.tags_all.iter().all(|t| page.tags.contains(t)) {
                return false;
            }
            if q.tags_none.iter().any(|t| page.tags.contains(t)) {
                return false;
            }

            // PageParentSelector
            if let Some(parent_sel) = &q.parent {
                let page_parents: HashSet<i64> = page.parents.iter().copied().collect();
                match parent_sel {
                    FixtureParentSelector::All => {}
                    FixtureParentSelector::NoParent => {
                        if !page.parents.is_empty() {
                            return false;
                        }
                    }
                    FixtureParentSelector::SameParents => {
                        if page_parents != current_parents {
                            return false;
                        }
                    }
                    FixtureParentSelector::DifferentParents => {
                        if page_parents == current_parents {
                            return false;
                        }
                    }
                    FixtureParentSelector::ChildOf => {
                        let Some(cur_id) = current_page_id else {
                            return false;
                        };
                        if !page_parents.contains(&cur_id) {
                            return false;
                        }
                    }
                    FixtureParentSelector::HasParents { page_ids } => {
                        if !page_ids.iter().all(|id| page_parents.contains(id)) {
                            return false;
                        }
                    }
                }
            }

            // Outgoing links
            if !q
                .outgoing_links
                .iter()
                .all(|link_id| page.outgoing_links.contains(link_id))
            {
                return false;
            }

            // Dates
            if let Some(date_filter) = &q.creation_date
                && !matches_date_filter(parse_rfc3339(&page.created_at), date_filter)
            {
                return false;
            }
            if let Some(date_filter) = &q.update_date {
                let Some(updated_at) = page.updated_at.as_deref() else {
                    return false;
                };
                if !matches_date_filter(parse_rfc3339(updated_at), date_filter) {
                    return false;
                }
            }

            // AuthorSelector
            if let Some(author_filter) = &q.author {
                let page_author_norm = page
                    .author_name
                    .as_deref()
                    .map(normalize_wikidot_author_name);
                match author_filter {
                    FixtureAuthorFilter::All => {}
                    FixtureAuthorFilter::None => {
                        if page.created_by.is_some() || page.author_name.is_some() {
                            return false;
                        }
                    }
                    FixtureAuthorFilter::Any { user_ids, names } => {
                        let id_match =
                            page.created_by.is_some_and(|id| user_ids.contains(&id));
                        let name_match =
                            page_author_norm.as_deref().is_some_and(|norm| {
                                names
                                    .iter()
                                    .any(|n| normalize_wikidot_author_name(n) == norm)
                            });
                        if !(id_match || name_match) {
                            return false;
                        }
                    }
                    FixtureAuthorFilter::NotAny { user_ids, names } => {
                        let id_match =
                            page.created_by.is_some_and(|id| user_ids.contains(&id));
                        let name_match =
                            page_author_norm.as_deref().is_some_and(|norm| {
                                names
                                    .iter()
                                    .any(|n| normalize_wikidot_author_name(n) == norm)
                            });
                        if id_match || name_match {
                            return false;
                        }
                    }
                }
            }

            // Score & Votes
            for score_filter in &q.score {
                if !compare_f32(
                    page.score,
                    parse_op(&score_filter.op),
                    score_filter.value,
                ) {
                    return false;
                }
            }
            for vote_filter in &q.votes {
                if !compare_f32(
                    page.votes as f32,
                    parse_op(&vote_filter.op),
                    vote_filter.value,
                ) {
                    return false;
                }
            }

            // Name / Slug / Slugs
            if let Some(name) = &q.name
                && !matches_name_wildcard(&page.slug, name)
            {
                return false;
            }
            if let Some(slug) = &q.slug
                && &page.slug != slug
            {
                return false;
            }
            if !q.slugs.is_empty() && !q.slugs.contains(&page.slug) {
                return false;
            }

            // DataFormSelector
            if !q.data_form_fields.is_empty() {
                let values = parse_static_wikidot_data_form_values(&page.wikitext);
                let selectors: Vec<DataFormSelector<'_>> = q
                    .data_form_fields
                    .iter()
                    .map(|f| DataFormSelector {
                        field: Cow::Borrowed(f.field.as_str()),
                        value: Cow::Borrowed(f.value.as_str()),
                        negated: f.negated,
                    })
                    .collect();
                if !static_wikidot_data_form_matches(&values, &selectors) {
                    return false;
                }
            }

            true
        })
        .collect();

    // Ordering
    let order_by = q.order_by.as_deref().unwrap_or("created_at");
    let ascending = q.ascending;
    matched.sort_by(|left, right| {
        let ord = match order_by {
            "slug" | "page_slug" => left.slug.cmp(&right.slug),
            "full_slug" => {
                let lf = format!("{}:{}", left.category, left.slug);
                let rf = format!("{}:{}", right.category, right.slug);
                lf.cmp(&rf)
            }
            "title" => left.title.to_lowercase().cmp(&right.title.to_lowercase()),
            "created_at" => {
                parse_rfc3339(&left.created_at).cmp(&parse_rfc3339(&right.created_at))
            }
            "updated_at" => left
                .updated_at
                .as_deref()
                .map(parse_rfc3339)
                .cmp(&right.updated_at.as_deref().map(parse_rfc3339)),
            "score" => left
                .score
                .partial_cmp(&right.score)
                .unwrap_or(Ordering::Equal),
            "votes" => left.votes.cmp(&right.votes),
            "revisions" => left.revisions.len().cmp(&right.revisions.len()),
            field if field.starts_with("form:") => {
                let key = &field["form:".len()..];
                let lv = parse_static_wikidot_data_form_values(&left.wikitext)
                    .get(key)
                    .cloned();
                let rv = parse_static_wikidot_data_form_values(&right.wikitext)
                    .get(key)
                    .cloned();
                lv.cmp(&rv)
            }
            other => panic!("unknown order_by '{other}'"),
        };
        let directed = if ascending { ord } else { ord.reverse() };
        directed.then_with(|| left.page_id.cmp(&right.page_id))
    });

    if q.reversed {
        matched.reverse();
    }
    if q.offset > 0 {
        matched = matched.into_iter().skip(q.offset).collect();
    }
    if let Some(limit) = q.limit {
        matched.truncate(limit);
    }

    let mut category_slugs = BTreeMap::new();
    let found_rows: Vec<FoundPageRow> = matched
        .into_iter()
        .map(|page| {
            category_slugs.insert(page.page_category_id, page.category.clone());
            FoundPageRow {
                page_id: page.page_id,
                site_id: page.site_id,
                title: Some(page.title.clone()),
                alt_title: page.alt_title.clone(),
                slug: Some(page.slug.clone()),
                page_category_id: Some(page.page_category_id),
                page_revision_id: page.revisions.last().map(|r| r.revision_id),
                tags: Some(page.tags.clone()),
                preview: page.preview.clone(),
                override_title: None,
                override_description: None,
                created_at: Some(parse_rfc3339(&page.created_at)),
                created_by: page.created_by,
                updated_at: page.updated_at.as_deref().map(parse_rfc3339),
                updated_by: page.updated_by,
                score: Some(page.score),
                revision_count: Some(page.revisions.len() as u64),
            }
        })
        .collect();

    PageQueryService::select_from_found(
        &FoundPages { pages: found_rows },
        &case.select,
        &category_slugs,
    )
}

#[test]
fn run_page_query_fixture_suite() {
    let fixture_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test/page_query");
    let mut files: Vec<PathBuf> = fs::read_dir(&fixture_dir)
        .unwrap_or_else(|err| {
            panic!(
                "failed to read fixture directory {}: {err}",
                fixture_dir.display()
            )
        })
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension().and_then(|e| e.to_str()) == Some("json")).then_some(path)
        })
        .collect();
    files.sort();
    assert!(
        !files.is_empty(),
        "expected at least one fixture file in {}",
        fixture_dir.display()
    );

    let mut total_cases = 0usize;
    for path in files {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
        let fixture: PageQueryFixtureFile = serde_json::from_str(&raw)
            .unwrap_or_else(|err| panic!("invalid JSON in {}: {err}", path.display()));
        assert!(
            !fixture.description.trim().is_empty(),
            "fixture {} must have a description",
            path.display()
        );
        assert!(
            !fixture.cases.is_empty(),
            "fixture {} must define at least one case",
            path.display()
        );

        for case in &fixture.cases {
            total_cases += 1;
            let actual = evaluate_fixture_case(&fixture, case);
            let actual_json = serde_json::to_value(&actual)
                .expect("SelectedPages must serialize to JSON");
            assert_eq!(
                actual_json,
                case.expected,
                "fixture {} case '{}' mismatch",
                path.display(),
                case.name
            );
        }
    }

    assert!(
        total_cases >= 15,
        "expected comprehensive PageQuery fixture coverage, found {total_cases}"
    );
}

#[test]
fn selected_fields_serialization_and_projection_omits_unselected_fields() {
    let fields = SelectedFields {
        title: true,
        slug: true,
        category: true,
        score: true,
        ..SelectedFields::default()
    };
    let serialized = serde_json::to_string(&fields).expect("SelectedFields serializes");
    let round_tripped: SelectedFields =
        serde_json::from_str(&serialized).expect("SelectedFields deserializes");
    assert_eq!(round_tripped, fields);

    let found_fields = fields.to_found_page_fields();
    assert!(found_fields.title);
    assert!(found_fields.slug);
    assert!(found_fields.page_category_id);
    assert!(found_fields.score);
    assert!(!found_fields.tags);
    assert!(!found_fields.preview);

    let found = FoundPages {
        pages: vec![FoundPageRow {
            page_id: 42,
            site_id: 7,
            title: Some("Sample Page".to_owned()),
            alt_title: Some("Alt".to_owned()),
            slug: Some("sample-page".to_owned()),
            page_category_id: Some(3),
            page_revision_id: Some(99),
            tags: Some(vec!["scp".to_owned()]),
            preview: Some("Preview".to_owned()),
            override_title: None,
            override_description: None,
            created_at: Some(parse_rfc3339("2025-01-01T00:00:00Z")),
            created_by: Some(10),
            updated_at: None,
            updated_by: None,
            score: Some(12.0),
            revision_count: Some(4),
        }],
    };
    let categories = BTreeMap::from([(3_i64, "tale".to_owned())]);
    let selected = PageQueryService::select_from_found(&found, &fields, &categories);
    let value = serde_json::to_value(&selected).expect("SelectedPages serializes");
    let obj = value["pages"][0].as_object().expect("page object");
    assert_eq!(obj.get("page_id").and_then(Value::as_i64), Some(42));
    assert_eq!(
        obj.get("title").and_then(Value::as_str),
        Some("Sample Page")
    );
    assert_eq!(obj.get("slug").and_then(Value::as_str), Some("sample-page"));
    assert_eq!(obj.get("category").and_then(Value::as_str), Some("tale"));
    assert_eq!(obj.get("score").and_then(Value::as_f64), Some(12.0));
    assert!(!obj.contains_key("tags"));
    assert!(!obj.contains_key("alt_title"));
    assert!(!obj.contains_key("preview"));
    assert!(!obj.contains_key("revision_count"));
}
