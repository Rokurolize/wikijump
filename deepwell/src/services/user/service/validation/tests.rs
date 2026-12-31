/*
 * services/user/service/validation/tests.rs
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
use crate::constants::{
    ADMIN_USER_ID, ANONYMOUS_USER_ID, SAMPLE_USER_ID, SYSTEM_USER_ID,
};
use crate::error::exn_any_error;
use crate::error::prelude::ExnError;
use crate::models::alias::Model as AliasModel;
use crate::models::filter::Model as FilterModel;
use crate::services::context::RequestContext;
use crate::services::email::EmailService;
use crate::services::user::test_support::Script;
use crate::types::{AliasType, FilterMatchKind, FilterSeverity};
use sea_orm::RuntimeErr;
use sea_orm::sqlx::{Connection, PgConnection};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::Arc;
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub(in crate::services::user::service) const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// Log arguments are evaluated only while their level is enabled.
pub(in crate::services::user::service) fn evaluate_log_arguments() {
    log::set_max_level(log::LevelFilter::Trace);
}

pub(in crate::services::user::service) fn caused_by(
    error: &ExnError,
    expected: &ErrorType,
) -> bool {
    exn_any_error(error, |cause| cause.error_type == *expected)
}

pub(in crate::services::user::service) fn is_filter_violation(
    error: &ExnError,
    expected_field: &str,
) -> bool {
    exn_any_error(error, |cause| {
        matches!(
            &cause.error_type,
            ErrorType::FilterViolation { field, .. } if field == expected_field
        )
    })
}

pub(in crate::services::user::service) fn filter(
    regex: &str,
    severity: FilterSeverity,
) -> FilterModel {
    FilterModel {
        filter_id: 3,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        site_id: None,
        affects_user: true,
        affects_email: true,
        affects_page: false,
        affects_file: false,
        affects_forum: false,
        affects_message: false,
        match_kind: FilterMatchKind::Regex,
        severity,
        public_reason: Some(str!("not allowed here")),
        regex: str!(regex),
        description: str!("test filter"),
    }
}

pub(in crate::services::user::service) fn user_alias(
    slug: &str,
    target_id: i64,
) -> AliasModel {
    AliasModel {
        alias_id: 5,
        alias_type: AliasType::User,
        created_at: OffsetDateTime::UNIX_EPOCH,
        created_by: target_id,
        target_id,
        slug: str!(slug),
    }
}

/// The driver builds its database errors only from a server's reply, so a loopback server sends one.
async fn postgres_error(code: &str, message: &str) -> DbErr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let url = format!("postgres://test:test@{address}/test?sslmode=disable");
    let fields = format!("SERROR\0VERROR\0C{code}\0M{message}\0\0");
    let refuse = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        assert_ne!(stream.read(&mut [0; 1024]).await.unwrap(), 0);
        stream.write_u8(b'E').await.unwrap();
        stream.write_u32(fields.len() as u32 + 4).await.unwrap();
        stream.write_all(fields.as_bytes()).await.unwrap();
    };
    let (connection, ()) = join!(PgConnection::connect(&url), refuse);
    DbErr::Exec(RuntimeErr::SqlxError(Arc::new(connection.unwrap_err())))
}

pub(in crate::services::user::service) async fn duplicate_key(index: &str) -> DbErr {
    let message = format!("duplicate key value violates unique constraint \"{index}\"");
    postgres_error("23505", &message).await
}

#[tokio::test]
async fn unique_violations_are_told_apart_by_index() {
    for (error, expected) in [
        (
            duplicate_key(SLUG_UNIQUE_INDEX).await,
            Some(UserUniqueViolation::Slug),
        ),
        (
            duplicate_key(VERIFIED_EMAIL_UNIQUE_INDEX).await,
            Some(UserUniqueViolation::VerifiedEmail),
        ),
        (duplicate_key("user_pkey").await, None),
        (postgres_error("23503", SLUG_UNIQUE_INDEX).await, None),
        (DbErr::Custom(str!(SLUG_UNIQUE_INDEX)), None),
    ] {
        assert_eq!(user_unique_violation(&error), expected, "{error}");
    }
}

async fn lock(ctx: &ServiceContext<'_>) -> Result<()> {
    lock_email_claims(ctx, "User@example.com").await
}

#[tokio::test]
async fn email_claims_are_locked_by_normalized_address() {
    let script = Script::default().affected(1);
    let (locked, sql) = script.run(lock).await;
    locked.unwrap();
    assert!(sql[0].starts_with("SELECT pg_advisory_xact_lock("));
    assert!(sql[0].contains("lower(normalize('User@example.com', nfkc))"));
    script.assert_failures_surface(ErrorType::User, lock).await;
}

#[test]
fn forum_signature_is_limited_to_400_characters_and_4_lines() {
    for accepted in [str!(""), "\u{3042}".repeat(400), str!("a\nb\nc\nd")] {
        validate_forum_signature(&accepted).unwrap();
    }
    for refused in ["\u{3042}".repeat(401), str!("a\nb\nc\nd\ne")] {
        let error = validate_forum_signature(&refused).unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
    }
}

#[test]
fn only_site_users_keep_the_category_separator() {
    for (user_type, name, slug) in [
        (UserType::Site, "site:Test Wiki", "site:test-wiki"),
        (UserType::Regular, "group:Some Name", "group-some-name"),
    ] {
        assert_eq!(get_user_slug(name, user_type), slug);
    }
}

#[test]
fn user_name_needs_4_bytes_and_2_characters_and_no_invisible_ones() {
    evaluate_log_arguments();
    let config = Config::integration_testing();
    assert_eq!(config.minimum_name_bytes, 4);
    assert_eq!(config.minimum_name_chars, 2);

    for name in ["user", "\u{65e5}\u{672c}"] {
        check_user_name(&config, name, name).unwrap();
    }
    for (slug, name, expected) in [
        ("", "----", ErrorType::UserSlugEmpty),
        ("abc", "abc", ErrorType::UserNameTooShort),
        ("\u{20bb7}", "\u{20bb7}", ErrorType::UserNameTooShort),
        ("user", "us\u{200b}er", ErrorType::UserNameInvalidCharacters),
        ("us\u{200b}er", "user", ErrorType::UserNameInvalidCharacters),
    ] {
        let error = check_user_name(&config, slug, name).unwrap_err();
        assert_eq!(error.error_type, expected, "{name:?}");
    }

    let error = check_user_name(&config, "a-b", "\u{e9}").unwrap_err();
    assert!(error.message.contains("(2 < 4 bytes)"), "{}", error.message);
}

async fn validated(email: &str) -> EmailValidationOutput {
    evaluate_log_arguments();
    let (output, _) = Script::default()
        .run(async |ctx| EmailService::validate(ctx, email).await)
        .await;
    output.unwrap()
}

#[tokio::test]
async fn deliverable_emails_pass_and_keep_the_validation_result() {
    for (email, classification) in [
        ("user@example.com", "normal"),
        ("user+tag@example.com", "alias"),
        ("admin@example.com", "role"),
    ] {
        let output = validated(email).await;
        let json = check_email_validation("example-user", &output).unwrap();
        assert_eq!(json["classification"], classification, "{email}");
        assert_eq!(json["email"], email);
    }
}

#[tokio::test]
async fn disposable_spam_and_undeliverable_emails_are_refused() {
    for (email, expected) in [
        ("user@disposable.com", ErrorType::DisallowedEmail),
        ("user@spam.xxx", ErrorType::DisallowedEmail),
        ("user@invalid.com", ErrorType::InvalidEmail),
    ] {
        let output = validated(email).await;
        let error = check_email_validation("example-user", &output).unwrap_err();
        assert_eq!(error.error_type, expected, "{email}");
    }
}

#[test]
fn filters_apply_to_everyone_but_internal_accounts_and_bypasses() {
    for (bypass, user_type, user_id, expected) in [
        (false, UserType::Regular, None, true),
        (false, UserType::Bot, Some(42), true),
        (true, UserType::Regular, Some(42), false),
        (false, UserType::Site, None, false),
        (false, UserType::System, None, false),
        (false, UserType::Regular, Some(ADMIN_USER_ID), false),
        (false, UserType::Regular, Some(SYSTEM_USER_ID), false),
        (false, UserType::Regular, Some(ANONYMOUS_USER_ID), false),
        (false, UserType::Regular, Some(SAMPLE_USER_ID), false),
    ] {
        assert_eq!(
            should_check_filter(bypass, user_type, user_id),
            expected,
            "{bypass} {user_type:?} {user_id:?}"
        );
    }
}

fn live_slugs(slugs: &[&str]) -> Script {
    Script::default().rows(
        slugs
            .iter()
            .map(|slug| BTreeMap::from([("slug", Value::from(*slug))])),
    )
}

#[tokio::test]
async fn slug_that_looks_like_another_live_slug_is_refused() {
    evaluate_log_arguments();
    let (checked, sql) = live_slugs(&["unrelated", "example-user"])
        .run(async |ctx| {
            UserService::check_slug_confusable(ctx, "examp1e-user", Some(42)).await
        })
        .await;
    assert_eq!(checked.unwrap_err().error_type, ErrorType::UserExists);
    assert!(sql[0].contains("deleted_at IS NULL AND user_id <> 42"));
}

async fn check(ctx: &ServiceContext<'_>) -> Result<()> {
    UserService::check_slug_confusable(ctx, "example-user", None).await
}

#[tokio::test]
async fn distinct_and_identical_slugs_are_not_confusable() {
    let script = live_slugs(&["unrelated", "example-user"]);
    let (checked, sql) = script.run(check).await;
    checked.unwrap();
    assert!(sql[0].ends_with(&format!("user_id <> {}", i64::MIN)));
    script.assert_failures_surface(ErrorType::User, check).await;
}

async fn filter_name(
    ctx: &ServiceContext<'_>,
    override_requested: bool,
) -> Result<Vec<FilterFlag>> {
    UserService::run_name_filter(
        ctx,
        "Spam User",
        "spam-user",
        ObjectScope::User(42),
        IP,
        override_requested,
    )
    .await
}

async fn filter_email(
    ctx: &ServiceContext<'_>,
    override_requested: bool,
) -> Result<Vec<FilterFlag>> {
    UserService::run_email_filter(
        ctx,
        "spam@example.com",
        ObjectScope::User(42),
        IP,
        override_requested,
    )
    .await
}

fn flagged_fields(flags: Vec<FilterFlag>) -> Vec<(String, String)> {
    flags
        .into_iter()
        .map(|flag| (flag.field, flag.value))
        .collect()
}

#[tokio::test]
async fn flagging_filters_report_each_matching_field_without_writing() {
    let script = Script::default().rows([filter("(?i)spam", FilterSeverity::Flag)]);
    let (flags, sql) = script.run(async |ctx| filter_name(ctx, false).await).await;
    assert_eq!(
        flagged_fields(flags.unwrap()),
        [
            (str!("name"), str!("Spam User")),
            (str!("slug"), str!("spam-user")),
        ],
    );
    assert!(sql[0].contains(r#""affects_user" = TRUE"#));
    assert!(sql[0].contains(r#""site_id" IS NULL"#));
    assert!(sql[0].contains(r#""deleted_at" IS NULL"#));

    let (flags, sql) = script.run(async |ctx| filter_email(ctx, false).await).await;
    assert_eq!(
        flagged_fields(flags.unwrap()),
        [(str!("email"), str!("spam@example.com"))],
    );
    assert!(sql[0].contains(r#""affects_email" = TRUE"#));
}

#[tokio::test]
async fn blocking_filters_refuse_the_value_and_record_the_violation() {
    let blocked = Script::default().rows([filter("(?i)spam", FilterSeverity::Block)]);

    let script = blocked
        .clone()
        .value("event_id", 1i64)
        .value("event_id", 2i64);
    let (flags, sql) = script.run(async |ctx| filter_name(ctx, false).await).await;
    let error = flags.unwrap_err();
    assert_eq!(error.error_type, ErrorType::User);
    assert!(is_filter_violation(&error, "name"));
    assert!(sql[1].contains("'filter.violation'"));
    assert!(sql[2].contains("'filter.violation'"));

    let script = blocked.value("event_id", 1i64);
    let (flags, sql) = script.run(async |ctx| filter_email(ctx, false).await).await;
    let error = flags.unwrap_err();
    assert_eq!(error.error_type, ErrorType::User);
    assert!(is_filter_violation(&error, "email"));
    assert!(sql[1].contains("'filter.violation'"));
}

fn requested_by(user_id: i64) -> RequestContext {
    RequestContext {
        user_id: Some(user_id),
        ..Default::default()
    }
}

#[tokio::test]
async fn platform_filter_override_is_refused_to_ordinary_users() {
    let script = Script::default()
        .request(requested_by(7))
        .rows([filter("(?i)spam", FilterSeverity::Block)]);
    let (by_name, _) = script.run(override_name).await;
    let (by_email, _) = script.run(override_email).await;
    for flags in [by_name, by_email] {
        let error = flags.unwrap_err();
        assert_eq!(error.error_type, ErrorType::User);
        assert!(caused_by(&error, &ErrorType::PermissionDenied));
    }
}

async fn override_name(ctx: &ServiceContext<'_>) -> Result<Vec<FilterFlag>> {
    filter_name(ctx, true).await
}

async fn override_email(ctx: &ServiceContext<'_>) -> Result<Vec<FilterFlag>> {
    filter_email(ctx, true).await
}

#[tokio::test]
async fn admin_override_passes_the_filter_and_is_audited() {
    let email_script = Script::default()
        .request(requested_by(ADMIN_USER_ID))
        .rows([filter("(?i)spam", FilterSeverity::Block)])
        .value("event_id", 1i64);
    let (flags, sql) = email_script.run(override_email).await;
    assert!(flags.unwrap().is_empty());
    assert!(sql[1].contains("'filter.override'"));
    email_script
        .assert_failures_surface(ErrorType::User, override_email)
        .await;

    let name_script = email_script.value("event_id", 2i64);
    let (flags, sql) = name_script.run(override_name).await;
    assert!(flags.unwrap().is_empty());
    assert!(sql[1].contains("'filter.override'"));
    assert!(sql[2].contains("'filter.override'"));

    // The name and the slug are checked together, so a failure on the name does not stop the slug.
    for failing in [
        name_script.failing_at(0),
        name_script.failing_at(1).value("event_id", 2i64),
        name_script.failing_at(2),
    ] {
        let (flags, _) = failing.run(override_name).await;
        assert_eq!(flags.unwrap_err().error_type, ErrorType::User);
    }
}
