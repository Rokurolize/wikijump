/*
 * services/page_hold/service/lifecycle_tests.rs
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
use crate::services::context::test_database::TestDatabase;
use crate::services::context::test_state::{inserted_id_row, sample_page};
use std::net::Ipv4Addr;
use time::OffsetDateTime;
use time::macros::datetime;

const IP_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const PAGE: Reference<'static> = Reference::Id(10);

fn hold() -> PageHoldModel {
    PageHoldModel {
        page_hold_id: 3,
        page_id: 10,
        site_id: 1,
        user_id: 5,
        reason: "under review".to_owned(),
        created_at: OffsetDateTime::UNIX_EPOCH,
        lifted_at: None,
        lifted_by_user_id: None,
    }
}

fn lifted_hold() -> PageHoldModel {
    PageHoldModel {
        lifted_at: Some(OffsetDateTime::UNIX_EPOCH),
        lifted_by_user_id: Some(6),
        ..hold()
    }
}

fn hold_active() -> ErrorType {
    ErrorType::PageHoldActive {
        page_hold_id: 3,
        user_id: 5,
        created_at: "1970-01-01T00:00:00Z".to_owned(),
        reason: "under review".to_owned(),
    }
}

fn hold_input(reason: &str) -> CreatePageHoldInput {
    CreatePageHoldInput {
        page: PAGE,
        reason: reason.to_owned(),
        ip_address: IP_ADDRESS,
    }
}

fn free_page() -> TestDatabase {
    TestDatabase::new()
        .rows("FROM \"page\"", [sample_page()])
        .rows("INSERT INTO \"page_hold\"", [hold()])
        .rows("UPDATE \"page_hold\"", [lifted_hold()])
        .rows(
            "INSERT INTO \"audit_log\"",
            [inserted_id_row("event_id", 1)],
        )
}

fn held_page() -> TestDatabase {
    free_page().rows("FROM \"page_hold\"", [hold()])
}

#[tokio::test]
async fn a_held_page_is_refused_and_a_free_page_is_not() {
    let runtime = held_page().start().await;
    let error =
        PageHoldService::require_not_held_for_page(&runtime.ctx(), &sample_page())
            .await
            .unwrap_err();
    assert_eq!(error.error_type, hold_active());
    assert!(
        error.to_string().contains(
            "page ID 10 is held by user ID 5 since 1970-01-01T00:00:00Z: under review"
        ),
        "{error}"
    );

    let runtime = free_page().start().await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageHoldService::require_not_held_for_page(ctx, &sample_page()).await
        })
        .await;
    assert_eq!(failed, 1);
    assert_eq!(
        runtime.count(["\"page_id\" = 10", "\"lifted_at\" IS NULL"]),
        1
    );
}

#[test]
fn a_hold_time_that_rfc_3339_cannot_express_is_still_shown() {
    let error = PageHoldService::hold_active_error(&PageHoldModel {
        created_at: datetime!(2026-01-02 03:04:05 +00:00:01),
        ..hold()
    });
    assert_eq!(
        error.error_type,
        ErrorType::PageHoldActive {
            page_hold_id: 3,
            user_id: 5,
            created_at: "2026-01-02 3:04:05.0 +00:00:01".to_owned(),
            reason: "under review".to_owned(),
        }
    );
}

#[tokio::test]
async fn creating_a_hold_saves_the_trimmed_reason_and_an_audit_event() {
    let runtime = free_page().start().await;
    let created = PageHoldService::create(
        &runtime.ctx(),
        1,
        5,
        PAGE,
        hold_input("  under review \n"),
    )
    .await
    .unwrap();
    assert_eq!(created, hold());
    assert_eq!(
        runtime.count(["INSERT INTO \"page_hold\"", "'under review'"]),
        1
    );
    assert_eq!(
        runtime.count(["INSERT INTO \"audit_log\"", "'page_hold.create'"]),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageHoldService::create(ctx, 1, 5, PAGE, hold_input("under review")).await
        })
        .await;
    assert_eq!(failed, 5);
}

#[tokio::test]
async fn a_hold_needs_a_reason_and_a_page_that_is_not_held() {
    let runtime = held_page().start().await;
    for (reason, expected) in [
        (" \t\n", ErrorType::BadRequest),
        ("second hold", hold_active()),
    ] {
        let error =
            PageHoldService::create(&runtime.ctx(), 1, 5, PAGE, hold_input(reason))
                .await
                .unwrap_err();
        assert_eq!(error.error_type, expected);
    }
    assert_eq!(runtime.count("FROM \"page\""), 1);
    assert_eq!(runtime.count("INSERT INTO"), 0);
}

#[tokio::test]
async fn lifting_a_hold_records_who_lifted_it() {
    let runtime = held_page().start().await;
    let lifted = PageHoldService::lift(&runtime.ctx(), 1, 6, PAGE, IP_ADDRESS)
        .await
        .unwrap();
    assert_eq!(lifted, lifted_hold());
    assert_eq!(
        runtime.count([
            "UPDATE \"page_hold\"",
            "\"lifted_by_user_id\" = 6",
            "\"page_hold_id\" = 3",
        ]),
        1
    );
    assert_eq!(
        runtime.count(["INSERT INTO \"audit_log\"", "'page_hold.lift'"]),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageHoldService::lift(ctx, 1, 6, PAGE, IP_ADDRESS).await
        })
        .await;
    assert_eq!(failed, 5);
}

#[tokio::test]
async fn a_page_without_a_hold_has_nothing_to_lift() {
    let runtime = free_page().start().await;
    let error = PageHoldService::lift(&runtime.ctx(), 1, 6, PAGE, IP_ADDRESS)
        .await
        .unwrap_err();
    assert_eq!(error.error_type, ErrorType::BadRequest);
    assert!(
        error
            .to_string()
            .contains("no active hold exists for page ID 10")
    );
    assert_eq!(runtime.count("UPDATE"), 0);
    assert_eq!(runtime.count("INSERT INTO"), 0);
}

#[tokio::test]
async fn the_active_hold_leaves_out_lifted_ones_and_the_history_keeps_them() {
    let runtime = free_page()
        .rows(["FROM \"page_hold\"", "\"lifted_at\" IS NULL"], [hold()])
        .rows("FROM \"page_hold\"", [hold(), lifted_hold()])
        .start()
        .await;
    let active = PageHoldService::get_active(&runtime.ctx(), 1, PAGE)
        .await
        .unwrap();
    assert_eq!(active, Some(hold()));
    let history = PageHoldService::get_history(&runtime.ctx(), 1, PAGE)
        .await
        .unwrap();
    assert_eq!(history, [hold(), lifted_hold()]);
    assert_eq!(
        runtime.count(["FROM \"page_hold\"", "\"created_at\" DESC"]),
        1
    );

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageHoldService::get_active(ctx, 1, PAGE).await
        })
        .await;
    assert_eq!(failed, 2);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageHoldService::get_history(ctx, 1, PAGE).await
        })
        .await;
    assert_eq!(failed, 2);
}
