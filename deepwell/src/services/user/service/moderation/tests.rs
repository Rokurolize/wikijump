/*
 * services/user/service/moderation/tests.rs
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
use crate::services::context::test_state::sample_user;
use crate::services::user::structs::SetPlatformBan;
use crate::services::user::test_support::Script;
use std::net::Ipv4Addr;
use time::OffsetDateTime;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

fn deleted_user(user_id: i64) -> WikijumpUserModel {
    WikijumpUserModel {
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..sample_user(user_id)
    }
}

fn deletion() -> Script {
    Script::default()
        .redis(&[b":1\r\n"])
        .rows([sample_user(42)])
        .affected(0)
        .affected(1)
        .value("event_id", 1i64)
        .rows([deleted_user(42)])
}

async fn delete(ctx: &ServiceContext<'_>) -> Result<WikijumpUserModel> {
    UserService::delete(ctx, Reference::Id(42), 7, IP).await
}

#[tokio::test]
async fn delete_drops_aliases_marks_the_user_and_records_the_actor() {
    let script = deletion();
    let (user, sql) = script.run(delete).await;
    assert!(user.unwrap().deleted_at.is_some());
    assert!(sql[1].starts_with(r#"DELETE FROM "alias""#));
    assert!(sql[1].contains(r#""target_id" = 42"#));
    assert!(sql[2].starts_with(r#"UPDATE "user" SET "deleted_at" = "#));
    assert!(sql[2].contains(r#""user"."user_id" = 42 AND "user"."deleted_at" IS NULL"#));
    assert!(sql[3].contains("'user.delete'"));
    assert_eq!(script.redis_commands(), ["DEL user_avatar:42"]);
}

#[tokio::test]
async fn deleting_a_deleted_user_again_writes_no_audit_event() {
    let script = Script::default()
        .rows([deleted_user(42)])
        .affected(0)
        .affected(0)
        .rows([deleted_user(42)]);
    let (user, sql) = script.run(delete).await;
    assert!(user.unwrap().deleted_at.is_some());
    assert!(!sql.iter().any(|sql| sql.starts_with("INSERT")));
}

#[tokio::test]
async fn deletion_that_touches_several_rows_is_an_error() {
    let script = Script::default()
        .rows([sample_user(42)])
        .affected(0)
        .affected(2);
    let (user, _) = script.run(delete).await;
    let error = user.unwrap_err();
    assert_eq!(error.error_type, ErrorType::User);
    assert!(error.message.contains("updated 2 rows"));
}

#[tokio::test]
async fn deletion_reports_database_and_cache_failures() {
    deletion()
        .assert_failures_surface(ErrorType::User, delete)
        .await;

    let script = Script::default()
        .redis(&[b"-ERR offline\r\n"])
        .rows([sample_user(42)])
        .affected(0)
        .affected(1)
        .value("event_id", 1i64);
    let (user, _) = script.run(delete).await;
    assert_eq!(user.unwrap_err().error_type, ErrorType::User);
}

fn memorial_conversion() -> Script {
    Script::default()
        .rows([sample_user(42)])
        .affected(3)
        .rows([WikijumpUserModel {
            user_type: UserType::Memorial,
            ..sample_user(42)
        }])
        .value("event_id", 1i64)
}

async fn convert(ctx: &ServiceContext<'_>) -> Result<WikijumpUserModel> {
    UserService::convert_to_memorial(ctx, Reference::Id(42), 7, IP).await
}

#[tokio::test]
async fn memorial_conversion_ends_sessions_and_disables_the_password() {
    let (user, sql) = memorial_conversion().run(convert).await;
    assert_eq!(user.unwrap().user_type, UserType::Memorial);
    assert!(
        sql[1].starts_with(r#"DELETE FROM "session" WHERE "session"."user_id" = 42"#)
    );
    assert!(sql[2].contains(&format!(r#""password" = '{DISABLED_PASSWORD_HASH}'"#)));
    assert!(sql[2].contains(r#""revision" = 1"#));
    assert!(sql[3].contains("'user.convert_memorial'"));
}

#[tokio::test]
async fn memorial_conversion_reports_database_failures() {
    memorial_conversion()
        .assert_failures_surface(ErrorType::User, convert)
        .await;
}

#[tokio::test]
async fn memorial_conversion_refuses_deleted_and_special_users() {
    let site_user = WikijumpUserModel {
        user_type: UserType::Site,
        ..sample_user(42)
    };
    for (user, expected) in [
        (deleted_user(42), ErrorType::BadRequest),
        (site_user, ErrorType::UserWrongType),
    ] {
        let (converted, _) = Script::default().rows([user]).run(convert).await;
        assert_eq!(converted.unwrap_err().error_type, expected);
    }
}

fn ban(banned: bool, reason: Option<&str>) -> SetPlatformBan {
    SetPlatformBan {
        user_id: 42,
        actor_user_id: ADMIN_USER_ID,
        banned,
        reason: reason.map(str::to_owned),
        ip_address: IP,
    }
}

fn banning() -> Script {
    Script::default()
        .rows([sample_user(42)])
        .rows([sample_user(42)])
        .affected(1)
        .value("event_id", 1i64)
}

#[tokio::test]
async fn platform_ban_stores_the_reason_and_ends_sessions() {
    let (user, sql) = banning()
        .run(async |ctx| {
            UserService::set_platform_ban(ctx, ban(true, Some(" spam "))).await
        })
        .await;
    user.unwrap();
    assert!(sql[1].contains(r#""platform_ban_reason" = 'spam'"#));
    assert!(sql[1].contains(&format!(r#""platform_banned_by" = {ADMIN_USER_ID}"#)));
    assert!(sql[2].starts_with(r#"DELETE FROM "session""#));
    assert!(sql[3].contains("platform_ban"), "{}", sql[3]);
}

#[tokio::test]
async fn lifting_a_platform_ban_clears_every_ban_column_and_keeps_sessions() {
    let banned_user = WikijumpUserModel {
        platform_banned_at: Some(OffsetDateTime::UNIX_EPOCH),
        platform_ban_reason: Some(str!("spam")),
        platform_banned_by: Some(ADMIN_USER_ID),
        ..sample_user(42)
    };
    let script = Script::default()
        .rows([banned_user])
        .rows([sample_user(42)])
        .value("event_id", 1i64);
    let (user, sql) = script
        .run(async |ctx| {
            UserService::set_platform_ban(ctx, ban(false, Some("ignored"))).await
        })
        .await;
    assert!(user.unwrap().platform_banned_at.is_none());
    for column in [
        "platform_banned_at",
        "platform_ban_reason",
        "platform_banned_by",
    ] {
        assert!(
            sql[1].contains(&format!(r#""{column}" = NULL"#)),
            "{column}"
        );
    }
    assert!(!sql.iter().any(|sql| sql.contains("ignored")));
}

#[tokio::test]
async fn platform_ban_reports_database_failures_and_unknown_users() {
    banning()
        .assert_failures_surface(ErrorType::User, async |ctx| {
            UserService::set_platform_ban(ctx, ban(true, None)).await
        })
        .await;

    let (user, _) = Script::default()
        .no_rows()
        .run(async |ctx| UserService::set_platform_ban(ctx, ban(true, None)).await)
        .await;
    assert_eq!(user.unwrap_err().error_type, ErrorType::UserNotFound);
}

#[tokio::test]
async fn platform_ban_is_refused_before_any_statement() {
    let by_member = SetPlatformBan {
        actor_user_id: 7,
        ..ban(true, None)
    };
    let of_system = SetPlatformBan {
        user_id: SYSTEM_USER_ID,
        ..ban(true, None)
    };
    let of_admin = SetPlatformBan {
        user_id: ADMIN_USER_ID,
        ..ban(true, None)
    };
    let long_reason = "x".repeat(10_000);
    for (input, expected) in [
        (by_member, ErrorType::PermissionDenied),
        (of_system, ErrorType::PermissionDenied),
        (of_admin, ErrorType::PermissionDenied),
        (ban(true, Some(&long_reason)), ErrorType::BadRequest),
    ] {
        let (user, _) = Script::default()
            .run(async |ctx| UserService::set_platform_ban(ctx, input).await)
            .await;
        assert_eq!(user.unwrap_err().error_type, expected);
    }
}
