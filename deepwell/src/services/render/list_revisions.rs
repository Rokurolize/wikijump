/*
 * services/render/list_revisions.rs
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

use super::compat::CompatHtmlFragments;
use super::compat::text_fragments::CompatTextFragments;
use super::list_pages::substitution::{
    ListPagesContentGeometry, ListPagesSubstitutionArgs, ListPagesSubstitutionContext,
    WikidotUserDisplay, parse_list_pages_date_selector,
    parse_list_pages_numeric_argument, split_list_pages_tag_values,
    split_list_pages_values, substitute_list_pages_variables_inner,
};
use super::list_pages::template::LISTPAGES_VARIABLE_REGEX;
use super::list_pages::{
    ListPagesPagerRoute, list_pages_runtime_container_close,
    list_pages_runtime_container_open, list_pages_runtime_row_container_close,
    list_pages_runtime_row_container_open, push_list_pages_pager_target,
};
use super::literal_regions::LiteralRegionIndex;
use super::module_arguments::wikidot_module_arguments;
use super::service::{
    MAX_LISTPAGES_RENDER_LIMIT, escape_list_pages_html_attr, escape_list_pages_html_text,
};
use super::url_arguments::{UrlArguments, list_pages_page_argument_key};
use super::{ViewablePageRef, view_decisions_for_scanned_pages};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use crate::services::page_query::{
    ComparisonOperation, DateSelector, DateTimeResolution, FoundPageRow,
    normalize_wikidot_author_name, wikidot_author_name_sql,
};
use crate::services::render::ascii_search::contains_ignore_ascii_case;
use crate::utils::get_category_name;
use ftml::data::PageInfo;
use ftml::settings::WikitextSettings;
use regex::Regex;
use sea_orm::sea_query::ArrayType;
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use wikidot_normalize::normalize;

const LIST_REVISIONS_QUERY_BATCH: usize = 250;
const LIST_REVISIONS_MAX_RAW_SCAN: usize = 5_000;
const LIST_REVISIONS_SCAN_ERROR: &str = "ListRevisions query exceeded its bounded scan.";
const MAX_LIST_REVISIONS_MODULES_PER_RENDER: usize = 32;
const DEFAULT_LIST_REVISIONS_TEMPLATE: &str =
    "%%title_linked%% — revision %%revision_number%% by %%created_by%% at %%created_at%%";

static LIST_REVISIONS_OPEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)\[\[module[ \t]+ListRevisions\b(?P<head>(?:[^\]"'\r\n]+|"[^"\r\n]*"|'[^'\r\n]*')*)\]\]"#,
    )
    .expect("ListRevisions opening expression is valid")
});
static LIST_REVISIONS_CLOSE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[/module\]\]").expect("module closing expression is valid")
});
static LIST_REVISIONS_CUSTOM_VARIABLE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)%%(?P<name>comments|revision_id|revision_number|revision_type|changes|change_flags|current|page_id)%%",
    )
    .expect("ListRevisions variable expression is valid")
});
static LIST_REVISIONS_USER_VARIABLE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)%%(?P<name>user_linked|user)%%")
        .expect("ListRevisions user variable expression is valid")
});

#[derive(Clone, Debug)]
struct ListRevisionsArguments {
    current: bool,
    revision_types: Vec<String>,
    changes: Vec<String>,
    users: Vec<String>,
    date: Option<DateSelector>,
    exact_page: Option<String>,
    name_pattern: Option<String>,
    include_categories: Vec<String>,
    exclude_categories: Vec<String>,
    any_tags: Vec<String>,
    all_tags: Vec<String>,
    no_tags: Vec<String>,
    untagged: bool,
    reverse: bool,
    per_page: u64,
    limit: Option<u64>,
    offset: u64,
    url_attr_prefix: Option<String>,
    separate: bool,
    wrapper: bool,
    prepend_line: Option<String>,
    append_line: Option<String>,
}

#[derive(Clone, Copy, Debug)]
struct ListRevisionsCursor {
    created_at: time::OffsetDateTime,
    revision_id: i64,
}

#[derive(Debug, FromQueryResult)]
struct ListRevisionsRow {
    revision_id: i64,
    revision_type: String,
    created_at: time::OffsetDateTime,
    revision_number: i32,
    page_id: i64,
    site_id: i64,
    user_id: i64,
    changes: Vec<String>,
    comments: String,
    title: String,
    slug: String,
    tags: Vec<String>,
    preview: Option<String>,
    override_title: Option<String>,
    override_description: Option<String>,
    latest_revision_id: i64,
    page_category_id: i64,
    current_slug: String,
    wikidot_user_name: Option<String>,
    wikidot_user_slug: Option<String>,
    local_user_name: Option<String>,
    local_user_slug: Option<String>,
}

struct ListRevisionsQuery {
    sql: String,
    cursor_filter: String,
    values: Vec<Value>,
}

struct ListRevisionsInvocation<'a> {
    start: usize,
    end: usize,
    head: &'a str,
    body: Option<&'a str>,
    literal: bool,
}

fn normalized_slug(value: &str) -> String {
    let mut slug = value.trim().to_owned();
    normalize(&mut slug);
    slug
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "yes" | "true" | "1" => Some(true),
        "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

fn parse_list_revisions_arguments(
    head: &str,
    page_info: &PageInfo<'_>,
) -> Option<ListRevisionsArguments> {
    let mut arguments = ListRevisionsArguments {
        current: false,
        revision_types: Vec::new(),
        changes: Vec::new(),
        users: Vec::new(),
        date: None,
        exact_page: None,
        name_pattern: None,
        include_categories: Vec::new(),
        exclude_categories: Vec::new(),
        any_tags: Vec::new(),
        all_tags: Vec::new(),
        no_tags: Vec::new(),
        untagged: false,
        reverse: false,
        per_page: 20,
        limit: None,
        offset: 0,
        url_attr_prefix: None,
        separate: true,
        wrapper: true,
        prepend_line: None,
        append_line: None,
    };
    for argument in wikidot_module_arguments(head)? {
        if argument.op != "=" {
            return None;
        }
        let key = argument.key.to_ascii_lowercase();
        let value = argument.value.trim();
        match key.as_str() {
            "current" => arguments.current = parse_bool(value)?,
            "type" | "types" | "revision_type" => {
                arguments.revision_types = split_list_pages_values(value)
                    .into_iter()
                    .map(|value| value.to_ascii_lowercase())
                    .collect();
                if arguments.revision_types.is_empty()
                    || !arguments.revision_types.iter().all(|value| {
                        matches!(
                            value.as_str(),
                            "create"
                                | "regular"
                                | "rollback"
                                | "undo"
                                | "delete"
                                | "undelete"
                                | "move"
                        )
                    })
                {
                    return None;
                }
            }
            "change" | "changes" => {
                arguments.changes = split_list_pages_values(value)
                    .into_iter()
                    .map(|value| match value.to_ascii_lowercase().as_str() {
                        "source" => "wikitext".to_owned(),
                        "move" => "slug".to_owned(),
                        other => other.to_owned(),
                    })
                    .collect();
                if arguments.changes.is_empty()
                    || !arguments.changes.iter().all(|value| {
                        matches!(
                            value.as_str(),
                            "wikitext"
                                | "title"
                                | "alt_title"
                                | "slug"
                                | "tags"
                                | "parent"
                        )
                    })
                {
                    return None;
                }
            }
            "user" | "created_by" | "createdby" => {
                arguments.users = split_list_pages_values(value);
                if arguments.users.is_empty() {
                    return None;
                }
            }
            "date" | "created_at" => {
                arguments.date = Some(parse_list_pages_date_selector(value)?);
            }
            "page" | "fullname" => {
                let slug = if value == "." {
                    page_info_full_slug(page_info)
                } else {
                    normalized_slug(value)
                };
                if slug.is_empty() {
                    return None;
                }
                arguments.exact_page = Some(slug);
                arguments.name_pattern = None;
            }
            "name" => {
                if value == "." {
                    arguments.exact_page = Some(page_info_full_slug(page_info));
                    arguments.name_pattern = None;
                } else if let Some(prefix) = value.strip_suffix('*') {
                    let prefix = normalized_slug(prefix);
                    if prefix.is_empty() {
                        return None;
                    }
                    arguments.name_pattern = Some(prefix);
                    arguments.exact_page = None;
                } else {
                    let slug = normalized_slug(value);
                    if slug.is_empty() {
                        return None;
                    }
                    arguments.exact_page = Some(slug);
                    arguments.name_pattern = None;
                }
            }
            "category" | "categories" => {
                arguments.include_categories.clear();
                arguments.exclude_categories.clear();
                for token in split_list_pages_values(value) {
                    let (excluded, token) = match token.strip_prefix('-') {
                        Some(token) => (true, token),
                        None => (false, token.as_str()),
                    };
                    let category = if token == "." {
                        page_info
                            .category
                            .as_deref()
                            .unwrap_or("_default")
                            .to_owned()
                    } else {
                        token.trim_end_matches(':').to_ascii_lowercase()
                    };
                    if category.is_empty() {
                        return None;
                    }
                    if excluded {
                        arguments.exclude_categories.push(category);
                    } else if category != "*" {
                        arguments.include_categories.push(category);
                    }
                }
            }
            "tags" | "tag" => {
                arguments.any_tags.clear();
                arguments.all_tags.clear();
                arguments.no_tags.clear();
                arguments.untagged = false;
                let tags = split_list_pages_tag_values(value);
                if tags.is_empty()
                    || (tags.len() > 1 && tags.iter().any(|tag| tag == "_"))
                {
                    return None;
                }
                arguments.untagged = tags.len() == 1 && tags[0] == "_";
                for tag in tags {
                    if tag == "_" {
                        continue;
                    }
                    if let Some(tag) = tag.strip_prefix('-') {
                        arguments.no_tags.push(tag.to_owned());
                    } else if let Some(tag) = tag.strip_prefix('+') {
                        arguments.all_tags.push(tag.to_owned());
                    } else {
                        arguments.any_tags.push(tag);
                    }
                }
            }
            "reverse" => arguments.reverse = parse_bool(value)?,
            "perpage" | "per_page" => {
                arguments.per_page = parse_list_pages_numeric_argument(value)
                    .filter(|value| *value > 0)
                    .unwrap_or(20)
                    .min(MAX_LISTPAGES_RENDER_LIMIT);
            }
            "limit" => arguments.limit = parse_list_pages_numeric_argument(value),
            "offset" => {
                arguments.offset = parse_list_pages_numeric_argument(value).unwrap_or(0);
            }
            "urlattrprefix" => {
                arguments.url_attr_prefix = (!value.is_empty()).then(|| value.to_owned());
            }
            "separate" => arguments.separate = parse_bool(value)?,
            "wrapper" => arguments.wrapper = parse_bool(value)?,
            "prependline" | "prepend_line" => {
                arguments.prepend_line = Some(argument.value.to_owned());
            }
            "appendline" | "append_line" => {
                arguments.append_line = Some(argument.value.to_owned());
            }
            _ => return None,
        }
    }
    Some(arguments)
}

fn page_info_full_slug(page_info: &PageInfo<'_>) -> String {
    match page_info.category.as_deref() {
        Some(category) if !category.is_empty() => {
            format!("{}:{}", category, page_info.page)
        }
        _ => page_info.page.to_string(),
    }
}

fn string_array(values: Vec<String>) -> Value {
    Value::Array(
        ArrayType::String,
        Some(Box::new(
            values.into_iter().map(Value::from).collect::<Vec<_>>(),
        )),
    )
}

fn push_value(values: &mut Vec<Value>, next: &mut usize, value: Value) -> String {
    let placeholder = format!("${next}");
    *next += 1;
    values.push(value);
    placeholder
}

fn push_array_condition(
    column: &str,
    operator: &str,
    values_vec: Vec<String>,
    values: &mut Vec<Value>,
    next: &mut usize,
) -> String {
    let placeholder = push_value(values, next, string_array(values_vec));
    if operator == "= ANY" {
        format!("{column} = ANY({placeholder}::TEXT[])")
    } else {
        format!("{column} {operator} {placeholder}::TEXT[]")
    }
}

fn date_span_bounds(
    timestamp: time::OffsetDateTime,
    resolution: DateTimeResolution,
) -> (time::OffsetDateTime, Option<time::OffsetDateTime>) {
    let start = match resolution {
        DateTimeResolution::Second => timestamp.replace_nanosecond(0).unwrap(),
        DateTimeResolution::Minute => timestamp
            .replace_second(0)
            .unwrap()
            .replace_nanosecond(0)
            .unwrap(),
        DateTimeResolution::Hour => timestamp
            .replace_minute(0)
            .unwrap()
            .replace_second(0)
            .unwrap()
            .replace_nanosecond(0)
            .unwrap(),
        DateTimeResolution::Day => timestamp
            .date()
            .with_time(time::Time::MIDNIGHT)
            .assume_offset(timestamp.offset()),
        DateTimeResolution::Month => {
            time::Date::from_calendar_date(timestamp.year(), timestamp.month(), 1)
                .unwrap()
                .with_time(time::Time::MIDNIGHT)
                .assume_offset(timestamp.offset())
        }
        DateTimeResolution::Year => {
            time::Date::from_calendar_date(timestamp.year(), time::Month::January, 1)
                .unwrap()
                .with_time(time::Time::MIDNIGHT)
                .assume_offset(timestamp.offset())
        }
    };
    let end = match resolution {
        DateTimeResolution::Second => start.checked_add(time::Duration::SECOND),
        DateTimeResolution::Minute => start.checked_add(time::Duration::MINUTE),
        DateTimeResolution::Hour => start.checked_add(time::Duration::HOUR),
        DateTimeResolution::Day => start.checked_add(time::Duration::DAY),
        DateTimeResolution::Month => {
            let (year, month) = if start.month() == time::Month::December {
                (start.year().saturating_add(1), time::Month::January)
            } else {
                (start.year(), start.month().next())
            };
            time::Date::from_calendar_date(year, month, 1)
                .ok()
                .map(|date| {
                    date.with_time(time::Time::MIDNIGHT)
                        .assume_offset(start.offset())
                })
        }
        DateTimeResolution::Year => time::Date::from_calendar_date(
            start.year().saturating_add(1),
            time::Month::January,
            1,
        )
        .ok()
        .map(|date| {
            date.with_time(time::Time::MIDNIGHT)
                .assume_offset(start.offset())
        }),
    };
    (start, end)
}

fn push_date_condition(
    selector: DateSelector,
    values: &mut Vec<Value>,
    next: &mut usize,
) -> String {
    match selector {
        DateSelector::FromPresent { start } => {
            let placeholder = push_value(values, next, start.into());
            format!("pr.created_at >= {placeholder}")
        }
        DateSelector::Span {
            timestamp,
            resolution,
            comparison,
        } => {
            let (start, end) = date_span_bounds(timestamp, resolution);
            let start_placeholder = push_value(values, next, start.into());
            match (comparison, end) {
                (ComparisonOperation::GreaterThan, Some(end)) => {
                    let end_placeholder = push_value(values, next, end.into());
                    format!("pr.created_at >= {end_placeholder}")
                }
                (ComparisonOperation::GreaterThan, None) => "FALSE".to_owned(),
                (ComparisonOperation::LessThan, _) => {
                    format!("pr.created_at < {start_placeholder}")
                }
                (ComparisonOperation::GreaterOrEqualThan, _) => {
                    format!("pr.created_at >= {start_placeholder}")
                }
                (ComparisonOperation::LessOrEqualThan, Some(end)) => {
                    let end_placeholder = push_value(values, next, end.into());
                    format!("pr.created_at < {end_placeholder}")
                }
                (ComparisonOperation::LessOrEqualThan, None) => "TRUE".to_owned(),
                (ComparisonOperation::Equal, Some(end)) => {
                    let end_placeholder = push_value(values, next, end.into());
                    format!(
                        "pr.created_at >= {start_placeholder} AND pr.created_at < {end_placeholder}"
                    )
                }
                (ComparisonOperation::Equal, None) => {
                    format!("pr.created_at >= {start_placeholder}")
                }
                (ComparisonOperation::NotEqual, Some(end)) => {
                    let end_placeholder = push_value(values, next, end.into());
                    format!(
                        "(pr.created_at < {start_placeholder} OR pr.created_at >= {end_placeholder})"
                    )
                }
                (ComparisonOperation::NotEqual, None) => {
                    format!("pr.created_at < {start_placeholder}")
                }
            }
        }
    }
}

fn revision_category_sql() -> &'static str {
    "CASE WHEN position(':' in pr.slug) > 0 THEN split_part(pr.slug, ':', 1) ELSE '_default' END"
}

fn build_list_revisions_query(
    site_id: i64,
    viewer_user_id: Option<i64>,
    arguments: &ListRevisionsArguments,
    reverse: bool,
) -> ListRevisionsQuery {
    let mut values = vec![Value::from(site_id)];
    let mut next = 2usize;
    let mut filters = vec![
        "pr.site_id = $1".to_owned(),
        "p.deleted_at IS NULL".to_owned(),
        "cardinality(pr.hidden) = 0".to_owned(),
    ];
    if arguments.current {
        filters.push("pr.revision_id = p.latest_revision_id".to_owned());
    }
    if !arguments.revision_types.is_empty() {
        let condition = push_array_condition(
            "pr.revision_type",
            "= ANY",
            arguments.revision_types.clone(),
            &mut values,
            &mut next,
        );
        filters.push(format!("({condition})"));
    }
    if !arguments.changes.is_empty() {
        filters.push(push_array_condition(
            "pr.changes",
            "&&",
            arguments.changes.clone(),
            &mut values,
            &mut next,
        ));
    }
    if !arguments.users.is_empty() {
        let mut parts = Vec::new();
        let mut names = Vec::new();
        for user in &arguments.users {
            if user == "." {
                if let Some(user_id) = viewer_user_id {
                    let placeholder =
                        push_value(&mut values, &mut next, Value::from(user_id));
                    parts.push(format!("pr.user_id = {placeholder}"));
                }
            } else {
                let normalized = normalize_wikidot_author_name(user);
                if !normalized.is_empty() {
                    names.push(normalized);
                }
            }
        }
        if !names.is_empty() {
            let placeholder = push_value(&mut values, &mut next, string_array(names));
            let local_name = wikidot_author_name_sql("local_user.name");
            let local_slug = wikidot_author_name_sql("local_user.slug");
            let wikidot_name = wikidot_author_name_sql("wikidot_user.name");
            let wikidot_slug = wikidot_author_name_sql("wikidot_user.slug");
            parts.push(format!(
                "({local_name} = ANY({placeholder}::TEXT[]) OR {local_slug} = ANY({placeholder}::TEXT[]) OR {wikidot_name} = ANY({placeholder}::TEXT[]) OR {wikidot_slug} = ANY({placeholder}::TEXT[]))"
            ));
        }
        filters.push(if parts.is_empty() {
            "FALSE".to_owned()
        } else {
            format!("({})", parts.join(" OR "))
        });
    }
    if let Some(date) = arguments.date {
        filters.push(push_date_condition(date, &mut values, &mut next));
    }
    if let Some(slug) = &arguments.exact_page {
        let placeholder = push_value(&mut values, &mut next, slug.clone().into());
        filters.push(format!("pr.slug = {placeholder}"));
    }
    if let Some(prefix) = &arguments.name_pattern {
        let escaped = prefix
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let placeholder =
            push_value(&mut values, &mut next, format!("{escaped}%").into());
        filters.push(format!("pr.slug LIKE {placeholder} ESCAPE '\\'"));
    }
    if !arguments.include_categories.is_empty() {
        let categories = arguments
            .include_categories
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let condition = push_array_condition(
            revision_category_sql(),
            "= ANY",
            categories,
            &mut values,
            &mut next,
        );
        filters.push(format!("({condition})"));
    }
    if arguments
        .exclude_categories
        .iter()
        .any(|category| category == "*")
    {
        filters.push("FALSE".to_owned());
    } else if !arguments.exclude_categories.is_empty() {
        let categories = arguments
            .exclude_categories
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let placeholder = push_value(&mut values, &mut next, string_array(categories));
        filters.push(format!(
            "NOT ({}) = ANY({placeholder}::TEXT[])",
            revision_category_sql()
        ));
    }
    if arguments.untagged {
        filters.push("cardinality(pr.tags) = 0".to_owned());
    } else {
        if !arguments.any_tags.is_empty() {
            filters.push(push_array_condition(
                "pr.tags",
                "&&",
                arguments.any_tags.clone(),
                &mut values,
                &mut next,
            ));
        }
        if !arguments.all_tags.is_empty() {
            filters.push(push_array_condition(
                "pr.tags",
                "@>",
                arguments.all_tags.clone(),
                &mut values,
                &mut next,
            ));
        }
        if !arguments.no_tags.is_empty() {
            let placeholder = push_value(
                &mut values,
                &mut next,
                string_array(arguments.no_tags.clone()),
            );
            filters.push(format!("NOT pr.tags && {placeholder}::TEXT[]"));
        }
    }

    let cursor_time_index = next;
    let cursor_id_index = next + 1;
    let direction = if reverse { "ASC" } else { "DESC" };
    let comparison = if reverse { ">" } else { "<" };
    filters.push(format!(
        "(pr.created_at, pr.revision_id) {comparison} (${cursor_time_index}::TIMESTAMPTZ, ${cursor_id_index}::BIGINT)"
    ));
    let cursor_filter_index = filters.len() - 1;
    let base_filters = filters[..cursor_filter_index].join(" AND ");
    let cursor_filter = filters[cursor_filter_index].clone();
    let sql = format!(
        "SELECT pr.revision_id, pr.revision_type, pr.created_at, pr.revision_number, \
                pr.page_id, pr.site_id, pr.user_id, pr.changes, pr.comments, pr.title, \
                pr.slug, pr.tags, pr.preview, pr.override_title, pr.override_description, \
                p.latest_revision_id, p.page_category_id, \
                p.slug AS current_slug, wikidot_user.name AS wikidot_user_name, \
                wikidot_user.slug AS wikidot_user_slug, local_user.name AS local_user_name, \
                local_user.slug AS local_user_slug \
         FROM page_revision pr \
         JOIN page p ON p.page_id = pr.page_id AND p.site_id = pr.site_id \
         LEFT JOIN wikidot_user wikidot_user \
           ON wikidot_user.user_id = pr.user_id AND wikidot_user.is_deleted = FALSE \
         LEFT JOIN \"user\" local_user \
           ON local_user.user_id = pr.user_id AND local_user.deleted_at IS NULL \
         WHERE {base_filters} AND %CURSOR% \
         ORDER BY pr.created_at {direction}, pr.revision_id {direction} \
         LIMIT %BATCH%",
    );
    let sql = sql.replace("%CURSOR%", "%CURSOR_CONDITION%");
    ListRevisionsQuery {
        sql,
        cursor_filter,
        values,
    }
}

async fn scan_list_revisions(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    viewer_user_id: Option<i64>,
    arguments: &ListRevisionsArguments,
    target_rows: usize,
) -> Result<(Vec<ListRevisionsRow>, bool)> {
    let make_error = || {
        Error::new(
            format!("failed to scan ListRevisions rows for site ID {site_id}"),
            ErrorType::Render,
        )
    };
    let query =
        build_list_revisions_query(site_id, viewer_user_id, arguments, arguments.reverse);
    let txn = ctx.transaction();
    let mut category_permissions = BTreeMap::new();
    let mut visible = Vec::new();
    let mut cursor: Option<ListRevisionsCursor> = None;
    let mut raw_scanned = 0usize;
    let mut naturally_exhausted = false;

    while visible.len() < target_rows && raw_scanned < LIST_REVISIONS_MAX_RAW_SCAN {
        let batch_size =
            LIST_REVISIONS_QUERY_BATCH.min(LIST_REVISIONS_MAX_RAW_SCAN - raw_scanned);
        if batch_size == 0 {
            break;
        }
        let mut values = query.values.clone();
        if let Some(cursor) = cursor {
            values.push(cursor.created_at.into());
            values.push(cursor.revision_id.into());
        }
        let cursor_condition = if cursor.is_some() {
            query.cursor_filter.as_str()
        } else {
            "TRUE"
        };
        let sql = query
            .sql
            .replace("%CURSOR_CONDITION%", cursor_condition)
            .replace("%BATCH%", &batch_size.to_string());
        let rows = ListRevisionsRow::find_by_statement(Statement::from_sql_and_values(
            txn.get_database_backend(),
            sql,
            values,
        ))
        .all(txn)
        .await
        .or_raise(make_error)?;
        let row_count = rows.len();
        if row_count == 0 {
            naturally_exhausted = true;
            break;
        }
        cursor = rows.last().map(|row| ListRevisionsCursor {
            created_at: row.created_at,
            revision_id: row.revision_id,
        });
        raw_scanned = raw_scanned.saturating_add(row_count);
        let page_refs = rows
            .iter()
            .map(|row| ViewablePageRef {
                page_id: row.page_id,
                site_id: row.site_id,
                page_category_id: Some(row.page_category_id),
                slug: Some(row.current_slug.clone()),
            })
            .collect::<Vec<_>>();
        let viewable = view_decisions_for_scanned_pages(
            ctx,
            viewer_user_id,
            &page_refs,
            &mut category_permissions,
        )
        .await
        .or_raise(make_error)?;
        for (row, can_view) in rows.into_iter().zip(viewable) {
            if can_view {
                visible.push(row);
                if visible.len() == target_rows {
                    break;
                }
            }
        }
        if row_count < batch_size {
            naturally_exhausted = true;
            break;
        }
    }

    let saturated = visible.len() < target_rows
        && !naturally_exhausted
        && raw_scanned >= LIST_REVISIONS_MAX_RAW_SCAN;
    Ok((visible, saturated))
}

fn revision_change_flags(row: &ListRevisionsRow) -> String {
    if row.revision_type == "create" {
        return "N".to_owned();
    }
    let has_change = |name: &str| row.changes.iter().any(|change| change == name);
    let mut flags = String::new();
    if has_change("wikitext") {
        flags.push('S');
    }
    if has_change("title") || has_change("alt_title") {
        flags.push('T');
    }
    if has_change("slug") {
        flags.push('R');
    }
    if has_change("tags") {
        flags.push('A');
    }
    if has_change("parent") {
        flags.push('M');
    }
    flags
}

fn list_revisions_supports_variable(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "title"
            | "title_linked"
            | "name"
            | "slug"
            | "fullname"
            | "category"
            | "tags"
            | "comments"
            | "preview"
            | "created_by"
            | "createdby"
            | "created_by_linked"
            | "user"
            | "user_linked"
            | "created_at"
            | "revision_id"
            | "revision_number"
            | "revision_type"
            | "changes"
            | "change_flags"
            | "current"
            | "page_id"
            | "index"
    )
}

fn protect_unsupported_list_revisions_variables(template: &str) -> (String, Vec<String>) {
    let mut protected = String::with_capacity(template.len());
    let mut variables = Vec::new();
    let mut cursor = 0usize;
    for captures in LISTPAGES_VARIABLE_REGEX.captures_iter(template) {
        if list_revisions_supports_variable(&captures["name"]) {
            continue;
        }
        let matched = captures
            .get(0)
            .expect("a template variable capture always has a complete match");
        protected.push_str(&template[cursor..matched.start()]);
        protected.push_str("\u{e000}LISTREVISIONS");
        protected.push_str(&variables.len().to_string());
        protected.push('\u{e000}');
        variables.push(matched.as_str().to_owned());
        cursor = matched.end();
    }
    if variables.is_empty() {
        return (template.to_owned(), variables);
    }
    protected.push_str(&template[cursor..]);
    (protected, variables)
}

fn restore_unsupported_list_revisions_variables(
    template: String,
    variables: &[String],
) -> String {
    let mut restored = template;
    for (index, variable) in variables.iter().enumerate() {
        restored =
            restored.replace(&format!("\u{e000}LISTREVISIONS{index}\u{e000}"), variable);
    }
    restored
}

fn substitute_revision_variables(
    template: &str,
    row: &ListRevisionsRow,
    compat_text: &mut CompatTextFragments,
) -> String {
    let aliased = LIST_REVISIONS_USER_VARIABLE_REGEX
        .replace_all(template, |captures: &regex::Captures<'_>| {
            if captures["name"].eq_ignore_ascii_case("user_linked") {
                "%%created_by_linked%%"
            } else {
                "%%created_by%%"
            }
        })
        .into_owned();
    let mut output = String::with_capacity(aliased.len());
    let mut cursor = 0usize;
    for captures in LIST_REVISIONS_CUSTOM_VARIABLE_REGEX.captures_iter(&aliased) {
        let matched = captures
            .get(0)
            .expect("a ListRevisions variable capture always has a complete match");
        output.push_str(&aliased[cursor..matched.start()]);
        let replacement = match captures["name"].to_ascii_lowercase().as_str() {
            "comments" => compat_text.push_escaped_html_text(row.comments.trim()),
            "revision_id" => row.revision_id.to_string(),
            "revision_number" => row.revision_number.to_string(),
            "revision_type" => row.revision_type.clone(),
            "changes" => compat_text.push_escaped_html_text(&row.changes.join(" ")),
            "change_flags" => revision_change_flags(row),
            "current" => if row.revision_id == row.latest_revision_id {
                "yes"
            } else {
                "no"
            }
            .to_owned(),
            "page_id" => row.page_id.to_string(),
            _ => unreachable!(),
        };
        output.push_str(&replacement);
        cursor = matched.end();
    }
    output.push_str(&aliased[cursor..]);
    output
}

#[allow(clippy::too_many_arguments)]
fn render_list_revisions_row(
    template: &str,
    row: &ListRevisionsRow,
    index: usize,
    total: usize,
    arguments: &ListRevisionsArguments,
    page_info: &PageInfo<'_>,
    compat_html: &mut CompatHtmlFragments,
    compat_text: &mut CompatTextFragments,
) -> String {
    let (template, unsupported_variables) =
        protect_unsupported_list_revisions_variables(template);
    let template = substitute_revision_variables(&template, row, compat_text);
    let row_category = get_category_name(&row.slug).to_owned();
    let display_name = row
        .local_user_name
        .clone()
        .or_else(|| row.wikidot_user_name.clone())
        .or_else(|| row.wikidot_user_slug.clone())
        .unwrap_or_else(|| row.user_id.to_string());
    let display_slug = row
        .local_user_slug
        .clone()
        .or_else(|| row.wikidot_user_slug.clone());
    let mut user_displays = BTreeMap::new();
    user_displays.insert(
        row.user_id,
        WikidotUserDisplay {
            user_id: row.user_id,
            name: display_name,
            slug: display_slug,
            wikidot_profile: row.wikidot_user_name.is_some()
                || row.wikidot_user_slug.is_some(),
            avatar_data: None,
        },
    );
    let snapshot_displays = BTreeMap::new();
    let runtime_displays = BTreeMap::new();
    let data_form_values = BTreeMap::new();
    let page = FoundPageRow {
        page_id: row.page_id,
        site_id: row.site_id,
        title: Some(row.title.clone()),
        alt_title: None,
        slug: Some(row.slug.clone()),
        page_category_id: Some(row.page_category_id),
        page_revision_id: Some(row.revision_id),
        tags: Some(row.tags.clone()),
        preview: row.preview.clone(),
        override_title: row.override_title.clone(),
        override_description: row.override_description.clone(),
        created_at: Some(row.created_at),
        created_by: Some(row.user_id),
        updated_at: Some(row.created_at),
        updated_by: Some(row.user_id),
        score: None,
        revision_count: None,
    };
    let context = ListPagesSubstitutionContext {
        authored_limit: arguments.limit,
        page_preview: false,
        site: page_info.site.as_ref(),
        site_title: "",
        category: &row_category,
        tag_target: None,
        user_displays: &user_displays,
        snapshot_displays: &snapshot_displays,
        runtime_displays: &runtime_displays,
        page_wikitext: None,
        content_geometry: ListPagesContentGeometry {
            fullname_selection: false,
            exact_selection: false,
            category_selector_present: false,
            body_has_section_variable: false,
            body_has_non_content_variable: true,
        },
        page_block_content: None,
        page_rendered_content: None,
        page_rendered_summary: None,
        page_rendered_summary_is_block: false,
        default_summary_first_paragraph: false,
        fallback_link_titles: None,
        page_rendered_first_paragraph: None,
        page_compiled_body_html: None,
        page_stored_preview: row.preview.as_deref(),
        page_wikitext_scalar_count: None,
        page_parent_fullname: None,
        page_parent_display: None,
        page_child_count: None,
        page_revision_count: None,
        data_form_values: &data_form_values,
        data_form_definition: None,
        render_generated_html: true,
    };
    let substituted = substitute_list_pages_variables_inner(ListPagesSubstitutionArgs {
        template: &template,
        page: &page,
        index,
        total,
        context: &context,
        compat_html,
        compat_text,
        tracked_content_fragments: None,
        generated_slots: None,
        runtime_text_ranges: None,
        runtime_title_is_delayed: false,
        raw_content_bytes: None,
    });
    restore_unsupported_list_revisions_variables(substituted, &unsupported_variables)
}

fn collect_list_revisions_invocations<'a>(
    wikitext: &'a str,
) -> Vec<ListRevisionsInvocation<'a>> {
    let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(wikitext);
    let openings = LIST_REVISIONS_OPEN_REGEX
        .captures_iter(wikitext)
        .map(|captures| {
            let matched = captures
                .get(0)
                .expect("a ListRevisions capture always has a complete match");
            (
                matched.range(),
                captures.name("head").map_or("", |head| head.as_str()),
            )
        })
        .collect::<Vec<_>>();
    let mut invocations = Vec::new();
    let mut skip_until = 0usize;
    for (range, head) in openings {
        if range.start < skip_until {
            continue;
        }
        let close = LIST_REVISIONS_CLOSE_REGEX
            .find_iter(&wikitext[range.end..])
            .map(|close| range.end + close.start()..range.end + close.end())
            .next();
        let end = close.as_ref().map_or(range.end, |close| close.end);
        skip_until = end;
        invocations.push(ListRevisionsInvocation {
            start: range.start,
            end,
            head,
            body: close.map(|close| &wikitext[range.end..close.start]),
            literal: literal_regions.contains(range.start),
        });
    }
    invocations
}

fn push_list_revisions_pager(
    output: &mut String,
    page_info: &PageInfo<'_>,
    url: UrlArguments<'_>,
    url_attr_prefix: Option<&str>,
    current_page: u32,
    has_next: bool,
) {
    if current_page == 1 && !has_next {
        return;
    }
    let page_key = list_pages_page_argument_key(url_attr_prefix);
    output.push_str(r#"<div class="pager" data-lp-key=""#);
    output.push_str(&escape_list_pages_html_attr(&page_key));
    output.push_str(r#""><span class="pager-no">page "#);
    output.push_str(&current_page.to_string());
    output.push_str("</span>");
    if current_page > 1 {
        push_list_pages_pager_target(
            output,
            page_info,
            ListPagesPagerRoute::SavedPage,
            url,
            url_attr_prefix,
            (current_page - 1) as usize,
            "« previous",
        );
    }
    output.push_str(r#"<span class="current">"#);
    output.push_str(&current_page.to_string());
    output.push_str("</span>");
    if has_next {
        push_list_pages_pager_target(
            output,
            page_info,
            ListPagesPagerRoute::SavedPage,
            url,
            url_attr_prefix,
            current_page as usize + 1,
            "next »",
        );
    }
    output.push_str("</div>\n");
}

#[allow(clippy::too_many_arguments)]
async fn render_list_revisions_invocation(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    viewer_user_id: Option<i64>,
    page_info: &PageInfo<'_>,
    url: UrlArguments<'_>,
    invocation: &ListRevisionsInvocation<'_>,
    compat_html: &mut CompatHtmlFragments,
    compat_text: &mut CompatTextFragments,
) -> Result<Option<String>> {
    let Some(arguments) = parse_list_revisions_arguments(invocation.head, page_info)
    else {
        return Ok(None);
    };
    if invocation
        .body
        .is_some_and(|body| contains_ignore_ascii_case(body, "[[module listrevisions"))
    {
        return Ok(None);
    }
    let page = url
        .page_for_prefix(arguments.url_attr_prefix.as_deref())
        .unwrap_or(1)
        .max(1);
    let per_page = arguments.per_page.clamp(1, MAX_LISTPAGES_RENDER_LIMIT);
    let page_index = u64::from(page.saturating_sub(1));
    let selection_limit = arguments
        .limit
        .unwrap_or(LIST_REVISIONS_MAX_RAW_SCAN as u64)
        .min(LIST_REVISIONS_MAX_RAW_SCAN as u64);
    let window_end = page_index.saturating_mul(per_page).saturating_add(per_page);
    let scan_rows_after_offset = if window_end < selection_limit {
        selection_limit.min(window_end.saturating_add(1))
    } else {
        selection_limit.min(window_end)
    };
    let target = arguments
        .offset
        .saturating_add(scan_rows_after_offset)
        .min(LIST_REVISIONS_MAX_RAW_SCAN as u64) as usize;
    let (rows, saturated) =
        scan_list_revisions(ctx, site_id, viewer_user_id, &arguments, target).await?;
    if saturated {
        return Ok(Some(format!(
            r#"<div class="error-block">{}</div>"#,
            escape_list_pages_html_text(LIST_REVISIONS_SCAN_ERROR),
        )));
    }

    let offset = arguments.offset.min(usize::MAX as u64) as usize;
    let selection_limit_usize = selection_limit.min(usize::MAX as u64) as usize;
    let total_selected = rows.len().saturating_sub(offset).min(selection_limit_usize);
    let has_next = total_selected as u64 > window_end && selection_limit > window_end;
    let rows = rows
        .into_iter()
        .skip(offset)
        .take(selection_limit_usize)
        .skip((page_index as usize).saturating_mul(per_page as usize))
        .take(per_page as usize)
        .collect::<Vec<_>>();
    let template = invocation
        .body
        .map(str::trim)
        .filter(|body| !body.is_empty())
        .unwrap_or(DEFAULT_LIST_REVISIONS_TEMPLATE);
    let mut output = String::new();
    if arguments.wrapper {
        output.push_str(&list_pages_runtime_container_open(
            compat_html,
            "list-pages-box",
        ));
        output.push_str("\n\n");
    }
    if let Some(prepend) = arguments.prepend_line.as_deref() {
        output.push_str(prepend);
        output.push_str("\n\n");
    }
    for (row_index, row) in rows.iter().enumerate() {
        if arguments.separate {
            output.push_str(&list_pages_runtime_row_container_open(compat_html));
        }
        output.push_str(&render_list_revisions_row(
            template,
            row,
            row_index + 1,
            rows.len(),
            &arguments,
            page_info,
            compat_html,
            compat_text,
        ));
        if arguments.separate {
            output.push_str(&list_pages_runtime_row_container_close(compat_html));
        }
        output.push_str("\n\n");
    }
    if let Some(append) = arguments.append_line.as_deref() {
        output.push_str(append);
        output.push_str("\n\n");
    }
    let mut pager = String::new();
    push_list_revisions_pager(
        &mut pager,
        page_info,
        url,
        arguments.url_attr_prefix.as_deref(),
        page,
        has_next,
    );
    if !pager.is_empty() {
        output.push_str(&compat_html.push_block_html(pager));
    }
    if arguments.wrapper {
        output.push_str(&list_pages_runtime_container_close(compat_html));
    }
    Ok(Some(output))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn expand_list_revisions_modules(
    ctx: &ServiceContext<'_>,
    wikitext: String,
    settings: &WikitextSettings,
    current_site_id: Option<i64>,
    viewer_user_id: Option<i64>,
    view_independent_compiled: bool,
    page_info: &PageInfo<'_>,
    url: UrlArguments<'_>,
    compat_html: &mut CompatHtmlFragments,
    compat_text: &mut CompatTextFragments,
) -> Result<String> {
    if !settings.enable_page_syntax
        || view_independent_compiled
        || !LIST_REVISIONS_OPEN_REGEX.is_match(&wikitext)
    {
        return Ok(wikitext);
    }
    let Some(site_id) = current_site_id else {
        return Ok(wikitext);
    };
    let invocations = collect_list_revisions_invocations(&wikitext);
    if invocations.is_empty() {
        return Ok(wikitext);
    }
    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    let mut expanded = false;
    let mut expanded_count = 0usize;
    for invocation in invocations {
        if invocation.literal || expanded_count >= MAX_LIST_REVISIONS_MODULES_PER_RENDER {
            continue;
        }
        let Some(rendered) = render_list_revisions_invocation(
            ctx,
            site_id,
            viewer_user_id,
            page_info,
            url,
            &invocation,
            compat_html,
            compat_text,
        )
        .await?
        else {
            continue;
        };
        output.push_str(&wikitext[cursor..invocation.start]);
        output.push_str(&rendered);
        cursor = invocation.end;
        expanded = true;
        expanded_count += 1;
    }
    if !expanded {
        return Ok(wikitext);
    }
    output.push_str(&wikitext[cursor..]);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    fn dummy_page_info() -> PageInfo<'static> {
        PageInfo {
            page: Cow::Borrowed("sample"),
            category: None,
            site: Cow::Borrowed("example"),
            title: Cow::Borrowed("Sample"),
            alt_title: None,
            score: ftml::data::ScoreValue::Float(0.0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        }
    }

    #[test]
    fn parses_current_and_change_type_arguments() {
        let info = dummy_page_info();
        let parsed = parse_list_revisions_arguments(
            r#" current="yes" type="create regular" changes="source tags" perPage="10" offset="2" limit="5" reverse="true""#,
            &info,
        )
        .expect("valid ListRevisions arguments");

        assert!(parsed.current);
        assert_eq!(parsed.revision_types, vec!["create", "regular"]);
        assert_eq!(parsed.changes, vec!["wikitext", "tags"]);
        assert_eq!(parsed.per_page, 10);
        assert_eq!(parsed.offset, 2);
        assert_eq!(parsed.limit, Some(5));
        assert!(parsed.reverse);
    }

    #[test]
    fn rejects_invalid_revision_and_change_types() {
        let info = dummy_page_info();
        assert!(
            parse_list_revisions_arguments(r#" type="nonexistent""#, &info).is_none()
        );
        assert!(parse_list_revisions_arguments(r#" changes="unknown""#, &info).is_none());
    }

    #[test]
    fn renders_revision_rows_without_runtime_link_titles() {
        let info = dummy_page_info();
        let arguments = parse_list_revisions_arguments("", &info).unwrap();
        let row = ListRevisionsRow {
            revision_id: 1,
            revision_type: "edit".to_owned(),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            revision_number: 1,
            page_id: 2,
            site_id: 1,
            user_id: 3,
            changes: Vec::new(),
            comments: String::new(),
            title: "Page title".to_owned(),
            slug: "page".to_owned(),
            tags: Vec::new(),
            preview: None,
            override_title: None,
            override_description: None,
            latest_revision_id: 1,
            page_category_id: 1,
            current_slug: "page".to_owned(),
            wikidot_user_name: None,
            wikidot_user_slug: None,
            local_user_name: None,
            local_user_slug: None,
        };
        let mut compat_html = CompatHtmlFragments::new("");
        let mut compat_text = CompatTextFragments::new("");

        let rendered = render_list_revisions_row(
            "%%title%%",
            &row,
            0,
            1,
            &arguments,
            &info,
            &mut compat_html,
            &mut compat_text,
        );

        assert!(rendered.contains("Page title"), "{rendered}");
    }
}
