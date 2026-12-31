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
use crate::models::page::{self, Entity as Page};
use crate::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use crate::services::{PermissionService, ServiceContext, TextService};
use regex::{Regex, RegexBuilder};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult, QueryFilter, Statement,
    Value,
};
use std::collections::{BTreeMap, HashSet};

const REGEX_SIZE_LIMIT: usize = 1 << 20;
const REGEX_DFA_SIZE_LIMIT: usize = 1 << 20;
const SOURCE_BATCH_SIZE: usize = 100;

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
    wikitext_hash: Vec<u8>,
    restricted: bool,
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
            "SELECT p.page_id, p.site_id, p.page_category_id, \
                    pc.slug AS category, p.slug, r.title, r.revision_id, r.wikitext_hash, \
                    (p.source_restricted OR p.visibility_policy NOT IN ('default', 'unlisted')) \
                        AS restricted \
             FROM page p \
             JOIN page_category pc ON pc.category_id = p.page_category_id \
             JOIN page_revision r ON r.revision_id = p.latest_revision_id \
             WHERE p.site_id = {site_param} \
               AND p.deleted_at IS NULL"
        );

        if !query.include_hidden_categories {
            sql.push_str(
                " AND (pc.slug = '_default' OR pc.slug NOT LIKE '\\_%' ESCAPE '\\')",
            );
        }

        let normalized_categories: Vec<String> = query
            .categories
            .iter()
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty())
            .collect();
        if !normalized_categories.is_empty() {
            let cat_param = push_value(&mut values, Value::from(normalized_categories));
            sql.push_str(&format!(" AND LOWER(pc.slug) = ANY({cat_param})"));
        }

        let normalized_tags: Vec<String> = query
            .tags
            .iter()
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        if !normalized_tags.is_empty() {
            let tag_param = push_value(&mut values, Value::from(normalized_tags));
            sql.push_str(&format!(" AND r.tags && {tag_param}::TEXT[]"));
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

        let restricted_ids: Vec<i64> = rows
            .iter()
            .zip(&decisions)
            .filter(|(row, allowed)| **allowed && row.restricted)
            .map(|(row, _)| row.page_id)
            .collect();
        let readable_ids =
            Self::readable_restricted_pages(ctx, viewer_user_id, restricted_ids).await?;
        let mut readable: Vec<PageSourceRow> = rows
            .into_iter()
            .zip(decisions)
            .filter(|(row, allowed)| {
                *allowed && (!row.restricted || readable_ids.contains(&row.page_id))
            })
            .map(|(row, _)| row)
            .collect();

        let pages_scanned = readable.len();
        let mut pages_matched = 0usize;
        let mut total_matches = 0usize;
        let mut truncated = false;
        let mut results = Vec::new();

        while !readable.is_empty() {
            let batch: Vec<PageSourceRow> = readable
                .drain(..readable.len().min(SOURCE_BATCH_SIZE))
                .collect();
            let sources = TextService::get_all(
                ctx,
                batch.iter().map(|row| row.wikitext_hash.as_slice()),
            )
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load page sources for wikigrep",
                    ErrorType::DatabaseQuery,
                )
            })?;

            for (row, source) in batch.into_iter().zip(sources) {
                let (matches, match_count, truncated_matches) = grep_page_source(
                    &source,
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

    async fn readable_restricted_pages(
        ctx: &ServiceContext<'_>,
        viewer_user_id: Option<i64>,
        page_ids: Vec<i64>,
    ) -> Result<HashSet<i64>> {
        let mut readable = HashSet::new();
        if page_ids.is_empty() {
            return Ok(readable);
        }

        let pages = Page::find()
            .filter(page::Column::PageId.is_in(page_ids))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load restricted pages for wikigrep",
                    ErrorType::DatabaseQuery,
                )
            })?;
        for page in pages {
            if PermissionService::check_user_can_view_page(ctx, viewer_user_id, &page)
                .await?
                && PermissionService::check_user_can_view_page_source(
                    ctx,
                    viewer_user_id,
                    &page,
                )
                .await?
            {
                readable.insert(page.page_id);
            }
        }
        Ok(readable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{site, text};
    use crate::runtime::ServerState;
    use crate::services::context::test_state::{sample_page, state_with_database};
    use crate::types::{
        AccessPolicy, Action, License, PageVisibilityPolicy, Permission, Resource,
    };
    use sea_orm::{
        DatabaseTransaction, DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow,
        TransactionTrait,
    };
    use time::OffsetDateTime;

    const SITE_ID: i64 = 1;

    fn row<const N: usize>(cells: [(&'static str, Value); N]) -> MockRow {
        BTreeMap::from(cells).into_mock_row()
    }

    async fn harness(db: MockDatabase) -> (ServerState, DatabaseTransaction) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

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

    fn query(max_pages: usize) -> WikigrepQuery {
        WikigrepQuery {
            site_id: SITE_ID,
            pattern: "statue".to_owned(),
            mode: WikigrepPatternMode::Literal,
            case_sensitive: false,
            categories: vec!["_default".to_owned()],
            tags: vec![" Euclid ".to_owned()],
            include_hidden_categories: false,
            context_lines: 0,
            max_pages: Some(max_pages),
            max_matches_per_page: None,
        }
    }

    fn admin_reader<'a>(
        state: &'a ServerState,
        transaction: &'a DatabaseTransaction,
    ) -> ServiceContext<'a> {
        let ctx = ServiceContext::new(state, transaction);
        ctx.cache_site_by_id(SITE_ID, &site_model());
        ctx.cache_user_permissions_without_page_roles(
            None,
            SITE_ID,
            &HashSet::from([Permission {
                resource_type: Resource::Site,
                resource_category: None,
                action: Action::Edit,
            }]),
        );
        ctx
    }

    fn source_row(page_id: i64, restricted: bool) -> MockRow {
        row([
            ("page_id", Value::from(page_id)),
            ("site_id", Value::from(SITE_ID)),
            ("page_category_id", Value::from(5i64)),
            ("category", Value::from("_default")),
            ("slug", Value::from("_admin")),
            ("title", Value::from("Admin")),
            ("revision_id", Value::from(page_id * 10)),
            ("wikitext_hash", Value::from(vec![page_id as u8; 16])),
            ("restricted", Value::from(restricted)),
        ])
    }

    fn source(page_id: i64, contents: &str) -> text::Model {
        text::Model {
            hash: vec![page_id as u8; 16],
            contents: contents.to_owned(),
        }
    }

    #[tokio::test]
    async fn sources_are_loaded_only_for_readable_pages() {
        let mut restricted = sample_page();
        restricted.page_id = 2;
        restricted.slug = "_admin".to_owned();
        restricted.source_restricted = true;
        let mut staff_only = restricted.clone();
        staff_only.page_id = 3;
        staff_only.visibility_policy = PageVisibilityPolicy::StaffOnly;
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[
                    source_row(1, false),
                    source_row(2, true),
                    source_row(3, true),
                    source_row(4, false),
                ]])
                .append_query_results([[site_model()]])
                .append_query_results([[restricted, staff_only]])
                .append_query_results([[site_model()], [site_model()], [site_model()]])
                .append_query_results([[
                    source(1, "no match"),
                    source(2, "a statue\nStatue"),
                    source(4, "statue"),
                ]]),
        )
        .await;
        let ctx = admin_reader(&state, &transaction);

        let output = WikigrepService::search(&ctx, None, query(1)).await.unwrap();
        assert_eq!(output.pages_scanned, 3);
        assert_eq!(output.pages_matched, 2);
        assert_eq!(output.total_matches, 3);
        assert!(output.truncated);
        assert_eq!(output.results.len(), 1);
        assert_eq!(output.results[0].page_id, 2);
        assert_eq!(output.results[0].match_count, 2);
    }

    #[tokio::test]
    async fn failed_loads_name_the_step() {
        let offline = || DbErr::Custom("offline".to_owned());
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[source_row(1, false)]])
                .append_query_results([[site_model()]])
                .append_query_errors([offline(), offline()]),
        )
        .await;
        let ctx = admin_reader(&state, &transaction);

        let sources = WikigrepService::search(&ctx, None, query(1))
            .await
            .unwrap_err();
        assert!(sources.to_string().contains("failed to load page sources"));
        let restricted = WikigrepService::readable_restricted_pages(&ctx, None, vec![2])
            .await
            .unwrap_err();
        assert!(
            restricted
                .to_string()
                .contains("failed to load restricted pages"),
        );
    }
}
