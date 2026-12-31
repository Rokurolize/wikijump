/*
 * services/slug_rule/service/rule_tests.rs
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
use crate::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use crate::error::exn_any_error;
use crate::services::context::test_database::TestDatabase;
use crate::services::context::test_state::{sample_site, state_with_database};
use crate::types::{Action, Resource};
use sea_orm::{DatabaseBackend, DbErr, MockDatabase, TransactionTrait};
use time::OffsetDateTime;

const SELECT: &str = "FROM \"slug_rule\"";
const INSERT: &str = "INSERT INTO \"slug_rule\"";
const UPDATE: &str = "UPDATE \"slug_rule\"";

fn rule(kind: SlugRuleKind, pattern: &str) -> SlugRuleModel {
    SlugRuleModel {
        slug_rule_id: 9,
        site_id: 1,
        kind,
        pattern: pattern.to_owned(),
        note: None,
        created_by: 2,
        created_at: OffsetDateTime::UNIX_EPOCH,
        deleted_at: None,
    }
}

fn input(pattern: &str, note: &str) -> CreateSlugRule {
    CreateSlugRule {
        kind: SlugRuleKind::Blacklist,
        pattern: pattern.to_owned(),
        note: Some(note.to_owned()),
    }
}

#[tokio::test]
async fn a_rule_is_stored_with_its_pattern_and_note_trimmed() {
    let stored = rule(SlugRuleKind::Blacklist, "scp-.*");
    let runtime = TestDatabase::new()
        .rows(INSERT, [stored.clone()])
        .start()
        .await;
    let ctx = runtime.ctx();
    for (note, values) in [
        (" No articles ", "'blacklist', 'scp-.*', 'No articles', 2"),
        ("  ", "'blacklist', 'scp-.*', NULL, 2"),
    ] {
        let created = SlugRuleService::create(&ctx, 1, 2, input(" scp-.* ", note))
            .await
            .unwrap();
        assert_eq!(created, stored);
        assert_eq!(runtime.count([INSERT, values]), 1, "{values}");
    }
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            SlugRuleService::create(ctx, 1, 2, input("scp-.*", "")).await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn unusable_patterns_are_refused_without_touching_the_database() {
    let runtime = TestDatabase::new().start().await;
    let too_long = "a".repeat(SLUG_RULE_REGEX_MAX_BYTES + 1);
    for (pattern, message) in [
        ("  ", "cannot be empty"),
        (too_long.as_str(), "exceeds 4096 bytes"),
        ("scp-(", "failed to compile"),
        ("a)|(b", "failed to compile"),
        ("(?x)scp # comment", "failed to compile"),
        ("(a{1000}){1000}", "failed to compile"),
    ] {
        let error = SlugRuleService::create(&runtime.ctx(), 1, 2, input(pattern, ""))
            .await
            .unwrap_err();
        assert!(error.message.contains(message), "{message}");
        assert_eq!(
            error.error_type,
            ErrorType::SlugRuleRegexInvalid {
                regex: pattern.to_owned(),
            },
        );
    }
    assert_eq!(runtime.statements(), ["BEGIN"]);
    assert_eq!(
        SlugRuleService::normalize_pattern(&too_long[1..]).unwrap(),
        too_long[1..],
    );
}

#[tokio::test]
async fn a_pattern_already_in_use_on_the_site_is_refused() {
    let runtime = TestDatabase::new()
        .rows(
            [SELECT, "\"pattern\" = 'scp'", "\"deleted_at\" IS NULL"],
            [rule(SlugRuleKind::Whitelist, "scp")],
        )
        .start()
        .await;
    let error = SlugRuleService::create(&runtime.ctx(), 1, 2, input("scp", ""))
        .await
        .unwrap_err();
    assert!(exn_any_error(&error, |error| {
        error.error_type == ErrorType::SlugRuleExists
    }));
    assert_eq!(runtime.count(INSERT), 0);
}

#[tokio::test]
async fn losing_a_race_for_the_same_pattern_is_reported_as_a_duplicate() {
    let database = MockDatabase::new(DatabaseBackend::Postgres)
        .append_query_results([Vec::<SlugRuleModel>::new()])
        .append_query_errors([DbErr::Custom(
            "duplicate key value violates unique constraint \"slug_rule_active_site_pattern_unique_idx\""
                .to_owned(),
        )])
        .into_connection();
    let state = state_with_database(database.clone()).await;
    let transaction = database.begin().await.unwrap();
    let ctx = ServiceContext::new(&state, &transaction);
    let error = SlugRuleService::create(&ctx, 1, 2, input("scp", ""))
        .await
        .unwrap_err();
    assert_eq!(error.error_type, ErrorType::SlugRuleExists);
}

#[tokio::test]
async fn deleting_a_rule_marks_it_deleted_once() {
    let live = rule(SlugRuleKind::Blacklist, "scp");
    let deleted = SlugRuleModel {
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..live.clone()
    };
    let runtime = TestDatabase::new()
        .rows([SELECT, "\"slug_rule_id\" = 9"], [live])
        .rows([SELECT, "\"slug_rule_id\" = 8"], [deleted.clone()])
        .rows(UPDATE, [deleted.clone()])
        .start()
        .await;
    let ctx = runtime.ctx();
    assert_eq!(SlugRuleService::delete(&ctx, 9).await.unwrap(), deleted);
    assert_eq!(
        runtime.count([UPDATE, "SET \"deleted_at\" = '", "\"slug_rule_id\" = 9"]),
        1,
    );

    for (slug_rule_id, message) in [(8, "is already deleted"), (7, "does not exist")] {
        let error = SlugRuleService::delete(&ctx, slug_rule_id)
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::SlugRuleNotFound);
        assert!(error.message.contains(message), "{message}");
    }
    assert_eq!(runtime.count(UPDATE), 1);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            SlugRuleService::delete(ctx, 9).await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn a_slug_must_avoid_the_blacklist_and_match_any_whitelist() {
    let blocked = Some(ErrorType::PageSlugRuleBlocked);
    let broken = Some(ErrorType::SlugRuleRegexInvalid {
        regex: "(".to_owned(),
    });
    let black = |pattern| rule(SlugRuleKind::Blacklist, pattern);
    let white = |pattern| rule(SlugRuleKind::Whitelist, pattern);
    for (rules, slug, expected) in [
        (vec![], "scp-173", None),
        (vec![black("scp-.*")], "scp-173", blocked.clone()),
        (vec![black("scp|tale")], "my-scp", None),
        (vec![black("scp|tale")], "tale-1", None),
        (vec![white("scp-.*"), white("tale")], "scp-173", None),
        (vec![white("scp-.*")], "my-scp-173", blocked.clone()),
        (vec![white("scp-.*"), black("scp-1.*")], "scp-173", blocked),
        (vec![black("(")], "scp-173", broken),
    ] {
        let runtime = TestDatabase::new()
            .rows([SELECT, "\"site_id\" = 1", "\"deleted_at\" IS NULL"], rules)
            .rows("FROM \"site\"", [sample_site()])
            .start()
            .await;
        let result =
            SlugRuleService::check_creation_allowed(&runtime.ctx(), 1, slug, 42).await;
        assert_eq!(result.err().map(|error| error.error_type.clone()), expected);
        assert_eq!(runtime.count(SELECT), 1);
    }
}

#[tokio::test]
async fn site_admins_and_system_users_bypass_slug_rules() {
    for user_id in [ADMIN_USER_ID, SYSTEM_USER_ID, 42] {
        let runtime = TestDatabase::new()
            .rows(SELECT, [rule(SlugRuleKind::Blacklist, ".*")])
            .rows("FROM \"site\"", [sample_site()])
            .grants([(Resource::Site, Action::Edit)])
            .start()
            .await;
        SlugRuleService::check_creation_allowed(&runtime.ctx(), 1, "scp-173", user_id)
            .await
            .unwrap();
        assert_eq!(runtime.count(SELECT), 0);
    }
}

#[tokio::test]
async fn a_failed_permission_or_rule_query_blocks_creation() {
    let runtime = TestDatabase::new()
        .rows("FROM \"site\"", [sample_site()])
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            SlugRuleService::check_creation_allowed(ctx, 1, "scp-173", 42).await
        })
        .await;
    assert!(failed > 2);
    assert_eq!(runtime.count(SELECT), 1);
}
