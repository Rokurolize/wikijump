/*
 * services/content_warning/service/tests.rs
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
use crate::models::user_content_warning_tag::Model as TagModel;
use crate::services::user::test_support::Script;
use time::Duration;

const LATER: OffsetDateTime = OffsetDateTime::UNIX_EPOCH.saturating_add(Duration::DAY);

fn saved(tag: &str, mode: UserContentWarningMode) -> TagModel {
    TagModel {
        user_id: 42,
        tag: str!(tag),
        mode,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: LATER,
    }
}

fn preference(
    tag: &str,
    mode: UserContentWarningMode,
) -> UserContentWarningTagPreference {
    UserContentWarningTagPreference {
        tag: str!(tag),
        mode,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: LATER,
    }
}

/// The user warns about "gore" and hides "adult" and "spoiler".
fn preferences() -> Script {
    Script::default().rows([
        saved("adult", UserContentWarningMode::Hide),
        saved("gore", UserContentWarningMode::Warn),
        saved("spoiler", UserContentWarningMode::Hide),
    ])
}

#[test]
fn tags_are_normalized_and_limited_in_size() {
    let longest = "a".repeat(MAX_CONTENT_WARNING_TAG_BYTES);
    for (input, expected) in [
        (" Body-Horror\n", "body-horror"),
        (longest.as_str(), longest.as_str()),
    ] {
        assert_eq!(normalize_content_warning_tag(input).unwrap(), expected);
    }
    let too_long = format!("{longest}a");
    for (input, message) in [
        ("  ", "content-warning tag cannot be empty"),
        (&too_long, "content-warning tag exceeds 256 bytes"),
    ] {
        let error = normalize_content_warning_tag(input).unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert_eq!(error.message, message);
    }
}

#[test]
fn matches_are_empty_only_without_warned_and_hidden_tags() {
    for (warned, hidden, empty) in
        [(0, 0, true), (1, 0, false), (0, 1, false), (1, 1, false)]
    {
        let matches = ContentWarningPageMatches {
            warned_tags: vec![str!("gore"); warned],
            hidden_tags: vec![str!("adult"); hidden],
        };
        assert_eq!(matches.is_empty(), empty);
    }
}

async fn list(ctx: &ServiceContext<'_>) -> Result<Vec<UserContentWarningTagPreference>> {
    ContentWarningPreferenceService::list(ctx, 42).await
}

#[tokio::test]
async fn preferences_are_listed_for_one_user_by_tag() {
    let script = preferences();
    let (listed, sql) = script.run(list).await;
    assert_eq!(
        listed.unwrap(),
        [
            preference("adult", UserContentWarningMode::Hide),
            preference("gore", UserContentWarningMode::Warn),
            preference("spoiler", UserContentWarningMode::Hide),
        ],
    );
    assert!(sql[0].contains(r#"WHERE "user_content_warning_tag"."user_id" = 42"#));
    assert!(sql[0].ends_with(r#"ORDER BY "user_content_warning_tag"."tag" ASC"#));
    script.assert_failures_surface(ErrorType::User, list).await;
}

async fn hide_adult(ctx: &ServiceContext<'_>) -> Result<UserContentWarningTagPreference> {
    let mode = UserContentWarningMode::Hide;
    ContentWarningPreferenceService::set(ctx, 42, " Adult ", mode).await
}

#[tokio::test]
async fn the_tag_limit_stops_only_new_tags() {
    let limit = MAX_CONTENT_WARNING_TAGS_PER_USER as i64;
    let existing = saved("adult", UserContentWarningMode::Warn);
    let below_limit = Script::default().value("num_items", limit - 1).no_rows();
    let replacing = Script::default().value("num_items", limit).rows([existing]);
    for script in [below_limit, replacing] {
        let script = script.rows([saved("adult", UserContentWarningMode::Hide)]);
        let (set, sql) = script.run(hide_adult).await;
        let expected = preference("adult", UserContentWarningMode::Hide);
        assert_eq!(set.unwrap(), expected);
        assert!(sql[0].contains(r#""user_content_warning_tag"."user_id" = 42"#));
        assert!(sql[1].contains(r#""user_content_warning_tag"."tag" = 'adult'"#));
        assert!(sql[2].contains("VALUES (42, 'adult', 'hide', NOW(), NOW())"));
        script
            .assert_failures_surface(ErrorType::User, hide_adult)
            .await;
    }

    let full = Script::default().value("num_items", limit).no_rows();
    let (set, sql) = full.run(hide_adult).await;
    assert_eq!(set.unwrap_err().error_type, ErrorType::BadRequest);
    assert!(sql.iter().all(|sql| sql.starts_with("SELECT")));
}

#[tokio::test]
async fn an_upsert_without_a_row_is_an_error() {
    let (set, _) = Script::default()
        .value("num_items", 0i64)
        .no_rows()
        .no_rows()
        .run(hide_adult)
        .await;
    let error = set.unwrap_err();
    assert_eq!(error.error_type, ErrorType::User);
    assert!(error.message.contains("returned no row"));
}

async fn remove_adult(ctx: &ServiceContext<'_>) -> Result<bool> {
    ContentWarningPreferenceService::remove(ctx, 42, " Adult ").await
}

#[tokio::test]
async fn removal_deletes_one_tag_of_one_user_and_reports_whether_it_existed() {
    for (rows, expected) in [(1, true), (0, false)] {
        let script = Script::default().affected(rows);
        let (removed, sql) = script.run(remove_adult).await;
        assert_eq!(removed.unwrap(), expected);
        assert!(sql[0].starts_with(r#"DELETE FROM "user_content_warning_tag""#));
        assert!(sql[0].contains(r#""user_content_warning_tag"."user_id" = 42"#));
        assert!(sql[0].contains(r#""user_content_warning_tag"."tag" = 'adult'"#));
        script
            .assert_failures_surface(ErrorType::User, remove_adult)
            .await;
    }
}

#[tokio::test]
async fn an_empty_tag_is_refused_before_any_statement() {
    let (outcomes, _) = Script::default()
        .run(async |ctx| {
            let mode = UserContentWarningMode::Warn;
            let set = ContentWarningPreferenceService::set(ctx, 42, " ", mode).await;
            let removed = ContentWarningPreferenceService::remove(ctx, 42, " ").await;
            (set, removed)
        })
        .await;
    assert_eq!(outcomes.0.unwrap_err().error_type, ErrorType::BadRequest);
    assert_eq!(outcomes.1.unwrap_err().error_type, ErrorType::BadRequest);
}

async fn matches(
    ctx: &ServiceContext<'_>,
    user_id: Option<i64>,
) -> Result<ContentWarningPageMatches> {
    let page_tags = ["Gore", "scp", "ADULT", "gore", "adult"].map(str::to_owned);
    ContentWarningPreferenceService::page_matches(ctx, user_id, &page_tags).await
}

#[tokio::test]
async fn page_tags_are_matched_once_each_without_regard_to_case() {
    let script = preferences();
    let (matched, _) = script.run(async |ctx| matches(ctx, Some(42)).await).await;
    let expected = ContentWarningPageMatches {
        warned_tags: vec![str!("gore")],
        hidden_tags: vec![str!("adult")],
    };
    assert_eq!(matched.unwrap(), expected);
    script
        .assert_failures_surface(ErrorType::User, async |ctx| {
            matches(ctx, Some(42)).await
        })
        .await;
}

#[tokio::test]
async fn anonymous_readers_have_no_preferences() {
    let ((matched, hidden_tags, hidden_pages), _) = Script::default()
        .run(async |ctx| {
            let tags = ContentWarningPreferenceService::hidden_tags(ctx, None).await;
            let pages =
                ContentWarningPreferenceService::hidden_page_ids(ctx, None, &[10]).await;
            (matches(ctx, None).await, tags, pages)
        })
        .await;
    assert!(matched.unwrap().is_empty());
    assert!(hidden_tags.unwrap().is_empty());
    assert!(hidden_pages.unwrap().is_empty());
}

fn tagged_page(page_id: i64, tags: Option<&[&str]>) -> BTreeMap<&'static str, Value> {
    let tags = tags.map(|tags| {
        let tags = tags.iter().map(|tag| Value::from(*tag));
        Box::new(tags.collect::<Vec<_>>())
    });
    BTreeMap::from([
        ("page_id", Value::from(page_id)),
        ("tags", Value::Array(ArrayType::String, tags)),
    ])
}

fn pages_with_tags() -> Script {
    preferences().rows([
        tagged_page(10, Some(&["scp", "Adult"])),
        tagged_page(11, Some(&["gore"])),
        tagged_page(12, None),
        tagged_page(13, Some(&["spoiler"])),
    ])
}

async fn hidden_pages(ctx: &ServiceContext<'_>) -> Result<BTreeSet<i64>> {
    let page_ids = [10, 11, 12, 13];
    ContentWarningPreferenceService::hidden_page_ids(ctx, Some(42), &page_ids).await
}

#[tokio::test]
async fn only_pages_with_a_hidden_tag_are_hidden() {
    let script = pages_with_tags();
    let (hidden, sql) = script.run(hidden_pages).await;
    assert_eq!(hidden.unwrap(), BTreeSet::from([10, 13]));
    assert!(sql[1].contains("ANY(ARRAY [10,11,12,13]::BIGINT[])"));
    script
        .assert_failures_surface(ErrorType::User, hidden_pages)
        .await;

    for (page_id, expected) in [(10, true), (11, false)] {
        let (hidden, _) = script
            .run(async |ctx| {
                ContentWarningPreferenceService::page_is_hidden(ctx, Some(42), page_id)
                    .await
            })
            .await;
        assert_eq!(hidden.unwrap(), expected);
    }
    let (hidden, _) = script
        .failing_at(1)
        .run(async |ctx| {
            ContentWarningPreferenceService::page_is_hidden(ctx, Some(42), 10).await
        })
        .await;
    assert_eq!(hidden.unwrap_err().error_type, ErrorType::User);
}

#[tokio::test]
async fn pages_are_not_queried_without_hidden_tags_or_pages() {
    let warning_only =
        Script::default().rows([saved("gore", UserContentWarningMode::Warn)]);
    for (script, page_ids) in [(warning_only, vec![10]), (preferences(), vec![])] {
        let (hidden, _) = script
            .run(async |ctx| {
                ContentWarningPreferenceService::hidden_page_ids(ctx, Some(42), &page_ids)
                    .await
            })
            .await;
        assert!(hidden.unwrap().is_empty());
    }
}
