/*
 * services/wikigrep/service.rs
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
    MAX_PATTERN_BYTES, WikigrepLineMatch, WikigrepOutput, WikigrepPageResult,
    WikigrepPatternMode, WikigrepQuery,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use crate::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use regex::{Regex, RegexBuilder};
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value};
use std::collections::BTreeMap;

const REGEX_SIZE_LIMIT: usize = 1 << 20;
const REGEX_DFA_SIZE_LIMIT: usize = 1 << 20;

#[derive(Debug)]
pub struct WikigrepService;

#[derive(Debug)]
pub struct WikigrepMatcher {
    regex: Regex,
}

impl WikigrepMatcher {
    pub fn find_all<'a>(&self, line: &'a str) -> Vec<(usize, &'a str)> {
        self.regex
            .find_iter(line)
            .map(|mat| (mat.start(), mat.as_str()))
            .collect()
    }
}

pub fn compile_wikigrep_matcher(
    pattern: &str,
    mode: WikigrepPatternMode,
    case_sensitive: bool,
) -> Result<WikigrepMatcher> {
    if pattern.is_empty() {
        return Err(Error::new(
            "wikigrep pattern must not be empty",
            ErrorType::BadRequest,
        )
        .into());
    }
    if pattern.len() > MAX_PATTERN_BYTES {
        return Err(Error::new(
            format!(
                "wikigrep pattern exceeds maximum length of {MAX_PATTERN_BYTES} bytes"
            ),
            ErrorType::BadRequest,
        )
        .into());
    }

    let raw_regex = match mode {
        WikigrepPatternMode::Literal => regex::escape(pattern),
        WikigrepPatternMode::Regex => pattern.to_owned(),
    };

    let regex = RegexBuilder::new(&raw_regex)
        .case_insensitive(!case_sensitive)
        .size_limit(REGEX_SIZE_LIMIT)
        .dfa_size_limit(REGEX_DFA_SIZE_LIMIT)
        .build()
        .map_err(|err| {
            Error::new(
                format!("invalid wikigrep pattern: {err}"),
                ErrorType::BadRequest,
            )
        })?;

    Ok(WikigrepMatcher { regex })
}

pub fn grep_page_source(
    source: &str,
    matcher: &WikigrepMatcher,
    context_lines: usize,
    max_matches: usize,
) -> (Vec<WikigrepLineMatch>, usize, bool) {
    let lines: Vec<&str> = source.lines().collect();
    let mut matches = Vec::new();
    let mut total_matches = 0usize;
    let mut truncated = false;

    for (idx, line) in lines.iter().enumerate() {
        for (byte_start, matched_str) in matcher.find_all(line) {
            total_matches += 1;
            if matches.len() >= max_matches {
                truncated = true;
                continue;
            }
            let column = line[..byte_start].chars().count() + 1;
            let match_len = matched_str.chars().count();
            let before_start = idx.saturating_sub(context_lines);
            let before_context = lines[before_start..idx]
                .iter()
                .map(|ctx_line| (*ctx_line).to_owned())
                .collect();
            let after_end = (idx + 1 + context_lines).min(lines.len());
            let after_context = lines[(idx + 1)..after_end]
                .iter()
                .map(|ctx_line| (*ctx_line).to_owned())
                .collect();

            matches.push(WikigrepLineMatch {
                line_number: idx + 1,
                column,
                match_len,
                line: (*line).to_owned(),
                matched_text: matched_str.to_owned(),
                before_context,
                after_context,
            });
        }
    }

    (matches, total_matches, truncated)
}

#[derive(Debug, FromQueryResult)]
struct PageSourceRow {
    page_id: i64,
    site_id: i64,
    page_category_id: i64,
    category: String,
    slug: String,
    title: String,
    revision_id: i64,
    wikitext: String,
}

fn push_value(values: &mut Vec<Value>, value: Value) -> String {
    values.push(value);
    format!("${}", values.len())
}

impl WikigrepService {
    pub async fn search(
        ctx: &ServiceContext<'_>,
        viewer_user_id: Option<i64>,
        query: WikigrepQuery,
    ) -> Result<WikigrepOutput> {
        let matcher =
            compile_wikigrep_matcher(&query.pattern, query.mode, query.case_sensitive)?;
        let max_pages = query.effective_max_pages();
        let max_matches_per_page = query.effective_max_matches_per_page();
        let context_lines = query.effective_context_lines();

        let mut values: Vec<Value> = Vec::new();
        let site_param = push_value(&mut values, Value::from(query.site_id));

        let mut sql = format!(
            "SELECT p.id AS page_id, p.site_id, p.page_category_id, \
                    pc.name AS category, p.slug, r.title, r.id AS revision_id, r.wikitext \
             FROM page p \
             JOIN page_category pc ON pc.id = p.page_category_id \
             JOIN LATERAL ( \
                 SELECT id, title, wikitext \
                 FROM page_revision \
                 WHERE page_id = p.id \
                 ORDER BY revision_number DESC, id DESC \
                 LIMIT 1 \
             ) r ON TRUE \
             WHERE p.site_id = {site_param} \
               AND p.deleted_at IS NULL"
        );

        if !query.include_hidden_categories {
            sql.push_str(" AND pc.name NOT LIKE '\\_%' ESCAPE '\\'");
        }

        let normalized_categories: Vec<String> = query
            .categories
            .iter()
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty())
            .collect();
        if !normalized_categories.is_empty() {
            let cat_param = push_value(&mut values, Value::from(normalized_categories));
            sql.push_str(&format!(" AND LOWER(pc.name) = ANY({cat_param})"));
        }

        let normalized_tags: Vec<String> = query
            .tags
            .iter()
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        if !normalized_tags.is_empty() {
            let tag_param = push_value(&mut values, Value::from(normalized_tags));
            sql.push_str(&format!(
                " AND EXISTS ( \
                     SELECT 1 FROM site_tag_relation str \
                     JOIN site_tag st ON st.id = str.site_tag_id \
                     WHERE str.page_id = p.id AND LOWER(st.name) = ANY({tag_param}) \
                 )"
            ));
        }

        sql.push_str(" ORDER BY p.slug ASC");

        let rows = PageSourceRow::find_by_statement(Statement::from_sql_and_values(
            ctx.transaction().get_database_backend(),
            sql,
            values,
        ))
        .all(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to query page sources for wikigrep",
                ErrorType::DatabaseQuery,
            )
        })?;

        let viewable_refs: Vec<ViewablePageRef> = rows
            .iter()
            .map(|row| ViewablePageRef {
                page_id: row.page_id,
                site_id: row.site_id,
                page_category_id: Some(row.page_category_id),
                slug: Some(row.slug.clone()),
            })
            .collect();

        let mut category_permissions = BTreeMap::new();
        let decisions = view_decisions_for_scanned_pages(
            ctx,
            viewer_user_id,
            &viewable_refs,
            &mut category_permissions,
        )
        .await?;

        let mut pages_scanned = 0usize;
        let mut pages_matched = 0usize;
        let mut total_matches = 0usize;
        let mut truncated = false;
        let mut results = Vec::new();

        for (row, allowed) in rows.into_iter().zip(decisions) {
            if !allowed {
                continue;
            }
            pages_scanned += 1;

            let (matches, match_count, truncated_matches) = grep_page_source(
                &row.wikitext,
                &matcher,
                context_lines,
                max_matches_per_page,
            );
            if match_count == 0 {
                continue;
            }

            pages_matched += 1;
            total_matches += match_count;
            if results.len() >= max_pages {
                truncated = true;
                continue;
            }

            results.push(WikigrepPageResult {
                page_id: row.page_id,
                slug: row.slug,
                category: row.category,
                title: row.title,
                revision_id: row.revision_id,
                match_count,
                truncated_matches,
                matches,
            });
        }

        Ok(WikigrepOutput {
            pattern: query.pattern,
            mode: query.mode,
            case_sensitive: query.case_sensitive,
            pages_scanned,
            pages_matched,
            total_matches,
            truncated,
            results,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_case_insensitive_matches_with_context() {
        let matcher =
            compile_wikigrep_matcher("[[include", WikigrepPatternMode::Literal, false)
                .expect("literal matcher should compile");

        let source = "line one\n[[INCLUDE :theme:black-highlighter]]\nline three\n[[include :component:rate]]\nline five";
        let (matches, count, truncated) = grep_page_source(source, &matcher, 1, 10);

        assert_eq!(count, 2);
        assert!(!truncated);
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].line_number, 2);
        assert_eq!(matches[0].column, 1);
        assert_eq!(matches[0].matched_text, "[[INCLUDE");
        assert_eq!(matches[0].before_context, vec!["line one"]);
        assert_eq!(matches[0].after_context, vec!["line three"]);
        assert_eq!(matches[1].line_number, 4);
    }

    #[test]
    fn regex_mode_respects_case_sensitivity_and_truncates() {
        let matcher =
            compile_wikigrep_matcher(r"SCP-\d{3,4}", WikigrepPatternMode::Regex, true)
                .expect("regex matcher should compile");

        let source = "scp-173 is lowercase\nSCP-173 and SCP-096 and SCP-682\n";
        let (matches, count, truncated) = grep_page_source(source, &matcher, 0, 2);

        assert_eq!(count, 3);
        assert!(truncated);
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].matched_text, "SCP-173");
        assert_eq!(matches[0].column, 1);
        assert_eq!(matches[1].matched_text, "SCP-096");
        assert_eq!(matches[1].column, 13);
    }

    #[test]
    fn rejects_empty_or_invalid_patterns() {
        assert!(
            compile_wikigrep_matcher("", WikigrepPatternMode::Literal, false).is_err()
        );
        assert!(
            compile_wikigrep_matcher("[unclosed", WikigrepPatternMode::Regex, false)
                .is_err()
        );
        let oversized = "a".repeat(MAX_PATTERN_BYTES + 1);
        assert!(
            compile_wikigrep_matcher(&oversized, WikigrepPatternMode::Literal, false)
                .is_err()
        );
    }

    #[test]
    fn query_clamps_limits() {
        let query = WikigrepQuery {
            site_id: 1,
            pattern: "foo".into(),
            mode: WikigrepPatternMode::Literal,
            case_sensitive: false,
            categories: vec![],
            tags: vec![],
            include_hidden_categories: false,
            context_lines: 99,
            max_pages: Some(9999),
            max_matches_per_page: Some(0),
        };
        assert_eq!(query.effective_context_lines(), 5);
        assert_eq!(query.effective_max_pages(), 500);
        assert_eq!(query.effective_max_matches_per_page(), 1);
    }
}
