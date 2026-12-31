/*
 * services/page/service/lease_tests.rs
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
use crate::models::page_edit_lock::Model as EditLock;
use crate::models::{page_category, page_lock, platform_setting, site, text};
use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
use crate::services::context::test_state::{
    inserted_id_row, sample_category, sample_page, sample_revision, sample_site,
    sample_text,
};
use crate::types::PageLockType;
use serde_json::json;
use std::net::Ipv4Addr;
use time::Duration;

const EDITOR: i64 = 50;
const SITE_BY_ID: &str = "FROM \"site\" WHERE \"site\".\"site_id\"";

fn live_lock(
    mode: PageEditLockMode,
    section_index: Option<i32>,
    base_revision_id: Option<i64>,
) -> EditLock {
    EditLock {
        page_edit_lock_id: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        expires_at: now() + Duration::hours(1),
        lock_id: 100,
        lock_secret: "secret".to_owned(),
        mode,
        section_index,
        base_revision_id,
        page_id: 10,
        user_id: EDITOR,
    }
}

fn expired(lock: EditLock) -> EditLock {
    EditLock {
        expires_at: now() - Duration::hours(1),
        ..lock
    }
}

fn gone(lock: EditLock) -> EditLock {
    EditLock {
        expires_at: OffsetDateTime::UNIX_EPOCH,
        ..lock
    }
}

fn rival(mode: PageEditLockMode, section_index: Option<i32>) -> EditLock {
    EditLock {
        page_edit_lock_id: 2,
        lock_id: 101,
        user_id: 51,
        ..live_lock(mode, section_index, None)
    }
}

fn lease(mode: PageEditLockMode, section_index: Option<i32>) -> EditPageLease {
    EditPageLease {
        lock_id: 100,
        lock_secret: "secret".to_owned(),
        mode,
        section_index,
    }
}

fn save(
    lease: EditPageLease,
    last_revision_id: i64,
    body: EditPageBody,
) -> EditPage<'static> {
    EditPage {
        site_id: 1,
        page: Reference::Id(10),
        last_revision_id,
        revision_comments: "a comment".to_owned(),
        user_id: EDITOR,
        body,
        ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
        bypass_filter: false,
        confirm_redirect: false,
        lease: Some(lease),
        system_writer: false,
    }
}

fn new_source(source: &str) -> EditPageBody {
    EditPageBody {
        wikitext: Maybe::Set(source.to_owned()),
        ..Default::default()
    }
}

fn new_secondary_title() -> EditPageBody {
    EditPageBody {
        secondary_title: Maybe::Set(Some("Subtitle".to_owned())),
        ..Default::default()
    }
}

fn revision_with(
    revision_type: PageRevisionType,
    change: PageRevisionChange,
) -> PageRevisionModel {
    PageRevisionModel {
        revision_id: 21,
        revision_number: 1,
        revision_type,
        changes: vec![change.database_value().to_owned()],
        ..sample_revision()
    }
}

fn on_another_page() -> PageRevisionModel {
    PageRevisionModel {
        page_id: 11,
        ..sample_revision()
    }
}

/// Adds everything a save reads and writes to the rules that a test wants to answer differently.
fn page_under_edit(
    overrides: TestDatabase,
    source: &str,
    locks: Vec<EditLock>,
) -> TestDatabase {
    let no = || Value::from(false);
    overrides
        .rows::<PageModel>("\"slug\" = 'nav:", [])
        .rows::<PageModel>("\"slug\" = '_template'", [])
        .rows(
            "FROM \"page_vote\"",
            [row([
                ("count", Value::from(0_i64)),
                ("sum", Value::from(None::<i64>)),
            ])],
        )
        .rows::<text::Model>("SELECT \"text\".\"hash\" FROM", [])
        .rows("FROM \"text\"", [sample_text(source)])
        .rows(["FROM \"page_edit_lock\"", "\"page_id\" = 10"], locks)
        .rows("FROM \"page\"", [sample_page()])
        .rows("FROM \"page_revision\"", [sample_revision()])
        .rows::<page_category::Model>("\"top_bar_page\" = ", [])
        .rows("FROM \"page_category\"", [sample_category("_default")])
        .rows(
            SITE_BY_ID,
            [site::Model {
                enable_append_editing: true,
                ..sample_site()
            }],
        )
        .rows(
            "FROM \"platform_setting\"",
            [platform_setting::Model {
                key: "monitoring".to_owned(),
                value: json!({ "enabled": false }),
                updated_at: OffsetDateTime::UNIX_EPOCH,
                updated_by: None,
            }],
        )
        .rows(
            "AS missing,",
            [row([
                ("external", no()),
                ("missing", no()),
                ("present", no()),
            ])],
        )
        .rows("AS unchanged", [row([("unchanged", Value::from(true))])])
        .rows(
            "INSERT INTO \"page_revision\"",
            [revision_with(
                PageRevisionType::Regular,
                PageRevisionChange::Wikitext,
            )],
        )
        .rows("UPDATE \"page_revision\"", [sample_revision()])
        .rows(
            "UPDATE \"page\" SET",
            [PageModel {
                latest_revision_id: Some(21),
                ..sample_page()
            }],
        )
        .rows(
            "INSERT INTO \"audit_log\"",
            [inserted_id_row("event_id", 1)],
        )
}

fn denials(runtime: &TestRuntime, cause: PageEditDenialCause) -> usize {
    let key = format!("page-edit-denied:1:10:edit:{}:user:{EDITOR}", cause.value());
    runtime.count([key.as_str()])
}

#[tokio::test]
async fn a_metadata_save_releases_its_lock_and_reports_every_database_failure() {
    let runtime = page_under_edit(
        TestDatabase::new(),
        "source",
        vec![live_lock(PageEditLockMode::Page, None, Some(20))],
    )
    .start()
    .await;
    let input = || {
        save(
            lease(PageEditLockMode::Page, None),
            20,
            new_secondary_title(),
        )
    };

    let output = PageService::edit(&runtime.ctx(), input()).await.unwrap();
    let output = output.expect("a new secondary title makes a revision");
    assert_eq!((output.revision_id, output.revision_number), (21, 1));
    assert!(!output.lock_recreated);
    assert_eq!(
        runtime.count(["INSERT INTO \"page_revision\"", "'Subtitle'", "'a comment'"]),
        1,
    );
    assert_eq!(
        runtime.count(["UPDATE \"page_edit_lock\"", "\"page_edit_lock_id\" IN (1)"]),
        1,
    );
    assert_eq!(
        runtime.count(["UPDATE \"page\" SET", "\"latest_revision_id\" = 21"]),
        1,
    );
    assert_eq!(
        runtime.count(["INSERT INTO \"audit_log\"", "'page.edit'"]),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageService::edit(ctx, input()).await
        })
        .await;
    assert!(failed >= 20, "{failed}");
}

#[tokio::test]
async fn each_lease_mode_stores_the_whole_page_with_its_own_part_replaced() {
    let cases = [
        (PageEditLockMode::Page, None, false, "all new", "all new"),
        (
            PageEditLockMode::Append,
            None,
            true,
            "more",
            "+ One\\nold\\n+ Two\\nkept\\nmore",
        ),
        (
            PageEditLockMode::Section,
            Some(0),
            false,
            "+ One\nnew",
            "+ One\\nnew\\n+ Two\\nkept",
        ),
    ];
    for (mode, section_index, recreated, written, stored) in cases {
        let live = live_lock(mode, section_index, Some(20));
        let lock = if recreated { expired(live) } else { live };
        let runtime =
            page_under_edit(TestDatabase::new(), "+ One\nold\n+ Two\nkept", vec![lock])
                .start()
                .await;
        let body = EditPageBody {
            title: Maybe::Set("Other title".to_owned()),
            alt_title: Maybe::Set(Some("Other alt title".to_owned())),
            ..new_source(written)
        };

        let output =
            PageService::edit(&runtime.ctx(), save(lease(mode, section_index), 20, body))
                .await
                .unwrap()
                .expect("new source makes a revision");
        assert_eq!(output.revision_id, 21, "{mode:?}");
        assert_eq!(output.lock_recreated, recreated, "{mode:?}");
        assert!(output.parser_errors.is_some(), "{mode:?}");
        assert_eq!(
            runtime.count(["INSERT INTO \"text\"", &format!("'{stored}'")]),
            1,
            "{mode:?}",
        );
        let whole_page = usize::from(mode == PageEditLockMode::Page);
        for title in ["'Other title'", "'Other alt title'"] {
            assert_eq!(
                runtime.count(["INSERT INTO \"page_revision\"", title]),
                whole_page,
                "{mode:?} {title}",
            );
        }
    }
}

#[tokio::test]
async fn a_save_without_changes_rerenders_and_releases_but_makes_no_revision() {
    for (mode, section_index) in [
        (PageEditLockMode::Page, None),
        (PageEditLockMode::Append, None),
        (PageEditLockMode::Section, Some(0)),
    ] {
        let runtime = page_under_edit(
            TestDatabase::new(),
            "+ One\nold",
            vec![live_lock(mode, section_index, Some(20))],
        )
        .start()
        .await;
        let input = save(lease(mode, section_index), 20, EditPageBody::default());

        let output = PageService::edit(&runtime.ctx(), input).await.unwrap();
        assert!(output.is_none(), "{mode:?}");
        assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
        assert_eq!(runtime.count("UPDATE \"page_revision\""), 1);
        assert_eq!(runtime.count("UPDATE \"page_edit_lock\""), 1);
        assert_eq!(runtime.count("UPDATE \"page\" SET"), 1);
        assert_eq!(
            runtime.count(["UPDATE \"page\" SET", "\"latest_revision_id\" = "]),
            0,
        );
    }
}

#[tokio::test]
async fn a_lease_that_no_longer_protects_the_page_is_refused() {
    let page_lock = |base| live_lock(PageEditLockMode::Page, None, base);
    let rival = || rival(PageEditLockMode::Page, None);
    let elsewhere = EditLock {
        page_id: 11,
        ..page_lock(None)
    };
    let wrong_secret = EditLock {
        lock_secret: "other".to_owned(),
        ..page_lock(None)
    };
    let wrong_user = EditLock {
        user_id: 51,
        ..page_lock(None)
    };
    let conflict = ErrorType::PageEditLockConflict;
    let not_latest = ErrorType::NotLatestRevisionId;
    let source_changed = "the source changed after edit lock 100 took its base";
    let cases = [
        (
            vec![page_lock(Some(19))],
            vec![],
            20,
            &conflict,
            source_changed,
        ),
        (
            vec![page_lock(None), rival()],
            vec![],
            20,
            &conflict,
            "another live edit lock conflicting with lock 100",
        ),
        (
            vec![],
            vec![elsewhere],
            20,
            &conflict,
            "lock 100 does not belong to page ID 10",
        ),
        (
            vec![],
            vec![],
            20,
            &conflict,
            "lock 100 is not a known lease",
        ),
        (
            vec![wrong_secret],
            vec![],
            20,
            &conflict,
            "not a valid lock held by user ID 50",
        ),
        (
            vec![wrong_user],
            vec![],
            20,
            &conflict,
            "not a valid lock held by user ID 50",
        ),
        (
            vec![expired(page_lock(Some(19)))],
            vec![],
            20,
            &not_latest,
            source_changed,
        ),
        (
            vec![gone(page_lock(Some(19)))],
            vec![],
            19,
            &not_latest,
            source_changed,
        ),
        (
            vec![gone(page_lock(Some(20)))],
            vec![],
            19,
            &conflict,
            source_changed,
        ),
        (
            vec![expired(page_lock(None)), rival()],
            vec![],
            20,
            &conflict,
            "a live edit lock conflicting with the presented lock 100",
        ),
    ];
    for (locks, locks_elsewhere, presented, expected, message) in cases {
        let overrides = TestDatabase::new()
            .rows::<PageRevisionModel>(
                ["FROM \"page_revision\"", "\"revision_id\" = 19"],
                [],
            )
            .rows(
                ["FROM \"page_edit_lock\"", "\"lock_id\" = 100"],
                locks_elsewhere,
            );
        let runtime = page_under_edit(overrides, "source", locks).start().await;
        let input = save(
            lease(PageEditLockMode::Page, None),
            presented,
            new_source("new source"),
        );

        let error = PageService::edit(&runtime.ctx(), input).await.unwrap_err();
        assert!(
            exn_any_error(&error, |error| error.error_type == *expected),
            "{expected:?}: {error:?}",
        );
        assert!(
            format!("{error:?}").contains(message),
            "{message}: {error:?}"
        );
        assert_eq!(
            denials(&runtime, PageEditDenialCause::EditLease),
            usize::from(*expected == conflict),
            "{message}",
        );
        assert_eq!(runtime.count("INSERT INTO \"text\""), 0, "{message}");
    }
}

#[tokio::test]
async fn a_lease_with_a_mode_or_section_mismatch_is_refused() {
    for (stored_mode, stored_section, presented_mode, presented_section) in [
        (
            PageEditLockMode::Section,
            Some(0),
            PageEditLockMode::Page,
            None,
        ),
        (
            PageEditLockMode::Section,
            Some(1),
            PageEditLockMode::Section,
            Some(0),
        ),
    ] {
        let runtime = page_under_edit(
            TestDatabase::new(),
            "+ One\nold\n+ Two\nkept",
            vec![live_lock(stored_mode, stored_section, Some(20))],
        )
        .start()
        .await;
        let error = PageService::edit(
            &runtime.ctx(),
            save(
                lease(presented_mode, presented_section),
                20,
                new_source("new source"),
            ),
        )
        .await
        .unwrap_err();
        assert!(exn_any_error(&error, |error| {
            error.error_type == ErrorType::PageEditLockConflict
        }));
        assert!(format!("{error:?}").contains("does not match"));
        assert_eq!(runtime.count("INSERT INTO \"text\""), 0);
        assert_eq!(denials(&runtime, PageEditDenialCause::EditLease), 1);
    }
}

#[tokio::test]
async fn an_append_lease_survives_other_section_locks_and_its_own_expiry() {
    let append = || live_lock(PageEditLockMode::Append, None, None);
    for (lock, recreated) in [
        (append(), false),
        (expired(append()), true),
        (gone(append()), true),
    ] {
        let section = rival(PageEditLockMode::Section, Some(0));
        let runtime = page_under_edit(TestDatabase::new(), "source", vec![lock, section])
            .start()
            .await;
        let decision = PageService::decide_lease_save(
            &runtime.ctx(),
            10,
            EDITOR,
            &lease(PageEditLockMode::Append, None),
            20,
            &sample_revision(),
        )
        .await
        .unwrap();
        assert_eq!(
            (decision.lock_recreated, decision.release_row_id),
            (recreated, 1),
        );
    }
}

#[tokio::test]
async fn a_partial_save_that_does_not_fit_the_site_or_the_page_is_refused() {
    let too_long = "x".repeat(MAX_PAGE_SOURCE_LENGTH);
    let cases = [
        (
            PageEditLockMode::Append,
            None,
            false,
            "more",
            "append editing is disabled for this site",
        ),
        (
            PageEditLockMode::Section,
            Some(0),
            false,
            "more",
            "section editing is disabled for this site",
        ),
        (
            PageEditLockMode::Section,
            None,
            true,
            "more",
            "last revision verification failed",
        ),
        (
            PageEditLockMode::Section,
            Some(7),
            true,
            "more",
            "last revision verification failed",
        ),
        (
            PageEditLockMode::Append,
            None,
            true,
            too_long.as_str(),
            "exceeds the maximum of 200001 characters",
        ),
    ];
    for (mode, section_index, enabled, written, message) in cases {
        let overrides = TestDatabase::new().rows(
            SITE_BY_ID,
            [site::Model {
                enable_append_editing: enabled,
                enable_section_editing: enabled,
                ..sample_site()
            }],
        );
        let locks = vec![live_lock(mode, section_index, Some(20))];
        let runtime = page_under_edit(overrides, "+ One\nold", locks)
            .start()
            .await;
        let input = save(lease(mode, section_index), 20, new_source(written));

        let error = PageService::edit(&runtime.ctx(), input).await.unwrap_err();
        assert!(
            format!("{error:?}").contains(message),
            "{message}: {error:?}"
        );
        assert_eq!(runtime.count("INSERT INTO \"text\""), 0, "{message}");
        assert_eq!(runtime.count("UPDATE \"page_edit_lock\""), 0, "{message}");
    }
}

#[tokio::test]
async fn a_page_deleted_while_saving_is_not_written() {
    let overrides =
        TestDatabase::new().rows::<PageModel>(["FROM \"page\"", "FOR UPDATE"], []);
    let locks = vec![live_lock(PageEditLockMode::Page, None, None)];
    let runtime = page_under_edit(overrides, "source", locks).start().await;
    let input = save(
        lease(PageEditLockMode::Page, None),
        20,
        new_source("new source"),
    );

    let error = PageService::edit(&runtime.ctx(), input).await.unwrap_err();
    assert_eq!(error.error_type, ErrorType::Page);
    assert!(
        format!("{error:?}")
            .contains("page ID 10 was deleted before the edit could proceed")
    );
    assert_eq!(runtime.count("INSERT INTO"), 0);
}

#[tokio::test]
async fn a_lease_does_not_open_a_locked_page() {
    let overrides = TestDatabase::new().rows(
        "FROM \"page_lock\"",
        [page_lock::Model {
            page_lock_id: 3,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            expires_at: None,
            from_wikidot: false,
            lock_type: PageLockType::PermissionOnly,
            page_id: 10,
            user_id: 51,
            reason: "finished".to_owned(),
            allowed_role_ids: Vec::new(),
        }],
    );
    let locks = vec![live_lock(PageEditLockMode::Page, None, None)];
    let runtime = page_under_edit(overrides, "source", locks).start().await;
    let input = save(
        lease(PageEditLockMode::Page, None),
        20,
        new_source("new source"),
    );

    let error = PageService::edit(&runtime.ctx(), input).await.unwrap_err();
    assert_eq!(error.error_type, ErrorType::PermissionDenied);
    assert_eq!(denials(&runtime, PageEditDenialCause::PageLock), 1);
    assert_eq!(denials(&runtime, PageEditDenialCause::EditLease), 0);
    assert_eq!(runtime.count("INSERT INTO \"text\""), 0);
    assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
}

#[tokio::test]
async fn a_page_lease_is_stale_only_after_a_source_change_or_with_an_unusable_base() {
    let later = |change| vec![revision_with(PageRevisionType::Regular, change)];
    let cases = [
        (None, vec![], vec![], false),
        (Some(20), vec![], vec![], true),
        (Some(20), vec![on_another_page()], vec![], true),
        (Some(20), vec![sample_revision()], vec![], false),
        (
            Some(20),
            vec![sample_revision()],
            later(PageRevisionChange::Wikitext),
            true,
        ),
        (
            Some(20),
            vec![sample_revision()],
            later(PageRevisionChange::Title),
            false,
        ),
    ];
    for (index, (base_revision_id, base, later, moved)) in cases.into_iter().enumerate() {
        let runtime = TestDatabase::new()
            .rows(["FROM \"page_revision\"", "\"revision_id\" = 20"], base)
            .rows(["FROM \"page_revision\"", "\"revision_number\" > 0"], later)
            .start()
            .await;
        let result = PageService::lease_base_moved(
            &runtime.ctx(),
            10,
            base_revision_id,
            PageEditLockMode::Page,
            None,
            &sample_revision(),
        )
        .await;
        assert_eq!(result.unwrap(), moved, "case {index}");
    }
}

#[tokio::test]
async fn a_section_lease_is_stale_only_when_its_own_section_differs_or_is_missing() {
    let source = "+ One\nold\n+ Two\nkept";
    let base = || vec![sample_revision()];
    let cases = [
        (None, Some(0), base(), source, true),
        (Some(20), None, base(), source, true),
        (Some(20), Some(0), vec![], source, true),
        (Some(20), Some(0), vec![on_another_page()], source, true),
        (Some(20), Some(0), base(), source, false),
        (
            Some(20),
            Some(0),
            base(),
            "+ One\nold\n+ Two\nedited",
            false,
        ),
        (Some(20), Some(1), base(), "+ One\nold\n+ Two\nedited", true),
        (Some(20), Some(1), base(), "+ One\nold", true),
    ];
    for (index, (base_revision_id, section_index, base, latest, moved)) in
        cases.into_iter().enumerate()
    {
        let runtime = TestDatabase::new()
            .rows_once("FROM \"text\"", [sample_text(source)])
            .rows("FROM \"text\"", [sample_text(latest)])
            .rows("FROM \"page_revision\"", base)
            .start()
            .await;
        let result = PageService::section_moved(
            &runtime.ctx(),
            10,
            base_revision_id,
            section_index,
            &sample_revision(),
        )
        .await;
        assert_eq!(result.unwrap(), moved, "case {index}");
    }

    let runtime = TestDatabase::new()
        .rows("FROM \"text\"", [sample_text(source)])
        .rows("FROM \"page_revision\"", base())
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageService::section_moved(ctx, 10, Some(20), Some(0), &sample_revision())
                .await
        })
        .await;
    assert_eq!(failed, 3);
}

async fn record_parent(ctx: &ServiceContext<'_>) -> Result<CreatePageRevisionOutput> {
    PageService::record_parent_metadata_revision(
        ctx,
        1,
        Reference::Id(10),
        Reference::from("parent-page"),
        EDITOR,
    )
    .await
}

#[tokio::test]
async fn setting_a_parent_records_a_revision_that_names_the_parent() {
    let overrides = TestDatabase::new().rows(
        ["FROM \"page\"", "\"slug\" = 'parent-page'"],
        [PageModel {
            page_id: 12,
            slug: "parent-page".to_owned(),
            ..sample_page()
        }],
    );
    let runtime = page_under_edit(overrides, "source", Vec::new())
        .start()
        .await;
    let output = record_parent(&runtime.ctx()).await.unwrap();
    assert_eq!((output.revision_id, output.revision_number), (21, 1));
    assert_eq!(
        runtime.count([
            "INSERT INTO \"page_revision\"",
            "Parent page set to: ",
            "parent-page",
        ]),
        1,
    );
    assert_eq!(
        runtime.count([
            "UPDATE \"page\" SET",
            "\"latest_revision_id\" = 21",
            "\"page_id\" = 10",
        ]),
        1,
    );

    let failed = runtime
        .assert_every_failure_is_reported(record_parent)
        .await;
    assert!(failed >= 10, "{failed}");
}

#[tokio::test]
async fn a_move_may_start_from_an_older_revision_only_if_the_page_kept_its_place() {
    let regular = PageRevisionType::Regular;
    let base = || vec![sample_revision()];
    let later = |kind, change| vec![revision_with(kind, change)];
    let cases = [
        (21, vec![], vec![], true),
        (20, vec![], vec![], false),
        (20, vec![on_another_page()], vec![], false),
        (
            20,
            base(),
            later(regular, PageRevisionChange::Wikitext),
            true,
        ),
        (20, base(), later(regular, PageRevisionChange::Slug), false),
        (
            20,
            base(),
            later(PageRevisionType::Move, PageRevisionChange::Title),
            false,
        ),
        (
            20,
            base(),
            later(PageRevisionType::Delete, PageRevisionChange::Title),
            false,
        ),
        (
            20,
            base(),
            later(PageRevisionType::Undelete, PageRevisionChange::Title),
            false,
        ),
    ];
    for (index, (presented, base, later, accepted)) in cases.into_iter().enumerate() {
        let runtime = TestDatabase::new()
            .rows(["FROM \"page_revision\"", "\"revision_id\" = 20"], base)
            .rows(["FROM \"page_revision\"", "\"revision_number\" > 0"], later)
            .start()
            .await;
        let result = PageService::check_move_base_after_lock(
            &runtime.ctx(),
            10,
            Some(21),
            presented,
        )
        .await;
        let refusal = result.err().map(|error| error.error_type.clone());
        let expected = (!accepted).then_some(ErrorType::NotLatestRevisionId);
        assert_eq!(refusal, expected, "case {index}");
    }

    let runtime = TestDatabase::new()
        .rows("\"revision_id\" = 20", base())
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageService::check_move_base_after_lock(ctx, 10, Some(21), 20).await
        })
        .await;
    assert_eq!(failed, 2);
}
