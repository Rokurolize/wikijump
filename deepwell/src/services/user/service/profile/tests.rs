/*
 * services/user/service/profile/tests.rs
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

use super::super::{SLUG_UNIQUE_INDEX, VERIFIED_EMAIL_UNIQUE_INDEX};
use super::*;
use crate::error::ExnError;
use crate::models::{
    alias, blob_pending, filter, moderation_review_incidence, moderation_review_item,
    user_username_history,
};
use crate::services::context::RequestContext;
use crate::services::context::test_state::{
    inserted_id_row, sample_user, state_with_database,
};
use crate::services::moderation_review::ContentFlagWarning;
use crate::services::user::MessageEmailForwarding;
use crate::services::user::test_support::Script;
use crate::types::{
    FilterMatchKind, FilterSeverity, UserColorScheme, UserFontPreference,
    UserNotificationDisplayMode,
};
use s3::bucket::Bucket;
use s3::creds::Credentials;
use s3::region::Region;
use sea_orm::prelude::IpNetwork;
use sea_orm::sqlx::{Connection, PgConnection};
use sea_orm::{DbBackend, DbErr, MockDatabase, RuntimeErr, TransactionTrait};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use time::OffsetDateTime;
use time::macros::date;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const NEW_EMAIL: &str = "new@example.com";

fn unverified_user(user_id: i64) -> user::Model {
    user::Model {
        email_verified_at: None,
        ..sample_user(user_id)
    }
}

async fn update(
    ctx: &ServiceContext<'_>,
    input: UpdateUserBody,
) -> Result<UpdateUserOutput> {
    UserService::update(ctx, Reference::Id(42), IP, input).await
}

/// Runs an update that must fail, and checks that it never writes a user row.
async fn refusal(script: Script, input: UpdateUserBody) -> ExnError {
    let (output, sql) = script.run(async |ctx| update(ctx, input).await).await;
    assert!(!sql.iter().any(|sql| sql.starts_with(r#"UPDATE "user""#)));
    output.unwrap_err()
}

/// Finding and locking `user`, for an update that claims no email address.
fn locked(user: &user::Model) -> Script {
    Script::default().rows([user.clone()]).rows([user.clone()])
}

/// Finding and locking `user`, for an update that claims an email address.
fn locked_with_email_claim(user: &user::Model) -> Script {
    Script::default()
        .rows([user.clone()])
        .affected(1)
        .rows([user.clone()])
}

#[tokio::test]
async fn preferences_and_profile_fields_are_stored_and_audited() {
    let stored = user::Model {
        real_name: Some(str!("Old Name")),
        forum_signature: Some(str!("old")),
        ..sample_user(42)
    };
    let input = UpdateUserBody {
        expected_user_revision: Some(0),
        locales: Maybe::Set(vec![str!("ja"), str!("en")]),
        color_scheme: Maybe::Set(UserColorScheme::Dark),
        font_preference: Maybe::Set(UserFontPreference::OpenDyslexic),
        no_redirect: Maybe::Set(true),
        desktop_notifications_enabled: Maybe::Set(true),
        notify_forum_replies: Maybe::Set(false),
        message_email_forwarding: Maybe::Set(MessageEmailForwarding::DirectOnly),
        notification_display_mode: Maybe::Set(UserNotificationDisplayMode::Muted),
        forum_signature: Maybe::Set(Some(str!("signed"))),
        real_name: Maybe::Set(Some(str!("New Name"))),
        pronouns: Maybe::Set(Some(str!(" they/them "))),
        birthday: Maybe::Set(Some(date!(2000 - 02 - 29))),
        location: Maybe::Set(Some(str!("Kyoto"))),
        biography: Maybe::Set(Some(str!("Bio"))),
        website: Maybe::Set(Some(str!("https://example.com"))),
        user_page: Maybe::Set(Some(str!("home"))),
        ..Default::default()
    };
    let (output, sql) = locked(&stored)
        .value("event_id", 1i64)
        .rows([sample_user(42)])
        .run(async |ctx| update(ctx, input).await)
        .await;
    assert!(output.unwrap().content_flags.is_empty());

    for audited in [
        r#"'{"locales":["en"],"color_scheme":"system","font_preference":"default","no_redirect":false,"desktop_notifications_enabled":false,"notify_forum_replies":true,"message_email_forwarding":"disabled","notification_display_mode":"standard","forum_signature":true,"real_name":"Old Name","pronouns":null,"birthday":null,"location":null,"biography":null,"website":null,"user_page":null}'"#,
        r#"'{"locales":["ja","en"],"color_scheme":"dark","font_preference":"open-dyslexic","no_redirect":true,"desktop_notifications_enabled":true,"notify_forum_replies":false,"message_email_forwarding":"direct_only","notification_display_mode":"muted","forum_signature":true,"real_name":"New Name","pronouns":" they/them ","birthday":"#,
        r#","location":"Kyoto","biography":"Bio","website":"https://example.com","user_page":"home"}'"#,
    ] {
        assert!(sql[2].contains(audited), "{audited}\n{}", sql[2]);
    }
    for column in [
        r#""locales" = ARRAY ['ja','en']"#,
        r#""color_scheme" = 'dark'"#,
        r#""font_preference" = 'open-dyslexic'"#,
        r#""no_redirect" = TRUE"#,
        r#""desktop_notifications_enabled" = TRUE"#,
        r#""notify_forum_replies" = FALSE"#,
        r#""message_email_forwarding" = 'direct_only'"#,
        r#""notification_display_mode" = 'muted'"#,
        r#""forum_signature" = 'signed'"#,
        r#""real_name" = 'New Name'"#,
        r#""pronouns" = 'they/them'"#,
        r#""birthday" = '2000-02-29'"#,
        r#""location" = 'Kyoto'"#,
        r#""biography" = 'Bio'"#,
        r#""website" = 'https://example.com'"#,
        r#""user_page" = 'home'"#,
        r#""revision" = 1"#,
        r#"WHERE "user"."user_id" = 42"#,
    ] {
        assert!(sql[3].contains(column), "{column}\n{}", sql[3]);
    }
    for column in ["name", "slug", "email", "password", "avatar_s3_hash"] {
        assert!(!sql[3].contains(&format!(r#""{column}" = "#)), "{column}");
    }
}

#[tokio::test]
async fn blank_signature_and_pronouns_are_cleared() {
    let input = UpdateUserBody {
        forum_signature: Maybe::Set(Some(String::new())),
        pronouns: Maybe::Set(Some(str!("  "))),
        ..Default::default()
    };
    let (output, sql) = locked(&sample_user(42))
        .value("event_id", 1i64)
        .rows([sample_user(42)])
        .run(async |ctx| update(ctx, input).await)
        .await;
    output.unwrap();
    assert!(sql[2].contains(r#"'{"forum_signature":false,"pronouns":null}'"#));
    assert!(sql[2].contains(r#"'{"forum_signature":false,"pronouns":"  "}'"#));
    assert!(sql[3].contains(r#""forum_signature" = NULL"#));
    assert!(sql[3].contains(r#""pronouns" = NULL"#));
}

#[tokio::test]
async fn update_is_refused_before_the_audit_event() {
    for (input, expected) in [
        (
            UpdateUserBody {
                require_unverified_email: true,
                ..Default::default()
            },
            ErrorType::EmailVerification,
        ),
        (
            UpdateUserBody {
                expected_user_revision: Some(3),
                ..Default::default()
            },
            ErrorType::UserRevisionConflict {
                expected_revision: 3,
                current_revision: 0,
            },
        ),
        (
            UpdateUserBody {
                forum_signature: Maybe::Set(Some("x".repeat(401))),
                ..Default::default()
            },
            ErrorType::BadRequest,
        ),
    ] {
        let error = refusal(locked(&sample_user(42)), input).await;
        assert_eq!(error.error_type, expected);
    }
}

#[tokio::test]
async fn invalid_field_values_never_reach_the_user_row() {
    for (input, expected) in [
        (
            UpdateUserBody {
                locales: Maybe::Set(Vec::new()),
                ..Default::default()
            },
            ErrorType::BadRequest,
        ),
        (
            UpdateUserBody {
                pronouns: Maybe::Set(Some("x".repeat(100))),
                ..Default::default()
            },
            ErrorType::BadRequest,
        ),
        (
            UpdateUserBody {
                password: Maybe::Set(str!("fourteen chars")),
                ..Default::default()
            },
            ErrorType::UserPasswordTooShort {
                length: 14,
                minimum: 15,
            },
        ),
    ] {
        let script = locked(&sample_user(42)).value("event_id", 1i64);
        let error = refusal(script, input).await;
        assert_eq!(error.error_type, expected);
    }
}

#[tokio::test]
async fn password_is_hashed_disabled_or_exempt_from_the_policy_by_user_type() {
    let disabled = user::Model {
        password: str!(DISABLED_PASSWORD_HASH),
        ..sample_user(42)
    };
    let bot = user::Model {
        user_type: UserType::Bot,
        ..sample_user(42)
    };
    for (stored, password, previous, changed, column) in [
        (
            sample_user(42),
            "",
            r#"'{"password":true}'"#,
            r#"'{"password":false}'"#,
            r#""password" = '!'"#,
        ),
        (
            disabled,
            "a brand new passphrase",
            r#"'{"password":false}'"#,
            r#"'{"password":true}'"#,
            r#""password" = '$argon2id$"#,
        ),
        (
            bot,
            "short",
            r#"'{"password":true}'"#,
            r#"'{"password":true}'"#,
            r#""password" = '$argon2id$"#,
        ),
    ] {
        let input = UpdateUserBody {
            password: Maybe::Set(password.to_owned()),
            ..Default::default()
        };
        let (output, sql) = locked(&stored)
            .value("event_id", 1i64)
            .rows([sample_user(42)])
            .run(async |ctx| update(ctx, input).await)
            .await;
        output.unwrap();
        assert!(sql[2].contains(&format!("{previous}, {changed}")));
        assert!(sql[3].contains(column), "{}", sql[3]);
    }
}

fn email_filter(severity: FilterSeverity) -> filter::Model {
    filter::Model {
        filter_id: 11,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        site_id: None,
        affects_user: false,
        affects_email: true,
        affects_page: false,
        affects_file: false,
        affects_forum: false,
        affects_message: false,
        match_kind: FilterMatchKind::Regex,
        severity,
        public_reason: Some(str!("unusual address")),
        regex: str!("^new@"),
        description: String::new(),
    }
}

fn review_item() -> moderation_review_item::Model {
    moderation_review_item::Model {
        review_item_id: 12,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        resolved_at: None,
        site_id: None,
        item_type: str!("content_flag"),
        object_type: str!("user"),
        object_id: str!("42"),
        filter_id: Some(11),
        field: Some(str!("email")),
        status: str!("open"),
        resolution_outcome: None,
        resolved_by: None,
        resolution_note: None,
        dedupe_key: str!("key"),
        occurrence_count: 0,
        reporter_user_id: None,
        report_reason: None,
        report_body: None,
        resolution_note_visibility: str!("staff"),
        vandalism_score_id: None,
    }
}

fn review_incidence() -> moderation_review_incidence::Model {
    moderation_review_incidence::Model {
        incidence_id: 13,
        review_item_id: 12,
        created_at: OffsetDateTime::UNIX_EPOCH,
        actor_user_id: None,
        ip_address: IpNetwork::from(IP),
        filter_id: 11,
        severity: str!("flag"),
        object_type: str!("user"),
        object_id: str!("42"),
        field: str!("email"),
        public_reason: None,
        submitted_value: str!(NEW_EMAIL),
        context: serde_json::Value::Null,
    }
}

/// An email change up to the point where the address is filtered.
fn email_change_up_to_filter(filters: Option<filter::Model>) -> Script {
    locked_with_email_claim(&sample_user(42))
        .value("event_id", 1i64)
        .rows(filters)
}

fn email_change(filters: Option<filter::Model>) -> Script {
    email_change_up_to_filter(filters)
        .no_rows()
        .affected(1)
        .rows([unverified_user(42)])
}

fn new_email(email: &str) -> UpdateUserBody {
    UpdateUserBody {
        email: Maybe::Set(email.to_owned()),
        ..Default::default()
    }
}

#[tokio::test]
async fn new_email_is_claimed_unverified_and_older_tokens_are_revoked() {
    let (output, sql) = email_change(None)
        .run(async |ctx| update(ctx, new_email(NEW_EMAIL)).await)
        .await;
    assert!(output.unwrap().content_flags.is_empty());
    assert!(sql[1].contains("pg_advisory_xact_lock"));
    assert!(sql[1].contains("'new@example.com'"));
    assert!(sql[2].ends_with("FOR UPDATE"));
    assert!(sql[3].contains(r#"'{"email":"user@example.com"}'"#));
    assert!(sql[3].contains(r#"'{"email":"new@example.com"}'"#));
    assert!(sql[5].contains("'new@example.com'"));
    assert!(sql[5].contains(r#""user"."email_verified_at" IS NOT NULL"#));
    assert!(sql[5].contains(r#""user"."user_id" <> 42"#));
    assert!(sql[6].starts_with(r#"DELETE FROM "email_token""#));
    assert!(sql[6].contains(r#""user_id" = 42"#));
    assert!(sql[7].contains(r#""email" = 'new@example.com'"#));
    assert!(sql[7].contains(r#""email_verified_at" = NULL"#));
    assert!(sql[7].contains(r#""email_validation_at" = '"#));
    assert!(!sql[7].contains(r#""email_validation_info" = NULL"#));
}

#[tokio::test]
async fn unchanged_email_keeps_its_verification_and_tokens() {
    let (output, sql) = email_change_up_to_filter(None)
        .rows([sample_user(42)])
        .run(async |ctx| update(ctx, new_email("user@example.com")).await)
        .await;
    output.unwrap();
    assert!(sql[5].contains(r#""email" = 'user@example.com'"#));
    assert!(!sql[5].contains(r#""email_verified_at" = "#));
}

#[tokio::test]
async fn email_is_stored_without_a_verdict_while_mailcheck_is_unreachable() {
    let (output, sql) = email_change(None)
        .configure(|server| {
            server.config.mock_mailcheck = false;
            server.mailcheck_api_client = reqwest::Client::builder()
                .no_proxy()
                .resolve("api.mailcheck.ai", SocketAddr::from(([127, 0, 0, 1], 1)))
                .build()
                .unwrap();
        })
        .run(async |ctx| update(ctx, new_email(NEW_EMAIL)).await)
        .await;
    output.unwrap();
    assert!(sql[7].contains(r#""email" = 'new@example.com'"#));
    assert!(sql[7].contains(r#""email_validation_at" = NULL"#));
    assert!(sql[7].contains(r#""email_validation_info" = NULL"#));
}

#[tokio::test]
async fn flagged_email_is_stored_and_queued_for_review() {
    let script = email_change(Some(email_filter(FilterSeverity::Flag)))
        .affected(1)
        .no_rows()
        .rows([review_item()])
        .rows([review_incidence()])
        .rows([review_item()])
        .value("event_id", 2i64);
    let (output, sql) = script
        .run(async |ctx| update(ctx, new_email(NEW_EMAIL)).await)
        .await;
    assert_eq!(
        output.unwrap().content_flags,
        [ContentFlagWarning {
            field: str!("email"),
            reason_category: str!("content_flag"),
            public_reason: Some(str!("unusual address")),
        }]
    );
    assert!(sql[7].contains(r#""email" = 'new@example.com'"#));
    assert!(sql[10].starts_with(r#"INSERT INTO "moderation_review_item""#));
    assert!(sql[10].contains("'user', '42', 11, 'email'"), "{}", sql[10]);

    script
        .assert_failures_surface(ErrorType::User, async |ctx| {
            update(ctx, new_email(NEW_EMAIL)).await
        })
        .await;
}

#[tokio::test]
async fn only_platform_staff_bypass_the_email_filter() {
    let script = email_change_up_to_filter(Some(email_filter(FilterSeverity::Block)));
    let bypass = || UpdateUserBody {
        bypass_filter: true,
        ..new_email(NEW_EMAIL)
    };
    let by_member = script.clone().request(RequestContext {
        user_id: Some(42),
        ..Default::default()
    });
    let error = refusal(by_member, bypass()).await;
    assert!(exn_any_error(&error, |error| {
        error.error_type == ErrorType::PermissionDenied
    }));

    let by_admin = script
        .value("event_id", 2i64)
        .no_rows()
        .affected(1)
        .rows([unverified_user(42)])
        .request(RequestContext {
            user_id: Some(crate::constants::ADMIN_USER_ID),
            ..Default::default()
        });
    let (output, sql) = by_admin.run(async |ctx| update(ctx, bypass()).await).await;
    assert!(output.unwrap().content_flags.is_empty());
    assert!(sql[5].starts_with(r#"INSERT INTO "audit_log""#));
    assert!(sql[5].contains("override"), "{}", sql[5]);
}

#[tokio::test]
async fn unusable_or_taken_emails_are_refused() {
    let audited = || locked_with_email_claim(&sample_user(42)).value("event_id", 1i64);
    for (script, email, expected) in [
        (
            audited(),
            "ne\u{200b}w@example.com",
            ErrorType::InvalidEmail,
        ),
        (audited(), "\u{ff4e}ew@example.com", ErrorType::InvalidEmail),
        (
            email_change_up_to_filter(None).rows([sample_user(77)]),
            NEW_EMAIL,
            ErrorType::UserExists,
        ),
        (
            locked(&sample_user(42)).value("event_id", 1i64).no_rows(),
            "",
            ErrorType::User,
        ),
    ] {
        let error = refusal(script, new_email(email)).await;
        assert_eq!(error.error_type, expected, "{email}");
    }

    let script = email_change_up_to_filter(None).no_rows();
    let error = refusal(script, new_email("new@disposable.com")).await;
    assert_eq!(error.error_type, ErrorType::User);
    assert!(exn_any_error(&error, |error| {
        error.error_type == ErrorType::DisallowedEmail
    }));
}

fn verify_email() -> UpdateUserBody {
    UpdateUserBody {
        email_verified: Maybe::Set(true),
        ..Default::default()
    }
}

#[tokio::test]
async fn verifying_an_email_displaces_other_pending_claims() {
    let other = user::Model {
        revision: 3,
        ..unverified_user(50)
    };
    let script = locked_with_email_claim(&unverified_user(42))
        .value("event_id", 1i64)
        .no_rows()
        .rows([other.clone()])
        .affected(1)
        .rows([other])
        .rows([sample_user(42)]);
    let (output, sql) = script
        .run(async |ctx| update(ctx, verify_email()).await)
        .await;
    assert!(output.unwrap().email_verified_at.is_some());
    assert!(sql[1].contains("'user@example.com'"));
    assert!(sql[4].contains(r#""user"."email_verified_at" IS NOT NULL"#));
    for predicate in [
        "'user@example.com'",
        r#""user"."user_type" = 'regular'"#,
        r#""user"."email_verified_at" IS NULL"#,
        r#""user"."deleted_at" IS NULL"#,
        r#""user"."user_id" <> 42"#,
    ] {
        assert!(sql[5].contains(predicate), "{predicate}");
    }
    assert!(sql[6].starts_with(r#"DELETE FROM "email_token""#));
    assert!(sql[6].contains(r#""user_id" = 50"#));
    assert!(sql[7].contains(r#""email" = ''"#));
    assert!(sql[7].contains(r#""email_verified_at" = NULL"#));
    assert!(sql[7].contains(r#""revision" = 4"#));
    assert!(sql[7].contains(r#""user"."user_id" = 50"#));
    assert!(sql[8].contains(r#""email_verified_at" = '"#));
    assert!(sql[8].contains(r#""user"."user_id" = 42"#));

    script
        .assert_failures_surface(ErrorType::User, async |ctx| {
            update(ctx, verify_email()).await
        })
        .await;
}

#[tokio::test]
async fn email_verification_can_be_withdrawn_without_claiming_the_address() {
    let input = UpdateUserBody {
        email_verified: Maybe::Set(false),
        ..Default::default()
    };
    let (output, sql) = locked(&sample_user(42))
        .value("event_id", 1i64)
        .rows([unverified_user(42)])
        .run(async |ctx| update(ctx, input).await)
        .await;
    output.unwrap();
    assert!(sql[3].contains(r#""email_verified_at" = NULL"#));
}

#[tokio::test]
async fn email_owned_by_another_user_is_not_verified() {
    let taken = locked_with_email_claim(&unverified_user(42))
        .value("event_id", 1i64)
        .rows([sample_user(77)]);
    let error = refusal(taken.clone(), verify_email()).await;
    assert_eq!(error.error_type, ErrorType::UserExists);

    let if_unclaimed = UpdateUserBody {
        verify_email_if_unclaimed: true,
        ..verify_email()
    };
    let (output, sql) = taken
        .rows([unverified_user(42)])
        .run(async |ctx| update(ctx, if_unclaimed).await)
        .await;
    assert!(output.unwrap().email_verified_at.is_none());
    assert!(!sql[5].contains(r#""email_verified_at" = "#));
}

#[tokio::test]
async fn new_or_missing_email_cannot_be_verified() {
    let change_and_verify = UpdateUserBody {
        email: Maybe::Set(str!(NEW_EMAIL)),
        ..verify_email()
    };
    let script = email_change_up_to_filter(None).no_rows().affected(1);
    let error = refusal(script, change_and_verify).await;
    assert_eq!(error.error_type, ErrorType::BadRequest);

    for user_type in [UserType::Regular, UserType::Bot] {
        let without_email = user::Model {
            user_type,
            email: String::new(),
            ..unverified_user(42)
        };
        let script = locked(&without_email).value("event_id", 1i64);
        let error = refusal(script, verify_email()).await;
        assert_eq!(error.error_type, ErrorType::UserEmailEmpty, "{user_type}");
    }
}

fn username_history() -> user_username_history::Model {
    user_username_history::Model {
        history_id: 1,
        user_id: 42,
        previous_name: str!("Example User"),
        previous_slug: str!("example-user"),
        new_name: str!("Former Name"),
        new_slug: str!("former-name"),
        changed_by: 42,
        changed_at: OffsetDateTime::UNIX_EPOCH,
    }
}

fn rename_to(name: &str) -> UpdateUserBody {
    UpdateUserBody {
        name: Maybe::Set(name.to_owned()),
        ..Default::default()
    }
}

/// User 42 takes back a past name, up to the check that no slug is both a user and an alias.
fn rename_to_past_name() -> Script {
    let past_name = alias::Model {
        alias_id: 8,
        alias_type: AliasType::User,
        created_at: OffsetDateTime::UNIX_EPOCH,
        created_by: 42,
        target_id: 42,
        slug: str!("former-name"),
    };
    let renamed = user::Model {
        name: str!("Former Name"),
        slug: str!("former-name"),
        ..sample_user(42)
    };
    locked(&sample_user(42))
        .value("event_id", 1i64)
        .no_rows()
        .no_rows()
        .no_rows()
        .rows([past_name])
        .affected(1)
        .value("alias_id", 9i64)
        .rows([username_history()])
        .rows([renamed])
}

#[tokio::test]
async fn rename_updates_the_slug_and_checks_both_slugs_against_aliases() {
    let script = rename_to_past_name()
        .no_rows()
        .no_rows()
        .no_rows()
        .no_rows();
    let (output, sql) = script
        .run(async |ctx| update(ctx, rename_to("Former Name")).await)
        .await;
    assert_eq!(output.unwrap().slug, "former-name");
    assert!(sql[2].contains(r#"'{"name":"Example User","slug":"example-user"}'"#));
    assert!(sql[2].contains(r#"'{"name":"Former Name","slug":"former-name"}'"#));
    assert!(sql[10].contains(r#""name" = 'Former Name'"#));
    assert!(sql[10].contains(r#""slug" = 'former-name'"#));
    for (index, table, slug) in [
        (11, "alias", "example-user"),
        (12, "user", "example-user"),
        (13, "alias", "former-name"),
        (14, "user", "former-name"),
    ] {
        let condition = format!(r#""{table}"."slug" = '{slug}'"#);
        assert!(sql[index].contains(&condition), "{}", sql[index]);
    }
}

#[tokio::test]
async fn rename_reports_database_failures() {
    let checked = rename_to_past_name()
        .no_rows()
        .no_rows()
        .no_rows()
        .no_rows();
    let failing = (0..15).map(|index| {
        let script = checked.failing_at(index);
        // Both slugs are checked concurrently, so the second check still runs after the first fails.
        match index {
            11 | 12 => script.no_rows().no_rows(),
            _ => script,
        }
    });
    for script in failing {
        let (output, _) = script
            .run(async |ctx| update(ctx, rename_to("Former Name")).await)
            .await;
        assert_eq!(output.unwrap_err().error_type, ErrorType::User);
    }
}

#[tokio::test]
async fn rename_within_the_same_slug_skips_the_alias_checks() {
    let (output, sql) = locked(&sample_user(42))
        .value("event_id", 1i64)
        .no_rows()
        .rows([username_history()])
        .rows([sample_user(42)])
        .run(async |ctx| update(ctx, rename_to("EXAMPLE user")).await)
        .await;
    output.unwrap();
    assert!(sql[2].contains(r#"'{"name":"EXAMPLE user"}'"#));
    assert!(sql[5].contains(r#""name" = 'EXAMPLE user'"#));
    assert!(!sql[5].contains(r#""slug" = "#));
}

fn set_avatar(uploaded_blob_id: Option<&str>) -> UpdateUserBody {
    UpdateUserBody {
        avatar_uploaded_blob_id: Maybe::Set(uploaded_blob_id.map(str::to_owned)),
        ..Default::default()
    }
}

#[tokio::test]
async fn removed_avatar_is_cleared_in_both_sizes_and_in_the_cache() {
    let with_avatar = user::Model {
        avatar_s3_hash: Some(vec![0xab; 64]),
        tinyavatar_s3_hash: Some(vec![0xcd; 64]),
        ..sample_user(42)
    };
    let script = locked(&with_avatar)
        .value("event_id", 1i64)
        .rows([sample_user(42)])
        .redis(&[b":1\r\n"]);
    let (output, sql) = script
        .run(async |ctx| update(ctx, set_avatar(None)).await)
        .await;
    output.unwrap();
    assert!(
        sql[2].contains(r#"'{"avatar":true}', '{"avatar":false}'"#),
        "{}",
        sql[2]
    );
    assert!(sql[3].contains(r#""avatar_s3_hash" = NULL"#));
    assert!(sql[3].contains(r#""tinyavatar_s3_hash" = NULL"#));
    assert_eq!(script.redis_commands(), ["DEL user_avatar:42"]);

    let (output, _) = script
        .redis(&[b"-ERR offline\r\n"])
        .run(async |ctx| update(ctx, set_avatar(None)).await)
        .await;
    assert_eq!(output.unwrap_err().error_type, ErrorType::User);
}

/// Serves `object` at every path and records each request line.
async fn serve_objects(
    listener: TcpListener,
    object: Vec<u8>,
    requests: Arc<Mutex<Vec<String>>>,
) {
    loop {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            request.push(socket.read_u8().await.unwrap());
        }
        let request = String::from_utf8(request).unwrap();
        let line = request.lines().next().unwrap().to_owned();
        let mut response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: image/png\r\ncontent-length: {}\r\nlast-modified: Thu, 01 Jan 2026 00:00:00 GMT\r\nconnection: close\r\n\r\n",
            object.len(),
        )
        .into_bytes();
        if line.starts_with("GET ") {
            response.extend_from_slice(&object);
        }
        requests.lock().unwrap().push(line);
        socket.write_all(&response).await.unwrap();
    }
}

fn uploaded_avatar(created_by: i64, size: usize) -> blob_pending::Model {
    blob_pending::Model {
        external_id: str!("upload"),
        created_by,
        created_at: OffsetDateTime::UNIX_EPOCH,
        expires_at: OffsetDateTime::UNIX_EPOCH,
        expected_length: i64::try_from(size).unwrap(),
        s3_path: str!("uploads/upload"),
        s3_hash: Some(vec![0xab; 64]),
        presign_url: String::new(),
        site_id: None,
        page_id: None,
        content_type_label: Some(str!("PNG image data")),
        content_type_description: Some(str!("PNG image data, 1 x 1")),
    }
}

#[tokio::test]
async fn uploaded_avatar_is_stored_by_its_hash() {
    static ENDPOINT: OnceLock<String> = OnceLock::new();
    let png = hex::decode(concat!(
        "89504e470d0a1a0a0000000d4948445200000001000000010802000000907753de",
        "0000000c49444154789c63f8cfc0000003010100c9fe92ef0000000049454e44ae426082",
    ))
    .unwrap();
    let size = png.len();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    ENDPOINT
        .set(format!("http://{}", listener.local_addr().unwrap()))
        .unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let server = tokio::spawn(serve_objects(listener, png, Arc::clone(&requests)));

    let script = locked(&sample_user(42))
        .value("event_id", 1i64)
        .rows([uploaded_avatar(42, size)])
        .rows([sample_user(42)])
        .redis(&[b":1\r\n"])
        .configure(|server| {
            let region = Region::Custom {
                region: str!("test"),
                endpoint: ENDPOINT.get().unwrap().clone(),
            };
            let credentials = Credentials::anonymous().unwrap();
            server.s3_files_bucket = Bucket::new("unit-test", region, credentials)
                .unwrap()
                .with_path_style();
        });
    let (output, sql) = script
        .run(async |ctx| update(ctx, set_avatar(Some("upload"))).await)
        .await;
    server.abort();
    output.unwrap();

    assert!(
        sql[2].contains(r#"'{"avatar":false}', '{"avatar":true}'"#),
        "{}",
        sql[2]
    );
    let hash = format!(r#""avatar_s3_hash" = '\x{}'"#, "AB".repeat(64));
    assert!(sql[4].contains(&hash), "{}", sql[4]);
    assert!(sql[4].contains(r#""tinyavatar_s3_hash" = "#));
    assert_eq!(script.redis_commands(), ["DEL user_avatar:42"]);
    let object = format!("/unit-test/{}", "ab".repeat(64));
    let requests = requests.lock().unwrap();
    assert!(requests[0].starts_with(&format!("HEAD {object} ")));
    assert!(requests[1].starts_with(&format!("GET {object} ")));
}

#[tokio::test]
async fn avatar_uploaded_by_another_user_is_refused() {
    let script = locked(&sample_user(42))
        .value("event_id", 1i64)
        .rows([uploaded_avatar(77, 69)]);
    let error = refusal(script, set_avatar(Some("upload"))).await;
    assert_eq!(error.error_type, ErrorType::User);
    assert!(exn_any_error(&error, |error| {
        error.error_type == ErrorType::BlobNotFound
    }));
}

/// The error for a violation of the unique index `index`, decoded by the driver from PostgreSQL's wire format because it has no public constructor.
async fn unique_violation(index: &str) -> DbErr {
    let fields = format!(
        "SERROR\0VERROR\0C23505\0Mduplicate key value violates unique constraint \"{index}\"\0\0",
    );
    let length = u32::try_from(fields.len() + 4).unwrap().to_be_bytes();
    let response = [b"E".as_slice(), &length, fields.as_bytes()].concat();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let length = socket.read_u32().await.unwrap();
        let mut startup = vec![0; usize::try_from(length).unwrap() - 4];
        socket.read_exact(&mut startup).await.unwrap();
        socket.write_all(&response).await.unwrap();
    });
    let url = format!("postgres://wikijump@{address}/wikijump?sslmode=disable");
    let error = PgConnection::connect(&url).await.unwrap_err();
    server.await.unwrap();
    DbErr::Query(RuntimeErr::SqlxError(Arc::new(error)))
}

#[tokio::test]
async fn unique_index_violations_name_the_value_that_is_taken() {
    for (index, expected, message) in [
        (
            VERIFIED_EMAIL_UNIQUE_INDEX,
            ErrorType::UserExists,
            "cannot verify email, another active user already owns it",
        ),
        (
            SLUG_UNIQUE_INDEX,
            ErrorType::UserExists,
            "cannot rename user, another user already has the slug",
        ),
        (
            "user_pkey",
            ErrorType::User,
            "failed to update user 'example-user' (ID 42)",
        ),
    ] {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_user(42)], [sample_user(42)]])
            .append_query_results([[inserted_id_row("event_id", 1)]])
            .append_query_errors([unique_violation(index).await])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let input = UpdateUserBody {
            no_redirect: Maybe::Set(true),
            ..Default::default()
        };
        let error = update(&ctx, input).await.unwrap_err();
        assert_eq!(error.error_type, expected);
        assert_eq!(error.message, message);
    }
}

async fn correct_email(ctx: &ServiceContext<'_>) -> Result<bool> {
    UserService::update_unverified_email(ctx, 42, str!(NEW_EMAIL), IP).await
}

#[tokio::test]
async fn unverified_email_can_be_corrected() {
    let script = Script::default()
        .rows([unverified_user(42)])
        .rows([unverified_user(42)])
        .affected(1)
        .rows([unverified_user(42)])
        .value("event_id", 1i64)
        .no_rows()
        .no_rows()
        .affected(1)
        .rows([unverified_user(42)]);
    let (updated, sql) = script.run(correct_email).await;
    assert!(updated.unwrap());
    assert!(sql[8].contains(r#""email" = 'new@example.com'"#));

    script
        .assert_failures_surface(ErrorType::User, correct_email)
        .await;
}

#[tokio::test]
async fn verified_or_special_users_keep_their_email() {
    let bot = user::Model {
        user_type: UserType::Bot,
        ..unverified_user(42)
    };
    let verified_meanwhile = Script::default()
        .rows([unverified_user(42)])
        .rows([unverified_user(42)])
        .affected(1)
        .rows([sample_user(42)]);
    for script in [
        Script::default().rows([sample_user(42)]),
        Script::default().rows([bot]),
        verified_meanwhile,
    ] {
        let (updated, sql) = script.run(correct_email).await;
        assert!(!updated.unwrap());
        assert!(!sql.iter().any(|sql| sql.starts_with("UPDATE")));
    }
}
