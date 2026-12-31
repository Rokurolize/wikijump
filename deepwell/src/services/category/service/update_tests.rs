/*
 * services/category/service/update_tests.rs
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
use crate::services::context::PostCommitAction;
use crate::services::context::test_database::TestDatabase;
use crate::services::context::test_state::{
    inserted_id_row, sample_category, sample_page,
};
use crate::services::page_revision::RerenderType;
use serde_json::{Value as JsonValue, json};

const UPDATE: &str = "UPDATE \"page_category\"";

fn category(slug: &str) -> PageCategoryModel {
    PageCategoryModel {
        top_bar_page: Some("nav:old".to_owned()),
        settings_revision: 4,
        ..sample_category(slug)
    }
}

fn scenario(category_slug: &str, template_slug: &str) -> TestDatabase {
    let template = page::Model {
        page_id: 30,
        slug: template_slug.to_owned(),
        ..sample_page()
    };
    let updated = PageCategoryModel {
        settings_revision: 5,
        ..category(category_slug)
    };
    TestDatabase::new()
        .rows(
            [
                "FROM \"page_category\"",
                "\"category_id\" = 5",
                "FOR UPDATE",
            ],
            [category(category_slug)],
        )
        .rows(["FROM \"page\"", "\"page_id\" = 30"], [template])
        .rows(
            ["FROM \"page\"", "\"page_category_id\" = 5"],
            [inserted_id_row("page_id", 10)],
        )
        .rows(
            "INSERT INTO \"audit_log\"",
            [inserted_id_row("event_id", 1)],
        )
        .rows(UPDATE, [updated])
}

async fn update(
    ctx: &ServiceContext<'_>,
    input: JsonValue,
    expected_revision: Option<i64>,
) -> Result<PageCategoryModel> {
    CategoryService::update(
        ctx,
        1,
        Reference::Id(5),
        serde_json::from_value(input).unwrap(),
        expected_revision,
        2,
        IpAddr::from([127, 0, 0, 1]),
    )
    .await
}

fn every_setting() -> JsonValue {
    json!({
        "top_bar_page": "nav:new",
        "side_bar_page": null,
        "template_page_id": 30,
        "license": "other",
        "license_other": "Ask the author",
        "rating_enabled": true,
        "rating_permission": "members",
        "rating_visibility": "anonymous",
        "rating_type": "stars",
        "rating_hide_duration_seconds": 0,
        "hide_score_before_vote": true,
        "self_vote_blocked_values": [5, 1, 5],
        "per_page_discussion": true,
        "theme": { "type": "external", "url": "https://example.com/theme.css" },
        "autonumber_enabled": true,
        "is_theme_category": true,
        "pull_requests_enabled": true,
    })
}

#[tokio::test]
async fn every_given_setting_is_stored_and_audited() {
    let runtime = scenario("scp", "template:article").start().await;
    let ctx = runtime.ctx();
    let updated = update(&ctx, every_setting(), Some(4)).await.unwrap();
    assert_eq!(updated.settings_revision, 5);
    for assignment in [
        "\"top_bar_page\" = 'nav:new'",
        "\"side_bar_page\" = NULL",
        "\"template_page_id\" = 30",
        "\"license\" = 'other'",
        "\"license_other\" = 'Ask the author'",
        "\"rating_enabled\" = TRUE",
        "\"rating_permission\" = 'members'",
        "\"rating_visibility\" = 'anonymous'",
        "\"rating_type\" = 'stars'",
        "\"rating_hide_duration_seconds\" = 0",
        "\"hide_score_before_vote\" = TRUE",
        "\"self_vote_blocked_values\" = ARRAY [1,5]",
        "\"per_page_discussion\" = TRUE",
        "\"theme_kind\" = 'external'",
        "\"theme_builtin_id\" = NULL",
        "\"theme_external_url\" = 'https://example.com/theme.css'",
        "\"theme_custom_css\" = NULL",
        "\"autonumber_enabled\" = TRUE",
        "\"is_theme_category\" = TRUE",
        "\"pull_requests_enabled\" = TRUE",
        "\"settings_revision\" = 5",
    ] {
        assert_eq!(runtime.count([UPDATE, assignment]), 1, "{assignment}");
    }
    assert_eq!(
        runtime.count([
            "INSERT INTO \"audit_log\"",
            "'page_category.update'",
            r#""top_bar_page":"nav:old""#,
            r#""top_bar_page":"nav:new""#,
            r#""self_vote_blocked_values":null"#,
            r#""self_vote_blocked_values":[1,5]"#,
            r#""theme_kind":"inherit""#,
            r#""theme_external_url":"https://example.com/theme.css""#,
            r#""license_other":"Ask the author""#,
        ]),
        1,
    );

    let actions = ctx.drain_post_commit_actions_vec().unwrap();
    assert!(matches!(
        actions.as_slice(),
        [
            PostCommitAction::PublicContentSite { site_id: 1 },
            PostCommitAction::RerenderPage {
                id,
                depth: RerenderDepth(1),
                r#type: RerenderType::NavigationOnly,
            },
        ] if (id.site_id, id.category_id, id.page_id) == (1, 5, 10)
    ));
}

#[tokio::test]
async fn every_failed_statement_of_an_update_is_reported() {
    let runtime = scenario("scp", "template:article").start().await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            update(ctx, every_setting(), Some(4)).await
        })
        .await;
    assert_eq!(failed, 5);
}

#[tokio::test]
async fn settings_left_out_are_neither_changed_nor_audited() {
    for (input, stored, previous_audit, changed_audit) in [
        (json!({}), "\"settings_revision\" = 5", "'{}'", "'{}'"),
        (
            json!({ "rating_enabled": false }),
            "\"rating_enabled\" = FALSE",
            r#"'{"rating_enabled":null}'"#,
            r#"'{"rating_enabled":false}'"#,
        ),
        (
            json!({ "top_bar_page": "nav:old" }),
            "\"top_bar_page\" = 'nav:old'",
            r#"'{"top_bar_page":"nav:old"}'"#,
            r#"'{"top_bar_page":"nav:old"}'"#,
        ),
        (
            json!({ "license": "copyright" }),
            "\"license\" = 'copyright', \"license_other\" = NULL",
            r#"'{"license":null,"license_other":null}'"#,
            r#"'{"license":"copyright","license_other":null}'"#,
        ),
        (
            json!({ "self_vote_blocked_values": null }),
            "\"self_vote_blocked_values\" = NULL",
            r#"'{"self_vote_blocked_values":null}'"#,
            r#"'{"self_vote_blocked_values":null}'"#,
        ),
    ] {
        let runtime = scenario("scp", "template:article").start().await;
        let ctx = runtime.ctx();
        update(&ctx, input, None).await.unwrap();
        assert_eq!(runtime.count([UPDATE, stored]), 1, "{stored}");
        assert_eq!(runtime.count([UPDATE, "\"theme_kind\" ="]), 0);
        assert_eq!(
            runtime.count(["INSERT INTO \"audit_log\"", previous_audit, changed_audit]),
            1,
            "{changed_audit}",
        );
        let actions = ctx.drain_post_commit_actions_vec().unwrap();
        assert!(matches!(
            actions.as_slice(),
            [PostCommitAction::PublicContentSite { site_id: 1 }]
        ));
    }
}

#[tokio::test]
async fn a_new_side_bar_alone_rerenders_the_navigation_of_the_category() {
    for (side_bar, rerenders) in [(JsonValue::Null, 0), (json!("nav:other"), 1)] {
        let runtime = scenario("scp", "template:article").start().await;
        let ctx = runtime.ctx();
        update(&ctx, json!({ "side_bar_page": side_bar }), None)
            .await
            .unwrap();
        let actions = ctx.drain_post_commit_actions_vec().unwrap();
        let navigation = actions
            .iter()
            .filter(|action| {
                matches!(
                    action,
                    PostCommitAction::RerenderPage {
                        r#type: RerenderType::NavigationOnly,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(navigation, rerenders, "{side_bar}");
    }
}

#[tokio::test]
async fn invalid_updates_are_refused_before_anything_is_written() {
    let runtime = scenario("scp", "article").start().await;
    for (input, revision, error_type, message) in [
        (
            json!({}),
            Some(9),
            ErrorType::BadRequest,
            "current revision is 4",
        ),
        (
            json!({ "theme": { "type": "inherit" } }),
            None,
            ErrorType::BadRequest,
            "require expected_settings_revision",
        ),
        (
            json!({ "autonumber_enabled": true }),
            None,
            ErrorType::BadRequest,
            "require expected_settings_revision",
        ),
        (
            json!({ "theme": { "type": "built_in", "id": 0 } }),
            Some(4),
            ErrorType::BadRequest,
            "invalid theme setting",
        ),
        (
            json!({ "rating_hide_duration_seconds": -1 }),
            None,
            ErrorType::BadRequest,
            "must be zero or greater",
        ),
        (
            json!({ "self_vote_blocked_values": [0] }),
            None,
            ErrorType::BadRequest,
            "invalid self-vote blocked score value 0",
        ),
        (
            json!({ "template_page_id": 31 }),
            None,
            ErrorType::PageCategory,
            "must reference a live page in the same site",
        ),
        (
            json!({ "template_page_id": 30 }),
            None,
            ErrorType::PageCategory,
            "must reference a page in the template category",
        ),
        (
            json!({ "license_other": "Ask the author" }),
            None,
            ErrorType::PageCategory,
            "license_other cannot be updated without license",
        ),
        (
            json!({ "license": "other" }),
            None,
            ErrorType::License,
            "missing its description",
        ),
        (
            json!({ "license": "nonsense", "license_other": null }),
            None,
            ErrorType::License,
            "unknown Wikidot license mode",
        ),
    ] {
        let error = update(&runtime.ctx(), input, revision).await.unwrap_err();
        assert!(
            exn_any_error(&error, |error| {
                error.error_type == error_type && error.message.contains(message)
            }),
            "{message}: {error:?}",
        );
    }
    assert_eq!(runtime.count("INSERT INTO"), 0);
    assert_eq!(runtime.count(UPDATE), 0);
}

#[tokio::test]
async fn a_template_is_a_template_page_or_the_live_template_of_its_own_category() {
    for (category_slug, template_slug, accepted) in [
        ("_default", "_template", true),
        ("scp", "scp:_template", true),
        ("scp", "template:article", true),
        ("scp", "_template", false),
        ("_default", "scp:_template", false),
    ] {
        let runtime = scenario(category_slug, template_slug).start().await;
        let result =
            update(&runtime.ctx(), json!({ "template_page_id": 30 }), None).await;
        assert_eq!(
            (result.is_ok(), runtime.count(UPDATE)),
            (accepted, usize::from(accepted)),
            "{template_slug} for {category_slug}",
        );
    }
}

#[tokio::test]
async fn updating_a_missing_category_is_reported_as_not_found() {
    let runtime = TestDatabase::new().start().await;
    let error = update(&runtime.ctx(), json!({}), None).await.unwrap_err();
    assert_eq!(error.error_type, ErrorType::PageCategory);
    assert!(exn_any_error(&error, |error| {
        error.error_type == ErrorType::PageCategoryNotFound
    }));
}
