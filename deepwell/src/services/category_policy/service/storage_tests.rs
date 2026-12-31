/*
 * services/category_policy/service/storage_tests.rs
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
use crate::services::context::test_state::sample_page;
use serde_json::json;
use time::OffsetDateTime;

const SELECT: &str = "FROM \"category_policy\"";
const INSERT: &str = "INSERT INTO \"category_policy\"";
const UPDATE: &str = "UPDATE \"category_policy\"";

fn stored(category_slug: &str) -> CategoryPolicyModel {
    CategoryPolicyModel {
        category_policy_id: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        site_id: 1,
        category_slug: category_slug.to_owned(),
        settings_overrides: json!({ "rating_enabled": false }),
        content_policy: json!({ "required_tags": ["scp"] }),
        template_schema: None,
        require_template_for_creation: true,
    }
}

fn blank_input() -> UpsertCategoryPolicyInput {
    UpsertCategoryPolicyInput {
        site_id: 1,
        category_slug: " SCP ".to_owned(),
        settings_overrides: None,
        content_policy: None,
        template_schema: None,
        require_template_for_creation: None,
    }
}

fn full_input() -> UpsertCategoryPolicyInput {
    UpsertCategoryPolicyInput {
        settings_overrides: Some(BTreeMap::from([(
            "forum_enabled".to_owned(),
            Value::Bool(true),
        )])),
        content_policy: Some(CategoryContentPolicy {
            max_wikitext_bytes: Some(500),
            ..Default::default()
        }),
        template_schema: Some(default_category_template("other")),
        require_template_for_creation: Some(true),
        ..blank_input()
    }
}

const FULL_INPUT_VALUES: [&str; 5] = [
    r#"{"forum_enabled":true}"#,
    r#""max_wikitext_bytes":500"#,
    r#""category_slug":"scp""#,
    r#""is_generated_default":false"#,
    "TRUE",
];

#[test]
fn paths_that_name_no_single_category_are_not_template_paths() {
    for path in [
        "templates/",
        "templates/scp/extra",
        ":_template",
        "scp-173",
        "",
    ] {
        assert_eq!(resolve_template_category_from_path(path), None, "{path}");
    }
}

#[test]
fn content_limits_and_the_module_allowlist_are_enforced() {
    let source = "[[module ListPages]][[module Rate]]";
    let policy = |max_wikitext_bytes, allowed: &[&str]| CategoryContentPolicy {
        allowed_modules: Some(allowed.iter().map(ToString::to_string).collect()),
        disallowed_tags: vec!["archived".to_owned()],
        required_tags: vec!["scp".to_owned()],
        max_wikitext_bytes: Some(max_wikitext_bytes),
        ..Default::default()
    };
    let tags = ["SCP".to_owned()];
    assert_eq!(
        validate_page_against_content_policy(
            &policy(source.len(), &["rate", "listpages"]),
            source,
            &tags,
        ),
        Vec::<String>::new(),
    );
    assert_eq!(
        validate_page_against_content_policy(
            &policy(source.len() - 1, &["rate"]),
            source,
            &tags,
        ),
        [
            "wikitext length 35 exceeds category maximum of 34 bytes",
            "module 'listpages' is not in the category allowlist",
        ],
    );
}

#[tokio::test]
async fn a_category_without_a_stored_policy_gets_the_defaults() {
    let runtime = TestDatabase::new().start().await;
    let view = CategoryPolicyService::get(&runtime.ctx(), 1, "  ")
        .await
        .unwrap();
    assert_eq!(
        view,
        CategoryPolicyView {
            site_id: 1,
            category_slug: "_default".to_owned(),
            settings_overrides: BTreeMap::new(),
            content_policy: CategoryContentPolicy::default(),
            template_schema: default_category_template("_default"),
            template_link: TemplateLinkInfo {
                category_slug: "_default".to_owned(),
                canonical_path: "templates/_default".to_owned(),
                legacy_slug: "_template".to_owned(),
            },
            require_template_for_creation: false,
        },
    );
    assert_eq!(runtime.count([SELECT, "\"category_slug\" = '_default'"]), 1);
}

#[tokio::test]
async fn a_stored_policy_is_read_back() {
    let runtime = TestDatabase::new()
        .rows(SELECT, [stored("scp")])
        .start()
        .await;
    let view = CategoryPolicyService::get(&runtime.ctx(), 1, "SCP")
        .await
        .unwrap();
    assert_eq!(
        view.settings_overrides,
        BTreeMap::from([("rating_enabled".to_owned(), Value::Bool(false))]),
    );
    assert_eq!(view.content_policy.required_tags, ["scp"]);
    assert_eq!(view.template_schema, default_category_template("scp"));
    assert_eq!(view.template_link.legacy_slug, "scp:_template");
    assert!(view.require_template_for_creation);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            CategoryPolicyService::get(ctx, 1, "scp").await
        })
        .await;
    assert_eq!(failed, 1);
}

#[tokio::test]
async fn a_site_lists_its_policies_with_their_own_or_a_generated_template() {
    let own_schema = CategoryTemplateSchema {
        category_slug: "scp".to_owned(),
        fields: Vec::new(),
        is_generated_default: false,
    };
    let runtime = TestDatabase::new()
        .rows(
            SELECT,
            [
                CategoryPolicyModel {
                    template_schema: Some(serde_json::to_value(&own_schema).unwrap()),
                    ..stored("scp")
                },
                CategoryPolicyModel {
                    template_schema: Some(json!("unreadable")),
                    ..stored("tale")
                },
            ],
        )
        .start()
        .await;
    let views = CategoryPolicyService::list_for_site(&runtime.ctx(), 1)
        .await
        .unwrap();
    let schemas: Vec<_> = views.into_iter().map(|view| view.template_schema).collect();
    assert_eq!(schemas, [own_schema, default_category_template("tale")]);
    assert_eq!(
        runtime.count([
            "\"site_id\" = 1",
            "ORDER BY \"category_policy\".\"category_slug\" ASC",
        ]),
        1,
    );
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            CategoryPolicyService::list_for_site(ctx, 1).await
        })
        .await;
    assert_eq!(failed, 1);
}

#[tokio::test]
async fn a_new_policy_is_inserted_under_the_normalized_category() {
    let runtime = TestDatabase::new()
        .rows(INSERT, [stored("scp")])
        .start()
        .await;
    let ctx = runtime.ctx();
    let view = CategoryPolicyService::upsert(&ctx, full_input())
        .await
        .unwrap();
    assert_eq!(view.category_slug, "scp");
    for value in FULL_INPUT_VALUES {
        assert_eq!(runtime.count([INSERT, "'scp'", value]), 1, "{value}");
    }

    CategoryPolicyService::upsert(&ctx, blank_input())
        .await
        .unwrap();
    assert_eq!(runtime.count([INSERT, "'{}'", "NULL, FALSE)"]), 1);
    assert_eq!(runtime.count(UPDATE), 0);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            CategoryPolicyService::upsert(ctx, full_input()).await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn an_existing_policy_is_changed_only_where_the_input_says_so() {
    let runtime = TestDatabase::new()
        .rows(SELECT, [stored("scp")])
        .rows(UPDATE, [stored("scp")])
        .start()
        .await;
    let ctx = runtime.ctx();
    CategoryPolicyService::upsert(&ctx, blank_input())
        .await
        .unwrap();
    assert_eq!(runtime.count([UPDATE, "SET \"updated_at\" = "]), 1);
    for column in [
        "\"settings_overrides\" =",
        "\"content_policy\" =",
        "\"template_schema\" =",
        "\"require_template_for_creation\" =",
    ] {
        assert_eq!(runtime.count([UPDATE, column]), 0, "{column}");
    }

    let view = CategoryPolicyService::upsert(&ctx, full_input())
        .await
        .unwrap();
    assert_eq!(view.site_id, 1);
    for value in FULL_INPUT_VALUES {
        assert_eq!(runtime.count([UPDATE, value]), 1, "{value}");
    }
    assert_eq!(runtime.count(INSERT), 0);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            CategoryPolicyService::upsert(ctx, full_input()).await
        })
        .await;
    assert_eq!(failed, 2);
}

#[tokio::test]
async fn the_legacy_template_page_satisfies_a_required_template() {
    let runtime = TestDatabase::new()
        .rows(SELECT, [stored("scp")])
        .rows(
            ["FROM \"page\"", "\"slug\" = 'scp:_template'"],
            [sample_page()],
        )
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            CategoryPolicyService::check_creation_allowed(ctx, 1, "scp").await
        })
        .await;
    assert_eq!(failed, 2);
}
