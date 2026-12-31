/*
 * services/user/service/rename/tests.rs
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
    IP, caused_by, evaluate_log_arguments, filter, is_filter_violation, user_alias,
};
use super::*;
use crate::models::user_username_history::Model as HistoryModel;
use crate::services::context::test_state::sample_user;
use crate::services::user::test_support::Script;
use crate::types::FilterSeverity;
use std::time::Duration as StdDuration;
use time::OffsetDateTime;

fn history() -> HistoryModel {
    HistoryModel {
        history_id: 1,
        user_id: 42,
        previous_name: str!("Example User"),
        previous_slug: str!("example-user"),
        new_name: str!("Fresh Name"),
        new_slug: str!("fresh-name"),
        changed_by: 42,
        changed_at: OffsetDateTime::UNIX_EPOCH,
    }
}

async fn rename_user(
    ctx: &ServiceContext<'_>,
    user: &WikijumpUserModel,
    new_name: &str,
    should_check_filter: bool,
) -> Result<(user::ActiveModel, Vec<FilterFlag>)> {
    evaluate_log_arguments();
    let mut model = <user::ActiveModel as Default>::default();
    let flags = UserService::update_name(
        ctx,
        str!(new_name),
        user,
        &mut model,
        should_check_filter,
        IP,
        false,
    )
    .await?;
    Ok((model, flags))
}

async fn rename(ctx: &ServiceContext<'_>) -> Result<user::ActiveModel> {
    rename_user(ctx, &sample_user(42), "Fresh Name", false)
        .await
        .map(|(model, _)| model)
}

fn unclaimed_slug() -> Script {
    Script::default().no_rows().value("slug", "somebody-else")
}

fn paid_rename() -> Script {
    unclaimed_slug()
        .no_rows()
        .no_rows()
        .rows([history()])
        .no_rows()
        .rows([sample_user(42)])
        .value("alias_id", 1i64)
}

#[tokio::test]
async fn new_slug_costs_a_token_and_leaves_the_old_slug_as_an_alias() {
    let (model, sql) = paid_rename().run(rename).await;
    let model = model.unwrap();
    assert_eq!(model.name, Set(str!("Fresh Name")));
    assert_eq!(model.slug, Set(str!("fresh-name")));
    assert_eq!(model.name_changes_left, Set(1));
    assert!(model.last_renamed_at.is_set_and(Option::is_some));
    assert!(model.last_name_change_added_at.is_not_set());

    assert!(sql[0].contains(
        r#""user"."slug" = 'fresh-name' AND "user"."deleted_at" IS NULL AND "user"."user_id" <> 42"#
    ));
    assert!(sql[1].contains("user_id <> 42"));
    assert!(sql[4].starts_with(r#"INSERT INTO "user_username_history""#));
    assert!(
        sql[4].contains(
            "42, 'Example User', 'example-user', 'Fresh Name', 'fresh-name', 42"
        )
    );
    assert!(sql[7].starts_with(r#"INSERT INTO "alias""#));
    assert!(sql[7].contains("42, 42, 'example-user'"));
}

#[tokio::test]
async fn rename_reports_database_failures() {
    paid_rename()
        .assert_failures_surface(ErrorType::User, rename)
        .await;
}

#[tokio::test]
async fn elapsed_cooldown_allows_a_rename_without_tokens() {
    let user = WikijumpUserModel {
        name_changes_left: 0,
        ..sample_user(42)
    };
    let (renamed, _) = paid_rename()
        .run(async |ctx| rename_user(ctx, &user, "Fresh Name", false).await)
        .await;
    let (model, _) = renamed.unwrap();
    assert_eq!(model.slug, Set(str!("fresh-name")));
    assert!(model.name_changes_left.is_not_set());
    assert!(model.last_name_change_added_at.is_set());
}

#[tokio::test]
async fn rename_without_allowance_is_refused_and_writes_nothing() {
    let cooling_down = WikijumpUserModel {
        name_changes_left: 0,
        last_renamed_at: Some(now()),
        ..sample_user(42)
    };
    let exhausted = WikijumpUserModel {
        name_changes_left: 0,
        ..sample_user(42)
    };
    let without_cooldown = unclaimed_slug().no_rows().configure(|server| {
        server.config.name_change_cooldown = None;
        server.config.refill_name_change = None;
    });
    for (script, user, reason) in [
        (unclaimed_slug().no_rows(), cooling_down, "must wait until"),
        (without_cooldown, exhausted, "no remaining name changes"),
    ] {
        let (renamed, sql) = script
            .run(async |ctx| rename_user(ctx, &user, "Fresh Name", false).await)
            .await;
        let error = renamed.unwrap_err();
        assert_eq!(error.error_type, ErrorType::InsufficientNameChanges);
        assert!(error.message.contains(reason), "{}", error.message);
        assert!(sql.iter().all(|sql| sql.starts_with("SELECT")));
    }
}

fn past_name_rename() -> Script {
    unclaimed_slug()
        .rows([user_alias("fresh-name", 42)])
        .affected(1)
        .value("alias_id", 6i64)
        .rows([history()])
}

#[tokio::test]
async fn returning_to_a_past_name_is_free_and_swaps_the_alias() {
    let (model, sql) = past_name_rename().run(rename).await;
    let model = model.unwrap();
    assert_eq!(model.name, Set(str!("Fresh Name")));
    assert_eq!(model.slug, Set(str!("fresh-name")));
    assert!(model.last_renamed_at.is_set_and(Option::is_some));
    assert!(model.name_changes_left.is_not_set());
    assert!(sql[3].starts_with(r#"DELETE FROM "alias" WHERE "alias"."alias_id" = 5"#));
    assert!(sql[4].starts_with(r#"INSERT INTO "alias""#));
    assert!(sql[4].contains("'example-user'"));
    assert!(sql[5].starts_with(r#"INSERT INTO "user_username_history""#));

    past_name_rename()
        .assert_failures_surface(ErrorType::User, rename)
        .await;
}

#[tokio::test]
async fn slug_held_now_or_before_by_another_user_is_refused_without_writing() {
    let held_now = Script::default().rows([sample_user(43)]);
    let held_before = unclaimed_slug().rows([user_alias("fresh-name", 43)]);
    for script in [held_now, held_before] {
        let (renamed, sql) = script.run(rename).await;
        assert_eq!(renamed.unwrap_err().error_type, ErrorType::UserExists);
        assert!(sql.iter().all(|sql| sql.starts_with("SELECT")));
    }

    let lookalike = Script::default()
        .no_rows()
        .value("slug", "fresh-n\u{430}me");
    let (renamed, _) = lookalike.run(rename).await;
    let error = renamed.unwrap_err();
    assert_eq!(error.error_type, ErrorType::User);
    assert!(caused_by(&error, &ErrorType::UserExists));
}

#[tokio::test]
async fn same_slug_renames_only_the_display_name() {
    let respelled = Script::default().rows([history()]);
    let respell = async |ctx: &ServiceContext<'_>| {
        rename_user(ctx, &sample_user(42), "EXAMPLE user", false).await
    };
    let (renamed, sql) = respelled.run(&respell).await;
    let (model, _) = renamed.unwrap();
    assert_eq!(model.name, Set(str!("EXAMPLE user")));
    assert!(model.slug.is_not_set());
    assert!(model.name_changes_left.is_not_set());
    assert!(sql[0].contains("'Example User', 'example-user', 'EXAMPLE user'"));
    respelled
        .assert_failures_surface(ErrorType::User, &respell)
        .await;

    let (renamed, _) = Script::default()
        .run(async |ctx| rename_user(ctx, &sample_user(42), "Example User", false).await)
        .await;
    assert_eq!(renamed.unwrap().0.name, Set(str!("Example User")));
}

#[tokio::test]
async fn invalid_name_is_refused_before_any_statement() {
    let (renamed, _) = Script::default()
        .run(async |ctx| rename_user(ctx, &sample_user(42), "abc", true).await)
        .await;
    assert_eq!(renamed.unwrap_err().error_type, ErrorType::UserNameTooShort);
}

#[tokio::test]
async fn filters_run_on_the_new_name() {
    let respell = async |ctx: &ServiceContext<'_>| {
        rename_user(ctx, &sample_user(42), "EXAMPLE user", true).await
    };
    let flagged = Script::default()
        .rows([filter("EXAMPLE", FilterSeverity::Flag)])
        .rows([history()]);
    let (renamed, _) = flagged.run(&respell).await;
    let (model, flags) = renamed.unwrap();
    assert_eq!(model.name, Set(str!("EXAMPLE user")));
    assert_eq!(flags.len(), 1);
    assert_eq!(flags[0].value, "EXAMPLE user");

    let blocked = Script::default()
        .rows([filter("EXAMPLE", FilterSeverity::Block)])
        .value("event_id", 1i64);
    let (renamed, _) = blocked.run(&respell).await;
    let error = renamed.unwrap_err();
    assert_eq!(error.error_type, ErrorType::User);
    assert!(is_filter_violation(&error, "name"));
}

async fn refresh(ctx: &ServiceContext<'_>) -> Result<()> {
    evaluate_log_arguments();
    UserService::refresh_name_change_tokens(ctx).await
}

#[tokio::test]
async fn token_refresh_gives_one_token_to_each_user_below_the_maximum() {
    let used_up = WikijumpUserModel {
        name_changes_left: 0,
        ..sample_user(42)
    };
    let one_left = WikijumpUserModel {
        name_changes_left: 1,
        ..sample_user(43)
    };
    let script = Script::default()
        .configure(|server| {
            server.config.refill_name_change = Some(StdDuration::from_secs(86_400));
        })
        .rows([used_up, one_left])
        .rows([sample_user(42)])
        .rows([sample_user(43)]);
    let (refreshed, sql) = script.run(refresh).await;
    refreshed.unwrap();
    assert!(sql[0].contains(
        r#""user"."deleted_at" IS NULL AND "user"."name_changes_left" < 2 AND "user"."last_name_change_added_at" <= "#
    ));
    for (statement, user_id, tokens) in [(&sql[1], 42, 1), (&sql[2], 43, 2)] {
        assert!(statement.starts_with(r#"UPDATE "user" SET "#));
        assert!(statement.contains(&format!(r#""name_changes_left" = {tokens}"#)));
        assert!(statement.contains(r#""revision" = 1"#));
        assert!(statement.contains(&format!(r#""user"."user_id" = {user_id}"#)));
    }
    script
        .assert_failures_surface(ErrorType::User, refresh)
        .await;
}

#[tokio::test]
async fn token_refresh_is_off_without_a_refill_interval() {
    let (refreshed, _) = Script::default().run(refresh).await;
    refreshed.unwrap();
}

#[tokio::test]
async fn name_change_tokens_never_exceed_the_maximum() {
    let full = sample_user(42);
    let (tokens, sql) = Script::default()
        .rows([sample_user(42)])
        .run(async |ctx| UserService::add_name_change_token(ctx, &full).await)
        .await;
    assert_eq!(tokens.unwrap(), 2);
    assert!(sql[0].contains(r#""name_changes_left" = 2"#));
}
