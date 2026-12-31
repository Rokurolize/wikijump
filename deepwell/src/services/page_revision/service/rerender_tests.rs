/*
 * services/page_revision/service/rerender_tests.rs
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
use crate::models::{page_connection, site, site_domain};
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{
    inserted_id_row, sample_category, sample_page, sample_revision, sample_site,
    sample_text,
};
use crate::services::context::{PostCommitAction, RenderAheadCache};
use crate::types::ConnectionType;
use sea_orm::Value;
use time::OffsetDateTime;

const PAGE: &str = "\"page\".\"theme_kind\"";
const REVISION: &str = "\"page_revision\".\"comments\"";
const LATEST_REVISION_ID: &str = "SELECT \"page_revision\".\"revision_id\" FROM";
const TEXT: &str = "\"text\".\"hash\", \"text\".\"contents\"";
const INSERT_REVISION: &str = "INSERT INTO \"page_revision\"";
const UPDATE_REVISION: &str = "UPDATE \"page_revision\"";
type Rerendered = Vec<(i64, RerenderDepth, RerenderType)>;

const ID: PageId = PageId {
    site_id: 1,
    category_id: 5,
    page_id: 10,
};

fn hash_literal(contents: &str) -> String {
    let digits = sample_text(contents)
        .hash
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>();
    format!("'\\x{}'", digits.concat())
}

fn page_at(page_id: i64, slug: &str) -> page::Model {
    page::Model {
        page_id,
        slug: slug.to_owned(),
        ..sample_page()
    }
}

fn revision_of(page: &page::Model, source: &str) -> page_revision::Model {
    page_revision::Model {
        revision_id: page.page_id * 2,
        page_id: page.page_id,
        slug: page.slug.clone(),
        from_wikidot: page.from_wikidot,
        wikitext_hash: sample_text(source).hash,
        alt_title: Some("Alternate".to_owned()),
        tags: vec!["fresh".to_owned()],
        ..sample_revision()
    }
}

fn store(database: TestDatabase, page: page::Model, source: &str) -> TestDatabase {
    let by_slug = format!("\"slug\" = '{}'", page.slug);
    let by_page = format!("\"page_id\" = {}", page.page_id);
    let by_hash = hash_literal(source);
    database
        .rows([REVISION, by_page.as_str()], [revision_of(&page, source)])
        .rows([PAGE, by_slug.as_str()], [page.clone()])
        .rows([PAGE, by_page.as_str()], [page])
        .rows([TEXT, by_hash.as_str()], [sample_text(source)])
        .rows(
            ["SELECT \"text\".\"contents\" FROM", by_page.as_str()],
            [row([("0", Value::from(source))])],
        )
}

/// Everything a render of page 10 reads and writes, with page 11 including it.
fn renderable(database: TestDatabase, page: page::Model, source: &str) -> TestDatabase {
    store(database, page, source)
        .rows([PAGE, "\"page_id\" = 11"], [page_at(11, "dependent")])
        .rows(
            "\"site\".\"tagline\"",
            [site::Model {
                preferred_domain: Some("wiki.example.com".to_owned()),
                ..sample_site()
            }],
        )
        .rows(
            "\"site_domain\".\"created_at\"",
            [site_domain::Model {
                domain: "docs.example.com".to_owned(),
                site_id: 1,
                created_at: OffsetDateTime::UNIX_EPOCH,
                www_redirect: false,
            }],
        )
        .rows(
            "\"page_category\".\"theme_kind\"",
            [sample_category("_default")],
        )
        .rows(
            LATEST_REVISION_ID,
            [row([("revision_id", Value::from(20_i64))])],
        )
        .rows(
            "FROM \"page_vote\"",
            [row([("sum", Value::from(Some(3_i64)))])],
        )
        .rows(
            "AS present",
            [row([
                ("present", Value::from(true)),
                ("missing", Value::from(true)),
                ("external", Value::from(true)),
            ])],
        )
        .rows("AS unchanged", [row([("unchanged", Value::from(false))])])
        .rows(
            ["FROM \"page_connection\"", "'include-messy'"],
            [page_connection::Model {
                from_page_id: 11,
                to_page_id: 10,
                connection_type: ConnectionType::IncludeMessy,
                created_at: OffsetDateTime::UNIX_EPOCH,
                updated_at: None,
                count: 1,
            }],
        )
        .rows(UPDATE_REVISION, [sample_revision()])
}

/// The sites whose public content is invalidated and the pages that are rerendered after the commit.
fn queued(ctx: &ServiceContext<'_>) -> (Vec<i64>, Rerendered) {
    let mut sites = Vec::new();
    let mut pages = Vec::new();
    for action in ctx.drain_post_commit_actions_vec().unwrap() {
        if let PostCommitAction::PublicContentSite { site_id } = &action {
            sites.push(*site_id);
        }
        if let PostCommitAction::RerenderPage { id, depth, r#type }
        | PostCommitAction::RerenderPageImmediate { id, depth, r#type } = action
        {
            pages.push((id.page_id, depth, r#type));
        }
    }
    (sites, pages)
}

fn dependent_rerender() -> (Vec<i64>, Rerendered) {
    (vec![1], vec![(11, RerenderDepth(1), RerenderType::Full)])
}

#[tokio::test]
async fn a_full_rerender_stores_metadata_links_and_the_title_block() {
    let source = "[[module Preview]]\nShort summary\n[[/module]]\n[[module Overrides title=\"Shown title\" description=\"Shown description\"]]\n[[module NoIndex]]\n[[titleblock class=\"custom\"]]\n\nSee [[[missing-page]]], [https://docs.example.com/guide the guide] and [https://wiki.example.com/manual the manual].";
    let runtime = renderable(TestDatabase::new(), sample_page(), source)
        .start()
        .await;
    let ctx = runtime.ctx();
    PageRevisionService::rerender(&ctx, ID, RerenderDepth::default(), RerenderType::Full)
        .await
        .unwrap();

    for stored in [
        "\"compiled_body_html_hash\" = ",
        "\"preview\" = 'Short summary'",
        "\"override_title\" = 'Shown title'",
        "\"override_description\" = 'Shown description'",
        "\"override_noindex\" = TRUE",
    ] {
        assert_eq!(runtime.count([UPDATE_REVISION, stored]), 1, "{stored}");
    }
    assert_eq!(
        runtime.count(["INSERT INTO \"text\"", "page-title titleblock custom"]),
        1,
    );
    for linked in ["'missing-page'", "'guide'", "'manual'"] {
        assert_eq!(
            runtime.count(["INSERT INTO page_connection_missing", linked]),
            1,
            "{linked}",
        );
    }
    assert_eq!(queued(&ctx), dependent_rerender());

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            let depth = RerenderDepth::default();
            PageRevisionService::rerender(ctx, ID, depth, RerenderType::Full).await
        })
        .await;
    assert!(failed > 25, "only {failed} statements ran");
}

#[tokio::test]
async fn only_the_wikidot_layout_connects_the_target_of_a_redirect() {
    let source = "[[module Redirect destination=\"/new-home\"]]";
    for (layout, connections) in [("wikidot", 1), ("wikijump", 0)] {
        let page = page::Model {
            layout: Some(layout.to_owned()),
            ..sample_page()
        };
        let runtime = renderable(TestDatabase::new(), page, source).start().await;
        PageRevisionService::rerender(
            &runtime.ctx(),
            ID,
            RerenderDepth::default(),
            RerenderType::Full,
        )
        .await
        .unwrap();
        assert_eq!(
            runtime.count([
                "INSERT INTO page_connection_missing",
                "'new-home'",
                "'redirect'",
            ]),
            connections,
            "{layout}",
        );
        assert_eq!(runtime.count(UPDATE_REVISION), 1, "{layout}");
    }
}

#[tokio::test]
async fn refreshing_a_mirrored_artifact_leaves_dependents_alone() {
    let runtime = renderable(TestDatabase::new(), sample_page(), "Mirrored text")
        .start()
        .await;
    let ctx = runtime.ctx();
    PageRevisionService::refresh_local_mirror_artifact(&ctx, ID)
        .await
        .unwrap();
    assert_eq!(
        runtime.count([UPDATE_REVISION, "\"compiled_body_html_hash\" = "]),
        1,
    );
    assert_eq!(queued(&ctx), (vec![1], Vec::new()));
}

#[tokio::test]
async fn corpus_dependents_are_rendered_and_spread_whether_or_not_they_were_imported() {
    for from_wikidot in [false, true] {
        let page = page::Model {
            from_wikidot,
            ..sample_page()
        };
        let runtime = renderable(TestDatabase::new(), page, "Dependent text")
            .start()
            .await;
        let ctx = runtime.ctx();
        PageRevisionService::rerender_dependent_for_corpus_finalizer(
            &ctx,
            ID,
            RerenderDepth::default(),
            RerenderType::Full,
        )
        .await
        .unwrap();
        assert_eq!(
            runtime.count(["INSERT INTO \"text\"", "Dependent text"]),
            1,
            "{from_wikidot}",
        );
        assert_eq!(runtime.count(UPDATE_REVISION), 1, "{from_wikidot}");
        assert_eq!(queued(&ctx), dependent_rerender(), "{from_wikidot}");
    }
}

#[tokio::test]
async fn a_navigation_rerender_keeps_the_stored_body_and_is_traced() {
    let source = "Traced text";
    let database = store(TestDatabase::new(), page_at(13, "nav:top"), "Top bar text");
    let runtime = renderable(database, sample_page(), source).start().await;
    let ctx = runtime.ctx();
    let trace = CorpusRenderTrace::new();
    PageRevisionService::rerender_for_corpus_finalizer_traced(
        &ctx,
        ID,
        RerenderDepth::default(),
        RerenderType::NavigationOnly,
        true,
        &trace,
    )
    .await
    .unwrap();

    let update = |column| runtime.count([UPDATE_REVISION, column]);
    assert_eq!(update("\"compiled_top_bar_html_hash\" = '\\x"), 1);
    assert_eq!(update("\"compiled_side_bar_html_hash\" = NULL"), 1);
    assert_eq!(update("\"compiled_body_html_hash\" = "), 0);
    assert_eq!(runtime.count(["INSERT INTO \"text\"", "Top bar text"]), 1);
    assert_eq!(queued(&ctx), (vec![1], Vec::new()));

    let snapshot = trace.snapshot();
    assert_eq!(snapshot.terminal_scope.as_deref(), Some("rerender"));
    assert_eq!(snapshot.terminal_stage.as_deref(), Some("revision_update"));
    assert_eq!(snapshot.dimensions["source_bytes"], source.len() as u64);
}

#[tokio::test]
async fn a_rerender_at_the_depth_fence_stops_after_reading_the_revision() {
    let runtime = renderable(TestDatabase::new(), sample_page(), "Looping text")
        .start()
        .await;
    let ctx = runtime.ctx();
    PageRevisionService::rerender(&ctx, ID, RerenderDepth(10), RerenderType::Full)
        .await
        .unwrap();
    assert_eq!(runtime.count(REVISION), 1);
    assert_eq!(runtime.statements().len(), 2);
    assert_eq!(queued(&ctx), (Vec::new(), Vec::new()));
}

#[test]
fn skip_window_only_matches_updates_inside_the_last_duration() {
    let current = OffsetDateTime::UNIX_EPOCH + time::Duration::days(1);
    let window = Some(time::Duration::milliseconds(100));
    assert!(is_recently_updated(
        window,
        Some(current - time::Duration::milliseconds(50)),
        current,
    ));
    assert!(!is_recently_updated(
        window,
        Some(current - time::Duration::milliseconds(100)),
        current,
    ));
    assert!(!is_recently_updated(
        window,
        Some(current - time::Duration::seconds(1)),
        current,
    ));
    assert!(!is_recently_updated(window, None, current));
    assert!(is_recently_updated(None, None, current));
    assert!(is_recently_updated(
        None,
        Some(current - time::Duration::seconds(1)),
        current,
    ));
}

#[tokio::test]
async fn rerender_skip_keeps_old_and_unrendered_revisions_but_skips_recent_ones() {
    let source = "Looped text";
    let now = OffsetDateTime::now_utc();
    for (updated_at, renders) in [
        (None, 1),
        (Some(now - time::Duration::hours(1)), 1),
        (Some(now + time::Duration::hours(1)), 0),
    ] {
        let revision = page_revision::Model {
            updated_at,
            ..revision_of(&sample_page(), source)
        };
        let database =
            TestDatabase::new().rows([REVISION, "\"page_id\" = 10"], [revision]);
        let runtime = renderable(database, sample_page(), source).start().await;
        let ctx = runtime.ctx();
        PageRevisionService::rerender(&ctx, ID, RerenderDepth(1), RerenderType::Full)
            .await
            .unwrap();
        assert_eq!(runtime.count(UPDATE_REVISION), renders, "{updated_at:?}");
        assert_eq!(runtime.count(REVISION), 1, "{updated_at:?}");
    }
}

#[tokio::test]
async fn a_render_whose_revision_was_superseded_or_removed_is_discarded() {
    let superseded = TestDatabase::new().rows(
        LATEST_REVISION_ID,
        [row([("revision_id", Value::from(21_i64))])],
    );
    let removed =
        TestDatabase::new().rows::<page_revision::Model>(LATEST_REVISION_ID, []);
    for (database, message, not_found) in [
        (superseded, "was superseded by revision 21", false),
        (removed, "page does not exist", true),
    ] {
        let runtime = renderable(database, sample_page(), "Stale text")
            .start()
            .await;
        let error = PageRevisionService::rerender(
            &runtime.ctx(),
            ID,
            RerenderDepth::default(),
            RerenderType::Full,
        )
        .await
        .unwrap_err();
        assert!(format!("{error:?}").contains(message), "{error:?}");
        assert_eq!(
            exn_any_error(&error, |error| {
                matches!(error.error_type, ErrorType::PageRevisionNotFound)
            }),
            not_found,
        );
        assert_eq!(runtime.count(UPDATE_REVISION), 0);
    }
}

#[tokio::test]
async fn a_batch_render_takes_source_score_and_page_from_the_batch() {
    let source = "Batched text";
    let database = TestDatabase::new()
        .rows("JOIN LATERAL", [revision_of(&sample_page(), source)])
        .rows(["FROM \"page\"", "\"page_id\" IN (10)"], [sample_page()])
        .rows(
            "SELECT page_id, site_id, page_category_id FROM page",
            [row([
                ("page_id", Value::from(10_i64)),
                ("site_id", Value::from(1_i64)),
                ("page_category_id", Value::from(5_i64)),
            ])],
        )
        .rows(
            "WITH input(page_id, ordinal)",
            [row([
                ("page_id", Value::from(10_i64)),
                ("initial_score", Value::from(0_i64)),
                ("imported_rating", Value::from(None::<i64>)),
                ("local_score", Value::from(Some(3_i64))),
            ])],
        );
    let runtime = renderable(database, sample_page(), source).start().await;
    let cache = RenderAheadCache::default().with_input_ids([10].into_iter());
    let ctx = runtime.ctx().with_render_ahead_cache(Arc::new(cache));
    let staged = PageRevisionService::prepare_ahead_row(&ctx, ID, None)
        .await
        .unwrap();
    assert_eq!(staged[0], Value::from(20_i64));
    assert_eq!(staged[2], Value::from(10_i64));
    assert_eq!(staged[3], Value::from(sample_text(source).hash));

    assert_eq!(runtime.count(TEXT), 1);
    assert_eq!(runtime.count([TEXT, "octet_length"]), 1);
    assert_eq!(runtime.count("FROM \"page_vote\""), 0);
    assert_eq!(runtime.count([PAGE, "\"page_id\" = 10"]), 0);
    assert_eq!(runtime.count("lock_timeout"), 0);
    assert_eq!(runtime.count(["INSERT INTO \"text\"", source]), 1);
}

#[tokio::test]
async fn a_tombstone_copies_the_last_revision_and_rerenders_parents() {
    let runtime = TestDatabase::new()
        .rows("\"site\".\"tagline\"", [sample_site()])
        .rows("FROM \"page_parent\"", [row([("0", Value::from(30_i64))])])
        .rows(
            ["FROM \"page\"", "\"page_id\" IN (30)"],
            [row([
                ("0", Value::from(30_i64)),
                ("1", Value::from(1_i64)),
                ("2", Value::from(5_i64)),
            ])],
        )
        .rows(
            INSERT_REVISION,
            [page_revision::Model {
                revision_id: 21,
                ..sample_revision()
            }],
        )
        .start()
        .await;
    let tombstone = || CreateTombstonePageRevision {
        site_id: 1,
        page_id: 10,
        user_id: 3,
        comments: "No longer needed".to_owned(),
    };
    let previous = || revision_of(&sample_page(), "Deleted text");
    let ctx = runtime.ctx();
    let output = PageRevisionService::create_tombstone(&ctx, tombstone(), previous())
        .await
        .unwrap();
    assert_eq!((output.revision_id, output.revision_number), (21, 1));
    assert!(output.parser_errors.is_none());
    let hash = hash_literal("Deleted text");
    assert_eq!(
        runtime.count([
            INSERT_REVISION,
            "'delete'",
            "'No longer needed'",
            hash.as_str(),
        ]),
        1,
    );
    let parent = (30, RerenderDepth(0), RerenderType::Full);
    assert_eq!(queued(&ctx), (vec![1], vec![parent]));

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageRevisionService::create_tombstone(ctx, tombstone(), previous()).await
        })
        .await;
    assert_eq!(failed, 5);
}

#[tokio::test]
async fn a_resurrected_page_is_rendered_under_its_new_slug_and_template() {
    let source = "origin: first-entry";
    let template = "Origin: %%form_raw{origin}%%\n====\n[[form]]\nfields:\n  origin:\n    label: Origin\n    type: pagepath\n    category: archive\n[[/form]]";
    let resurrection = |new_slug: &str| CreateResurrectionPageRevision {
        id: ID,
        user_id: 3,
        comments: "Restored".to_owned(),
        new_slug: new_slug.to_owned(),
    };
    let previous = || page_revision::Model {
        revision_type: PageRevisionType::Delete,
        revision_number: 4,
        ..revision_of(&sample_page(), source)
    };
    for (new_slug, moved) in [("archive:restored", 1), ("sample", 0)] {
        let database = store(
            TestDatabase::new(),
            page_at(12, "archive:_template"),
            template,
        );
        let database = store(database, page_at(13, "nav:top"), "Top bar text")
            .rows(
                "FROM \"page_connection_missing\"",
                [row([("0", Value::from(11_i64))])],
            )
            .rows(
                INSERT_REVISION,
                [page_revision::Model {
                    revision_id: 21,
                    ..sample_revision()
                }],
            );
        let runtime = renderable(database, sample_page(), source).start().await;
        let ctx = runtime.ctx();
        let persisted = PageRevisionService::create_resurrection(
            &ctx,
            resurrection(new_slug),
            previous(),
        )
        .await
        .unwrap();
        assert_eq!(persisted.output.revision_id, 21, "{new_slug}");
        assert_eq!(persisted.output.revision_number, 5, "{new_slug}");
        assert!(persisted.output.parser_errors.is_some(), "{new_slug}");
        assert!(!persisted.rerender_after_latest_revision, "{new_slug}");

        let slug = format!("'{new_slug}'");
        assert_eq!(
            runtime.count([INSERT_REVISION, "'undelete'", "'Restored'", slug.as_str()]),
            1,
            "{new_slug}",
        );
        assert_eq!(
            runtime.count([INSERT_REVISION, "ARRAY ['slug']"]),
            moved,
            "{new_slug}",
        );
        assert_eq!(
            runtime.count(["INSERT INTO \"text\"", "Origin: first-entry"]),
            moved,
            "{new_slug}",
        );
        assert_eq!(
            runtime.count(["INSERT INTO page_connection_missing", "'first-entry'"]),
            moved,
            "{new_slug}",
        );
        assert_eq!(queued(&ctx), dependent_rerender(), "{new_slug}");

        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                let input = resurrection(new_slug);
                PageRevisionService::create_resurrection(ctx, input, previous()).await
            })
            .await;
        assert!(failed > 25, "only {failed} statements ran");
    }
}

#[tokio::test]
async fn a_resurrected_page_is_rerendered_only_when_it_reads_its_own_revision() {
    for rerender_after_latest_revision in [false, true] {
        let runtime = renderable(TestDatabase::new(), sample_page(), "Restored text")
            .start()
            .await;
        let revision = PersistedResurrectionPageRevision {
            output: CreatePageRevisionOutput {
                revision_id: 20,
                revision_number: 5,
                parser_errors: None,
                lock_recreated: false,
                content_flags: Vec::new(),
                lint_diagnostics: Vec::new(),
            },
            rerender_after_latest_revision,
        };
        let output = PageRevisionService::apply_resurrection_followups(
            &runtime.ctx(),
            ID,
            revision,
        )
        .await
        .unwrap();
        assert_eq!(output.revision_id, 20);
        assert_eq!(
            runtime.count(UPDATE_REVISION),
            usize::from(rerender_after_latest_revision),
        );
    }
}

fn update_input(hidden: &[&str], comments: Option<&str>) -> UpdatePageRevision {
    UpdatePageRevision {
        site_id: 1,
        page_id: 10,
        revision_id: 20,
        user_id: 3,
        ip_address: "127.0.0.1".parse().unwrap(),
        hidden: hidden.iter().map(|field| (*field).to_owned()).collect(),
        comments: comments.map(str::to_owned),
    }
}

fn updatable(latest_revision_id: i64) -> TestDatabase {
    TestDatabase::new()
        .rows([REVISION, "\"revision_id\" = 20"], [sample_revision()])
        .rows(
            ["FROM \"page\"", "'include-messy'"],
            [row([
                ("0", Value::from(11_i64)),
                ("1", Value::from(2_i64)),
                ("2", Value::from(6_i64)),
            ])],
        )
        .rows(UPDATE_REVISION, [sample_revision()])
        .rows(
            "INSERT INTO \"audit_log\"",
            [inserted_id_row("event_id", 1)],
        )
        .rows(
            REVISION,
            [page_revision::Model {
                revision_id: latest_revision_id,
                ..sample_revision()
            }],
        )
}

#[tokio::test]
async fn a_revision_update_audits_and_outdates_only_what_it_changes() {
    let consumer = || vec![(11, RerenderDepth(1), RerenderType::Full)];
    for (latest, hidden, comments, visibility_audits, comment_audits, expected) in [
        (
            21,
            vec!["wikitext"],
            Some("Fixed typo"),
            1,
            1,
            (vec![1, 2], consumer()),
        ),
        (21, vec!["compiled"], None, 1, 0, (vec![1, 2], consumer())),
        (20, vec!["title"], None, 1, 0, (Vec::new(), Vec::new())),
        (
            20,
            vec![],
            Some("Fixed typo"),
            0,
            1,
            (Vec::new(), Vec::new()),
        ),
    ] {
        let runtime = updatable(latest).start().await;
        let ctx = runtime.ctx();
        PageRevisionService::update(&ctx, update_input(&hidden, comments))
            .await
            .unwrap();
        let stored = format!("\"hidden\" = ARRAY ['{}']", hidden.concat());
        for written in ["\"hidden\" = ", stored.as_str()] {
            assert_eq!(
                runtime.count([UPDATE_REVISION, written]),
                visibility_audits,
                "{written}",
            );
        }
        assert_eq!(
            runtime.count([UPDATE_REVISION, "\"comments\" = 'Fixed typo'"]),
            comment_audits,
            "{hidden:?}",
        );
        for (event, audits) in [
            ("'page_revision.update_visibility'", visibility_audits),
            ("'page_revision.update_comments'", comment_audits),
        ] {
            assert_eq!(
                runtime.count(["INSERT INTO \"audit_log\"", event]),
                audits,
                "{hidden:?} {event}",
            );
        }
        assert_eq!(queued(&ctx), expected, "{hidden:?}");
    }

    let runtime = updatable(21).start().await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            let input = update_input(&["wikitext"], Some("Fixed typo"));
            PageRevisionService::update(ctx, input).await
        })
        .await;
    assert_eq!(failed, 6);
}

#[tokio::test]
async fn a_revision_update_without_changes_writes_nothing() {
    let runtime = updatable(21).start().await;
    let ctx = runtime.ctx();
    PageRevisionService::update(&ctx, update_input(&[], Some("")))
        .await
        .unwrap();
    assert_eq!(runtime.count(UPDATE_REVISION), 0);
    assert_eq!(runtime.count("INSERT INTO \"audit_log\""), 0);
    assert_eq!(queued(&ctx), (Vec::new(), Vec::new()));
}

#[tokio::test]
async fn a_revision_update_that_is_not_allowed_is_refused_before_writing() {
    let without_target = TestDatabase::new()
        .rows::<page_revision::Model>([REVISION, "\"revision_id\" = 20"], [])
        .rows(REVISION, [sample_revision()]);
    for (database, hidden, message) in [
        (
            updatable(20),
            "wikitext",
            "cannot hide latest page revision",
        ),
        (
            updatable(21),
            "body",
            "unknown hidden page revision field: body",
        ),
        (
            without_target,
            "title",
            "failed to update page revision ID 20 on page ID 10",
        ),
        (TestDatabase::new(), "title", "page does not exist"),
    ] {
        let runtime = database.start().await;
        let error =
            PageRevisionService::update(&runtime.ctx(), update_input(&[hidden], None))
                .await
                .unwrap_err();
        assert!(format!("{error:?}").contains(message), "{error:?}");
        assert_eq!(
            exn_any_error(&error, |error| {
                matches!(error.error_type, ErrorType::CannotHideLatestRevision)
            }),
            hidden == "wikitext",
        );
        assert_eq!(runtime.count(UPDATE_REVISION), 0);
        assert_eq!(runtime.count("INSERT INTO \"audit_log\""), 0);
    }
}
