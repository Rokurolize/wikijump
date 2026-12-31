/*
 * services/page/service/create_edit_tests.rs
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
use crate::models::{
    filter, page_category, page_edit_lock, page_lock, site, vandalism_score,
};
use crate::services::context::PostCommitAction;
use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
use crate::services::context::test_state::{
    inserted_id_row, sample_category, sample_page, sample_revision, sample_site,
    sample_text,
};
use crate::services::render::LintCode;
use crate::types::{FilterMatchKind, FilterSeverity, PageLockType};
use sea_orm::RuntimeErr;
use sea_orm::sqlx::{Connection, PgConnection};
use serde_json::json;
use std::net::Ipv4Addr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const USER: i64 = 5;
const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const LINKED_SOURCE: &str = "See [http://example.com Example].";

fn wiki() -> TestDatabase {
    with_wiki(
        TestDatabase::new(),
        sample_site(),
        sample_category("_default"),
        sample_page(),
    )
}

/// Adds a site with one page (ID 10) and one category (ID 5) that is not found by its slug. The rules already in `db` come first.
fn with_wiki(
    db: TestDatabase,
    site: site::Model,
    category: page_category::Model,
    page: PageModel,
) -> TestDatabase {
    let new_revision = PageRevisionModel {
        revision_id: 21,
        ..sample_revision()
    };
    let score = vandalism_score::Model {
        score_id: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        site_id: 1,
        page_id: 10,
        revision_id: 21,
        actor_user_id: Some(USER),
        event_type: str!("edit"),
        score: 0.0,
        threshold: 1.0,
        flagged: false,
        model_version: str!("model"),
        heuristic_version: str!("heuristic"),
        config_snapshot: json!({}),
        factors: json!({}),
        inputs: json!({}),
    };
    db.rows("num_items", [row([("num_items", Value::from(0_i64))])])
        .rows(
            ["FROM \"text\"", "\"contents\""],
            [sample_text("old source")],
        )
        .rows(
            "FROM \"page_vote\"",
            [row([("sum", Value::from(None::<i64>))])],
        )
        .rows(
            ") AS external",
            [row([
                ("present", Value::from(false)),
                ("missing", Value::from(false)),
                ("external", Value::from(false)),
            ])],
        )
        .rows(") AS unchanged", [row([("unchanged", Value::from(true))])])
        .rows(["FROM \"page\"", "\"page_id\" = 10"], [page.clone()])
        .rows::<PageModel>("FROM \"page\"", [])
        .rows("INSERT INTO \"page\"", [page.clone()])
        .rows("UPDATE \"page\"", [page])
        .rows("FROM \"page_revision\"", [sample_revision()])
        .rows("INSERT INTO \"page_revision\"", [new_revision])
        .rows("UPDATE \"page_revision\"", [sample_revision()])
        .rows(
            ["FROM \"page_category\"", "\"category_id\" = 5"],
            [category.clone()],
        )
        .rows("INSERT INTO \"page_category\"", [category.clone()])
        .rows("UPDATE \"page_category\"", [category])
        .rows("FROM \"site\"", [site])
        .rows(
            "INSERT INTO \"audit_log\"",
            [inserted_id_row("event_id", 1)],
        )
        .rows("INSERT INTO \"vandalism_score\"", [score])
}

fn new_page(slug: &str) -> CreatePage {
    CreatePage {
        site_id: 1,
        wikitext: str!(LINKED_SOURCE),
        title: str!("New page"),
        alt_title: Some(str!("Other name")),
        secondary_title: None,
        tags: vec![str!("Tale")],
        slug: slug.to_owned(),
        layout: None,
        revision_comments: str!("first version"),
        user_id: USER,
        bypass_filter: false,
        confirm_redirect: false,
        ip_address: LOCALHOST,
    }
}

fn edit_of(body: EditPageBody) -> EditPage<'static> {
    EditPage {
        site_id: 1,
        page: Reference::Id(10),
        last_revision_id: 20,
        revision_comments: str!("fix"),
        user_id: USER,
        body,
        ip_address: LOCALHOST,
        bypass_filter: false,
        confirm_redirect: false,
        lease: None,
        system_writer: false,
    }
}

fn renamed() -> EditPageBody {
    EditPageBody {
        title: Maybe::Set(str!("Renamed")),
        alt_title: Maybe::Set(Some(str!("Alias"))),
        tags: Maybe::Set(vec![str!("Tale")]),
        ..Default::default()
    }
}

fn rewritten(source: &str) -> EditPageBody {
    EditPageBody {
        wikitext: Maybe::Set(source.to_owned()),
        ..Default::default()
    }
}

fn system_edit(source: &str) -> EditPage<'static> {
    EditPage {
        system_writer: true,
        ..edit_of(rewritten(source))
    }
}

fn edit_lock(user_id: i64) -> page_edit_lock::Model {
    page_edit_lock::Model {
        page_edit_lock_id: 30,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        expires_at: now() + time::Duration::hours(1),
        lock_id: 3,
        lock_secret: str!("secret"),
        mode: PageEditLockMode::Page,
        section_index: None,
        base_revision_id: Some(20),
        page_id: 10,
        user_id,
    }
}

fn permission_lock() -> page_lock::Model {
    page_lock::Model {
        page_lock_id: 40,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        expires_at: None,
        from_wikidot: false,
        lock_type: PageLockType::PermissionOnly,
        page_id: 10,
        user_id: 1,
        reason: String::new(),
        allowed_role_ids: Vec::new(),
    }
}

fn raised(error: &ExnError, kind: &ErrorType) -> bool {
    exn_any_error(error, |error| error.error_type == *kind)
}

fn assert_denial_recorded(runtime: &TestRuntime, cause: &str) {
    let key = format!("wikijump-page-edit-denied:1:10:edit:{cause}:user:{USER}");
    assert_eq!(runtime.count(key.as_str()), 1);
    assert_eq!(
        runtime.count(["INSERT INTO \"audit_log\"", "'page.edit_denied'"]),
        1,
    );
}

/// A unique violation can only be built by sqlx itself, so this has sqlx read one from a server that refuses every connection.
async fn unique_violation(constraint: &str) -> DbErr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let fields = format!("VERROR\0C23505\0Mduplicate key in \"{constraint}\"\0\0");
    let length = u32::try_from(fields.len() + 4).unwrap().to_be_bytes();
    let reply = [b"E".as_slice(), length.as_slice(), fields.as_bytes()].concat();
    let url = format!("postgres://wikijump@127.0.0.1:{port}/wikijump?sslmode=disable");
    let (refused, _stream) = tokio::join!(PgConnection::connect(&url), async {
        let mut stream = listener.accept().await.unwrap().0;
        assert!(stream.read(&mut [0; 1024]).await.unwrap() > 0);
        stream.write_all(&reply).await.unwrap();
        stream
    });
    DbErr::Exec(RuntimeErr::SqlxError(Arc::new(refused.unwrap_err())))
}

#[tokio::test]
async fn creating_a_page_saves_it_with_its_first_revision() {
    let runtime = wiki().start().await;
    let ctx = runtime.ctx();
    let output = PageService::create(&ctx, new_page("New Page"))
        .await
        .unwrap();

    assert_eq!(output.slug, "new-page");
    assert_eq!(
        (output.site_id, output.page_id, output.revision_id),
        (1, 10, 21)
    );
    assert!(output.parser_errors.is_empty());
    assert!(output.content_flags.is_empty());
    assert_eq!(output.lint_diagnostics.len(), 1);
    assert_eq!(output.lint_diagnostics[0].code, LintCode::InsecureHttpLink);

    for statement in [
        ["INSERT INTO \"page\"", "'new-page'"],
        ["INSERT INTO \"page_revision\"", "'tale'"],
        ["UPDATE \"page\"", "\"latest_revision_id\" = 21"],
        ["INSERT INTO \"audit_log\"", "'page.create'"],
        ["INSERT INTO \"vandalism_score\"", "'create'"],
    ] {
        assert_eq!(runtime.count(statement), 1, "{statement:?}");
    }
    assert_eq!(runtime.count("INSERT INTO \"page_lock\""), 0);
    assert!(matches!(
        ctx.drain_post_commit_actions_vec().unwrap().as_slice(),
        [PostCommitAction::PublicContentSite { site_id: 1 }]
    ));
}

#[tokio::test]
async fn every_failure_while_creating_a_page_in_a_new_category_is_reported() {
    let runtime = with_wiki(
        TestDatabase::new(),
        sample_site(),
        sample_category("news"),
        sample_page(),
    )
    .start()
    .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageService::create(ctx, new_page("news:hello")).await
        })
        .await;
    assert!(failed > 30, "only {failed} statements");
    assert_eq!(
        runtime.count(["INSERT INTO \"page_category\"", "'news'"]),
        1
    );
    assert_eq!(runtime.count(["INSERT INTO \"page\"", "'news:hello'"]), 1);
}

#[tokio::test]
async fn unusable_slugs_and_sources_are_refused_before_anything_is_saved() {
    let too_long = "x".repeat(MAX_PAGE_SOURCE_LENGTH + 1);
    for (slug, wikitext, expected) in [
        ("https://example.com/page", "text", ErrorType::PageSlugIsUrl),
        ("long", too_long.as_str(), ErrorType::Page),
        ("", "text", ErrorType::PageSlugEmpty),
        ("taken", "text", ErrorType::PageExists),
    ] {
        let taken = TestDatabase::new()
            .rows(["FROM \"page\"", "\"slug\" = 'taken'"], [sample_page()]);
        let runtime = with_wiki(
            taken,
            sample_site(),
            sample_category("_default"),
            sample_page(),
        )
        .start()
        .await;
        let input = CreatePage {
            wikitext: wikitext.to_owned(),
            ..new_page(slug)
        };
        let error = PageService::create(&runtime.ctx(), input)
            .await
            .unwrap_err();
        assert!(raised(&error, &expected), "{error:?}");
        assert_eq!(runtime.count("INSERT INTO \"page\""), 0);
    }
}

#[tokio::test]
async fn blank_sources_are_saved_unless_the_site_denies_them() {
    for deny_empty_pages in [false, true] {
        let site = site::Model {
            deny_empty_pages,
            ..sample_site()
        };
        let runtime = with_wiki(
            TestDatabase::new(),
            site,
            sample_category("_default"),
            sample_page(),
        )
        .start()
        .await;
        let input = CreatePage {
            wikitext: str!(" \n"),
            ..new_page("blank")
        };
        let created = PageService::create(&runtime.ctx(), input).await.map(|_| ());
        let edited = PageService::edit(&runtime.ctx(), system_edit(" \n"))
            .await
            .map(|_| ());

        for outcome in [created, edited] {
            let denied =
                outcome.is_err_and(|error| raised(&error, &ErrorType::PageEmptyDenied));
            assert_eq!(denied, deny_empty_pages);
        }
        let saved = runtime.count("INSERT INTO \"page_revision\"");
        assert_eq!(saved, if deny_empty_pages { 0 } else { 2 });
    }
}

#[tokio::test]
async fn an_autonumbered_category_replaces_the_requested_slug_with_its_next_number() {
    for (category_slug, slug) in [("_default", "7"), ("news", "news:7")] {
        let category = page_category::Model {
            autonumber_enabled: true,
            autonumber_next: 7,
            ..sample_category(category_slug)
        };
        let runtime =
            with_wiki(TestDatabase::new(), sample_site(), category, sample_page())
                .start()
                .await;
        let input = new_page(&format!("{category_slug}:draft"));
        let output = PageService::create(&runtime.ctx(), input).await.unwrap();

        assert_eq!(output.slug, slug);
        let quoted = format!("'{slug}'");
        assert_eq!(runtime.count(["INSERT INTO \"page\"", quoted.as_str()]), 1);
        assert_eq!(
            runtime.count(["UPDATE \"page_category\"", "\"autonumber_next\" = 8"]),
            1,
        );
    }
}

#[tokio::test]
async fn an_autonumbered_category_stops_at_a_taken_or_exhausted_number() {
    for (next, taken, message) in [
        (7, "7", "another page (ID 10) already exists"),
        (i64::MAX, "none", "page autonumber allocator exhausted"),
    ] {
        let category = page_category::Model {
            autonumber_enabled: true,
            autonumber_next: next,
            ..sample_category("_default")
        };
        let taken = format!("\"slug\" = '{taken}'");
        let db =
            TestDatabase::new().rows(["FROM \"page\"", taken.as_str()], [sample_page()]);
        let runtime = with_wiki(db, sample_site(), category, sample_page())
            .start()
            .await;
        let error = PageService::create(&runtime.ctx(), new_page("draft"))
            .await
            .unwrap_err();

        assert!(
            exn_any_error(&error, |error| error.message.contains(message)),
            "{error:?}",
        );
        assert_eq!(runtime.count("UPDATE \"page_category\""), 0);
        assert_eq!(runtime.count("INSERT INTO \"page\""), 0);
    }
}

#[tokio::test]
async fn a_new_system_page_is_locked_at_once() {
    let db = TestDatabase::new().rows("INSERT INTO \"page_lock\"", [permission_lock()]);
    let runtime = with_wiki(db, sample_site(), sample_category("search"), sample_page())
        .start()
        .await;
    PageService::create(&runtime.ctx(), new_page("search:site"))
        .await
        .unwrap();
    assert_eq!(
        runtime.count(["INSERT INTO \"page_lock\"", "'System-generated page lock'"]),
        1,
    );
}

#[tokio::test]
async fn titles_that_match_a_blocking_filter_are_refused() {
    let blocking = filter::Model {
        filter_id: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        site_id: Some(1),
        affects_user: false,
        affects_email: false,
        affects_page: true,
        affects_file: false,
        affects_forum: false,
        affects_message: false,
        match_kind: FilterMatchKind::Substring,
        severity: FilterSeverity::Block,
        public_reason: None,
        regex: str!("forbidden"),
        description: String::new(),
    };
    let runtime = wiki().rows("FROM \"filter\"", [blocking]).start().await;
    let created = CreatePage {
        title: str!("A forbidden title"),
        ..new_page("blocked")
    };
    let edited = edit_of(EditPageBody {
        alt_title: Maybe::Set(Some(str!("A forbidden alias"))),
        ..renamed()
    });
    let refusals = [
        (
            "title",
            PageService::create(&runtime.ctx(), created)
                .await
                .unwrap_err(),
        ),
        (
            "alt_title",
            PageService::edit(&runtime.ctx(), edited).await.unwrap_err(),
        ),
    ];
    for (name, error) in refusals {
        assert!(
            exn_any_error(&error, |error| matches!(
                &error.error_type,
                ErrorType::FilterViolation { field, .. } if field == name
            )),
            "{name}: {error:?}",
        );
    }
    assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
}

#[tokio::test]
async fn tags_that_a_strict_site_does_not_define_are_refused() {
    let site = site::Model {
        allow_ad_hoc_tags: false,
        ..sample_site()
    };
    let runtime = with_wiki(
        TestDatabase::new(),
        site,
        sample_category("_default"),
        sample_page(),
    )
    .start()
    .await;
    let created = PageService::create(&runtime.ctx(), new_page("tagged"))
        .await
        .unwrap_err();
    let edited = PageService::edit(&runtime.ctx(), edit_of(renamed()))
        .await
        .unwrap_err();
    for error in [created, edited] {
        assert!(raised(&error, &ErrorType::BadRequest), "{error:?}");
    }
    assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
}

#[tokio::test]
async fn editing_titles_and_tags_saves_a_revision() {
    let runtime = wiki().start().await;
    let output = PageService::edit(&runtime.ctx(), edit_of(renamed()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((output.revision_id, output.revision_number), (21, 1));
    assert!(output.lint_diagnostics.is_empty());
    for statement in [
        ["INSERT INTO \"page_revision\"", "'Renamed'"],
        ["INSERT INTO \"page_revision\"", "'Alias'"],
        ["UPDATE \"page\"", "\"latest_revision_id\" = 21"],
        ["INSERT INTO \"audit_log\"", "'page.edit'"],
        ["INSERT INTO \"vandalism_score\"", "'edit'"],
    ] {
        assert_eq!(runtime.count(statement), 1, "{statement:?}");
    }
}

#[tokio::test]
async fn every_failure_while_editing_a_page_is_reported() {
    let runtime = wiki().start().await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageService::edit(ctx, edit_of(renamed())).await
        })
        .await;
    assert!(failed > 30, "only {failed} statements");
}

#[tokio::test]
async fn a_system_writer_may_change_the_source_without_a_lease() {
    let runtime = wiki().start().await;
    let output = PageService::edit(&runtime.ctx(), system_edit(LINKED_SOURCE))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.revision_id, 21);
    assert_eq!(output.lint_diagnostics.len(), 1);
    assert_eq!(output.lint_diagnostics[0].code, LintCode::InsecureHttpLink);
    assert_eq!(runtime.count("FROM \"page_edit_lock\""), 0);
}

#[tokio::test]
async fn saving_an_unchanged_page_only_renders_it_again() {
    let runtime = wiki().start().await;
    let unchanged = EditPageBody {
        title: Maybe::Set(sample_revision().title),
        ..Default::default()
    };
    let output = PageService::edit(&runtime.ctx(), edit_of(unchanged))
        .await
        .unwrap();
    assert!(output.is_none());
    assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
    assert_eq!(runtime.count("UPDATE \"page_revision\""), 1);
    assert_eq!(runtime.count("UPDATE \"page\""), 1);
    assert_eq!(
        runtime.count(["UPDATE \"page\"", "\"latest_revision_id\" = "]),
        0
    );
    assert_eq!(
        runtime.count(["INSERT INTO \"audit_log\"", "'page.edit'"]),
        1
    );
}

#[tokio::test]
async fn an_edit_based_on_an_older_revision_is_refused() {
    let runtime = wiki().start().await;
    let stale = EditPage {
        last_revision_id: 19,
        ..edit_of(renamed())
    };
    let error = PageService::edit(&runtime.ctx(), stale).await.unwrap_err();
    assert!(raised(&error, &ErrorType::NotLatestRevisionId), "{error:?}");
    assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
}

#[tokio::test]
async fn an_edit_of_a_locked_page_is_refused_even_if_the_denial_cannot_be_recorded() {
    let locked = wiki().rows("FROM \"page_lock\"", [permission_lock()]);
    let runtime = locked.start().await;
    let error = PageService::edit(&runtime.ctx(), edit_of(renamed()))
        .await
        .unwrap_err();
    assert!(raised(&error, &ErrorType::PermissionDenied), "{error:?}");
    assert_denial_recorded(&runtime, "page-lock");

    let unrecorded = wiki()
        .rows("FROM \"page_lock\"", [permission_lock()])
        .fails("wikijump-page-edit-denied");
    let runtime = unrecorded.start().await;
    let error = PageService::edit(&runtime.ctx(), edit_of(renamed()))
        .await
        .unwrap_err();
    assert!(raised(&error, &ErrorType::PermissionDenied), "{error:?}");
    assert_eq!(runtime.count("INSERT INTO"), 0);
}

#[tokio::test]
async fn new_source_without_a_lease_is_refused_and_names_a_rival_lock() {
    for (locks, expected) in [
        (vec![], ErrorType::PageEditLockMissing),
        (vec![edit_lock(USER)], ErrorType::PageEditLockMissing),
        (vec![edit_lock(6)], ErrorType::PageEditLockConflict),
    ] {
        let runtime = wiki().rows("FROM \"page_edit_lock\"", locks).start().await;
        let error = PageService::edit(&runtime.ctx(), edit_of(rewritten(LINKED_SOURCE)))
            .await
            .unwrap_err();
        assert!(raised(&error, &expected), "{error:?}");
        assert_denial_recorded(&runtime, "edit-lease");
        assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
    }
}

#[tokio::test]
async fn new_source_with_its_lease_is_saved_and_releases_the_lock() {
    let runtime = wiki()
        .rows("FROM \"page_edit_lock\"", [edit_lock(USER)])
        .start()
        .await;
    let leased = EditPage {
        lease: Some(EditPageLease {
            lock_id: 3,
            lock_secret: str!("secret"),
            mode: PageEditLockMode::Page,
            section_index: None,
        }),
        ..edit_of(rewritten("new source"))
    };
    let output = PageService::edit(&runtime.ctx(), leased)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.revision_id, 21);
    assert!(!output.lock_recreated);
    assert_eq!(runtime.count("UPDATE \"page_edit_lock\""), 1);
}

#[tokio::test]
async fn a_page_length_extension_raises_the_limit_of_an_edit() {
    let source = "x".repeat(MAX_PAGE_SOURCE_LENGTH + 1);
    for (max_source_length_override, lock_checks) in [(None, 0), (Some(400_000), 1)] {
        let page = PageModel {
            max_source_length_override,
            ..sample_page()
        };
        let runtime = with_wiki(
            TestDatabase::new(),
            sample_site(),
            sample_category("_default"),
            page,
        )
        .start()
        .await;
        let error = PageService::edit(&runtime.ctx(), edit_of(rewritten(&source)))
            .await
            .unwrap_err();
        assert_eq!(
            raised(&error, &ErrorType::PageEditLockMissing),
            lock_checks == 1,
            "{error:?}",
        );
        assert_eq!(runtime.count("FROM \"page_edit_lock\""), lock_checks);
    }
}

#[tokio::test]
async fn the_lifecycle_identity_is_empty_without_a_matching_page() {
    let names = row([
        ("created_by", Value::from(str!("Alice"))),
        ("updated_by", Value::from(None::<String>)),
    ]);
    for (rows, created_by) in [(vec![names], Some(str!("Alice"))), (vec![], None)] {
        let runtime = TestDatabase::new()
            .rows("creator_revision", rows)
            .start()
            .await;
        let identity =
            PageService::get_lifecycle_identity(&runtime.ctx(), &sample_page())
                .await
                .unwrap();
        assert_eq!(
            identity,
            PageLifecycleIdentity {
                created_by,
                updated_by: None,
            },
        );
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                PageService::get_lifecycle_identity(ctx, &sample_page()).await
            })
            .await;
        assert_eq!(failed, 1);
    }
}

#[tokio::test]
async fn only_a_concurrent_revision_turns_a_database_error_into_a_conflict() {
    let revision_key = "page_revision_page_id_site_id_revision_number_key";
    for (cause, conflicts) in [
        (unique_violation(revision_key).await, true),
        (unique_violation("text_pkey").await, false),
        (DbErr::Custom(str!("deadlock detected")), true),
        (DbErr::Custom(str!("connection reset")), false),
    ] {
        let error = Err::<(), DbErr>(cause)
            .or_raise(|| Error::new("failed to insert", ErrorType::Page))
            .unwrap_err();
        let error =
            raise_if_revision_insert_conflict(error, 20, ErrorType::NotLatestRevisionId);
        assert_eq!(raised(&error, &ErrorType::NotLatestRevisionId), conflicts);
    }
}
