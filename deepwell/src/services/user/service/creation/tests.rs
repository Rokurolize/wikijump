/*
 * services/user/service/creation/tests.rs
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

use super::super::validation::tests::{
    IP, caused_by, duplicate_key, evaluate_log_arguments, filter, is_filter_violation,
    user_alias,
};
use super::super::{SLUG_UNIQUE_INDEX, VERIFIED_EMAIL_UNIQUE_INDEX};
use super::*;
use crate::error::prelude::ExnError;
use crate::models::moderation_review_incidence::Model as IncidenceModel;
use crate::models::moderation_review_item::Model as ReviewItemModel;
use crate::runtime::ServerStateInner;
use crate::services::context::test_state::{sample_user, state_with_database};
use crate::services::user::structs::tests::wikidot_user;
use crate::services::user::test_support::Script;
use crate::types::FilterSeverity;
use sea_orm::{DbBackend, DbErr, MockDatabase, MockExecResult, TransactionTrait};
use std::fmt::Debug;
use std::net::TcpListener;
use time::OffsetDateTime;

const PASSWORD: &str = "an unlikely phrase 8461";

fn new_user() -> CreateUser {
    CreateUser {
        user_type: UserType::Regular,
        name: str!("New User"),
        email: str!("new@example.com"),
        locales: vec![str!("en")],
        password: String::new(),
        bypass_filter: false,
        bypass_email_verification: false,
        override_user_id: None,
        passcode: None,
        ip_address: IP,
    }
}

fn site_user() -> CreateUser {
    CreateUser {
        user_type: UserType::Site,
        name: str!("site:test"),
        email: String::new(),
        ..new_user()
    }
}

async fn create(
    script: &Script,
    input: CreateUser,
) -> (Result<CreateUserOutput>, Vec<String>) {
    evaluate_log_arguments();
    script
        .run(async |ctx| UserService::create(ctx, input).await)
        .await
}

async fn refusal(script: &Script, input: CreateUser) -> ExnError {
    let (output, sql) = create(script, input).await;
    assert!(
        !sql.iter()
            .any(|sql| sql.starts_with(r#"INSERT INTO "user""#))
    );
    output.unwrap_err()
}

/// The name and email filters run together, so a failure of the first lets the second one through.
async fn assert_failures_surface<T: Debug>(
    script: &Script,
    name_filter: usize,
    expected: ErrorType,
    call: impl AsyncFn(&ServiceContext<'_>) -> Result<T>,
) {
    let (output, sql) = script.run(&call).await;
    output.unwrap();
    for index in 0..sql.len() {
        let mut failing = script.failing_at(index);
        if index == name_filter {
            failing = failing.no_rows();
        }
        let (output, _) = failing.run(&call).await;
        assert_eq!(output.unwrap_err().error_type, expected, "{index}");
    }
}

fn sequence_id() -> Script {
    Script::default().rows([KnownUserModel { user_id: 42 }])
}

fn filtered() -> Script {
    sequence_id().no_rows().no_rows()
}

fn unclaimed_name() -> Script {
    filtered()
        .no_rows()
        .no_rows()
        .value("slug", "somebody-else")
        .no_rows()
}

fn inserted(script: Script, user_id: i64) -> Script {
    script
        .affected(1)
        .no_rows()
        .value("user_id", user_id)
        .value("event_id", 1i64)
}

fn unremarkable(script: Script) -> Script {
    script
        .no_rows()
        .value("num_items", 0i64)
        .value("num_items", 0i64)
        .no_rows()
}

fn registration() -> Script {
    unremarkable(inserted(unclaimed_name(), 42).no_rows())
}

#[tokio::test]
async fn registration_stores_an_unverified_user_and_records_it() {
    let input = CreateUser {
        name: str!("- New User -"),
        password: str!(PASSWORD),
        ..new_user()
    };
    let (output, sql) = create(&registration(), input).await;
    let output = output.unwrap();
    assert_eq!(output.user_id, 42);
    assert_eq!(output.slug, "new-user");
    assert!(output.content_flags.is_empty());

    assert!(sql[0].starts_with(r#"INSERT INTO "known_user""#));
    assert!(sql[3].contains(
        r#"("wikidot_user"."name" = 'New User' OR "wikidot_user"."slug" = 'new-user') AND "wikidot_user"."is_deleted" = FALSE"#
    ));
    assert!(sql[4].contains(
        r#"("user"."name" = 'New User' OR "user"."slug" = 'new-user') AND "user"."deleted_at" IS NULL"#
    ));
    assert!(sql[8].contains(r#""user"."email_verified_at" IS NOT NULL"#));
    assert!(sql[9].starts_with(r#"INSERT INTO "user""#));
    assert!(sql[9].contains("(42, 'regular', "));
    assert!(sql[9].contains("'New User', 'new-user', 2, 'new@example.com', NULL, '{"));
    assert!(sql[9].contains("'$argon2id$"));
    assert!(sql[10].contains("'user.create'"));
    assert!(!sql.iter().any(|sql| sql.contains(PASSWORD)));
}

#[tokio::test]
async fn registration_reports_database_failures() {
    assert_failures_surface(&registration(), 1, ErrorType::User, async |ctx| {
        UserService::create(ctx, new_user()).await
    })
    .await;
}

fn mailcheck_offline(server: &mut ServerStateInner) {
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    server.config.mock_mailcheck = false;
    server.mailcheck_api_client = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all(format!("http://{closed}")).unwrap())
        .build()
        .unwrap();
}

#[tokio::test]
async fn email_goes_unvalidated_when_bypassed_or_the_checker_is_down() {
    for (script, bypass_email_verification) in [
        (registration(), true),
        (registration().configure(mailcheck_offline), false),
    ] {
        let input = CreateUser {
            bypass_email_verification,
            ..new_user()
        };
        let (output, sql) = create(&script, input).await;
        assert_eq!(output.unwrap().user_id, 42);
        assert!(sql[9].contains("'new@example.com', NULL, NULL, NULL, '!'"));
    }
}

#[tokio::test]
async fn malformed_input_is_refused() {
    let with_name = |name: &str| CreateUser {
        name: str!(name),
        ..new_user()
    };
    let with_email = |email: &str| CreateUser {
        email: str!(email),
        ..new_user()
    };
    for (input, expected) in [
        (with_name("----"), ErrorType::UserSlugEmpty),
        (with_name("abc"), ErrorType::UserNameTooShort),
        (
            with_email("ne\u{200b}w@example.com"),
            ErrorType::InvalidEmail,
        ),
        (
            with_email("ne\u{ff57}@example.com"),
            ErrorType::InvalidEmail,
        ),
    ] {
        let error = refusal(&sequence_id(), input).await;
        assert_eq!(error.error_type, expected);
    }

    let without_locale = CreateUser {
        locales: Vec::new(),
        ..new_user()
    };
    let error = refusal(&filtered(), without_locale).await;
    assert_eq!(error.error_type, ErrorType::User);
    assert!(caused_by(&error, &ErrorType::BadRequest));
}

#[tokio::test]
async fn blocked_name_stops_the_registration() {
    let script = sequence_id()
        .rows([filter("New User", FilterSeverity::Block)])
        .value("event_id", 1i64)
        .no_rows();
    let error = refusal(&script, new_user()).await;
    assert_eq!(error.error_type, ErrorType::User);
    assert!(is_filter_violation(&error, "name"));
}

#[tokio::test]
async fn name_taken_anywhere_is_refused() {
    for script in [
        filtered().rows([wikidot_user(7)]),
        filtered().no_rows().rows([sample_user(43)]),
        filtered()
            .no_rows()
            .no_rows()
            .no_rows()
            .rows([user_alias("new-user", 43)]),
    ] {
        let error = refusal(&script, new_user()).await;
        assert_eq!(error.error_type, ErrorType::UserExists);
    }

    let lookalike = filtered()
        .no_rows()
        .no_rows()
        .value("slug", "new-us\u{435}r");
    let error = refusal(&lookalike, new_user()).await;
    assert_eq!(error.error_type, ErrorType::User);
    assert!(caused_by(&error, &ErrorType::UserExists));
}

#[tokio::test]
async fn email_must_be_present_acceptable_and_unowned() {
    let with_email = |email: &str| CreateUser {
        email: str!(email),
        ..new_user()
    };
    let before_aliases = filtered().no_rows().no_rows().no_rows();
    let error = refusal(&before_aliases, with_email("")).await;
    assert_eq!(error.error_type, ErrorType::UserEmailEmpty);

    let error = refusal(&unclaimed_name(), with_email("new@disposable.com")).await;
    assert_eq!(error.error_type, ErrorType::User);
    assert!(caused_by(&error, &ErrorType::DisallowedEmail));

    let owned = unclaimed_name().affected(1).rows([sample_user(43)]);
    let error = refusal(&owned, new_user()).await;
    assert_eq!(error.error_type, ErrorType::UserExists);
}

#[tokio::test]
async fn weak_password_is_refused() {
    let input = CreateUser {
        password: str!("short"),
        ..new_user()
    };
    let error = refusal(&unclaimed_name(), input).await;
    assert_eq!(error.error_type, ErrorType::User);
    assert!(caused_by(
        &error,
        &ErrorType::UserPasswordTooShort {
            length: 5,
            minimum: 15,
        },
    ));
}

async fn registration_losing_a_race(error: DbErr) -> ExnError {
    evaluate_log_arguments();
    let database = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[KnownUserModel { user_id: 42 }]])
        .append_query_results(vec![Vec::<WikijumpUserModel>::new(); 7])
        .append_exec_results([MockExecResult::default()])
        .append_query_errors([error])
        .into_connection();
    let state = state_with_database(database.clone()).await;
    let transaction = database.begin().await.unwrap();
    let ctx = ServiceContext::new(&state, &transaction);
    UserService::create(&ctx, new_user()).await.unwrap_err()
}

#[tokio::test]
async fn losing_a_race_for_the_slug_or_email_reads_as_an_existing_user() {
    for (index, message) in [
        (SLUG_UNIQUE_INDEX, "conflicting name or slug"),
        (VERIFIED_EMAIL_UNIQUE_INDEX, "conflicting email"),
    ] {
        let error = registration_losing_a_race(duplicate_key(index).await).await;
        assert_eq!(error.error_type, ErrorType::UserExists);
        assert!(error.message.contains(message), "{}", error.message);
    }
    let error = registration_losing_a_race(duplicate_key("user_pkey").await).await;
    assert_eq!(error.error_type, ErrorType::User);
}

fn review_item() -> ReviewItemModel {
    ReviewItemModel {
        review_item_id: 6,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        resolved_at: None,
        site_id: None,
        item_type: str!("content_flag"),
        object_type: str!("user"),
        object_id: str!("42"),
        filter_id: Some(3),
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
        resolution_note_visibility: str!("reviewer_only"),
        vandalism_score_id: None,
    }
}

fn review_incidence() -> IncidenceModel {
    IncidenceModel {
        incidence_id: 8,
        review_item_id: 6,
        created_at: OffsetDateTime::UNIX_EPOCH,
        actor_user_id: None,
        ip_address: IP.into(),
        filter_id: 3,
        severity: str!("flag"),
        object_type: str!("user"),
        object_id: str!("42"),
        field: str!("email"),
        public_reason: None,
        submitted_value: str!("new@example.com"),
        context: serde_json::json!({}),
    }
}

#[tokio::test]
async fn flagged_email_registers_the_user_and_opens_a_review() {
    let named = sequence_id()
        .no_rows()
        .rows([filter("^new@", FilterSeverity::Flag)])
        .no_rows()
        .no_rows()
        .no_rows()
        .no_rows();
    let flagged = inserted(named, 42)
        .no_rows()
        .affected(1)
        .no_rows()
        .rows([review_item()])
        .rows([review_incidence()])
        .rows([review_item()])
        .value("event_id", 2i64);
    let (output, sql) = create(&unremarkable(flagged), new_user()).await;
    let output = output.unwrap();
    assert_eq!(output.user_id, 42);
    assert_eq!(output.content_flags.len(), 1);
    assert_eq!(output.content_flags[0].field, "email");
    assert!(sql[14].starts_with(r#"INSERT INTO "moderation_review_item""#));
    assert!(sql[14].contains("'user', '42'"));
}

#[tokio::test]
async fn explicit_id_must_be_free_and_fit_the_wikidot_range() {
    let with_id = |user_id| CreateUser {
        override_user_id: Some(user_id),
        ..new_user()
    };
    let error = refusal(&Script::default(), with_id(0)).await;
    assert_eq!(error.error_type, ErrorType::BadRequest);

    let taken = Script::default().rows([KnownUserModel { user_id: 7 }]);
    let error = refusal(&taken, with_id(7)).await;
    assert_eq!(error.error_type, ErrorType::BadRequest);

    let beyond_wikidot_ids = i64::from(i32::MAX) + 1;
    let free = |user_id| {
        Script::default()
            .no_rows()
            .rows([KnownUserModel { user_id }])
            .no_rows()
            .no_rows()
    };
    let error = refusal(&free(beyond_wikidot_ids), with_id(beyond_wikidot_ids)).await;
    assert_eq!(error.error_type, ErrorType::BadRequest);

    let of_another_name = free(7).rows([wikidot_user(7)]);
    let error = refusal(&of_another_name, with_id(7)).await;
    assert_eq!(error.error_type, ErrorType::UserExists);
    assert!(error.message.contains("'imported-user'"));
}

#[tokio::test]
async fn explicit_id_accepts_the_wikidot_user_of_the_same_slug() {
    let named = Script::default()
        .no_rows()
        .rows([KnownUserModel { user_id: 7 }])
        .no_rows()
        .no_rows()
        .rows([wikidot_user(7)])
        .no_rows()
        .no_rows()
        .no_rows();
    let script = unremarkable(inserted(named, 7).no_rows());
    let create = async |ctx: &ServiceContext<'_>| {
        let input = CreateUser {
            name: str!("Imported User"),
            override_user_id: Some(7),
            ..new_user()
        };
        UserService::create(ctx, input).await
    };
    let (output, sql) = script.run(&create).await;
    assert_eq!(output.unwrap().user_id, 7);
    assert!(sql[1].contains("VALUES (7)"));
    assert!(sql[4].contains(
        r#""wikidot_user"."user_id" = 7 AND "wikidot_user"."is_deleted" = FALSE"#
    ));
    assert_failures_surface(&script, 2, ErrorType::User, &create).await;
}

#[tokio::test]
async fn site_user_has_no_password_and_skips_registration_checks() {
    let named = sequence_id().no_rows().no_rows().no_rows();
    let script = named
        .clone()
        .value("user_id", 42i64)
        .value("event_id", 1i64);
    let (output, sql) = create(&script, site_user()).await;
    assert_eq!(output.unwrap().slug, "site:test");
    assert!(sql[4].contains("'site:test', 'site:test', 2, '', NULL, NULL, NULL, '!'"));

    let input = CreateUser {
        password: str!(PASSWORD),
        ..site_user()
    };
    let error = refusal(&named, input).await;
    assert_eq!(error.error_type, ErrorType::BadRequest);
}

#[tokio::test]
async fn bot_password_is_optional_and_stored_hashed() {
    let script = unclaimed_name()
        .value("user_id", 42i64)
        .value("event_id", 1i64);
    for (password, stored) in [("", "'!'"), ("bot secret", "'$argon2id$")] {
        let input = CreateUser {
            user_type: UserType::Bot,
            password: str!(password),
            ..new_user()
        };
        let (output, sql) = create(&script, input).await;
        assert_eq!(output.unwrap().user_id, 42);
        assert!(sql[7].contains("(42, 'bot', "));
        assert!(sql[7].contains(stored), "{stored}");
        assert!(!sql[7].contains("bot secret"));
    }
}

#[tokio::test]
async fn memorial_user_cannot_be_created_directly() {
    let input = CreateUser {
        user_type: UserType::Memorial,
        ..new_user()
    };
    let script = filtered().no_rows().no_rows().no_rows();
    let error = refusal(&script, input).await;
    assert_eq!(error.error_type, ErrorType::BadRequest);
}

fn activation() -> Script {
    let named = Script::default()
        .redis(&[b":1\r\n"])
        .no_rows()
        .rows([wikidot_user(7)])
        .value("event_id", 1i64)
        .rows([KnownUserModel { user_id: 7 }])
        .no_rows()
        .no_rows()
        .rows([wikidot_user(7)])
        .no_rows()
        .no_rows();
    let updated = WikijumpUserModel {
        revision: 1,
        ..sample_user(7)
    };
    unremarkable(inserted(named, 7))
        .rows([sample_user(7)])
        .rows([sample_user(7)])
        .value("event_id", 3i64)
        .rows([updated.clone()])
        .rows([WikijumpUserModel {
            revision: 2,
            ..updated
        }])
}

async fn activate_as(
    ctx: &ServiceContext<'_>,
    user_type: UserType,
) -> Result<WikijumpUserModel> {
    evaluate_log_arguments();
    let input = ActivateUserFromWikidot {
        user_id: 7,
        user_type,
        email: str!("imported@example.com"),
        locales: vec![str!("en")],
        password: String::new(),
        bypass_filter: false,
        bypass_email_verification: false,
        ip_address: IP,
    };
    UserService::activate_from_wikidot(ctx, input).await
}

async fn activate(ctx: &ServiceContext<'_>) -> Result<WikijumpUserModel> {
    activate_as(ctx, UserType::Regular).await
}

#[tokio::test]
async fn activation_copies_the_wikidot_profile_onto_a_new_account() {
    let script = activation();
    let (user, sql) = script.run(activate).await;
    assert_eq!(user.unwrap().revision, 2);
    assert!(sql[1].contains(r#""wikidot_user"."is_deleted" = FALSE"#));
    assert!(sql[2].contains("'user.activate-wikidot'"));
    assert!(sql[11].contains("'Imported User', 'imported-user'"));
    assert!(sql[11].contains("'imported@example.com'"));
    assert!(sql[20].contains(r#""real_name" = 'Real Name'"#));
    assert!(sql[20].contains(r#""pronouns" = 'they/them'"#));
    assert!(sql[20].contains(r#""birthday" = '2001-02-03'"#));
    assert!(sql[21].starts_with(r#"UPDATE "user" SET "created_at" = '1970-01-01"#));
    assert!(sql[21].contains(r#""revision" = 2"#));
    assert_eq!(script.redis_commands(), ["DEL user_avatar:7"]);
}

#[tokio::test]
async fn activation_reports_database_and_cache_failures() {
    assert_failures_surface(&activation(), 4, ErrorType::DatabaseImport, activate).await;

    let script = activation().redis(&[b"-ERR offline\r\n"]);
    let (user, _) = script.run(activate).await;
    assert_eq!(user.unwrap_err().error_type, ErrorType::DatabaseImport);
}

#[tokio::test]
async fn only_an_existing_unclaimed_wikidot_user_can_be_activated() {
    let deleted = WikidotUserModel {
        name: None,
        slug: None,
        is_deleted: true,
        ..wikidot_user(7)
    };
    for (script, reason) in [
        (Script::default().rows([sample_user(7)]), "already exists"),
        (Script::default().no_rows().rows([deleted]), "is deleted"),
    ] {
        let (user, _) = script.run(activate).await;
        let error = user.unwrap_err();
        assert_eq!(error.error_type, ErrorType::DatabaseImport);
        assert!(error.message.contains(reason), "{}", error.message);
    }

    let unknown = Script::default().no_rows().no_rows();
    let (user, _) = unknown.run(activate).await;
    let error = user.unwrap_err();
    assert_eq!(error.error_type, ErrorType::DatabaseImport);
    assert!(caused_by(&error, &ErrorType::UserNotFound));
}

#[tokio::test]
async fn activation_only_makes_regular_and_bot_users() {
    for user_type in [UserType::Site, UserType::System, UserType::Memorial] {
        let (user, _) = Script::default()
            .run(async |ctx| activate_as(ctx, user_type).await)
            .await;
        assert_eq!(user.unwrap_err().error_type, ErrorType::DatabaseImport);
    }
}

#[tokio::test]
async fn known_user_id_can_be_reserved_twice() {
    let reserve =
        async |ctx: &ServiceContext<'_>| UserService::insert_known_user_id(ctx, 42).await;
    let first = Script::default().value("user_id", 42i64);
    let again = Script::default().no_rows();
    for script in [&first, &again] {
        let (reserved, sql) = script.run(&reserve).await;
        reserved.unwrap();
        assert!(sql[0].contains(r#"ON CONFLICT ("user_id") DO NOTHING"#));
    }
    first
        .assert_failures_surface(ErrorType::User, &reserve)
        .await;
}
