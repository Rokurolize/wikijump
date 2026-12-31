/*
 * services/mass_tag/service/apply_tests.rs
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
use crate::constants::{ADMIN_USER_ID, SYSTEM_IP_ADDRESS};
use crate::models::{page_revision, platform_setting};
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{
    inserted_id_row, sample_category, sample_page, sample_revision, sample_site,
    sample_text,
};
use crate::services::mass_tag::TagRenameRule;
use time::OffsetDateTime;

const PAGE_IDS: [i64; 2] = [11, 12];

fn owned(tags: &[&str]) -> Vec<String> {
    tags.iter().map(|tag| (*tag).to_owned()).collect()
}

fn stored_page(page_id: i64) -> page::Model {
    page::Model {
        page_id,
        latest_revision_id: Some(page_id * 100),
        ..sample_page()
    }
}

fn revision(page_id: i64, tag: &str) -> page_revision::Model {
    page_revision::Model {
        revision_id: page_id * 100,
        page_id,
        tags: owned(&[tag]),
        ..sample_revision()
    }
}

/// Two pages tagged "old", of which page 12 turns out to be tagged "new" by the time it is edited.
fn tagged_pages() -> TestDatabase {
    let unmonitored = platform_setting::Model {
        key: "monitoring".to_owned(),
        value: serde_json::json!({ "enabled": false }),
        updated_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
    };
    TestDatabase::new()
        .rows(["FROM \"page\"", "\"page_id\" = 11"], [stored_page(11)])
        .rows(["FROM \"page\"", "\"page_id\" = 12"], [stored_page(12)])
        .rows(["FROM \"page\"", "FOR UPDATE"], PAGE_IDS.map(stored_page))
        .rows(["UPDATE \"page\"", "\"page_id\" = 11"], [stored_page(11)])
        .rows(["UPDATE \"page\"", "\"page_id\" = 12"], [stored_page(12)])
        .rows(["FROM \"text\"", "\"contents\""], [sample_text("source")])
        .rows(
            ["FROM \"page_revision\"", "DISTINCT ON"],
            PAGE_IDS.map(|page_id| revision(page_id, "old")),
        )
        .rows(
            ["FROM \"page_revision\"", "\"page_id\" = 11"],
            [revision(11, "old")],
        )
        .rows(
            ["FROM \"page_revision\"", "\"page_id\" = 12"],
            [revision(12, "new")],
        )
        .rows("INSERT INTO \"page_revision\"", [revision(11, "new")])
        .rows("UPDATE \"page_revision\"", [revision(12, "new")])
        .rows(
            ["FROM \"page_category\"", "\"category_id\" = 5"],
            [sample_category("_default")],
        )
        .rows("\"site\".\"site_id\" = 1", [sample_site()])
        .rows("FROM \"page_vote\"", [row([("sum", Value::from(0_i64))])])
        .rows(
            "AS external",
            [row([
                ("present", Value::from(false)),
                ("missing", Value::from(false)),
                ("external", Value::from(false)),
            ])],
        )
        .rows("AS unchanged", [row([("unchanged", Value::from(true))])])
        .rows("FROM \"platform_setting\"", [unmonitored])
        .rows(
            "INSERT INTO \"audit_log\"",
            [inserted_id_row("event_id", 1)],
        )
}

fn rename_old_to_new(revision_comments: &str) -> MassTagApplyInput {
    let previewed = PAGE_IDS.map(|page_id| MassTagPageSnapshot {
        page_id,
        latest_revision_id: page_id * 100,
        current_tags: owned(&["old"]),
    });
    MassTagApplyInput {
        lock_token: compute_preview_lock_token(1, &previewed),
        page_ids: PAGE_IDS.to_vec(),
        operation: MassTagOperation {
            rename_tags: vec![TagRenameRule {
                from: "old".to_owned(),
                to: "new".to_owned(),
            }],
            ..Default::default()
        },
        revision_comments: Some(revision_comments.to_owned()),
        ip_address: SYSTEM_IP_ADDRESS,
    }
}

#[tokio::test]
async fn applying_a_preview_edits_each_page_and_reports_only_the_changed_ones() {
    for (comments, stored_comments) in
        [("Retagged", "'Retagged'"), ("  ", "'Mass tag update'")]
    {
        let runtime = tagged_pages().start().await;
        let output = MassTagService::apply(
            &runtime.ctx(),
            1,
            ADMIN_USER_ID,
            rename_old_to_new(comments),
        )
        .await
        .unwrap();
        assert_eq!(output.updated_page_ids, [11]);
        assert_eq!(output.total_updated, 1);
        assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 1);
        assert_eq!(
            runtime.count(["INSERT INTO \"page_revision\"", stored_comments, "'new'",]),
            1
        );
    }
}

#[tokio::test]
async fn a_page_that_cannot_be_edited_stops_the_whole_change() {
    let runtime = tagged_pages().fails("FROM \"page_lock\"").start().await;
    let error = MassTagService::apply(
        &runtime.ctx(),
        1,
        ADMIN_USER_ID,
        rename_old_to_new("Retagged"),
    )
    .await
    .unwrap_err();
    assert_eq!(error.error_type, ErrorType::Page);
    assert!(
        error
            .to_string()
            .contains("failed to apply mass tag edit to page ID 11")
    );
    assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
}

#[tokio::test]
async fn an_operation_without_any_action_is_refused() {
    let runtime = TestDatabase::new().start().await;
    let ctx = runtime.ctx();
    let previewed = MassTagService::preview(
        &ctx,
        1,
        MassTagPreviewInput {
            criteria: MassTagCriteria::default(),
            operation: MassTagOperation::default(),
        },
    )
    .await
    .unwrap_err();
    let applied = MassTagService::apply(
        &ctx,
        1,
        ADMIN_USER_ID,
        MassTagApplyInput {
            operation: MassTagOperation::default(),
            ..rename_old_to_new("Retagged")
        },
    )
    .await
    .unwrap_err();
    for error in [previewed, applied] {
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.to_string().contains("at least one add, remove"));
    }
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[tokio::test]
async fn applying_to_no_pages_changes_nothing() {
    let runtime = TestDatabase::new().start().await;
    let output = MassTagService::apply(
        &runtime.ctx(),
        1,
        ADMIN_USER_ID,
        MassTagApplyInput {
            page_ids: Vec::new(),
            ..rename_old_to_new("Retagged")
        },
    )
    .await
    .unwrap();
    assert!(output.updated_page_ids.is_empty());
    assert_eq!(output.total_updated, 0);
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[tokio::test]
async fn a_preview_lists_the_matching_pages_whose_tags_would_change() {
    let candidate = |page_id: i64, slug: &str, tags: &[&str]| {
        row([
            ("page_id", Value::from(page_id)),
            ("slug", Value::from(slug)),
            ("latest_revision_id", Value::from(page_id * 100)),
            ("tags", Value::from(owned(tags))),
        ])
    };
    let runtime = TestDatabase::new()
        .rows(
            "FROM page p",
            [
                candidate(11, "first", &["scp", "old"]),
                candidate(12, "second", &["scp"]),
                candidate(13, "third", &["old", "archived"]),
            ],
        )
        .start()
        .await;
    let preview = async |ctx: &ServiceContext<'_>| {
        MassTagService::preview(
            ctx,
            1,
            MassTagPreviewInput {
                criteria: MassTagCriteria {
                    exclude_tags: owned(&["archived"]),
                    ..Default::default()
                },
                operation: rename_old_to_new("").operation,
            },
        )
        .await
    };
    let output = preview(&runtime.ctx()).await.unwrap();
    assert_eq!(output.total_affected, 1);
    assert_eq!(
        output.affected_pages,
        [MassTagPageDiff {
            page_id: 11,
            slug: "first".to_owned(),
            latest_revision_id: 1100,
            before_tags: owned(&["scp", "old"]),
            after_tags: owned(&["scp", "new"]),
        }]
    );
    assert_eq!(
        output.lock_token,
        compute_preview_lock_token(
            1,
            &[MassTagPageSnapshot {
                page_id: 11,
                latest_revision_id: 1100,
                current_tags: owned(&["scp", "old"]),
            }]
        )
    );
    assert_eq!(runtime.assert_every_failure_is_reported(preview).await, 1);
}

#[test]
fn a_blank_category_means_the_default_one_and_required_tags_must_be_present() {
    let criteria = MassTagCriteria {
        categories: owned(&[" "]),
        include_tags: owned(&["scp"]),
        ..Default::default()
    };
    let scp = owned(&["scp"]);
    assert!(matches_mass_tag_criteria(1, "scp-173", &scp, &criteria));
    assert!(!matches_mass_tag_criteria(1, "tale:one", &scp, &criteria));
    assert!(!matches_mass_tag_criteria(1, "scp-173", &[], &criteria));
}

#[test]
fn tags_that_become_equal_are_kept_once() {
    let operation = rename_old_to_new("").operation;
    assert_eq!(
        compute_updated_tags(&owned(&["SCP", "scp", "old", "new"]), &operation),
        Some(owned(&["scp", "new"]))
    );
}
