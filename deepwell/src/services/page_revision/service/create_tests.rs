/*
 * services/page_revision/service/create_tests.rs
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
use crate::services::context::PostCommitAction;
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{
    sample_category, sample_page, sample_revision, sample_site, sample_text,
};
use sea_orm::{MockRow, Value};
use std::collections::BTreeSet;
use time::OffsetDateTime;

const ID: PageId = PageId {
    site_id: 1,
    category_id: 5,
    page_id: 10,
};

const EVERY_TASK: PageRevisionTasks = PageRevisionTasks {
    render_and_update_links: true,
    rerender_incoming_links: true,
    rerender_outgoing_includes: true,
    rerender_templates: true,
};

fn other_page(page_id: i64) -> page::Model {
    page::Model {
        page_id,
        slug: format!("other-{page_id}"),
        ..sample_page()
    }
}

/// Lets page 10 be scored, laid out and rendered below a top bar that reads "menu", with every stored link out of date.
fn rendering(scenario: TestDatabase) -> TestDatabase {
    scenario
        .rows(["FROM \"page\"", "\"slug\" = 'nav:top'"], [other_page(11)])
        .rows(
            ["FROM \"text\"", "\"page_id\" = 11"],
            [row([("0", Value::from("menu"))])],
        )
        .rows(["FROM \"page\"", "\"page_id\" = 10"], [sample_page()])
        .rows(
            ["FROM \"site\"", "\"site\".\"site_id\" = 1"],
            [sample_site()],
        )
        .rows(
            ["FROM \"page_category\"", "\"category_id\" = 5"],
            [sample_category("_default")],
        )
        .rows(
            ["FROM \"page_category\"", "\"slug\" = '_default'"],
            [sample_category("_default")],
        )
        .rows(
            "FROM \"page_vote\"",
            [row([("sum", Value::from(Some(4_i64)))])],
        )
        .rows(
            "AS external",
            [row([
                ("external", Value::from(true)),
                ("missing", Value::from(true)),
                ("present", Value::from(true)),
            ])],
        )
        .rows("AS unchanged", [row([("unchanged", Value::from(false))])])
        .rows(
            "SELECT \"text\".\"hash\", \"text\".\"contents\"",
            [sample_text("source")],
        )
        .rows("FROM \"page_revision\"", [sample_revision()])
        .rows("UPDATE \"page_revision\"", [sample_revision()])
        .rows(
            "INSERT INTO \"page_revision\"",
            [PageRevisionModel {
                revision_id: 21,
                ..sample_revision()
            }],
        )
}

fn connection_from(from_page_id: i64) -> MockRow {
    row([
        ("from_page_id", Value::from(from_page_id)),
        ("to_page_id", Value::from(10_i64)),
        ("connection_type", Value::from("link")),
        ("created_at", Value::from(OffsetDateTime::UNIX_EPOCH)),
        ("updated_at", Value::from(None::<OffsetDateTime>)),
        ("count", Value::from(1_i32)),
    ])
}

/// Pages 12 and 10 link to page 10, page 13 includes it, and page 15 mentions the slug "sample" that had no page.
fn referenced(scenario: TestDatabase) -> TestDatabase {
    scenario
        .rows(
            ["FROM \"page_connection\"", "'redirect'"],
            [connection_from(12), connection_from(10)],
        )
        .rows(
            ["FROM \"page_connection\"", "'component'"],
            [connection_from(13)],
        )
        .rows(
            ["FROM \"page_connection_missing\"", "'sample'"],
            [row([("0", Value::from(15_i64))])],
        )
        .rows(["FROM \"page\"", "\"page_id\" = 12"], [other_page(12)])
        .rows(["FROM \"page\"", "\"page_id\" = 13"], [other_page(13)])
        .rows(["FROM \"page\"", "\"page_id\" = 15"], [other_page(15)])
}

fn rerender(page_id: i64, depth: u32) -> PostCommitAction {
    PostCommitAction::RerenderPage {
        id: PageId { page_id, ..ID },
        depth: RerenderDepth(depth),
        r#type: RerenderType::Full,
    }
}

fn rerender_at_once(page_id: i64, depth: u32) -> PostCommitAction {
    PostCommitAction::RerenderPageImmediate {
        id: PageId { page_id, ..ID },
        depth: RerenderDepth(depth),
        r#type: RerenderType::Full,
    }
}

fn site_invalidation() -> PostCommitAction {
    PostCommitAction::PublicContentSite { site_id: 1 }
}

fn described(actions: impl IntoIterator<Item = PostCommitAction>) -> BTreeSet<String> {
    actions
        .into_iter()
        .map(|action| format!("{action:?}"))
        .collect()
}

fn queued(ctx: &ServiceContext<'_>) -> BTreeSet<String> {
    described(ctx.drain_post_commit_actions_vec().unwrap())
}

fn edit(
    revision_type: PageRevisionType,
    body: CreatePageRevisionBody,
) -> CreatePageRevision {
    CreatePageRevision {
        user_id: 3,
        comments: "why".to_owned(),
        revision_type,
        body,
    }
}

fn full_edit() -> CreatePageRevision {
    edit(
        PageRevisionType::Move,
        CreatePageRevisionBody {
            wikitext: Maybe::Set("Hello there".to_owned()),
            title: Maybe::Set("New title".to_owned()),
            alt_title: Maybe::Set(Some("Alt".to_owned())),
            secondary_title: Maybe::Set(Some("Second".to_owned())),
            slug: Maybe::Set("renamed".to_owned()),
            tags: Maybe::Set(vec!["Alpha".to_owned()]),
            parent_changed: true,
        },
    )
}

fn first_revision() -> CreateFirstPageRevision {
    CreateFirstPageRevision {
        user_id: 3,
        comments: "why".to_owned(),
        wikitext: "Hello there".to_owned(),
        title: "New title".to_owned(),
        alt_title: Some("Alt".to_owned()),
        secondary_title: Some("Second".to_owned()),
        tags: vec!["Alpha".to_owned()],
        slug: "sample".to_owned(),
        layout: None,
    }
}

fn persisted(
    revision_type: PageRevisionType,
    old_slug: Option<&str>,
    slug: &str,
    tasks: PageRevisionTasks,
) -> PersistedPageRevision {
    PersistedPageRevision {
        output: CreatePageRevisionOutput {
            revision_id: 21,
            revision_number: 1,
            parser_errors: None,
            lock_recreated: false,
            content_flags: Vec::new(),
            lint_diagnostics: Vec::new(),
        },
        followups: PageRevisionFollowups {
            revision_type,
            old_slug: old_slug.map(str::to_owned),
            slug: slug.to_owned(),
            tasks,
        },
    }
}

#[test]
fn page_revision_changes_check_allows_every_revision_change_flag() {
    use strum::IntoEnumIterator;

    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut files = std::fs::read_dir(migrations)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "sql"))
        .collect::<Vec<_>>();
    files.sort();
    let mut latest = None;
    for path in files {
        let sql = std::fs::read_to_string(path).unwrap();
        if sql.contains("ADD CONSTRAINT page_revision_changes_check") {
            latest = Some(sql);
        }
    }
    let sql = latest.expect("migrations should define page_revision_changes_check");
    assert!(sql.contains("DROP CONSTRAINT page_revision_changes_check"));
    let start = sql
        .find("ADD CONSTRAINT page_revision_changes_check")
        .unwrap();
    let open = sql[start..]
        .find("<@ '{")
        .map(|index| start + index)
        .unwrap();
    let close = sql[open..].find("}'").map(|index| open + index).unwrap();
    let allowed = sql[open + "<@ '{".len()..close]
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect::<BTreeSet<&str>>();
    let expected = PageRevisionChange::iter()
        .map(PageRevisionChange::database_value)
        .collect::<BTreeSet<&str>>();
    assert_eq!(allowed, expected);
}

#[test]
fn each_hidden_field_name_hides_only_that_field() {
    const NAMES: [&str; 8] = [
        "wikitext",
        "compiled",
        "comments",
        "title",
        "alt_title",
        "secondary_title",
        "slug",
        "tags",
    ];
    let hidden = |fields: &[String]| {
        let parsed = PageRevisionService::parse_hidden_fields(fields).unwrap();
        [
            parsed.wikitext,
            parsed.compiled,
            parsed.comments,
            parsed.title,
            parsed.alt_title,
            parsed.secondary_title,
            parsed.slug,
            parsed.tags,
        ]
    };
    for (index, name) in NAMES.into_iter().enumerate() {
        let only_this: [bool; 8] = std::array::from_fn(|position| position == index);
        assert_eq!(hidden(&[name.to_owned()]), only_this, "{name}");
    }
    assert_eq!(hidden(&NAMES.map(str::to_owned)), [true; 8]);
    assert_eq!(hidden(&[]), [false; 8]);
}

#[test]
fn an_unknown_hidden_field_is_refused() {
    let fields = ["title".to_owned(), "Slug".to_owned()];
    let error = PageRevisionService::parse_hidden_fields(&fields).unwrap_err();
    assert_eq!(error.error_type, ErrorType::PageRevision);
    assert!(
        error
            .to_string()
            .contains("unknown hidden page revision field: Slug")
    );
}

#[tokio::test]
async fn an_edit_of_every_field_is_rendered_and_stored_as_the_next_revision() {
    let runtime = rendering(TestDatabase::new()).start().await;
    let previous = PageRevisionModel {
        revision_number: 4,
        ..sample_revision()
    };
    let ctx = runtime.ctx();
    let PersistedPageRevision { output, followups } =
        PageRevisionService::create(&ctx, ID, full_edit(), previous.clone())
            .await
            .unwrap()
            .unwrap();

    assert_eq!((output.revision_id, output.revision_number), (21, 5));
    assert!(matches!(output.parser_errors.as_deref(), Some([])));
    assert_eq!(followups.revision_type, PageRevisionType::Move);
    assert_eq!(followups.old_slug.as_deref(), Some("sample"));
    assert_eq!(followups.slug, "renamed");
    assert_eq!(followups.tasks, EVERY_TASK);
    assert_eq!(
        runtime.count([
            "INSERT INTO \"page_revision\"",
            "ARRAY ['parent','title','alt_title','secondary_title','slug','tags','wikitext']",
            "'move'",
            "'why'",
            "'New title'",
            "'Alt'",
            "'Second'",
            "'renamed'",
            "ARRAY ['alpha']",
        ]),
        1,
    );
    assert_eq!(
        runtime.count(["INSERT INTO \"text\"", "'Hello there'"]),
        1,
        "the source is stored",
    );
    assert_eq!(
        runtime.count(["INSERT INTO \"text\"", "Hello there", "menu"]),
        1,
        "the rendered body and top bar are stored together",
    );
    assert_eq!(queued(&ctx), described([site_invalidation()]));

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageRevisionService::create(ctx, ID, full_edit(), previous.clone()).await
        })
        .await;
    assert!(failed >= 20, "{failed}");
}

#[tokio::test]
async fn an_edit_that_changes_nothing_only_rerenders_the_latest_revision() {
    let runtime = rendering(TestDatabase::new()).start().await;
    let unchanged = || {
        edit(
            PageRevisionType::Regular,
            CreatePageRevisionBody {
                wikitext: Maybe::Set("source".to_owned()),
                title: Maybe::Set("Sample".to_owned()),
                alt_title: Maybe::Set(None),
                secondary_title: Maybe::Set(None),
                slug: Maybe::Set("sample".to_owned()),
                tags: Maybe::Set(Vec::new()),
                parent_changed: false,
            },
        )
    };
    let ctx = runtime.ctx();
    let created = PageRevisionService::create(&ctx, ID, unchanged(), sample_revision())
        .await
        .unwrap();

    assert!(created.is_none());
    assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
    assert_eq!(
        runtime.count(["UPDATE \"page_revision\"", "\"revision_id\" = 20"]),
        1,
    );
    assert_eq!(queued(&ctx), described([site_invalidation()]));

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageRevisionService::create(ctx, ID, unchanged(), sample_revision()).await
        })
        .await;
    assert!(failed >= 20, "{failed}");
}

#[tokio::test]
async fn a_change_outside_the_rendered_page_keeps_the_stored_render() {
    let runtime = rendering(TestDatabase::new()).start().await;
    let body = CreatePageRevisionBody {
        secondary_title: Maybe::Set(Some("Second".to_owned())),
        parent_changed: true,
        ..Default::default()
    };
    let previous = PageRevisionModel {
        preview: Some("stored preview".to_owned()),
        ..sample_revision()
    };
    let created = PageRevisionService::create(
        &runtime.ctx(),
        ID,
        edit(PageRevisionType::Regular, body),
        previous,
    )
    .await
    .unwrap()
    .unwrap();

    assert!(created.output.parser_errors.is_none());
    assert_eq!(created.followups.old_slug, None);
    assert_eq!(created.followups.tasks, PageRevisionTasks::default());
    assert_eq!(
        runtime.count([
            "INSERT INTO \"page_revision\"",
            "ARRAY ['parent','secondary_title']",
            "'stored preview'",
        ]),
        1,
    );
    assert_eq!(runtime.count("INSERT INTO \"text\""), 0);
    assert_eq!(runtime.count("AS external"), 0);
}

#[tokio::test]
async fn a_new_display_title_or_description_rerenders_the_pages_that_link_here() {
    let runtime = rendering(TestDatabase::new()).start().await;
    for (wikitext, stored, relinked) in [
        (
            "[[module Overrides title=\"Shown\"]]\nHello",
            "'Shown'",
            true,
        ),
        (
            "[[module Overrides description=\"About\"]]\nHello",
            "'About'",
            true,
        ),
        ("Hello", "'why'", false),
    ] {
        let before = runtime.count(["INSERT INTO \"page_revision\"", stored]);
        let body = CreatePageRevisionBody {
            wikitext: Maybe::Set(wikitext.to_owned()),
            ..Default::default()
        };
        let created = PageRevisionService::create(
            &runtime.ctx(),
            ID,
            edit(PageRevisionType::Regular, body),
            sample_revision(),
        )
        .await
        .unwrap()
        .unwrap();
        let expected = PageRevisionTasks {
            rerender_incoming_links: relinked,
            ..EVERY_TASK
        };
        assert_eq!(created.followups.tasks, expected, "{wikitext}");
        assert_eq!(
            runtime.count(["INSERT INTO \"page_revision\"", stored]),
            before + 1,
            "{wikitext}",
        );
    }
}

#[tokio::test]
async fn tags_the_site_does_not_define_are_refused_before_a_revision_is_stored() {
    let mut closed_site = sample_site();
    closed_site.allow_ad_hoc_tags = false;
    let runtime = rendering(
        TestDatabase::new()
            .rows(["FROM \"site\"", "\"site\".\"site_id\" = 1"], [closed_site]),
    )
    .start()
    .await;
    let edited =
        PageRevisionService::create(&runtime.ctx(), ID, full_edit(), sample_revision())
            .await
            .unwrap_err();
    let first = PageRevisionService::create_first(&runtime.ctx(), ID, first_revision())
        .await
        .unwrap_err();
    for error in [edited, first] {
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(
            error
                .to_string()
                .contains("ad-hoc tag 'alpha' is not allowed")
        );
    }
    assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
}

#[tokio::test]
async fn an_edit_reaches_the_pages_that_link_to_include_or_are_templated_by_it() {
    let template = page::Model {
        slug: "_template".to_owned(),
        ..sample_page()
    };
    let scenario = TestDatabase::new()
        .rows(
            ["FROM \"page\"", "\"page_category_id\" = 5"],
            [template, other_page(14)],
        )
        .rows(["FROM \"page\"", "\"page_id\" = 14"], [other_page(14)]);
    let runtime = rendering(referenced(scenario)).start().await;
    let revision = || persisted(PageRevisionType::Regular, None, "_template", EVERY_TASK);
    let ctx = runtime.ctx();
    let output = PageRevisionService::apply_followups(&ctx, ID, revision())
        .await
        .unwrap();

    assert_eq!(output.revision_id, 21);
    assert_eq!(
        queued(&ctx),
        described([rerender(12, 1), rerender_at_once(13, 1), rerender(14, 1)]),
    );
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageRevisionService::apply_followups(ctx, ID, revision()).await
        })
        .await;
    assert_eq!(failed, 7);
}

#[tokio::test]
async fn an_edit_without_tasks_reaches_no_other_page() {
    let runtime = rendering(referenced(TestDatabase::new())).start().await;
    let ctx = runtime.ctx();
    let revision = persisted(
        PageRevisionType::Rollback,
        None,
        "_template",
        PageRevisionTasks::default(),
    );
    PageRevisionService::apply_followups(&ctx, ID, revision)
        .await
        .unwrap();
    assert_eq!(queued(&ctx), BTreeSet::new());
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[tokio::test]
async fn a_move_reaches_the_pages_that_used_the_old_or_the_new_slug() {
    let runtime = rendering(referenced(TestDatabase::new())).start().await;
    let revision = || {
        persisted(
            PageRevisionType::Move,
            Some("sample"),
            "renamed",
            EVERY_TASK,
        )
    };
    let ctx = runtime.ctx();
    PageRevisionService::apply_followups(&ctx, ID, revision())
        .await
        .unwrap();

    assert_eq!(
        queued(&ctx),
        described([rerender(12, 1), rerender_at_once(13, 1)]),
    );
    assert_eq!(runtime.count("\"top_bar_page\" = 'sample'"), 1);
    assert_eq!(runtime.count("\"top_bar_page\" = 'renamed'"), 1);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageRevisionService::apply_followups(ctx, ID, revision()).await
        })
        .await;
    assert!(failed >= 8, "{failed}");
}

#[tokio::test]
async fn an_imported_edit_queues_its_dependents_one_level_deeper() {
    let runtime = rendering(referenced(TestDatabase::new())).start().await;
    let revision = || persisted(PageRevisionType::Undo, None, "sample", EVERY_TASK);
    let ctx = runtime.ctx();
    let output = PageRevisionService::apply_followups_for_import(&ctx, ID, revision())
        .await
        .unwrap();

    assert_eq!(output.revision_number, 1);
    assert_eq!(queued(&ctx), described([rerender(12, 2), rerender(13, 2)]),);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageRevisionService::apply_followups_for_import(ctx, ID, revision()).await
        })
        .await;
    assert_eq!(failed, 4);
}

#[tokio::test]
async fn the_first_revision_is_rendered_and_stored_with_every_field() {
    let runtime = rendering(TestDatabase::new()).start().await;
    let ctx = runtime.ctx();
    let output = PageRevisionService::create_first(&ctx, ID, first_revision())
        .await
        .unwrap();

    assert_eq!(output.revision_id, 21);
    assert!(output.parser_errors.is_empty());
    assert_eq!(
        output.followups,
        FirstRevisionFollowups {
            slug: "sample".to_owned(),
            rerender_after_latest_revision: false,
        },
    );
    assert_eq!(
        runtime.count([
            "INSERT INTO \"page_revision\"",
            "ARRAY ['wikitext','title','alt_title','slug','tags']",
            "'create'",
            "'why'",
            "'New title'",
            "'Alt'",
            "'Second'",
            "'sample'",
            "ARRAY ['alpha']",
        ]),
        1,
    );
    assert_eq!(runtime.count(["INSERT INTO \"text\"", "'Hello there'"]), 1);
    assert_eq!(
        runtime.count(["INSERT INTO \"text\"", "Hello there", "menu"]),
        1,
    );
    assert_eq!(queued(&ctx), described([site_invalidation()]));

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageRevisionService::create_first(ctx, ID, first_revision()).await
        })
        .await;
    assert!(failed >= 20, "{failed}");
}

#[tokio::test]
async fn a_new_page_reaches_the_pages_that_waited_for_it_and_renders_again() {
    let runtime = rendering(referenced(TestDatabase::new())).start().await;
    let followups = || FirstRevisionFollowups {
        slug: "sample".to_owned(),
        rerender_after_latest_revision: true,
    };
    let ctx = runtime.ctx();
    PageRevisionService::apply_first_followups(&ctx, ID, followups())
        .await
        .unwrap();

    assert_eq!(
        queued(&ctx),
        described([
            site_invalidation(),
            rerender(12, 1),
            rerender_at_once(13, 1),
            rerender_at_once(15, 1),
        ]),
    );
    assert_eq!(runtime.count("UPDATE \"page_revision\""), 1);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageRevisionService::apply_first_followups(ctx, ID, followups()).await
        })
        .await;
    assert!(failed >= 20, "{failed}");
}

#[tokio::test]
async fn an_imported_static_page_queues_its_referrers_deeper_without_rendering_again() {
    let runtime = rendering(referenced(TestDatabase::new())).start().await;
    let followups = || FirstRevisionFollowups {
        slug: "sample".to_owned(),
        rerender_after_latest_revision: false,
    };
    let ctx = runtime.ctx();
    PageRevisionService::apply_first_followups_for_import(&ctx, ID, followups())
        .await
        .unwrap();

    assert_eq!(
        queued(&ctx),
        described([rerender(12, 2), rerender(13, 2), rerender(15, 2)]),
    );
    assert_eq!(runtime.count("UPDATE \"page_revision\""), 0);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageRevisionService::apply_first_followups_for_import(ctx, ID, followups())
                .await
        })
        .await;
    assert!(failed >= 8, "{failed}");
}

#[tokio::test]
async fn a_fresh_render_names_the_revision_it_was_checked_against() {
    let runtime = rendering(TestDatabase::new()).start().await;
    let revision = RenderRevision::from(sample_revision());
    let rendered =
        PageRevisionService::render_revision(&runtime.ctx(), ID, &revision, false, None)
            .await
            .unwrap();
    assert_eq!(rendered.checked_revision_id(), 20);
    let output = rendered.into_output();
    assert!(output.html_output.body.contains("source"));
    assert!(output.compiled_top_bar_html_hash.is_some());
}
