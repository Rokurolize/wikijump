/*
 * services/page_edit_lock/service/lease_tests.rs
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
use crate::models::{page, page_lock};
use crate::services::context::test_database::TestDatabase;
use crate::services::context::test_state::{sample_page, sample_site};
use crate::types::PageLockType;

const USER: i64 = 3;
const OTHER: i64 = 9;

fn lock(lock_id: i64, user_id: i64, seconds_left: i64) -> PageEditLockModel {
    PageEditLockModel {
        page_edit_lock_id: lock_id + 100,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        expires_at: now() + Duration::seconds(seconds_left),
        lock_id,
        lock_secret: "secret".to_owned(),
        mode: PageEditLockMode::Section,
        section_index: Some(1),
        base_revision_id: Some(20),
        page_id: 10,
        user_id,
    }
}

fn gone_lock() -> PageEditLockModel {
    PageEditLockModel {
        expires_at: GONE_SENTINEL,
        ..lock(7, USER, 0)
    }
}

fn lock_on_another_section() -> PageEditLockModel {
    PageEditLockModel {
        section_index: Some(2),
        ..lock(12, OTHER, 600)
    }
}

fn database(locks: impl IntoIterator<Item = PageEditLockModel>) -> TestDatabase {
    TestDatabase::new()
        .rows("FROM \"site\" WHERE \"site\".", [sample_site()])
        .rows("FROM \"page\"", [sample_page()])
        .rows(["FROM \"page_edit_lock\"", "\"page_id\" = 10"], locks)
        .rows("INSERT INTO \"page_edit_lock\"", [lock(8, USER, 900)])
        .rows("UPDATE \"page_edit_lock\"", [lock(7, USER, 900)])
}

fn acquire(
    mode: PageEditLockMode,
    section_index: Option<i32>,
) -> AcquirePageEditLock<'static> {
    AcquirePageEditLock {
        site_id: 1,
        page: Reference::Id(10),
        user_id: USER,
        mode,
        section_index,
    }
}

fn renew(
    mode: PageEditLockMode,
    section_index: Option<i32>,
) -> RenewPageEditLock<'static> {
    RenewPageEditLock {
        site_id: 1,
        page: Reference::Id(10),
        user_id: USER,
        lock_id: 7,
        lock_secret: "secret".to_owned(),
        mode,
        section_index,
    }
}

fn acquire_section() -> AcquirePageEditLock<'static> {
    acquire(PageEditLockMode::Section, Some(1))
}

fn renew_section() -> RenewPageEditLock<'static> {
    renew(PageEditLockMode::Section, Some(1))
}

fn release() -> ReleasePageEditLock<'static> {
    ReleasePageEditLock {
        site_id: 1,
        page: Reference::Id(10),
        user_id: USER,
        lock_id: 7,
        lock_secret: "secret".to_owned(),
    }
}

fn fails_with<T>(result: Result<T>, expected: ErrorType) -> bool {
    result.is_err_and(|error| exn_any_error(&error, |error| error.error_type == expected))
}

#[tokio::test]
async fn a_section_lock_is_granted_beside_expired_locks_and_other_sections() {
    let runtime = database([lock(9, OTHER, -60), lock_on_another_section()])
        .start()
        .await;
    let output = PageEditLockService::acquire(&runtime.ctx(), acquire_section())
        .await
        .unwrap();
    assert!(output.conflicts.is_empty());
    let grant = output.grant.unwrap();
    assert_eq!(
        (
            grant.lock_id,
            grant.lock_secret.as_str(),
            grant.base_revision_id
        ),
        (8, "secret", Some(20)),
    );
    assert_eq!(
        runtime.count(["INSERT INTO \"page_edit_lock\"", "'section'"]),
        1
    );
    assert_eq!(runtime.count("UPDATE \"page_edit_lock\""), 0);
}

#[tokio::test]
async fn a_live_conflicting_lock_refuses_the_grant_and_tells_who_holds_it() {
    let runtime = database([lock(9, OTHER, 600), lock_on_another_section()])
        .start()
        .await;
    let output = PageEditLockService::acquire(&runtime.ctx(), acquire_section())
        .await
        .unwrap();
    assert!(output.grant.is_none());
    assert_eq!(output.conflicts.len(), 1);
    let conflict = &output.conflicts[0];
    assert_eq!(conflict.user_id, OTHER);
    assert_eq!(conflict.mode, PageEditLockMode::Section);
    assert_eq!(conflict.section_index, Some(1));
    assert!((540..=600).contains(&conflict.seconds_remaining));
    assert_eq!(runtime.count("INSERT INTO"), 0);
}

#[tokio::test]
async fn forcing_a_lock_ends_only_the_conflicting_ones() {
    let runtime = database([lock(9, OTHER, 600), lock_on_another_section()])
        .start()
        .await;
    let output = PageEditLockService::force_acquire(&runtime.ctx(), acquire_section())
        .await
        .unwrap();
    assert_eq!(output.grant.unwrap().lock_id, 8);
    assert_eq!(
        runtime.count([
            "UPDATE \"page_edit_lock\"",
            "\"expires_at\" = '1970-01-01",
            "\"page_edit_lock_id\" IN (109)",
        ]),
        1,
    );
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageEditLockService::force_acquire(ctx, acquire_section()).await
        })
        .await;
    assert_eq!(failed, 7);
}

#[tokio::test]
async fn a_section_index_that_does_not_fit_the_mode_is_refused_before_any_query() {
    let runtime = database([]).start().await;
    let ctx = runtime.ctx();
    for (mode, section_index) in [
        (PageEditLockMode::Section, None),
        (PageEditLockMode::Section, Some(-1)),
        (PageEditLockMode::Page, Some(0)),
        (PageEditLockMode::Append, Some(0)),
    ] {
        let acquired =
            PageEditLockService::acquire(&ctx, acquire(mode, section_index)).await;
        assert!(fails_with(acquired, ErrorType::BadRequest));
        let renewed = PageEditLockService::renew(&ctx, renew(mode, section_index)).await;
        assert!(fails_with(renewed, ErrorType::BadRequest));
    }
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[tokio::test]
async fn an_append_lock_is_refused_when_the_site_disables_append_editing() {
    let runtime = database([]).start().await;
    let result = PageEditLockService::acquire(
        &runtime.ctx(),
        acquire(PageEditLockMode::Append, None),
    )
    .await;
    let feature = "append_editing".to_owned();
    assert!(fails_with(
        result,
        ErrorType::SiteFeatureDisabled { feature }
    ));
    assert_eq!(runtime.count("FROM \"page\""), 0);
}

#[tokio::test]
async fn a_locked_page_gives_no_edit_lock_to_a_user_who_cannot_bypass_it() {
    let runtime = database([lock(7, USER, 600)])
        .rows(
            "FROM \"page_lock\"",
            [page_lock::Model {
                page_lock_id: 1,
                created_at: OffsetDateTime::UNIX_EPOCH,
                updated_at: None,
                deleted_at: None,
                expires_at: None,
                from_wikidot: false,
                lock_type: PageLockType::PermissionOnly,
                page_id: 10,
                user_id: OTHER,
                reason: String::new(),
                allowed_role_ids: Vec::new(),
            }],
        )
        .start()
        .await;
    let ctx = runtime.ctx();
    let acquired = PageEditLockService::acquire(&ctx, acquire_section()).await;
    assert!(fails_with(acquired, ErrorType::PermissionDenied));
    let renewed = PageEditLockService::renew(&ctx, renew_section()).await;
    assert!(fails_with(renewed, ErrorType::PermissionDenied));
    assert_eq!(runtime.count("INSERT INTO"), 0);
    assert_eq!(runtime.count("UPDATE \"page_edit_lock\""), 0);
}

#[tokio::test]
async fn a_page_deleted_before_it_could_be_locked_gets_no_edit_lock() {
    let deleted = page::Model {
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..sample_page()
    };
    let runtime = TestDatabase::new()
        .rows(["FROM \"page\"", "FOR UPDATE"], [deleted])
        .rows("FROM \"page\"", [sample_page()])
        .start()
        .await;
    let error = PageEditLockService::acquire(
        &runtime.ctx(),
        acquire(PageEditLockMode::Page, None),
    )
    .await
    .unwrap_err();
    assert_eq!(error.error_type, ErrorType::Page);
    assert!(format!("{error:?}").contains("failed to lock page ID 10"));
    assert_eq!(runtime.count("INSERT INTO"), 0);
}

#[tokio::test]
async fn renewing_extends_a_live_lock_and_revives_an_expired_one() {
    for (seconds_left, recreated) in [(600, false), (-60, true)] {
        let runtime = database([lock(7, USER, seconds_left), lock_on_another_section()])
            .start()
            .await;
        let output = PageEditLockService::renew(&runtime.ctx(), renew_section())
            .await
            .unwrap();
        assert_eq!(output.lock_recreated, recreated);
        assert_eq!(output.lock_id, 7);
        assert_eq!(output.lock_secret, "secret");
        assert_eq!(output.base_revision_id, Some(20));
        assert!(output.expires_at > now());
        assert_eq!(
            runtime.count(["UPDATE \"page_edit_lock\"", "\"page_edit_lock_id\" = 107"]),
            1,
        );
        assert_eq!(runtime.count("INSERT INTO"), 0);
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                PageEditLockService::renew(ctx, renew_section()).await
            })
            .await;
        assert_eq!(failed, 5);
    }
}

#[tokio::test]
async fn renewing_a_lock_that_was_ended_makes_a_new_one() {
    let runtime = database([gone_lock(), lock_on_another_section()])
        .start()
        .await;
    let output = PageEditLockService::renew(&runtime.ctx(), renew_section())
        .await
        .unwrap();
    assert!(output.lock_recreated);
    assert_eq!(output.lock_id, 8);
    assert_eq!(output.base_revision_id, Some(20));
    assert_eq!(runtime.count("INSERT INTO \"page_edit_lock\""), 1);
    assert_eq!(runtime.count("UPDATE \"page_edit_lock\""), 0);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageEditLockService::renew(ctx, renew_section()).await
        })
        .await;
    assert_eq!(failed, 5);
}

#[tokio::test]
async fn a_lock_that_is_not_the_callers_or_was_superseded_cannot_be_renewed() {
    let with_another_secret = PageEditLockModel {
        lock_secret: "other".to_owned(),
        ..lock(7, USER, 600)
    };
    let on_another_page = PageEditLockModel {
        page_id: 11,
        ..lock(7, USER, 600)
    };
    for scenario in [
        database([with_another_secret]),
        database([lock(7, OTHER, 600)]),
        database([lock(7, USER, -60), lock(9, OTHER, 600)]),
        database([gone_lock(), lock(9, OTHER, 600)]),
        database([]),
        database([]).rows(
            ["FROM \"page_edit_lock\"", "\"lock_id\" = 7"],
            [on_another_page],
        ),
    ] {
        let runtime = scenario.start().await;
        let error = PageEditLockService::renew(&runtime.ctx(), renew_section())
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::PageEditLockConflict);
        assert_eq!(runtime.count("INSERT INTO"), 0);
        assert_eq!(runtime.count("UPDATE \"page_edit_lock\""), 0);
    }
}

#[tokio::test]
async fn a_failed_lookup_of_an_unknown_lock_is_not_reported_as_a_conflict() {
    let runtime = database([])
        .fails(["FROM \"page_edit_lock\"", "\"lock_id\" = 7"])
        .start()
        .await;
    let error = PageEditLockService::renew(&runtime.ctx(), renew_section())
        .await
        .unwrap_err();
    assert_eq!(error.error_type, ErrorType::Page);
}

#[tokio::test]
async fn releasing_ends_only_the_callers_own_lock_that_was_not_ended_yet() {
    for (ended, released) in [(1, true), (0, false)] {
        let runtime = TestDatabase::new()
            .rows("FROM \"page\"", [sample_page()])
            .affects("UPDATE \"page_edit_lock\"", ended)
            .start()
            .await;
        assert_eq!(
            PageEditLockService::release(&runtime.ctx(), release())
                .await
                .unwrap(),
            released,
        );
        assert_eq!(
            runtime.count([
                "SET \"expires_at\" = '1970-01-01",
                "\"page_id\" = 10",
                "\"lock_id\" = 7",
                "\"lock_secret\" = 'secret'",
                "\"user_id\" = 3",
                "\"expires_at\" <> '1970-01-01",
            ]),
            1,
        );
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                PageEditLockService::release(ctx, release()).await
            })
            .await;
        assert_eq!(failed, 2);
    }
}

#[test]
fn a_plus_sign_without_a_following_space_starts_no_section() {
    let text = "+not a heading\n+ One\nalpha";
    assert_eq!(extract_section(text, 0).as_deref(), Some("+ One\nalpha"));
    assert_eq!(extract_section(text, 1), None);
}
