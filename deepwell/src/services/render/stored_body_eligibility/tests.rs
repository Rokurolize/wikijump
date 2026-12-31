/*
 * services/render/stored_body_eligibility/tests.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program.  If not, see <http://www.gnu.org/licenses/>.
 */

use super::super::test_support::{MockViewer, page_permission};
use super::super::wikidot_site;
use super::*;
use sea_orm::{DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow};
use time::Duration;

const COMPILED_AT: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;
const BOX: &str = "[[include component:box]]";
const FOREIGN_BOX: &str = "[[include :other-site:component:box]]";

/// A page of `site` compiled at [`COMPILED_AT`] whose source is `wikitext`.
struct Compiled<'a> {
    site: SiteModel,
    layout: Layout,
    tags: &'a [&'a str],
    wikitext: &'a str,
    has_module_arguments: bool,
    viewer: MockViewer,
}

impl<'a> Compiled<'a> {
    fn new(wikitext: &'a str) -> Self {
        Self {
            site: wikidot_site("sample-site", None),
            layout: Layout::Wikidot,
            tags: &[],
            wikitext,
            has_module_arguments: false,
            viewer: MockViewer::default(),
        }
    }

    async fn check(self, database: MockDatabase) -> (Result<bool>, Vec<String>) {
        let page_info = PageInfo {
            page: "sample".into(),
            category: None,
            site: "sample-site".into(),
            title: "Sample".into(),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: self.tags.iter().map(|tag| (*tag).into()).collect(),
            language: "en".into(),
        };
        let viewer_user_id = self.viewer.user_id;
        self.viewer
            .run(database, async |ctx| {
                ctx.cache_user_permissions_without_page_roles(
                    None,
                    2,
                    &HashSet::from([page_permission(Action::View)]),
                );
                if viewer_user_id.is_some() {
                    ctx.cache_user_permissions_without_page_roles(
                        None,
                        1,
                        &HashSet::from([page_permission(Action::View)]),
                    );
                }
                RenderService::included_wikitext_allows_stored_body(
                    ctx,
                    StoredBodyEligibilityInput {
                        site: &self.site,
                        page_compiled_at: COMPILED_AT,
                        page_info: &page_info,
                        layout: self.layout,
                        wikitext: self.wikitext,
                        viewer_user_id,
                        has_module_arguments: self.has_module_arguments,
                    },
                )
                .await
            })
            .await
    }

    async fn allows(self, results: Vec<Vec<MockRow>>) -> (bool, Vec<String>) {
        let (allowed, statements) = self.check(answering(results)).await;
        (allowed.unwrap(), statements)
    }
}

fn answering(results: Vec<Vec<MockRow>>) -> MockDatabase {
    MockDatabase::new(DbBackend::Postgres).append_query_results(results)
}

type Row = BTreeMap<&'static str, Value>;

fn included_page(page_id: i64, slug: &str, wikitext: &str) -> Row {
    let no_time = || Value::from(None::<OffsetDateTime>);
    BTreeMap::from([
        ("page_id", page_id.into()),
        ("site_id", 1_i64.into()),
        ("slug", slug.into()),
        ("page_category_id", 5_i64.into()),
        ("source_restricted", false.into()),
        ("page_updated_at", no_time()),
        ("page_deleted_at", no_time()),
        ("revision_created_at", COMPILED_AT.into()),
        ("wikitext", wikitext.into()),
    ])
}

fn the_box(wikitext: &str) -> Row {
    included_page(11, "component:box", wikitext)
}

fn with(mut row: Row, column: &'static str, value: impl Into<Value>) -> Row {
    row.insert(column, value.into());
    row
}

fn rows(rows: impl IntoIterator<Item = Row>) -> Vec<MockRow> {
    rows.into_iter().map(IntoMockRow::into_mock_row).collect()
}

fn site_row() -> Vec<MockRow> {
    vec![wikidot_site("sample-site", None).into_mock_row()]
}

fn other_site() -> SiteModel {
    SiteModel {
        site_id: 2,
        ..wikidot_site("other-site", None)
    }
}

fn lookups(statements: &[String]) -> Vec<&str> {
    statements
        .iter()
        .filter(|sql| sql.contains("source_text.contents"))
        .map(String::as_str)
        .collect()
}

#[tokio::test]
async fn sources_that_expand_no_include_are_decided_without_a_query() {
    let includes_disabled = SiteModel {
        enable_legacy_includes: false,
        ..wikidot_site("sample-site", None)
    };
    for (page, allowed) in [
        (Compiled::new("Plain text."), true),
        (
            Compiled {
                site: includes_disabled,
                ..Compiled::new(BOX)
            },
            true,
        ),
        (
            Compiled::new("[[code]]\n[[include component:box]]\n[[/code]]"),
            true,
        ),
        (Compiled::new("[[include component:box"), false),
        (Compiled::new("[[include component:{$name}]]"), false),
        (
            Compiled {
                layout: Layout::Wikijump,
                ..Compiled::new("[[include component:box@rev=3]]")
            },
            false,
        ),
        (
            Compiled {
                tags: &["theme"],
                ..Compiled::new(
                    "[[iftags +theme]]\n[[include component:box]]\n[[/iftags]]",
                )
            },
            false,
        ),
        (
            Compiled::new("[[iftags +theme]]\n[[include component:box]]\n[[/iftags]]"),
            true,
        ),
    ] {
        let source = page.wikitext;
        assert_eq!(page.allows(vec![]).await, (allowed, vec![]), "{source}");
    }
}

#[tokio::test]
async fn an_unchanged_viewable_include_allows_the_stored_body() {
    let (allowed, statements) = Compiled::new(BOX)
        .allows(vec![rows([the_box("Static box.")]), site_row()])
        .await;

    assert!(allowed);
    let lookups = lookups(&statements);
    assert_eq!(lookups.len(), 1);
    assert!(lookups[0].contains("page.site_id = 1"), "{}", lookups[0]);
    assert!(
        lookups[0].contains("page.slug IN ('component:box')"),
        "{}",
        lookups[0]
    );
}

#[tokio::test]
async fn the_state_of_an_included_page_decides_whether_the_stored_body_is_current() {
    let later = COMPILED_AT + Duration::SECOND;
    let no_time = None::<OffsetDateTime>;
    for (case, row, allowed) in [
        (
            "updated when compiled",
            with(the_box("Static."), "page_updated_at", COMPILED_AT),
            true,
        ),
        (
            "updated after",
            with(the_box("Static."), "page_updated_at", later),
            false,
        ),
        (
            "revised after",
            with(the_box("Static."), "revision_created_at", later),
            false,
        ),
        (
            "no revision",
            with(the_box("Static."), "revision_created_at", no_time),
            false,
        ),
        (
            "no source text",
            with(the_box("Static."), "wikitext", None::<String>),
            false,
        ),
        (
            "restricted source",
            with(the_box("Static."), "source_restricted", true),
            false,
        ),
        (
            "deleted",
            with(the_box("Static."), "page_deleted_at", later),
            true,
        ),
        (
            "runtime module",
            the_box("[[module CountPages]]%%total%%[[/module]]"),
            false,
        ),
        (
            "gated include",
            the_box("[[iftags +theme]]\n[[include component:inner]]\n[[/iftags]]"),
            false,
        ),
        (
            "include that names no page",
            the_box("[[include component:{$name}]]"),
            true,
        ),
    ] {
        let page = Compiled {
            tags: &["theme"],
            ..Compiled::new(BOX)
        };
        let (decision, _) = page.allows(vec![rows([row]), site_row()]).await;
        assert_eq!(decision, allowed, "{case}");
    }
}

#[tokio::test]
async fn a_missing_page_blocks_the_stored_body_only_when_its_site_is_named() {
    for (source, allowed) in [
        (BOX, true),
        ("[[include :sample-site:component:box]]", false),
    ] {
        let (decision, statements) = Compiled::new(source).allows(vec![vec![]]).await;
        assert_eq!(decision, allowed, "{source}");
        assert_eq!(statements.len(), 1, "{statements:?}");
        assert!(statements[0].contains("page.site_id = 1"), "{statements:?}");
    }
}

#[tokio::test]
async fn an_include_pinned_inside_an_included_page_needs_a_fresh_render() {
    let page = Compiled {
        layout: Layout::Wikijump,
        ..Compiled::new(BOX)
    };
    let pinned = the_box("[[include component:inner@rev=3]]");
    let (allowed, statements) = page.allows(vec![rows([pinned]), site_row()]).await;

    assert!(!allowed);
    assert_eq!(lookups(&statements).len(), 1);
}

#[tokio::test]
async fn an_include_whose_variables_expand_past_the_limit_needs_a_fresh_render() {
    let source = format!("[[include component:box |a={}]]", "x".repeat(65_536));
    let row = the_box(&"{$a}".repeat(65));
    let (allowed, _) = Compiled::new(&source)
        .allows(vec![rows([row]), site_row()])
        .await;

    assert!(!allowed);
}

#[tokio::test]
async fn request_arguments_matter_only_to_sources_that_read_them() {
    for (has_module_arguments, allowed) in [(false, true), (true, false)] {
        let page = Compiled {
            has_module_arguments,
            ..Compiled::new(BOX)
        };
        let quoted = the_box("[[code]]\n[[module ListPages]]\n[[/code]]");
        let (decision, _) = page.allows(vec![rows([quoted]), site_row()]).await;
        assert_eq!(decision, allowed);
    }
}

#[tokio::test]
async fn both_visitors_and_the_viewer_must_see_the_included_category() {
    let denied_visitor = MockViewer {
        permissions: vec![],
        ..MockViewer::default()
    };
    let member = || MockViewer {
        user_id: Some(7),
        ..MockViewer::default()
    };
    let denied_member = MockViewer {
        permissions: vec![],
        ..member()
    };
    for (viewer, allowed) in [
        (denied_visitor, false),
        (denied_member, false),
        (member(), true),
    ] {
        let page = Compiled {
            viewer,
            ..Compiled::new(BOX)
        };
        let results = vec![rows([the_box("Static.")]), site_row(), site_row(), vec![]];
        assert_eq!(page.allows(results).await.0, allowed);
    }
}

#[tokio::test]
async fn repeated_includes_are_loaded_and_authorized_once() {
    let source = concat!(
        "[[include component:box]]\n",
        "[[include component:box]]\n",
        "[[include component:box |a=1]]\n",
        "[[include component:outer]]",
    );
    let (allowed, statements) = Compiled::new(source)
        .allows(vec![
            rows([
                the_box("Static {$a}."),
                included_page(12, "component:outer", BOX),
            ]),
            site_row(),
        ])
        .await;

    assert!(allowed);
    assert_eq!(statements.len(), 2, "{statements:?}");
    assert!(
        statements[0].contains("page.slug IN ('component:box', 'component:outer')"),
        "{statements:?}"
    );
}

#[tokio::test]
async fn include_chains_longer_than_the_renderer_follows_need_a_fresh_render() {
    for (last, allowed) in [(10, true), (11, false)] {
        let mut results = Vec::new();
        for depth in 1..=10 {
            let child = format!("[[include component:step-{}]]", depth + 1);
            let source = if depth < last {
                child.as_str()
            } else {
                "Static."
            };
            results.push(rows([included_page(
                depth,
                &format!("component:step-{depth}"),
                source,
            )]));
            if depth == 1 {
                results.push(site_row());
            }
        }
        let (decision, statements) = Compiled::new("[[include component:step-1]]")
            .allows(results)
            .await;

        assert_eq!(decision, allowed, "{last}");
        assert_eq!(lookups(&statements).len(), 10, "{last}");
    }
}

#[tokio::test]
async fn an_include_that_calls_itself_with_the_same_arguments_ends() {
    let (allowed, statements) = Compiled::new(BOX)
        .allows(vec![rows([the_box(BOX)]), site_row()])
        .await;

    assert!(allowed);
    assert_eq!(statements.len(), 2, "{statements:?}");
}

#[tokio::test]
async fn sites_outside_wikidot_allow_fewer_includes() {
    let at_limit = vec![BOX; 256].join("\n");
    let over_limit = vec![BOX; 257].join("\n");
    for (from_wikidot, source, allowed) in [
        (false, &at_limit, true),
        (false, &over_limit, false),
        (true, &over_limit, true),
    ] {
        let page = Compiled {
            site: SiteModel {
                from_wikidot,
                ..wikidot_site("sample-site", None)
            },
            ..Compiled::new(source)
        };
        let (decision, statements) = page.allows(vec![vec![]]).await;
        assert_eq!(decision, allowed);
        assert_eq!(statements.len(), usize::from(allowed), "{statements:?}");
    }
}

#[tokio::test]
async fn an_include_of_another_local_site_reads_that_site() {
    let source =
        "[[include :other-site:component:box]]\n[[include :other-site:component:lid]]";
    let (allowed, statements) = Compiled::new(source)
        .allows(vec![
            vec![],
            vec![other_site().into_mock_row()],
            rows(
                [
                    the_box("Static."),
                    included_page(12, "component:lid", "Static."),
                ]
                .map(|row| with(row, "site_id", 2_i64)),
            ),
            vec![other_site().into_mock_row()],
        ])
        .await;

    assert!(allowed);
    assert_eq!(statements.len(), 4, "{statements:?}");
    assert!(statements[1].contains("'other-site'"), "{statements:?}");
    assert!(statements[2].contains("page.site_id = 2"), "{statements:?}");
    assert!(
        statements[2].contains("page.slug IN ('component:box', 'component:lid')"),
        "{statements:?}"
    );
}

#[tokio::test]
async fn the_settings_of_another_site_can_block_the_include_or_the_stored_body() {
    let changed = SiteModel {
        updated_at: Some(COMPILED_AT + Duration::SECOND),
        ..other_site()
    };
    let closed = SiteModel {
        block_cross_site_includes: true,
        updated_at: Some(COMPILED_AT),
        ..other_site()
    };
    for (site, allowed) in [(changed, false), (closed, true)] {
        let (decision, statements) = Compiled::new(FOREIGN_BOX)
            .allows(vec![vec![], vec![site.into_mock_row()]])
            .await;
        assert_eq!(decision, allowed);
        assert_eq!(lookups(&statements), Vec::<&str>::new());
    }
}

#[tokio::test]
async fn an_unknown_site_is_read_from_the_imported_snapshots() {
    let later = COMPILED_AT + Duration::SECOND;
    let deleted = |at: OffsetDateTime| with(the_box("Old."), "page_deleted_at", at);
    for (case, found, allowed) in [
        ("live", vec![the_box("Static.")], true),
        ("never imported", vec![], true),
        ("deleted before", vec![deleted(COMPILED_AT)], true),
        ("deleted after", vec![deleted(later)], false),
        (
            "deleted twice, last after",
            vec![deleted(later), deleted(COMPILED_AT)],
            false,
        ),
        (
            "deleted then imported again",
            vec![the_box("Static."), deleted(later)],
            true,
        ),
    ] {
        let (decision, statements) = Compiled::new(FOREIGN_BOX)
            .allows(vec![vec![], vec![], rows(found), site_row()])
            .await;
        assert_eq!(decision, allowed, "{case}");
        let lookups = lookups(&statements);
        assert_eq!(lookups.len(), 1, "{case}");
        assert!(
            lookups[0].contains("snapshot.source_site = 'other-site'"),
            "{case}: {}",
            lookups[0]
        );
        assert!(
            lookups[0].contains("snapshot.source_fullname IN ('component:box')"),
            "{case}: {}",
            lookups[0]
        );
    }
}

#[tokio::test]
async fn an_imported_page_that_includes_itself_is_loaded_once() {
    let (allowed, statements) = Compiled::new(FOREIGN_BOX)
        .allows(vec![
            vec![],
            vec![],
            rows([the_box(FOREIGN_BOX)]),
            site_row(),
        ])
        .await;

    assert!(allowed);
    assert_eq!(lookups(&statements).len(), 1);
}

#[tokio::test]
async fn a_missing_snapshot_with_another_spelling_needs_a_fresh_render() {
    let (allowed, _) = Compiled::new("[[include :other-site:art-scp-5125:the-gourmand]]")
        .allows(vec![vec![], vec![], vec![]])
        .await;

    assert!(!allowed);
}

#[tokio::test]
async fn an_imported_page_includes_from_its_own_site_and_then_from_the_host() {
    let child = |wikitext| included_page(12, "component:child", wikitext);
    for (case, local, snapshot, allowed) in [
        ("snapshot", vec![], vec![child("Static.")], true),
        ("host page", vec![child("Static.")], vec![], true),
        (
            "unsafe host page",
            vec![child("[[module CountPages]]%%total%%[[/module]]")],
            vec![],
            false,
        ),
        ("neither", vec![], vec![], true),
    ] {
        let (decision, statements) = Compiled::new(FOREIGN_BOX)
            .allows(vec![
                vec![],
                vec![],
                rows([the_box("[[include component:child]]")]),
                site_row(),
                rows(local),
                rows(snapshot),
            ])
            .await;
        assert_eq!(decision, allowed, "{case}");
        let lookups = lookups(&statements);
        assert_eq!(lookups.len(), 3, "{case}");
        assert!(lookups[1].contains("page.slug IN ('component:child')"));
        assert!(lookups[2].contains("snapshot.source_site = 'other-site'"));
    }
}

#[tokio::test]
async fn failed_queries_name_what_could_not_be_read() {
    let failure = || DbErr::Custom("connection lost".to_owned());
    for (source, answered, message) in [
        (BOX, 0, "failed to load include safety pages in site ID 1"),
        (FOREIGN_BOX, 0, "failed to get include site 'other-site'"),
        (
            FOREIGN_BOX,
            2,
            "failed to load imported cross-site include pages for 'other-site' in site ID 1",
        ),
    ] {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results(vec![Vec::<MockRow>::new(); answered])
            .append_query_errors([failure()]);
        let (result, _) = Compiled::new(source).check(database).await;
        assert_eq!(result.unwrap_err().message, message);
    }
}

#[tokio::test]
async fn an_empty_batch_of_slugs_sends_no_query() {
    let ((local, snapshots), statements) = MockViewer::default()
        .run(answering(vec![]), async |ctx| {
            let slugs = BTreeSet::new();
            let mut local = HashMap::new();
            let mut snapshots = HashMap::new();
            load_local_include_pages(ctx, 1, &slugs, &mut local)
                .await
                .unwrap();
            load_snapshot_include_pages(ctx, 1, "other-site", &slugs, &mut snapshots)
                .await
                .unwrap();
            (local.len(), snapshots.len())
        })
        .await;

    assert_eq!((local, snapshots), (0, 0));
    assert_eq!(statements, Vec::<String>::new());
}

#[test]
fn only_a_list_of_the_page_itself_with_fixed_options_is_static() {
    for head in [
        r#"range=".""#,
        r#"RANGE=".""#,
        r#"range="." separate="Yes""#,
        r#"range="." separate="false" wrapper="No""#,
        r#"range="." limit="1" perPage="20""#,
    ] {
        let source = format!("a[[module ListPages {head}]]%%Title%%[[/module]]b");
        assert_eq!(
            strip_static_self_list_pages_modules(&source),
            Some(Some("a b".to_owned())),
            "{head}"
        );
    }

    for (head, body) in [
        (r#"range="others""#, "x"),
        (r#"range!=".""#, "x"),
        (r#"separate="no""#, "x"),
        (r#"range="." separate="maybe""#, "x"),
        (r#"range="." wrapper="yes""#, "x"),
        (r#"range="." limit="0""#, "x"),
        (r#"range="." perPage="many""#, "x"),
        (r#"range="." category="*""#, "x"),
        (r#"range="." reversed"#, "x"),
        (r#"range="{$range}""#, "x"),
        (r#"range="." limit="@URL|1""#, "x"),
        (r#"range=".""#, "[[include component:box]]"),
        (r#"range=".""#, "%%rating%%"),
        (r#"range=".""#, "%%{$token}%%"),
    ] {
        let source = format!("[[module ListPages {head}]]{body}[[/module]]");
        assert_eq!(
            strip_static_self_list_pages_modules(&source),
            None,
            "{source}"
        );
    }
}

#[test]
fn a_list_module_that_is_only_documentation_is_left_in_place() {
    let documented = "[[module ListPages]]}}documentation";
    assert_eq!(strip_static_self_list_pages_modules(documented), Some(None));
    assert!(!included_source_is_stored_body_safe(documented, false));

    assert_eq!(
        strip_static_self_list_pages_modules("[[code]]\n[[module ListPages]]\n[[/code]]"),
        Some(None)
    );
    assert_eq!(strip_static_self_list_pages_modules("plain"), Some(None));
}

#[test]
fn an_unclosed_list_module_is_not_static() {
    let source = r#"[[module ListPages range="."]]"#;
    assert!(!included_source_is_stored_body_safe(source, false));
}

#[test]
fn static_self_list_pages_in_license_box_and_series_links_is_safe() {
    let license_box_backend = r#"
[[div class="licensebox"]]
[[module listpages range="."]]
> "%%title_linked%%" by %%created_by%%, from the [https://scpwiki.com SCP Wiki]. Source: https://scpwiki.com/%%fullname%%.
[[/module]]
[[/div]]
"#;
    assert!(included_source_is_stored_body_safe(
        license_box_backend,
        false
    ));
    assert!(included_source_is_stored_body_safe(
        license_box_backend,
        true
    ));

    let series_links = r#"
[[module ListPages separate="no" range="."]]
* **[[[%%name%%-tales-edition|]]]**
[[/module]]
"#;
    assert!(included_source_is_stored_body_safe(series_links, false));
    assert!(included_source_is_stored_body_safe(
        "[[code]]\n[[module ListPages]]\n[[/code]]",
        false,
    ));

    let with_delayed_if = concat!(
        "[[module ListPages range=\".\"]]\n",
        "[[#if {$l} | a | b]]\n",
        "[[/module]]",
    );
    assert!(!included_source_is_stored_body_safe(with_delayed_if, false));
    assert!(strip_static_self_list_pages_modules(with_delayed_if).is_none());
}

#[test]
fn dynamic_and_visibility_sensitive_included_sources_are_rejected() {
    for source in [
        concat!("[", "[module PlatformActivity]]"),
        concat!("[", "[module LoggedOut]]anon[[/module]]"),
        concat!(
            "[",
            "[module ListPages range=\".\"]]\n%%rating%%\n[[/module]]"
        ),
        concat!(
            "[",
            "[module ListPages range=\".\"]]\n%%preview%%\n[[/module]]"
        ),
        concat!(
            "[",
            "[module ListPages category=\"*\" created_by=\"=\" order=\"random\" range=\"others\"]]\n%%title_linked%%\n[[/module]]"
        ),
        concat!(
            "[",
            "[module ListPages range=\".\" offset=\"@URL|0\"]]\n%%title%%\n[[/module]]"
        ),
        concat!(
            "[",
            "[module ListPages range=\".\"]]\n[[module Rate]]\n[[/module]]"
        ),
        concat!(
            "[",
            "[module ListPages range=\".\"]]\n[[include component:activity]]\n[[/module]]"
        ),
        concat!("[", "[module {$dynamic_module}]]"),
        concat!("[", "[module CountPages]]%%total%%[[/module]]"),
    ] {
        assert!(
            !included_source_is_stored_body_safe(source, false),
            "expected rejection for: {source}",
        );
    }
}
