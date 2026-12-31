/*
 * services/tag/service/policy_tests.rs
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

use super::tests::{
    candidate_row, lock_row, relation_row, rule_row, tag_model, user_role_row,
};
use super::*;
use crate::models::site;
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{sample_page, sample_revision, sample_site};

fn closed_site() -> TestDatabase {
    TestDatabase::new().rows(
        "\"site\".\"site_id\" = 1",
        [site::Model {
            allow_ad_hoc_tags: false,
            ..sample_site()
        }],
    )
}

fn site_with_a_staff_tag(active_roles: Vec<user_role::Model>) -> TestDatabase {
    closed_site()
        .rows("num_items", [row([("num_items", Value::from(1_i64))])])
        .rows(
            [
                "FROM \"user_role\"",
                "\"user_role\".\"deleted_at\" IS NULL",
                "\"user_role\".\"expires_at\" > ",
            ],
            active_roles,
        )
        .rows(
            "FROM \"user_role\"",
            [user_role::Model {
                deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
                ..user_role_row(555, 7)
            }],
        )
        .rows("FROM \"site_tag\"", [tag_model(2, "staff-only")])
        .rows("FROM \"site_tag_role_lock\"", [lock_row(2, 7)])
}

#[tokio::test]
async fn an_actor_must_satisfy_the_relations_between_tags() {
    let runtime = closed_site()
        .rows(
            "FROM \"site_tag\"",
            [tag_model(1, "euclid"), tag_model(2, "scp")],
        )
        .rows(
            "FROM \"site_tag_relation\"",
            [relation_row(4, 1, 2, "requires", "")],
        )
        .start()
        .await;

    let error = TagService::enforce_for_page_actor(
        &runtime.ctx(),
        1,
        ADMIN_USER_ID,
        &[],
        &[str!("euclid")],
    )
    .await
    .unwrap_err();
    assert_eq!(error.error_type, ErrorType::BadRequest);
    assert!(
        error
            .to_string()
            .contains("tag 'euclid' requires tag 'scp'")
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            TagService::enforce_for_page_actor(
                ctx,
                1,
                ADMIN_USER_ID,
                &[],
                &[str!("euclid"), str!("scp")],
            )
            .await
        })
        .await;
    assert_eq!(failed, 6);
}

#[tokio::test]
async fn a_revoked_or_expired_role_does_not_unlock_its_tags() {
    let proposed = [str!("staff-only")];
    let runtime = site_with_a_staff_tag(Vec::new()).start().await;
    let error =
        TagService::enforce_page_tags(&runtime.ctx(), 1, None, &[], &proposed, Some(555))
            .await
            .unwrap_err();
    assert_eq!(error.error_type, ErrorType::BadRequest);
    assert!(
        error
            .to_string()
            .contains("tag 'staff-only' is locked to specific roles")
    );

    let runtime = site_with_a_staff_tag(vec![user_role_row(555, 7)])
        .start()
        .await;
    TagService::enforce_page_tags(&runtime.ctx(), 1, None, &[], &proposed, Some(555))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_new_rule_is_stored_with_trimmed_texts() {
    let runtime = TestDatabase::new()
        .rows(
            "INSERT INTO \"site_tag_rule\"",
            [rule_row(4, "lowercase", "pattern_match", &[])],
        )
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            TagService::create_rule(
                ctx,
                CreateSiteTagRule {
                    site_id: 1,
                    name: str!(" lowercase "),
                    rule_type: TagRuleType::PatternMatch,
                    category_pattern: Some(str!(" scp ")),
                    trigger_tags: Vec::new(),
                    tags: Vec::new(),
                    min_count: None,
                    max_count: None,
                    pattern: Some(str!(" ^[a-z] ")),
                    message: Some(str!(" Lowercase only ")),
                    enabled: true,
                    priority: 3,
                },
            )
            .await
        })
        .await;
    assert_eq!(failed, 2);
    assert_eq!(
        runtime.count([
            "INSERT INTO \"site_tag_rule\"",
            "'lowercase'",
            "'scp'",
            "'^[a-z]'",
            "'Lowercase only'",
        ]),
        1
    );
}

#[tokio::test]
async fn updating_a_rule_replaces_the_given_fields_and_keeps_the_rest() {
    let stored = site_tag_rule::Model {
        priority: 7,
        pattern: Some(str!("^scp")),
        ..rule_row(3, "needs-class", "require_all", &["scp"])
    };
    let runtime = TestDatabase::new()
        .rows("\"site_tag_rule\"", [stored])
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            TagService::update_rule(
                ctx,
                UpdateSiteTagRule {
                    site_id: 1,
                    site_tag_rule_id: 3,
                    name: Maybe::Unset,
                    rule_type: Maybe::Set(TagRuleType::RequireIfPresent),
                    category_pattern: Maybe::Set(Some(str!(" main "))),
                    trigger_tags: Maybe::Set(vec![str!(" SCP ")]),
                    tags: Maybe::Set(vec![str!("Safe")]),
                    min_count: Maybe::Set(Some(1)),
                    max_count: Maybe::Set(Some(2)),
                    pattern: Maybe::Set(Some(str!("  "))),
                    message: Maybe::Set(str!(" Choose a class ")),
                    enabled: Maybe::Set(false),
                    priority: Maybe::Unset,
                },
            )
            .await
        })
        .await;
    assert_eq!(failed, 2);
    assert_eq!(
        runtime.count([
            "UPDATE \"site_tag_rule\"",
            "\"name\" = 'needs-class'",
            "\"rule_type\" = 'require_if_present'",
            "\"category_pattern\" = 'main'",
            "'scp'",
            "'safe'",
            "\"min_count\" = 1",
            "\"max_count\" = 2",
            "\"pattern\" = NULL",
            "\"message\" = 'Choose a class'",
            "\"enabled\" = FALSE",
            "\"priority\" = 7",
        ]),
        1
    );
}

#[tokio::test]
async fn a_migration_is_limited_to_the_chosen_pages_and_stops_when_one_is_gone() {
    let input = || TagMigrationExecuteInput {
        site_id: 1,
        operations: vec![TagMigrationOperation::Remove { tag: str!("old") }],
        category: Some(str!(" SCP ")),
        page_ids: Some(vec![10]),
        comments: None,
        update_tag_catalog: false,
    };
    let revisions = TestDatabase::new()
        .rows(
            "FROM page p",
            [candidate_row(10, 20, "scp:sample", "Sample", &["old"])],
        )
        .rows("FROM \"page_revision\"", [sample_revision()])
        .rows("INSERT INTO \"page_revision\"", [sample_revision()]);

    let runtime = revisions.clone().start().await;
    let error = TagService::execute_migration(&runtime.ctx(), input(), 42)
        .await
        .unwrap_err();
    assert_eq!(error.error_type, ErrorType::Page);
    assert!(
        error
            .to_string()
            .contains("page 10 disappeared during tag migration")
    );

    let runtime = revisions
        .rows("FROM \"page\"", [sample_page()])
        .rows("UPDATE \"page\"", [sample_page()])
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            TagService::execute_migration(ctx, input(), 42).await
        })
        .await;
    assert_eq!(failed, 5);
    assert_eq!(
        runtime.count(["FROM page p", "lower(pc.slug) = 'scp'", "p.page_id = ANY(",]),
        1
    );
}

#[tokio::test]
async fn no_tags_need_no_lookup_of_their_role_locks() {
    let runtime = TestDatabase::new().start().await;
    let locks = TagService::load_role_locks_map(&runtime.ctx(), &[])
        .await
        .unwrap();
    assert!(locks.is_empty());
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[test]
fn violations_are_summarized_in_plain_words() {
    let too_many = TagViolation::RuleViolated {
        rule_name: str!("max-tags"),
        rule_type: str!("max_total_tags"),
        message: str!("too many tags"),
        offending_tags: vec![str!("a")],
    };
    let error = TagService::format_tag_violation_error(std::slice::from_ref(&too_many));
    assert_eq!(error.error_type, ErrorType::BadRequest);
    assert!(
        error
            .to_string()
            .contains("tag update rejected: [max-tags] too many tags")
    );

    let summary = format_tag_violations(&[
        TagViolation::TimeLocked {
            tag: str!("contest"),
            lock_start_at: None,
            lock_end_at: None,
        },
        TagViolation::MissingRequiredTag {
            tag: str!("euclid"),
            required_tag: str!("scp"),
            note: String::new(),
        },
        TagViolation::ConflictingTags {
            tag: str!("euclid"),
            conflicting_tag: str!("keter"),
            note: str!("pick one"),
        },
        too_many,
    ]);
    assert_eq!(
        summary,
        "tag 'contest' is currently time-locked; tag 'euclid' requires 'scp'; tag 'euclid' conflicts with 'keter' (pick one); [max-tags] too many tags"
    );
}
