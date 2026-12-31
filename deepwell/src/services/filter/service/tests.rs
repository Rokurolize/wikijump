/*
 * services/filter/service/tests.rs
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

use super::*;
use crate::error::exn_any_error;
use crate::error::prelude::ExnError;
use crate::services::context::test_state::state_with_database;
use crate::services::user::test_support::Script;
use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait};
use time::OffsetDateTime;

const UNIQUE_INDEX: &str = "filter_active_scope_pattern_unique_idx";

fn stored(filter_id: i64, regex: &str) -> FilterModel {
    FilterModel {
        filter_id,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        site_id: Some(1),
        affects_user: true,
        affects_email: false,
        affects_page: true,
        affects_file: false,
        affects_forum: true,
        affects_message: false,
        match_kind: FilterMatchKind::Regex,
        severity: FilterSeverity::Block,
        public_reason: None,
        regex: str!(regex),
        description: str!("test filter"),
    }
}

fn deleted(filter_id: i64, regex: &str) -> FilterModel {
    FilterModel {
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..stored(filter_id, regex)
    }
}

fn spam_filter() -> CreateFilter {
    CreateFilter {
        affects_user: true,
        affects_email: false,
        affects_page: true,
        affects_file: false,
        affects_forum: true,
        affects_message: false,
        match_kind: FilterMatchKind::Regex,
        severity: FilterSeverity::Block,
        public_reason: Some(str!(" No spam ")),
        case_sensitive: false,
        regex: str!("spam"),
        description: str!("test filter"),
    }
}

fn no_changes() -> UpdateFilter {
    UpdateFilter {
        affects_user: Maybe::Unset,
        affects_email: Maybe::Unset,
        affects_page: Maybe::Unset,
        affects_file: Maybe::Unset,
        affects_forum: Maybe::Unset,
        affects_message: Maybe::Unset,
        match_kind: Maybe::Unset,
        severity: Maybe::Unset,
        public_reason: Maybe::Unset,
        case_sensitive: Maybe::Unset,
        regex: Maybe::Unset,
        description: Maybe::Unset,
    }
}

fn invalid(regex: &str) -> ErrorType {
    ErrorType::FilterRegexInvalid { regex: str!(regex) }
}

fn caused_by(error: &ExnError, expected: &ErrorType) -> bool {
    exn_any_error(error, |cause| cause.error_type == *expected)
}

/// The error of a call whose last statement fails after the given answers.
async fn failing_write(
    answers: Vec<Vec<FilterModel>>,
    failure: &str,
    call: impl AsyncFnOnce(&ServiceContext<'_>) -> Result<FilterModel>,
) -> ErrorType {
    let database = MockDatabase::new(DbBackend::Postgres)
        .append_query_results(answers)
        .append_query_errors([DbErr::Custom(str!(failure))])
        .into_connection();
    let state = state_with_database(database.clone()).await;
    let transaction = database.begin().await.unwrap();
    let ctx = ServiceContext::new(&state, &transaction);
    call(&ctx).await.unwrap_err().error_type.clone()
}

async fn create_spam_filter(ctx: &ServiceContext<'_>) -> Result<FilterModel> {
    FilterService::create(ctx, Some(1), spam_filter()).await
}

#[tokio::test]
async fn creation_stores_the_normalized_pattern_after_a_conflict_check_in_its_scope() {
    for (site_id, scope, stored_site) in [
        (Some(1), r#""filter"."site_id" = 1"#, "1"),
        (None, r#""filter"."site_id" IS NULL"#, "NULL"),
    ] {
        let (filter, sql) = Script::default()
            .no_rows()
            .rows([stored(3, "(?i)spam")])
            .run(async |ctx| FilterService::create(ctx, site_id, spam_filter()).await)
            .await;
        assert_eq!(filter.unwrap().filter_id, 3);
        for predicate in [
            scope,
            r#""filter"."match_kind" = 'regex'"#,
            r#""filter"."regex" = '(?i)spam'"#,
            r#""filter"."deleted_at" IS NULL"#,
        ] {
            assert!(sql[0].contains(predicate), "{predicate}");
        }
        assert!(!sql[0].contains(r#""filter"."filter_id" <>"#));
        let values = format!(
            "VALUES ({stored_site}, TRUE, FALSE, TRUE, FALSE, TRUE, FALSE, 'regex', 'block', 'No spam', '(?i)spam', 'test filter')",
        );
        assert!(sql[1].starts_with(r#"INSERT INTO "filter""#));
        assert!(sql[1].contains(&values), "{}", sql[1]);
    }
}

#[tokio::test]
async fn creating_an_existing_filter_is_refused_without_an_insert() {
    let (filter, sql) = Script::default()
        .rows([stored(3, "(?i)spam")])
        .run(create_spam_filter)
        .await;
    let error = filter.unwrap_err();
    assert_eq!(error.error_type, ErrorType::Filter);
    assert!(caused_by(&error, &ErrorType::FilterExists));
    assert!(sql[0].starts_with("SELECT"));
}

#[tokio::test]
async fn invalid_filters_are_refused_before_any_statement() {
    let empty = CreateFilter {
        regex: String::new(),
        ..spam_filter()
    };
    let unexplained_block = CreateFilter {
        match_kind: FilterMatchKind::Substring,
        public_reason: Some(str!("  ")),
        ..spam_filter()
    };
    for (input, expected) in
        [(empty, invalid("")), (unexplained_block, ErrorType::Filter)]
    {
        let (filter, _) = Script::default()
            .run(async |ctx| FilterService::create(ctx, None, input).await)
            .await;
        assert_eq!(filter.unwrap_err().error_type, expected);
    }
}

#[tokio::test]
async fn creation_reports_database_failures() {
    Script::default()
        .no_rows()
        .rows([stored(3, "(?i)spam")])
        .assert_failures_surface(ErrorType::Filter, create_spam_filter)
        .await;
}

#[tokio::test]
async fn an_empty_update_rewrites_only_the_rule_itself() {
    for regex in ["(?i)spam", "Spam"] {
        let (filter, sql) = Script::default()
            .rows([stored(3, regex)])
            .rows([stored(3, regex)])
            .run(async |ctx| FilterService::update(ctx, 3, no_changes()).await)
            .await;
        assert_eq!(filter.unwrap().regex, regex);
        assert!(sql[1].starts_with(r#"UPDATE "filter" SET "updated_at" = "#));
        assert!(sql[1].contains(&format!(r#""regex" = '{regex}'"#)));
        assert!(sql[1].contains(r#""match_kind" = 'regex'"#));
        assert!(sql[1].contains(r#""severity" = 'block'"#));
        assert!(sql[1].contains(r#""public_reason" = NULL"#));
        assert!(sql[1].contains(r#"WHERE "filter"."filter_id" = 3"#));
        for untouched in ["affects_user", "affects_message", "description"] {
            assert!(!sql[1].contains(&format!(r#""{untouched}" = "#)));
        }
    }
}

fn changed_everywhere() -> UpdateFilter {
    UpdateFilter {
        affects_user: Maybe::Set(false),
        affects_email: Maybe::Set(true),
        affects_page: Maybe::Set(false),
        affects_file: Maybe::Set(true),
        affects_forum: Maybe::Set(false),
        affects_message: Maybe::Set(true),
        match_kind: Maybe::Set(FilterMatchKind::Substring),
        severity: Maybe::Set(FilterSeverity::Flag),
        public_reason: Maybe::Set(Some(str!(" Windows only "))),
        case_sensitive: Maybe::Set(true),
        regex: Maybe::Set(str!("Apple")),
        description: Maybe::Set(str!("fruit")),
    }
}

fn updating() -> Script {
    Script::default()
        .rows([stored(3, "(?i)spam")])
        .no_rows()
        .rows([stored(3, "apple")])
}

async fn update(ctx: &ServiceContext<'_>) -> Result<FilterModel> {
    FilterService::update(ctx, 3, changed_everywhere()).await
}

#[tokio::test]
async fn an_update_stores_every_given_field_after_a_conflict_check() {
    let script = updating();
    let (filter, sql) = script.run(update).await;
    assert_eq!(filter.unwrap().regex, "apple");
    for predicate in [
        r#""filter"."site_id" = 1"#,
        r#""filter"."match_kind" = 'substring'"#,
        r#""filter"."regex" = 'apple'"#,
        r#""filter"."deleted_at" IS NULL"#,
        r#""filter"."filter_id" <> 3"#,
    ] {
        assert!(sql[1].contains(predicate), "{predicate}");
    }
    for assignment in [
        r#""affects_user" = FALSE"#,
        r#""affects_email" = TRUE"#,
        r#""affects_page" = FALSE"#,
        r#""affects_file" = TRUE"#,
        r#""affects_forum" = FALSE"#,
        r#""affects_message" = TRUE"#,
        r#""match_kind" = 'substring'"#,
        r#""severity" = 'flag'"#,
        r#""public_reason" = 'Windows only'"#,
        r#""regex" = 'apple'"#,
        r#""description" = 'fruit'"#,
    ] {
        assert!(sql[2].contains(assignment), "{assignment}");
    }
    script
        .assert_failures_surface(ErrorType::Filter, update)
        .await;
}

#[tokio::test]
async fn changing_only_case_sensitivity_rewrites_the_pattern_prefix() {
    for (current, case_sensitive, expected) in
        [("(?i)spam", true, "spam"), ("spam", false, "(?i)spam")]
    {
        let input = UpdateFilter {
            case_sensitive: Maybe::Set(case_sensitive),
            ..no_changes()
        };
        let (filter, sql) = Script::default()
            .rows([stored(3, current)])
            .no_rows()
            .rows([stored(3, expected)])
            .run(async |ctx| FilterService::update(ctx, 3, input).await)
            .await;
        filter.unwrap();
        let regex = format!(r#""regex" = '{expected}'"#);
        assert!(sql[1].contains(&regex), "{current}");
        assert!(sql[2].contains(&regex), "{current}");
    }
}

#[tokio::test]
async fn refused_updates_write_nothing() {
    let current = Script::default().rows([stored(3, "(?i)spam")]);
    let unexplained_block = UpdateFilter {
        match_kind: Maybe::Set(FilterMatchKind::Substring),
        ..no_changes()
    };
    let broken = UpdateFilter {
        regex: Maybe::Set(str!("(")),
        ..no_changes()
    };
    let unknown = Script::default().no_rows();
    let taken = current.clone().rows([stored(4, "apple")]);
    for (script, input, expected) in [
        (unknown, no_changes(), ErrorType::FilterNotFound),
        (current.clone(), unexplained_block, ErrorType::Filter),
        (current, broken, invalid("(?i)(")),
        (taken, changed_everywhere(), ErrorType::FilterExists),
    ] {
        let (filter, sql) = script
            .run(async |ctx| FilterService::update(ctx, 3, input).await)
            .await;
        assert!(caused_by(&filter.unwrap_err(), &expected), "{expected:?}");
        assert!(sql.iter().all(|sql| sql.starts_with("SELECT")));
    }
}

async fn delete(ctx: &ServiceContext<'_>) -> Result<FilterModel> {
    FilterService::delete(ctx, 3).await
}

#[tokio::test]
async fn deletion_marks_the_filter_and_keeps_its_row() {
    let script = Script::default()
        .rows([stored(3, "spam")])
        .rows([deleted(3, "spam")]);
    let (filter, sql) = script.run(delete).await;
    assert!(filter.unwrap().deleted_at.is_some());
    assert!(sql[1].starts_with(r#"UPDATE "filter" SET "deleted_at" = '"#));
    assert!(sql[1].contains(r#"WHERE "filter"."filter_id" = 3"#));
    script
        .assert_failures_surface(ErrorType::Filter, delete)
        .await;
}

#[tokio::test]
async fn missing_and_deleted_filters_cannot_be_deleted() {
    for (script, outermost) in [
        (Script::default().no_rows(), ErrorType::Filter),
        (
            Script::default().rows([deleted(3, "spam")]),
            ErrorType::FilterNotFound,
        ),
    ] {
        let (filter, sql) = script.run(delete).await;
        let error = filter.unwrap_err();
        assert_eq!(error.error_type, outermost);
        assert!(caused_by(&error, &ErrorType::FilterNotFound));
        assert!(sql[0].starts_with("SELECT"));
    }
}

async fn restore(ctx: &ServiceContext<'_>) -> Result<FilterModel> {
    FilterService::restore(ctx, 3).await
}

#[tokio::test]
async fn restoring_clears_the_deletion_after_a_conflict_check() {
    let script = Script::default()
        .rows([deleted(3, "spam")])
        .no_rows()
        .rows([stored(3, "spam")]);
    let (filter, sql) = script.run(restore).await;
    assert!(filter.unwrap().deleted_at.is_none());
    assert!(sql[1].contains(r#""filter"."regex" = 'spam'"#));
    assert!(sql[1].contains(r#""filter"."filter_id" <> 3"#));
    assert!(sql[2].starts_with(r#"UPDATE "filter" SET "deleted_at" = NULL"#));
    assert!(sql[2].contains(r#"WHERE "filter"."filter_id" = 3"#));
    script
        .assert_failures_surface(ErrorType::Filter, restore)
        .await;
}

#[tokio::test]
async fn missing_live_and_superseded_filters_cannot_be_restored() {
    let superseded = Script::default()
        .rows([deleted(3, "spam")])
        .rows([stored(4, "spam")]);
    for (script, expected) in [
        (Script::default().no_rows(), ErrorType::FilterNotFound),
        (
            Script::default().rows([stored(3, "spam")]),
            ErrorType::FilterNotDeleted,
        ),
        (superseded, ErrorType::FilterExists),
    ] {
        let (filter, sql) = script.run(restore).await;
        assert!(caused_by(&filter.unwrap_err(), &expected), "{expected:?}");
        assert!(sql.iter().all(|sql| sql.starts_with("SELECT")));
    }
}

#[tokio::test]
async fn losing_a_race_for_a_pattern_reads_as_an_existing_filter() {
    for (failure, expected) in [
        (UNIQUE_INDEX, ErrorType::FilterExists),
        ("filter_pkey", ErrorType::Filter),
    ] {
        let created = failing_write(vec![vec![]], failure, create_spam_filter).await;
        let current = vec![vec![stored(3, "(?i)spam")], vec![]];
        let updated = failing_write(current, failure, update).await;
        let removed = vec![vec![deleted(3, "spam")], vec![]];
        let restored = failing_write(removed, failure, restore).await;
        for outcome in [created, updated, restored] {
            assert_eq!(outcome, expected, "{failure}");
        }
    }
}

#[tokio::test]
async fn listing_failures_name_the_requested_scope() {
    for (class, filter_type, deleted, message) in [
        (
            FilterClass::Platform,
            None,
            Some(true),
            "failed to get all platform deleted filters on the platform",
        ),
        (
            FilterClass::Site(1),
            Some(FilterType::Page),
            Some(false),
            "failed to get all site extant filters of type Page on site ID 1",
        ),
        (
            FilterClass::PlatformAndSite(1),
            None,
            None,
            "failed to get all platform and site filters on the platform and on site ID 1",
        ),
    ] {
        let (filters, _) = Script::default()
            .no_rows()
            .failing_at(0)
            .run(async |ctx| {
                FilterService::get_all(ctx, class, filter_type, deleted).await
            })
            .await;
        let error = filters.unwrap_err();
        assert_eq!(error.error_type, ErrorType::Filter);
        assert_eq!(error.message, message);
    }
}

#[tokio::test]
async fn listings_select_by_scope_type_and_deletion() {
    let both = r#""filter"."site_id" IS NULL OR "filter"."site_id" = 1"#;
    for (class, filter_type, deleted, present, absent) in [
        (
            FilterClass::Platform,
            None,
            Some(true),
            vec![
                r#""filter"."site_id" IS NULL"#,
                r#""filter"."deleted_at" IS NOT NULL"#,
            ],
            vec![r#""filter"."site_id" ="#, " = TRUE"],
        ),
        (
            FilterClass::Site(1),
            Some(FilterType::Page),
            Some(false),
            vec![
                r#""filter"."site_id" = 1"#,
                r#""filter"."affects_page" = TRUE"#,
                r#""filter"."deleted_at" IS NULL"#,
            ],
            vec![r#""filter"."site_id" IS NULL"#],
        ),
        (
            FilterClass::PlatformAndSite(1),
            None,
            None,
            vec![both],
            vec![r#""filter"."deleted_at" IS"#, " = TRUE"],
        ),
    ] {
        let script = Script::default().rows([stored(3, "spam")]);
        let (all, all_sql) = script
            .run(async |ctx| {
                FilterService::get_all(ctx, class, filter_type, deleted).await
            })
            .await;
        assert_eq!(all.unwrap(), [stored(3, "spam")]);
        let (page, page_sql) = script
            .run(async |ctx| {
                FilterService::list_page(ctx, class, filter_type, deleted, None, 50).await
            })
            .await;
        assert_eq!(page.unwrap(), (vec![stored(3, "spam")], None));
        for sql in [&all_sql[0], &page_sql[0]] {
            assert!(present.iter().all(|part| sql.contains(part)), "{sql}");
            assert!(!absent.iter().any(|part| sql.contains(part)), "{sql}");
        }
    }
}

async fn page_after(
    ctx: &ServiceContext<'_>,
    cursor: Option<i64>,
) -> Result<(Vec<FilterModel>, Option<i64>)> {
    FilterService::list_page(ctx, FilterClass::Platform, None, None, cursor, 2).await
}

#[tokio::test]
async fn pages_continue_right_after_the_last_listed_filter() {
    for (cursor, found, listed, next_cursor) in [
        (None, vec![9, 8, 7], vec![9, 8], Some(8)),
        (Some(8), vec![7, 6], vec![7, 6], None),
        (Some(6), vec![], vec![], None),
    ] {
        let (page, sql) = Script::default()
            .rows(found.into_iter().map(|id| stored(id, "spam")))
            .run(async |ctx| page_after(ctx, cursor).await)
            .await;
        let (filters, next) = page.unwrap();
        let ids: Vec<i64> = filters.iter().map(|filter| filter.filter_id).collect();
        assert_eq!((ids, next), (listed, next_cursor));
        assert!(sql[0].ends_with(r#"ORDER BY "filter"."filter_id" DESC LIMIT 3"#));
        let after = cursor.map(|id| format!(r#""filter"."filter_id" < {id}"#));
        assert_eq!(
            sql[0].contains(r#""filter"."filter_id" <"#),
            after.is_some()
        );
        assert!(sql[0].contains(&after.unwrap_or_default()));
    }
    Script::default()
        .no_rows()
        .assert_failures_surface(ErrorType::Filter, async |ctx| {
            page_after(ctx, None).await
        })
        .await;
}

#[tokio::test]
async fn matchers_combine_regex_and_substring_filters() {
    let literal = FilterModel {
        match_kind: FilterMatchKind::Substring,
        ..stored(2, "apple")
    };
    let script = Script::default().rows([stored(5, "(?i)spam"), literal]);
    let (matcher, sql) = script.run(page_matcher).await;
    let matcher = matcher.unwrap();
    for (value, expected) in [
        ("SPAM", vec![5]),
        ("AppleSauce", vec![2]),
        ("spam and apples", vec![2, 5]),
        ("ham", vec![]),
    ] {
        let matched: Vec<i64> = matcher
            .matched_filters(value)
            .iter()
            .map(|filter| filter.filter_id)
            .collect();
        assert_eq!(matched, expected, "{value}");
    }
    assert!(sql[0].contains(r#""filter"."deleted_at" IS NULL"#));
    assert!(sql[0].contains(r#""filter"."affects_page" = TRUE"#));
    script
        .assert_failures_surface(ErrorType::Filter, page_matcher)
        .await;
}

async fn page_matcher(ctx: &ServiceContext<'_>) -> Result<FilterMatcher> {
    FilterService::get_matcher(ctx, FilterClass::Site(1), FilterType::Page).await
}

#[tokio::test]
async fn a_broken_stored_regex_fails_the_matcher_instead_of_passing_everything() {
    let (matcher, _) = Script::default()
        .rows([stored(3, "(")])
        .run(page_matcher)
        .await;
    let error = matcher.unwrap_err();
    assert_eq!(error.error_type, ErrorType::Filter);
    assert!(error.message.contains("invalid regular expression"));
}

#[test]
fn patterns_are_normalized_by_kind_and_case_sensitivity() {
    let longest = "a".repeat(FILTER_REGEX_MAX_BYTES);
    let longest = longest.as_str();
    for (pattern, case_sensitive, match_kind, expected) in [
        ("Spam", true, FilterMatchKind::Regex, "Spam"),
        ("Spam", false, FilterMatchKind::Regex, "(?i)Spam"),
        ("(?i)Spam", false, FilterMatchKind::Regex, "(?i)Spam"),
        ("Spam (", true, FilterMatchKind::Substring, "spam ("),
        ("\u{ff21}B", false, FilterMatchKind::Substring, "ab"),
        (longest, true, FilterMatchKind::Regex, longest),
        (longest, true, FilterMatchKind::Substring, longest),
    ] {
        let normalized = FilterService::validate_and_normalize_pattern(
            pattern,
            case_sensitive,
            match_kind,
        );
        assert_eq!(normalized.unwrap(), expected);
    }
}

#[test]
fn unusable_patterns_are_rejected() {
    let too_long = "a".repeat(FILTER_REGEX_MAX_BYTES + 1);
    let too_long = too_long.as_str();
    // This ligature takes 3 bytes and normalizes to 33 bytes.
    let expanding = "\u{fdfa}".repeat(1000);
    let expanding = expanding.as_str();
    for (pattern, case_sensitive, match_kind, reported) in [
        ("", true, FilterMatchKind::Regex, ""),
        (too_long, true, FilterMatchKind::Regex, too_long),
        (expanding, true, FilterMatchKind::Substring, expanding),
        (" \t", true, FilterMatchKind::Regex, " \t"),
        ("(?i) ", false, FilterMatchKind::Regex, "(?i) "),
        ("(", true, FilterMatchKind::Regex, "("),
        ("(", false, FilterMatchKind::Regex, "(?i)("),
        (
            "(a{1000}){1000}",
            true,
            FilterMatchKind::Regex,
            "(a{1000}){1000}",
        ),
    ] {
        let error = FilterService::validate_and_normalize_pattern(
            pattern,
            case_sensitive,
            match_kind,
        )
        .unwrap_err();
        assert_eq!(error.error_type, invalid(reported));
    }
}

#[test]
fn only_literal_blocks_need_a_public_reason() {
    let reason = |text: &str| Some(str!(text));
    for (public_reason, match_kind, severity, expected) in [
        (
            None,
            FilterMatchKind::Regex,
            FilterSeverity::Block,
            Some(None),
        ),
        (
            reason(" "),
            FilterMatchKind::Substring,
            FilterSeverity::Flag,
            Some(None),
        ),
        (
            reason(" rude "),
            FilterMatchKind::Substring,
            FilterSeverity::Block,
            Some(reason("rude")),
        ),
        (
            reason(" "),
            FilterMatchKind::Substring,
            FilterSeverity::Block,
            None,
        ),
    ] {
        let validated =
            FilterService::validate_public_reason(public_reason, match_kind, severity);
        assert_eq!(validated.ok(), expected);
    }
}
