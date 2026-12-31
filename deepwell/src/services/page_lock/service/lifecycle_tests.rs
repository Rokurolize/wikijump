/*
 * services/page_lock/service/lifecycle_tests.rs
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
use crate::models::page_hold;
use crate::services::context::PostCommitAction;
use crate::services::context::test_database::{TestDatabase, TestRuntime};
use crate::services::context::test_state::{inserted_id_row, sample_page};
use std::net::Ipv4Addr;
use time::OffsetDateTime;
use time::macros::datetime;

pub(super) const FUTURE: OffsetDateTime = datetime!(2100-01-01 00:00:00 UTC);
const PAST: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;
const IP_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const PAGE: Reference<'static> = Reference::Id(10);
const ACTOR: i64 = 1;
const TARGET: i64 = 6;

pub(super) fn lock() -> PageLockModel {
    PageLockModel {
        page_lock_id: 7,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        expires_at: None,
        from_wikidot: false,
        lock_type: PageLockType::PermissionOnly,
        page_id: 10,
        user_id: ACTOR,
        reason: "edit war".to_owned(),
        allowed_role_ids: Vec::new(),
    }
}

pub(super) fn whitelisted(user_id: i64) -> page_lock_whitelist::Model {
    page_lock_whitelist::Model {
        page_lock_whitelist_id: user_id,
        page_lock_id: 7,
        user_id,
        created_at: OffsetDateTime::UNIX_EPOCH,
    }
}

pub(super) fn release(
    page_lock_release_id: i64,
    expires_at: OffsetDateTime,
) -> PageLockReleaseModel {
    PageLockReleaseModel {
        page_lock_release_id,
        page_lock_id: 7,
        user_id: TARGET,
        created_by: ACTOR,
        created_at: OffsetDateTime::UNIX_EPOCH,
        expires_at,
        revoked_at: None,
        revoked_by: None,
        consumed_at: None,
        consumed_by_revision_id: None,
        reason: String::new(),
    }
}

pub(super) fn unlocked() -> TestDatabase {
    TestDatabase::new()
        .rows("FROM \"page\"", [sample_page()])
        .rows("INSERT INTO \"page_lock\"", [lock()])
        .rows(
            "UPDATE \"page_lock\"",
            [PageLockModel {
                updated_at: Some(FUTURE),
                ..lock()
            }],
        )
        .rows("INSERT INTO \"page_lock_release\"", [release(32, FUTURE)])
        .rows(
            "UPDATE \"page_lock_release\"",
            [PageLockReleaseModel {
                revoked_by: Some(ACTOR),
                ..release(31, FUTURE)
            }],
        )
        .rows(
            "INSERT INTO \"audit_log\"",
            [inserted_id_row("event_id", 1)],
        )
}

fn locked() -> TestDatabase {
    unlocked().rows("FROM \"page_lock\"", [lock()])
}

fn held(scenario: TestDatabase) -> TestDatabase {
    scenario.rows(
        "FROM \"page_hold\"",
        [page_hold::Model {
            page_hold_id: 3,
            page_id: 10,
            site_id: 1,
            user_id: 5,
            reason: "under review".to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            lifted_at: None,
            lifted_by_user_id: None,
        }],
    )
}

fn lock_input(override_existing: bool) -> CreatePageLockInput {
    CreatePageLockInput {
        page: PAGE,
        expires_at: Some(FUTURE),
        from_wikidot: false,
        lock_type: PageLockType::RoleOrPermissionOnly,
        reason: None,
        override_existing,
        ip_address: IP_ADDRESS,
    }
}

fn audited(runtime: &TestRuntime, event: &str) -> usize {
    runtime.count(["INSERT INTO \"audit_log\"", event])
}

fn assert_page_will_be_rerendered(ctx: &ServiceContext<'_>) {
    assert!(matches!(
        ctx.drain_post_commit_actions_vec().unwrap().as_slice(),
        [PostCommitAction::RerenderPage {
            id: PageId {
                site_id: 1,
                category_id: 5,
                page_id: 10,
            },
            depth: RerenderDepth(0),
            ..
        }]
    ));
}

#[test]
fn only_exact_system_slugs_are_seeded_with_a_lock() {
    for (slug, seeded) in [
        ("nav:side", true),
        ("_admin", true),
        ("nav:sidebar", false),
        ("start", false),
    ] {
        assert_eq!(
            PageLockService::is_seeded_system_page_slug(slug),
            seeded,
            "{slug}"
        );
    }
}

#[tokio::test]
async fn a_seeded_lock_belongs_to_the_system_user_and_never_expires() {
    let runtime = unlocked().start().await;
    let ctx = runtime.ctx();
    let created = PageLockService::create_seeded_lock(&ctx, 1, 10, IP_ADDRESS)
        .await
        .unwrap();
    assert_eq!(created, lock());
    assert_page_will_be_rerendered(&ctx);
    assert_eq!(
        runtime.count([
            "INSERT INTO \"page_lock\"",
            "'permission-only'",
            " -2,",
            "'System-generated page lock'",
        ]),
        1
    );
    assert_eq!(
        runtime.count(["INSERT INTO \"page_lock\"", "'2100-01-01"]),
        0
    );
    assert_eq!(audited(&runtime, "'page_lock.create'"), 1);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::create_seeded_lock(ctx, 1, 10, IP_ADDRESS).await
        })
        .await;
    assert_eq!(failed, 5);
}

#[tokio::test]
async fn a_second_lock_is_refused_while_the_first_is_active() {
    let runtime = locked().start().await;
    let ctx = runtime.ctx();
    let error = PageLockService::create(&ctx, 1, ACTOR, PAGE, lock_input(false))
        .await
        .unwrap_err();
    assert_eq!(error.error_type, ErrorType::PageLockExists);
    assert_eq!(runtime.count("UPDATE"), 0);
    assert_eq!(runtime.count("INSERT INTO"), 0);
    assert!(ctx.drain_post_commit_actions_vec().unwrap().is_empty());
}

#[tokio::test]
async fn overriding_a_lock_retires_the_old_one_with_its_exceptions() {
    let runtime = locked().start().await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::create_with_roles(
                ctx,
                1,
                ACTOR,
                PAGE,
                lock_input(true),
                vec![5, 2, 5, 0],
            )
            .await
        })
        .await;
    assert_eq!(failed, 10);
    for retired in [
        ["UPDATE \"page_lock\"", "\"deleted_at\" = '"],
        [
            "DELETE FROM \"page_lock_whitelist\"",
            "\"page_lock_id\" = 7",
        ],
        ["DELETE FROM \"page_lock_release\"", "\"page_lock_id\" = 7"],
    ] {
        assert_eq!(runtime.count(retired), 1, "{retired:?}");
    }
    assert_eq!(
        runtime.count([
            "INSERT INTO \"page_lock\"",
            "'role-or-permission-only'",
            "'2100-01-01",
            "ARRAY [2,5]",
        ]),
        1
    );
    assert_eq!(audited(&runtime, "'page_lock.remove'"), 1);
    assert_eq!(audited(&runtime, "'page_lock.create'"), 1);
}

#[tokio::test]
async fn a_held_page_keeps_its_lock() {
    let runtime = held(locked()).start().await;
    let ctx = runtime.ctx();
    let override_error = PageLockService::create(&ctx, 1, ACTOR, PAGE, lock_input(true))
        .await
        .unwrap_err();
    let remove_error = PageLockService::remove(&ctx, 1, ACTOR, PAGE, IP_ADDRESS)
        .await
        .unwrap_err();
    for error in [override_error, remove_error] {
        assert_eq!(error.error_type, ErrorType::PageLock);
        assert!(exn_any_error(&error, |cause| matches!(
            cause.error_type,
            ErrorType::PageHoldActive {
                page_hold_id: 3,
                ..
            }
        )));
    }
    assert_eq!(runtime.count("UPDATE"), 0);
    assert_eq!(runtime.count("DELETE FROM"), 0);
}

#[tokio::test]
async fn removing_a_lock_retires_it_with_its_exceptions() {
    let runtime = locked().start().await;
    let ctx = runtime.ctx();
    let removed = PageLockService::remove(&ctx, 1, ACTOR, PAGE, IP_ADDRESS)
        .await
        .unwrap();
    assert_eq!(removed.unwrap().updated_at, Some(FUTURE));
    assert_page_will_be_rerendered(&ctx);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::remove(ctx, 1, ACTOR, PAGE, IP_ADDRESS).await
        })
        .await;
    assert_eq!(failed, 7);
    assert_eq!(
        runtime.count([
            "UPDATE \"page_lock\"",
            "\"deleted_at\" = '",
            "\"page_lock_id\" = 7",
        ]),
        1
    );
    assert_eq!(runtime.count("DELETE FROM \"page_lock_whitelist\""), 1);
    assert_eq!(runtime.count("DELETE FROM \"page_lock_release\""), 1);
    assert_eq!(audited(&runtime, "'page_lock.remove'"), 1);
}

#[tokio::test]
async fn removing_from_an_unlocked_page_changes_nothing() {
    let runtime = unlocked().start().await;
    let ctx = runtime.ctx();
    let removed = PageLockService::remove(&ctx, 1, ACTOR, PAGE, IP_ADDRESS)
        .await
        .unwrap();
    assert_eq!(removed, None);
    assert_eq!(runtime.count("UPDATE"), 0);
    assert_eq!(runtime.count("INSERT INTO"), 0);
    assert!(ctx.drain_post_commit_actions_vec().unwrap().is_empty());
}

#[tokio::test]
async fn allowed_roles_are_saved_sorted_without_duplicates() {
    let runtime = locked().start().await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::set_allowed_roles(ctx, 1, PAGE, vec![5, 2, 5, -1]).await
        })
        .await;
    assert_eq!(failed, 3);
    assert_eq!(
        runtime.count([
            "UPDATE \"page_lock\"",
            "\"allowed_role_ids\" = ARRAY [2,5]",
            "\"page_lock_id\" = 7",
        ]),
        1
    );
}

#[tokio::test]
async fn exceptions_cannot_be_changed_on_an_unlocked_page() {
    let runtime = unlocked().start().await;
    let ctx = runtime.ctx();
    for error in [
        PageLockService::set_allowed_roles(&ctx, 1, PAGE, vec![2])
            .await
            .unwrap_err(),
        PageLockService::set_whitelist(&ctx, 1, ACTOR, PAGE, vec![4], IP_ADDRESS)
            .await
            .unwrap_err(),
        PageLockService::grant_release(
            &ctx, 1, ACTOR, PAGE, TARGET, FUTURE, None, IP_ADDRESS,
        )
        .await
        .unwrap_err(),
        PageLockService::revoke_release(&ctx, 1, ACTOR, PAGE, 31, IP_ADDRESS)
            .await
            .unwrap_err(),
    ] {
        assert_eq!(error.error_type, ErrorType::PageLock);
        assert!(
            error.to_string().contains("no active lock exists"),
            "{error}"
        );
    }
    assert_eq!(runtime.count("UPDATE"), 0);
    assert_eq!(runtime.count("INSERT INTO"), 0);
}

#[tokio::test]
async fn an_unlocked_page_has_no_exceptions_to_list() {
    let runtime = unlocked()
        .rows("FROM \"page_lock_whitelist\"", [whitelisted(4)])
        .rows("FROM \"page_lock_release\"", [release(31, FUTURE)])
        .start()
        .await;
    let ctx = runtime.ctx();
    let whitelist = PageLockService::get_whitelist(&ctx, 1, PAGE).await.unwrap();
    assert!(whitelist.is_empty());
    let releases = PageLockService::get_releases(&ctx, 1, PAGE).await.unwrap();
    assert!(releases.is_empty());
}

#[tokio::test]
async fn the_whitelist_is_listed_in_user_order() {
    let runtime = locked()
        .rows(
            "FROM \"page_lock_whitelist\"",
            [whitelisted(9), whitelisted(4)],
        )
        .start()
        .await;
    let whitelist = PageLockService::get_whitelist(&runtime.ctx(), 1, PAGE)
        .await
        .unwrap();
    assert_eq!(whitelist, [4, 9]);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::get_whitelist(ctx, 1, PAGE).await
        })
        .await;
    assert_eq!(failed, 3);
}

#[tokio::test]
async fn setting_the_whitelist_removes_and_adds_only_the_difference() {
    let runtime = locked()
        .rows(
            "FROM \"known_user\"",
            [4, 5].map(|id| inserted_id_row("user_id", id)),
        )
        .rows(
            "FROM \"page_lock_whitelist\"",
            [whitelisted(3), whitelisted(4)],
        )
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::set_whitelist(ctx, 1, ACTOR, PAGE, vec![5, 4], IP_ADDRESS)
                .await
        })
        .await;
    assert_eq!(failed, 8);
    assert_eq!(
        runtime.count([
            "DELETE FROM \"page_lock_whitelist\"",
            "\"page_lock_id\" = 7",
            "\"user_id\" IN (3)",
        ]),
        1
    );
    assert_eq!(
        runtime.count(["INSERT INTO page_lock_whitelist", "ARRAY [5]"]),
        1
    );
    assert_eq!(audited(&runtime, "'page_lock.whitelist_update'"), 1);
}

#[tokio::test]
async fn releases_and_locks_are_listed_newest_first() {
    let runtime = locked()
        .rows(
            "FROM \"page_lock_release\"",
            [release(31, FUTURE), release(30, PAST)],
        )
        .start()
        .await;
    let releases = PageLockService::get_releases(&runtime.ctx(), 1, PAGE)
        .await
        .unwrap();
    assert_eq!(releases, [release(31, FUTURE), release(30, PAST)]);
    let locks = PageLockService::get_locks_for_page(&runtime.ctx(), 1, PAGE)
        .await
        .unwrap();
    assert_eq!(locks, [lock()]);
    for table in ["FROM \"page_lock_release\"", "FROM \"page_lock\""] {
        assert_eq!(runtime.count([table, "\"created_at\" DESC"]), 1, "{table}");
    }

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::get_releases(ctx, 1, PAGE).await
        })
        .await;
    assert_eq!(failed, 3);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::get_locks_for_page(ctx, 1, PAGE).await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn granting_a_release_ends_the_earlier_ones_of_that_user() {
    let runtime = locked()
        .rows(
            "FROM \"known_user\"",
            [known_user::Model { user_id: TARGET }],
        )
        .rows(
            "FROM \"page_lock_release\"",
            [release(30, PAST), release(31, FUTURE)],
        )
        .start()
        .await;
    let grant = async |ctx: &ServiceContext<'_>| {
        PageLockService::grant_release(
            ctx,
            1,
            ACTOR,
            PAGE,
            TARGET,
            FUTURE,
            Some("fix a typo".to_owned()),
            IP_ADDRESS,
        )
        .await
    };
    let granted = grant(&runtime.ctx()).await.unwrap();
    assert_eq!(granted, release(32, FUTURE));

    let failed = runtime.assert_every_failure_is_reported(grant).await;
    assert_eq!(failed, 11);
    for ended in [
        "\"page_lock_release_id\" = 30",
        "\"page_lock_release_id\" = 31",
    ] {
        assert_eq!(
            runtime.count([
                "UPDATE \"page_lock_release\"",
                "\"revoked_at\" = '",
                "\"revoked_by\" = 1",
                ended,
            ]),
            1,
            "{ended}"
        );
    }
    assert_eq!(
        runtime.count(["INSERT INTO \"page_lock_release\"", "'fix a typo'"]),
        1
    );
    assert_eq!(audited(&runtime, "'page_lock.release_expire'"), 1);
    assert_eq!(audited(&runtime, "'page_lock.release_revoke'"), 1);
    assert_eq!(audited(&runtime, "'page_lock.release_grant'"), 1);
}

#[tokio::test]
async fn a_release_needs_a_future_expiry_and_a_known_user() {
    let runtime = locked().start().await;
    for (expires_at, expected) in [
        (PAST, ErrorType::BadRequest),
        (FUTURE, ErrorType::UserNotFound),
    ] {
        let error = PageLockService::grant_release(
            &runtime.ctx(),
            1,
            ACTOR,
            PAGE,
            TARGET,
            expires_at,
            None,
            IP_ADDRESS,
        )
        .await
        .unwrap_err();
        assert_eq!(error.error_type, expected);
    }
    assert_eq!(runtime.count("INSERT INTO"), 0);
}

#[tokio::test]
async fn revoking_a_release_records_who_revoked_it() {
    let runtime = locked()
        .rows("FROM \"page_lock_release\"", [release(31, FUTURE)])
        .start()
        .await;
    let revoked =
        PageLockService::revoke_release(&runtime.ctx(), 1, ACTOR, PAGE, 31, IP_ADDRESS)
            .await
            .unwrap();
    assert_eq!(revoked.revoked_by, Some(ACTOR));

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::revoke_release(ctx, 1, ACTOR, PAGE, 31, IP_ADDRESS).await
        })
        .await;
    assert_eq!(failed, 6);
    assert_eq!(
        runtime.count([
            "UPDATE \"page_lock_release\"",
            "\"revoked_by\" = 1",
            "\"page_lock_release_id\" = 31",
        ]),
        1
    );
    assert_eq!(audited(&runtime, "'page_lock.release_revoke'"), 1);
}

#[tokio::test]
async fn only_an_active_release_of_the_active_lock_can_be_revoked() {
    let active = || release(31, FUTURE);
    for (stored, message) in [
        (vec![], "release ID 31 not found"),
        (
            vec![PageLockReleaseModel {
                page_lock_id: 8,
                ..active()
            }],
            "release ID 31 does not belong to active lock",
        ),
        (
            vec![PageLockReleaseModel {
                revoked_at: Some(PAST),
                ..active()
            }],
            "release ID 31 is not active",
        ),
        (
            vec![PageLockReleaseModel {
                consumed_at: Some(PAST),
                ..active()
            }],
            "release ID 31 is not active",
        ),
    ] {
        let runtime = locked()
            .rows("FROM \"page_lock_release\"", stored)
            .start()
            .await;
        let error = PageLockService::revoke_release(
            &runtime.ctx(),
            1,
            ACTOR,
            PAGE,
            31,
            IP_ADDRESS,
        )
        .await
        .unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.to_string().contains(message), "{error}");
        assert_eq!(runtime.count("UPDATE"), 0);
    }
}

#[tokio::test]
async fn an_edit_uses_up_the_release_that_allowed_it() {
    let consume = async |ctx: &ServiceContext<'_>| {
        PageLockService::consume_release_for_edit(ctx, 1, 10, TARGET, 20, IP_ADDRESS)
            .await
    };
    let runtime = locked()
        .rows("FROM \"page_lock_release\"", [release(31, FUTURE)])
        .start()
        .await;
    let failed = runtime.assert_every_failure_is_reported(consume).await;
    assert_eq!(failed, 4);
    assert_eq!(
        runtime.count([
            "FROM \"page_lock_release\"",
            "\"user_id\" = 6",
            "\"revoked_at\" IS NULL",
            "\"consumed_at\" IS NULL",
            "\"expires_at\" >",
        ]),
        1
    );
    assert_eq!(
        runtime.count([
            "UPDATE \"page_lock_release\"",
            "\"consumed_at\" = '",
            "\"consumed_by_revision_id\" = 20",
            "\"page_lock_release_id\" = 31",
        ]),
        1
    );
    assert_eq!(audited(&runtime, "'page_lock.release_consume'"), 1);

    for scenario in [unlocked(), locked()] {
        let runtime = scenario.start().await;
        consume(&runtime.ctx()).await.unwrap();
        assert_eq!(runtime.count("UPDATE"), 0);
        assert_eq!(runtime.count("INSERT INTO"), 0);
    }
}
