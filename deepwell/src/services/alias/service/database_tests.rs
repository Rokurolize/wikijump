/*
 * services/alias/service/database_tests.rs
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
use crate::constants::ADMIN_USER_ID;
use crate::error::exn_any_error;
use crate::models::filter;
use crate::services::context::RequestContext;
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{inserted_id_row, sample_site, sample_user};
use crate::types::{FilterMatchKind, FilterSeverity};
use sea_orm::Value;
use std::panic::{AssertUnwindSafe, catch_unwind};
use time::OffsetDateTime;

fn new_alias(alias_type: AliasType, slug: &str) -> CreateAlias {
    CreateAlias {
        slug: slug.to_owned(),
        alias_type,
        target_id: 1,
        created_by: 3,
        bypass_filter: false,
        ip_address: IpAddr::from([127, 0, 0, 1]),
    }
}

fn sample_alias(alias_id: i64, slug: &str) -> AliasModel {
    AliasModel {
        alias_id,
        alias_type: AliasType::User,
        created_at: OffsetDateTime::UNIX_EPOCH,
        created_by: 3,
        target_id: 1,
        slug: slug.to_owned(),
    }
}

/// The arguments of a log macro only run while its level is enabled.
fn logged_database() -> TestDatabase {
    TestDatabase::new()
}

fn existing_targets() -> TestDatabase {
    logged_database()
        .rows(
            ["FROM \"site\"", "\"site_id\" = 1"],
            [row([("0", Value::from(1_i32))])],
        )
        .rows(["FROM \"user\"", "\"user_id\" = 1"], [sample_user(1)])
        .rows("INSERT INTO \"alias\"", [inserted_id_row("alias_id", 30)])
}

#[tokio::test]
async fn an_alias_is_stored_under_its_normalized_slug() {
    for (alias_type, inserted, statements) in [
        (AliasType::Site, "('site', 3, 1, 'old-name')", 6),
        (AliasType::User, "('user', 3, 1, 'old-name')", 8),
    ] {
        let runtime = existing_targets().start().await;
        let output =
            AliasService::create(&runtime.ctx(), new_alias(alias_type, "Old:Name"))
                .await
                .unwrap();
        assert_eq!((output.alias_id, output.slug.as_str()), (30, "old-name"));
        assert_eq!(runtime.count(["INSERT INTO \"alias\"", inserted]), 1);

        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                AliasService::create(ctx, new_alias(alias_type, "Old:Name")).await
            })
            .await;
        assert_eq!(failed, statements);
    }
}

#[tokio::test]
async fn an_alias_for_a_pending_rename_keeps_the_slug_its_target_still_holds() {
    let slug = "旧サイト";
    let still_held = "\"slug\" = '旧サイト'";
    for (alias_type, statements) in [(AliasType::Site, 2), (AliasType::User, 3)] {
        let runtime = existing_targets()
            .rows(["FROM \"site\"", still_held], [sample_site()])
            .rows(["FROM \"user\"", still_held], [sample_user(1)])
            .start()
            .await;
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                let input = new_alias(alias_type, slug);
                AliasService::create_for_pending_target_rename(ctx, input).await
            })
            .await;
        assert_eq!(failed, statements);
        assert_eq!(runtime.count(["INSERT INTO \"alias\"", "'旧サイト'"]), 1);
        assert_eq!(runtime.count(still_held), 0);
    }
}

#[tokio::test]
async fn an_alias_with_a_bad_slug_or_target_is_refused_before_it_is_stored() {
    use AliasType::{Site, User};
    use ErrorType::{
        BadRequest, SiteExists, SiteNotFound, UserExists, UserNameTooShort, UserNotFound,
    };

    let taken = "\"slug\" = 'old-name'";
    let site_taken = existing_targets()
        .rows(["FROM \"site\"", taken], [row([("0", Value::from(1_i32))])]);
    let user_taken = existing_targets().rows(["FROM \"user\"", taken], [sample_user(2)]);

    for (database, alias_type, slug, expected) in [
        (existing_targets(), Site, "dns", BadRequest),
        (existing_targets(), Site, "旧サイト", BadRequest),
        (logged_database(), Site, "old-name", SiteNotFound),
        (site_taken, Site, "old-name", SiteExists),
        (logged_database(), User, "old-name", UserNotFound),
        (user_taken, User, "old-name", UserExists),
        (existing_targets(), User, "abc", UserNameTooShort),
        (existing_targets(), User, "𠮷", UserNameTooShort),
    ] {
        let runtime = database.start().await;
        let error = AliasService::create(&runtime.ctx(), new_alias(alias_type, slug))
            .await
            .unwrap_err();
        assert!(exn_any_error(&error, |e| e.error_type == expected));
        assert!(format!("{error:?}").contains(&format!("alias '{slug}'")));
        assert_eq!(runtime.count("INSERT INTO \"alias\""), 0);
    }
}

#[tokio::test]
async fn only_an_administrator_overrides_a_platform_filter_and_both_outcomes_are_audited()
{
    let filter = filter::Model {
        filter_id: 8,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        site_id: None,
        affects_user: true,
        affects_email: false,
        affects_page: false,
        affects_file: false,
        affects_forum: false,
        affects_message: false,
        match_kind: FilterMatchKind::Regex,
        severity: FilterSeverity::Block,
        public_reason: None,
        regex: "^old-".to_owned(),
        description: "Retired names".to_owned(),
    };
    let database = existing_targets().rows("FROM \"filter\"", [filter]).rows(
        "INSERT INTO \"audit_log\"",
        [inserted_id_row("event_id", 40)],
    );
    let attempt = async |user_id, bypass_filter| {
        let request = RequestContext {
            user_id: Some(user_id),
            ..Default::default()
        };
        let runtime = database.clone().request(request).start().await;
        let input = CreateAlias {
            bypass_filter,
            ..new_alias(AliasType::User, "old-name")
        };
        let result = AliasService::create(&runtime.ctx(), input).await;
        let audited = runtime.count("INSERT INTO \"audit_log\"");
        (result, audited, runtime.count("INSERT INTO \"alias\""))
    };

    let (blocked, audited, stored) = attempt(ADMIN_USER_ID, false).await;
    assert!(exn_any_error(&blocked.unwrap_err(), |e| {
        matches!(e.error_type, ErrorType::FilterViolation { .. })
    }));
    assert_eq!((audited, stored), (1, 0));

    let (denied, audited, stored) = attempt(3, true).await;
    assert!(exn_any_error(&denied.unwrap_err(), |e| {
        e.error_type == ErrorType::PermissionDenied
    }));
    assert_eq!((audited, stored), (0, 0));

    let (overridden, audited, stored) = attempt(ADMIN_USER_ID, true).await;
    assert_eq!(overridden.unwrap().alias_id, 30);
    assert_eq!((audited, stored), (1, 1));
}

#[tokio::test]
async fn aliases_are_found_by_slug_and_by_target() {
    let runtime = logged_database()
        .rows(
            ["FROM \"alias\"", "'user'", "\"slug\" = 'old-name'"],
            [sample_alias(30, "old-name")],
        )
        .rows(
            ["FROM \"alias\"", "'user'", "\"target_id\" = 1"],
            [sample_alias(30, "old-name"), sample_alias(31, "older-name")],
        )
        .start()
        .await;
    let ctx = runtime.ctx();
    for (alias_type, slug, expected) in [
        (AliasType::User, "old-name", true),
        (AliasType::User, "other", false),
        (AliasType::Site, "old-name", false),
    ] {
        let exists = AliasService::exists(&ctx, alias_type, slug).await;
        assert_eq!(exists.unwrap(), expected);
    }
    let aliases = AliasService::get_all(&ctx, AliasType::User, 1)
        .await
        .unwrap();
    let slugs: Vec<&str> = aliases.iter().map(|alias| alias.slug.as_str()).collect();
    assert_eq!(slugs, ["old-name", "older-name"]);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            AliasService::exists(ctx, AliasType::User, "old-name").await?;
            AliasService::get_all(ctx, AliasType::User, 1).await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn swapping_an_alias_deletes_it_and_stores_the_new_slug_for_the_same_target() {
    let runtime = existing_targets()
        .affects("DELETE FROM \"alias\"", 1)
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            let alias = sample_alias(30, "old-name");
            AliasService::swap(ctx, alias, "New Name", 9).await
        })
        .await;
    assert_eq!(failed, 2);
    let statements = runtime.statements();
    assert!(statements[0].starts_with("DELETE FROM \"alias\""));
    assert!(statements[0].contains("\"alias_id\" = 30"));
    assert!(statements[1].contains("('user', 9, 1, 'new-name')"));
}

#[tokio::test]
async fn removing_all_aliases_counts_the_ones_of_that_type_and_target() {
    let runtime = logged_database()
        .affects(["DELETE FROM \"alias\"", "'user'", "\"target_id\" = 1"], 2)
        .start()
        .await;
    let ctx = runtime.ctx();
    for (alias_type, expected) in [(AliasType::User, 2), (AliasType::Site, 0)] {
        let removed = AliasService::remove_all(&ctx, alias_type, 1).await;
        assert_eq!(removed.unwrap(), expected);
    }
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            AliasService::remove_all(ctx, AliasType::User, 1).await
        })
        .await;
    assert_eq!(failed, 1);
}

#[test]
fn a_slug_held_by_both_an_alias_and_a_target_panics() {
    let executor = tokio::runtime::Runtime::new().unwrap();
    let _entered = executor.enter();
    for (alias_type, table, expected) in [
        (AliasType::Site, "FROM \"site\"", "both a site and an alias"),
        (AliasType::User, "FROM \"user\"", "both a user and an alias"),
    ] {
        let alias = sample_alias(30, "old-name");
        let database = logged_database().rows("FROM \"alias\"", [alias]);
        let consistent = executor.block_on(database.clone().start());
        let ctx = consistent.ctx();
        let verify = AliasService::verify(&ctx, alias_type, "old-name");
        executor.block_on(verify).unwrap();
        assert_eq!(consistent.count([table, "\"slug\" = 'old-name'"]), 1);

        let database = database
            .rows("FROM \"site\"", [sample_site()])
            .rows("FROM \"user\"", [sample_user(1)]);
        let conflicting = executor.block_on(database.start());
        let ctx = conflicting.ctx();
        let verify = AliasService::verify(&ctx, alias_type, "old-name");
        let run = AssertUnwindSafe(|| executor.block_on(verify));
        let panic = catch_unwind(run).unwrap_err();
        assert!(panic.downcast_ref::<String>().unwrap().contains(expected));
    }
}
