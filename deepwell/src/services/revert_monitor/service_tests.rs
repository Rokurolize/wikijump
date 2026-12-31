/*
 * services/revert_monitor/service_tests.rs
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
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{
    inserted_id_row, sample_revision, sample_role,
};
use sea_orm::Value;
use serde_json::json;
use std::net::Ipv4Addr;
use time::OffsetDateTime;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const EDITOR: i64 = 4;
const STAFF: i64 = 8;

fn setting(value: serde_json::Value) -> platform_setting::Model {
    platform_setting::Model {
        key: str!(REVERT_MONITOR_SETTING_KEY),
        value,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
    }
}

fn review_item(occurrence_count: i64) -> moderation_review_item::Model {
    moderation_review_item::Model {
        review_item_id: 33,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        resolved_at: None,
        site_id: Some(1),
        item_type: str!("revert_alert"),
        object_type: str!("page"),
        object_id: str!("10"),
        filter_id: None,
        field: Some(str!("reversion")),
        status: str!("open"),
        resolution_outcome: None,
        resolved_by: None,
        resolution_note: None,
        dedupe_key: String::new(),
        occurrence_count,
        reporter_user_id: None,
        report_reason: None,
        report_body: None,
        resolution_note_visibility: str!("reviewer_only"),
        vandalism_score_id: None,
    }
}

fn revision(
    revision_id: i64,
    user_id: i64,
    revision_type: PageRevisionType,
    tags: &[&str],
) -> page_revision::Model {
    page_revision::Model {
        revision_id,
        user_id,
        revision_type,
        tags: strings(tags),
        ..sample_revision()
    }
}

fn strings(tags: &[&str]) -> Vec<String> {
    tags.iter().map(|tag| str!(*tag)).collect()
}

/// `STAFF` holds the site's staff role, and review items and audit events can be stored.
fn site_with_staff() -> TestDatabase {
    TestDatabase::new()
        .rows("FROM \"role\"", [sample_role()])
        .rows(
            [
                "FROM \"user_role\"",
                "\"user_id\" = 8",
                "\"role_id\" IN (7)",
            ],
            [row([("num_items", Value::from(1_i64))])],
        )
        .rows("INSERT INTO \"moderation_review_item\"", [review_item(1)])
        .rows(
            "INSERT INTO \"audit_log\"",
            [inserted_id_row("event_id", 1)],
        )
}

#[test]
fn each_out_of_range_limit_is_refused_by_name() {
    let valid = RevertMonitorConfig::default;
    let cases = [
        (
            "window_minutes",
            RevertMonitorConfig {
                window_minutes: 0,
                ..valid()
            },
        ),
        (
            "window_minutes",
            RevertMonitorConfig {
                window_minutes: 1441,
                ..valid()
            },
        ),
        (
            "min_revert_count",
            RevertMonitorConfig {
                min_revert_count: 0,
                ..valid()
            },
        ),
        (
            "min_tag_churn_count",
            RevertMonitorConfig {
                min_tag_churn_count: 0,
                ..valid()
            },
        ),
        (
            "staff_revert_weight",
            RevertMonitorConfig {
                staff_revert_weight: 0,
                ..valid()
            },
        ),
    ];
    for (field, config) in cases {
        let error = config.validate().unwrap_err();
        assert!(exn_any_error(&error, |error| {
            matches!(error.error_type, ErrorType::BadRequest)
                && error.message.starts_with(field)
        }));
    }
    for window_minutes in [1, 1440] {
        RevertMonitorConfig {
            window_minutes,
            ..valid()
        }
        .validate()
        .unwrap();
    }
}

#[test]
fn only_the_actors_own_reversions_count() {
    let sample = |actor_user_id, is_revert_action| ReversionSample {
        actor_user_id,
        is_revert_action,
        reverted_staff_edit: false,
        restores_earlier_content: false,
    };
    let assessment = evaluate_reversion_pattern(
        EDITOR,
        false,
        &[
            sample(STAFF, true),
            sample(EDITOR, false),
            sample(EDITOR, true),
        ],
        &RevertMonitorConfig::default(),
    );
    assert_eq!(assessment.revert_count, 1);
    assert_eq!(assessment.effective_revert_score, 1);
    assert_eq!(assessment.summary, "below_threshold");
    assert!(!assessment.should_alert);
}

#[test]
fn earlier_edits_without_tag_changes_are_not_churn() {
    let untouched = TagChangeSample {
        actor_user_id: EDITOR,
        actor_is_staff: false,
        added_tags: Vec::new(),
        removed_tags: Vec::new(),
    };
    let assessment = evaluate_tag_churn_pattern(
        EDITOR,
        false,
        &strings(&["new"]),
        &[],
        &[untouched.clone(), untouched],
        &RevertMonitorConfig::default(),
    );
    assert_eq!(assessment.tag_churn_count, 1);
    assert!(!assessment.should_alert);
}

#[test]
fn review_items_are_keyed_by_type_site_page_and_actor() {
    let keys = [
        revert_monitor_dedupe_key("revert_alert", 1, 10, 4),
        revert_monitor_dedupe_key("tag_churn_alert", 1, 10, 4),
        revert_monitor_dedupe_key("revert_alert", 2, 10, 4),
        revert_monitor_dedupe_key("revert_alert", 1, 11, 4),
        revert_monitor_dedupe_key("revert_alert", 1, 10, 5),
    ];
    assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), 5);
    assert_eq!(keys[0], revert_monitor_dedupe_key("revert_alert", 1, 10, 4));
}

#[tokio::test]
async fn a_stored_config_is_read_with_defaults_and_malformed_json_is_an_error() {
    let runtime = TestDatabase::new()
        .rows_once(
            "FROM \"platform_setting\"",
            [setting(json!({"window_minutes": 5}))],
        )
        .rows(
            "FROM \"platform_setting\"",
            [setting(json!({"window_minutes": "5"}))],
        )
        .start()
        .await;
    let ctx = runtime.ctx();
    assert_eq!(
        RevertMonitorService::get_config(&ctx).await.unwrap(),
        RevertMonitorConfig {
            window_minutes: 5,
            ..Default::default()
        },
    );
    let error = RevertMonitorService::get_config(&ctx).await.unwrap_err();
    assert!(exn_any_error(&error, |error| {
        matches!(error.error_type, ErrorType::DatabaseQuery)
            && error.message == "invalid revert monitor configuration JSON"
    }));
}

#[tokio::test]
async fn saving_a_config_audits_the_old_and_new_values() {
    let config = RevertMonitorConfig {
        disabled_site_ids: vec![9],
        window_minutes: 30,
        ..Default::default()
    };
    let unsaved = TestDatabase::new()
        .rows("INSERT INTO \"platform_setting\"", [setting(json!({}))])
        .rows(
            "INSERT INTO \"audit_log\"",
            [inserted_id_row("event_id", 1)],
        );
    let saved = unsaved
        .clone()
        .rows("UPDATE \"platform_setting\"", [setting(json!({}))])
        .rows(
            "FROM \"platform_setting\"",
            [setting(json!({"window_minutes": 5}))],
        );
    for (database, write, previous_window) in [
        (unsaved, "INSERT INTO \"platform_setting\"", 60),
        (saved, "UPDATE \"platform_setting\"", 5),
    ] {
        let runtime = database.start().await;
        let save = async |ctx: &ServiceContext<'_>| {
            RevertMonitorService::set_config(ctx, STAFF, config.clone(), IP).await
        };
        assert_eq!(save(&runtime.ctx()).await.unwrap(), config);
        assert_eq!(runtime.count("\"platform_setting\" "), 3);
        assert_eq!(runtime.count([write, r#""window_minutes":30"#]), 1);
        let previous = format!(
            r#"revert_monitor:{{"enabled":true,"disabled_site_ids":[],"window_minutes":{previous_window}"#
        );
        assert_eq!(
            runtime.count([
                "INSERT INTO \"audit_log\"",
                "'platform-setting.update'",
                previous.as_str(),
                r#"{"enabled":true,"disabled_site_ids":[9],"window_minutes":30"#,
            ]),
            1,
        );
        assert_eq!(runtime.assert_every_failure_is_reported(save).await, 4);
    }
}

#[tokio::test]
async fn an_invalid_config_is_refused_before_anything_is_read() {
    let runtime = TestDatabase::new().start().await;
    let config = RevertMonitorConfig {
        min_revert_count: 0,
        ..Default::default()
    };
    let error = RevertMonitorService::set_config(&runtime.ctx(), STAFF, config, IP)
        .await
        .unwrap_err();
    assert!(exn_any_error(&error, |error| {
        matches!(error.error_type, ErrorType::BadRequest)
    }));
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[tokio::test]
async fn staff_are_the_administrator_and_holders_of_the_sites_staff_role() {
    let runtime = site_with_staff().start().await;
    for (user_id, expected) in [(ADMIN_USER_ID, true), (STAFF, true), (EDITOR, false)] {
        let is_staff =
            RevertMonitorService::is_site_staff(&runtime.ctx(), 1, user_id).await;
        assert_eq!(is_staff.unwrap(), expected, "user {user_id}");
    }
    assert_eq!(runtime.count(["FROM \"role\"", "\"name\" = 'staff'"]), 2);

    let without_role = TestDatabase::new().start().await;
    let is_staff =
        RevertMonitorService::is_site_staff(&without_role.ctx(), 1, STAFF).await;
    assert!(!is_staff.unwrap());
    assert_eq!(without_role.count("FROM \"user_role\""), 0);
}

#[tokio::test]
async fn an_open_review_item_is_counted_up_instead_of_duplicated() {
    let runtime = TestDatabase::new()
        .rows("UPDATE \"moderation_review_item\"", [review_item(4)])
        .rows(
            ["FROM \"moderation_review_item\"", "\"status\" = 'open'"],
            [review_item(3)],
        )
        .start()
        .await;
    let upsert = async |ctx: &ServiceContext<'_>| {
        RevertMonitorService::upsert_review_item(
            ctx,
            "revert_alert",
            "reversion",
            1,
            10,
            EDITOR,
        )
        .await
    };
    assert_eq!(upsert(&runtime.ctx()).await.unwrap(), 33);
    assert_eq!(
        runtime.count([
            "UPDATE \"moderation_review_item\"",
            "\"occurrence_count\" = 4",
            "\"review_item_id\" = 33",
        ]),
        1,
    );
    assert_eq!(runtime.count("INSERT"), 0);
    assert_eq!(runtime.assert_every_failure_is_reported(upsert).await, 2);
}

#[tokio::test]
async fn repeatedly_reverting_staff_opens_a_review_item_and_is_audited() {
    let runtime = site_with_staff()
        .rows(
            ["FROM \"page_revision\"", "\"user_id\" = 4", "LIMIT 20"],
            [
                revision(20, EDITOR, PageRevisionType::Rollback, &[]),
                revision(19, EDITOR, PageRevisionType::Regular, &[]),
                revision(18, EDITOR, PageRevisionType::Undo, &[]),
            ],
        )
        .start()
        .await;
    let check = async |ctx: &ServiceContext<'_>| {
        RevertMonitorService::check_reversion(ctx, 1, 10, 20, EDITOR, Some(STAFF), IP)
            .await
    };
    assert_eq!(
        check(&runtime.ctx()).await.unwrap(),
        Some(ReversionAlertAssessment {
            should_alert: true,
            effective_revert_score: 3,
            revert_count: 2,
            reverted_staff_edit: true,
            summary: str!("repeated_reversions_including_staff(2)"),
        }),
    );
    let dedupe_key = revert_monitor_dedupe_key("revert_alert", 1, 10, EDITOR);
    assert_eq!(
        runtime.count([
            "INSERT INTO \"moderation_review_item\"",
            "'revert_alert'",
            "'reversion'",
            "'open'",
            dedupe_key.as_str(),
        ]),
        1,
    );
    assert_eq!(
        runtime.count([
            "INSERT INTO \"audit_log\"",
            "'page.repeated_reversion_detected'",
            "'reverted_staff_edit=true;repeated_reversions_including_staff(2)'",
        ]),
        1,
    );
    assert_eq!(runtime.assert_every_failure_is_reported(check).await, 9);
}

#[tokio::test]
async fn one_reversion_of_nobody_or_of_oneself_stays_below_the_threshold() {
    let runtime = site_with_staff().start().await;
    for overwritten_author in [None, Some(EDITOR)] {
        let assessment = RevertMonitorService::check_reversion(
            &runtime.ctx(),
            1,
            10,
            20,
            EDITOR,
            overwritten_author,
            IP,
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(assessment.summary, "below_threshold");
        assert_eq!(assessment.revert_count, 1);
        assert!(!assessment.reverted_staff_edit);
    }
    assert_eq!(runtime.count("FROM \"user_role\""), 2);
    assert_eq!(runtime.count("INSERT"), 0);
}

#[tokio::test]
async fn disabled_sites_and_staff_actors_are_not_monitored() {
    let (before, after) = (strings(&["a"]), strings(&["b"]));
    for (config, actor) in [
        (json!({"enabled": false}), EDITOR),
        (json!({"disabled_site_ids": [1]}), EDITOR),
        (json!({}), STAFF),
    ] {
        let runtime = site_with_staff()
            .rows("FROM \"platform_setting\"", [setting(config)])
            .rows(
                ["FROM \"page_revision\"", "LIMIT 2"],
                [
                    revision(20, actor, PageRevisionType::Regular, &["b"]),
                    revision(19, actor, PageRevisionType::Regular, &["a"]),
                ],
            )
            .start()
            .await;
        let ctx = runtime.ctx();
        let reversion =
            RevertMonitorService::check_reversion(&ctx, 1, 10, 20, actor, None, IP).await;
        assert_eq!(reversion.unwrap(), None);
        let tags = RevertMonitorService::check_tag_change(
            &ctx, 1, 10, 20, actor, &before, &after, IP,
        )
        .await;
        assert_eq!(tags.unwrap(), None);
        let latest = RevertMonitorService::check_tag_change_for_revision(
            &ctx, 1, 10, 20, actor, IP,
        )
        .await;
        assert_eq!(latest.unwrap(), None);
        assert_eq!(runtime.count("INSERT"), 0);
    }
}

#[tokio::test]
async fn restoring_a_tag_someone_else_removed_opens_a_review_item_and_is_audited() {
    let edit = |revision_id, user_id, tags: &[&str]| {
        revision(revision_id, user_id, PageRevisionType::Regular, tags)
    };
    let runtime = site_with_staff()
        .rows(
            [
                "FROM \"page_revision\"",
                "\"revision_number\" DESC",
                "LIMIT 2",
            ],
            [
                edit(20, EDITOR, &["a", "b", "c"]),
                edit(19, EDITOR, &["a", "c"]),
            ],
        )
        .rows(
            [
                "FROM \"page_revision\"",
                "\"revision_id\" <> 20",
                "\"revision_number\" ASC",
                "LIMIT 25",
            ],
            [
                edit(16, STAFF, &["a", "b"]),
                edit(17, STAFF, &["a"]),
                edit(18, EDITOR, &["a"]),
                edit(19, EDITOR, &["a", "c"]),
            ],
        )
        .start()
        .await;
    let check = async |ctx: &ServiceContext<'_>| {
        RevertMonitorService::check_tag_change_for_revision(ctx, 1, 10, 20, EDITOR, IP)
            .await
    };
    assert_eq!(
        check(&runtime.ctx()).await.unwrap(),
        Some(TagChurnAlertAssessment {
            should_alert: true,
            tag_churn_count: 2,
            reapplied_removed_tags: strings(&["b"]),
        }),
    );
    assert_eq!(
        runtime.count([
            "INSERT INTO \"moderation_review_item\"",
            "'tag_churn_alert'",
            "'tags'",
        ]),
        1,
    );
    assert_eq!(
        runtime.count([
            "INSERT INTO \"audit_log\"",
            "'page.repeated_tag_change_detected'",
            r#"["b"]"#,
        ]),
        1,
    );
    assert_eq!(runtime.assert_every_failure_is_reported(check).await, 9);
}

#[tokio::test]
async fn a_first_tag_change_is_assessed_without_an_alert_and_no_change_is_skipped() {
    let runtime = site_with_staff().start().await;
    let check = async |new_tags: &[&str]| {
        RevertMonitorService::check_tag_change(
            &runtime.ctx(),
            1,
            10,
            20,
            EDITOR,
            &strings(&["a"]),
            &strings(new_tags),
            IP,
        )
        .await
        .unwrap()
    };
    assert_eq!(check(&["a"]).await, None);
    assert_eq!(runtime.count("FROM \"role\""), 0);
    assert_eq!(
        check(&["b"]).await,
        Some(TagChurnAlertAssessment {
            should_alert: false,
            tag_churn_count: 1,
            reapplied_removed_tags: Vec::new(),
        }),
    );
    assert_eq!(runtime.count("INSERT"), 0);
}

#[tokio::test]
async fn a_revision_that_is_first_or_no_longer_the_latest_is_not_checked_for_tags() {
    let latest = revision(21, EDITOR, PageRevisionType::Regular, &["b"]);
    let previous = revision(20, EDITOR, PageRevisionType::Create, &["a"]);
    for revisions in [vec![previous.clone()], vec![latest, previous]] {
        let runtime = site_with_staff()
            .rows("FROM \"page_revision\"", revisions)
            .start()
            .await;
        let checked = RevertMonitorService::check_tag_change_for_revision(
            &runtime.ctx(),
            1,
            10,
            20,
            EDITOR,
            IP,
        )
        .await;
        assert_eq!(checked.unwrap(), None);
        assert_eq!(runtime.count("FROM \"role\""), 0);
    }
}
