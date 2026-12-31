/*
 * services/mass_rename/service/apply_tests.rs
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
use crate::hash::k12_hash;
use crate::models::{page_move_history, page_revision, platform_setting};
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{
    inserted_id_row, sample_category, sample_page, sample_revision, sample_site,
    sample_text,
};
use sea_orm::Value;
use time::OffsetDateTime;

const TARGET: i64 = 10;
const OLD_SOURCE: &str = "[[[old-name]]]";
const NEW_SOURCE: &str = "[[[new-name]]]";

fn stored_page(page_id: i64, slug: &str) -> PageModel {
    PageModel {
        page_id,
        slug: slug.to_owned(),
        latest_revision_id: Some(page_id * 100),
        ..sample_page()
    }
}

fn revision(page_id: i64, wikitext: &str) -> page_revision::Model {
    page_revision::Model {
        revision_id: page_id * 100,
        page_id,
        slug: "old-name".to_owned(),
        wikitext_hash: k12_hash(wikitext.as_bytes()).to_vec(),
        ..sample_revision()
    }
}

/// Pages 11 and 12 link to the target, but page 12 turns out to use the new name by the time it is edited.
fn linked_pages() -> TestDatabase {
    let target = || stored_page(TARGET, "old-name");
    let first = || stored_page(11, "first");
    let second = || stored_page(12, "second");
    let unmonitored = platform_setting::Model {
        key: "monitoring".to_owned(),
        value: serde_json::json!({ "enabled": false }),
        updated_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
    };
    let recorded_move = page_move_history::Model {
        page_move_history_id: 1,
        site_id: 1,
        page_id: TARGET,
        revision_id: 1001,
        moved_by_user_id: ADMIN_USER_ID,
        moved_at: OffsetDateTime::UNIX_EPOCH,
        from_category_id: 5,
        from_slug: "old-name".to_owned(),
        to_category_id: 5,
        to_slug: "new-name".to_owned(),
    };
    TestDatabase::new()
        .rows(["FROM \"page\"", "\"page_id\" = 10"], [target()])
        .rows(["FROM \"page\"", "\"page_id\" = 11"], [first()])
        .rows(["FROM \"page\"", "\"page_id\" = 12"], [second()])
        .rows(["FROM \"page\"", "FOR UPDATE"], [first(), second()])
        .rows(["UPDATE \"page\"", "\"page_id\" = 10"], [target()])
        .rows(["UPDATE \"page\"", "\"page_id\" = 11"], [first()])
        .rows(["UPDATE \"page\"", "\"page_id\" = 12"], [second()])
        .rows(
            "SELECT DISTINCT \"page_connection\"",
            [11_i64, 12].map(|id| row([("from_page_id", Value::from(id))])),
        )
        .rows(["FROM \"text\"", "\"contents\""], [sample_text(OLD_SOURCE)])
        .rows(
            ["FROM \"page_revision\"", "DISTINCT ON"],
            [revision(11, OLD_SOURCE), revision(12, OLD_SOURCE)],
        )
        .rows(
            ["FROM \"page_revision\"", "\"page_id\" = 10"],
            [revision(TARGET, OLD_SOURCE)],
        )
        .rows(
            ["FROM \"page_revision\"", "\"page_id\" = 11"],
            [revision(11, OLD_SOURCE)],
        )
        .rows(
            ["FROM \"page_revision\"", "\"page_id\" = 12"],
            [revision(12, NEW_SOURCE)],
        )
        .rows_once(
            "INSERT INTO \"page_revision\"",
            [page_revision::Model {
                revision_id: 1001,
                ..revision(TARGET, OLD_SOURCE)
            }],
        )
        .rows(
            "INSERT INTO \"page_revision\"",
            [page_revision::Model {
                revision_id: 1101,
                ..revision(11, NEW_SOURCE)
            }],
        )
        .rows("UPDATE \"page_revision\"", [revision(12, NEW_SOURCE)])
        .rows("INSERT INTO \"page_move_history\"", [recorded_move])
        .rows(
            ["FROM \"page_category\"", "\"category_id\" = 5"],
            [sample_category("_default")],
        )
        .rows(
            ["FROM \"page_category\"", "\"slug\" = '_default'"],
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

fn rename_to(
    new_slug: &str,
    lock_token: Option<String>,
    revision_comments: &str,
) -> MassRenameApplyInput<'static> {
    MassRenameApplyInput {
        page: Reference::Id(TARGET),
        new_slug: new_slug.to_owned(),
        last_revision_id: TARGET * 100,
        lock_token,
        revision_comments: Some(revision_comments.to_owned()),
        ip_address: SYSTEM_IP_ADDRESS,
    }
}

#[tokio::test]
async fn a_rename_moves_the_page_and_rewrites_the_links_to_it() {
    let previewed =
        compute_mass_rename_lock_token(1, TARGET, 1000, &[(11, 1100), (12, 1200)]);
    for (lock_token, comments, stored_comments) in [
        (Some(previewed), "Renamed by staff", "'Renamed by staff'"),
        (None, "  ", "Mass rename "),
    ] {
        let runtime = linked_pages().start().await;
        let output = MassRenameService::apply(
            &runtime.ctx(),
            1,
            ADMIN_USER_ID,
            rename_to("New Name", lock_token, comments),
        )
        .await
        .unwrap();
        assert_eq!(output.target_page_id, TARGET);
        assert_eq!(output.old_slug, "old-name");
        assert_eq!(output.new_slug, "new-name");
        assert_eq!(output.move_revision_id, 1001);
        assert_eq!(output.updated_page_ids, [11]);
        assert_eq!(output.total_updated_pages, 1);
        assert_eq!(output.total_replacements, 1);

        let revisions = "INSERT INTO \"page_revision\"";
        assert_eq!(runtime.count(revisions), 2);
        assert_eq!(runtime.count([revisions, stored_comments]), 1);
        assert_eq!(
            runtime.count([revisions, "Update references after mass rename"]),
            1
        );
        assert_eq!(
            runtime.count([
                "INSERT INTO \"page_move_history\"",
                "'old-name'",
                "'new-name'",
            ]),
            1
        );
        assert_eq!(
            runtime.count(["INSERT INTO \"text\"", "'[[[new-name]]]'"]),
            2
        );
    }
}

#[tokio::test]
async fn a_new_slug_that_is_empty_once_normalized_is_refused() {
    let runtime = TestDatabase::new().start().await;
    let ctx = runtime.ctx();
    let previewed = MassRenameService::preview(
        &ctx,
        1,
        MassRenamePreviewInput {
            page: Reference::Id(TARGET),
            new_slug: " ! ".to_owned(),
        },
    )
    .await
    .unwrap_err();
    let applied =
        MassRenameService::apply(&ctx, 1, ADMIN_USER_ID, rename_to(" ! ", None, ""))
            .await
            .unwrap_err();
    for error in [previewed, applied] {
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.to_string().contains("new_slug must not be empty"));
    }
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[tokio::test]
async fn a_page_without_a_revision_cannot_be_renamed() {
    let runtime = TestDatabase::new()
        .rows(
            "FROM \"page\"",
            [PageModel {
                latest_revision_id: None,
                ..stored_page(TARGET, "old-name")
            }],
        )
        .rows("\"site\".\"site_id\" = 1", [sample_site()])
        .start()
        .await;
    let ctx = runtime.ctx();
    let previewed = MassRenameService::preview(
        &ctx,
        1,
        MassRenamePreviewInput {
            page: Reference::Id(TARGET),
            new_slug: "new-name".to_owned(),
        },
    )
    .await
    .unwrap_err();
    let applied =
        MassRenameService::apply(&ctx, 1, ADMIN_USER_ID, rename_to("new-name", None, ""))
            .await
            .unwrap_err();
    for error in [previewed, applied] {
        assert_eq!(error.error_type, ErrorType::PageRevisionNotFound);
        assert!(
            error
                .to_string()
                .contains("page ID 10 has no latest revision")
        );
    }
}
