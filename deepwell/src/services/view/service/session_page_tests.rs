/*
 * services/view/service/session_page_tests.rs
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
    forum_thread, page_category, page_content_gate, page_meta_tag, relation, session,
    site_content_gate, user,
};
use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
use crate::services::context::test_state::{
    sample_category, sample_page, sample_revision, sample_site, sample_text, sample_user,
};
use crate::services::relation::{PageAttributionKind, PageAttributionMetadata};
use crate::services::render::compiled_styles::encode_with_links;
use crate::types::{AccessPolicy, RelationObjectType, RelationType};
use sea_orm::Value;
use sea_orm::prelude::IpNetwork;
use serde_json::{Value as Json, json};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

const VIEWER: i64 = 42;
const SAMPLE: (&str, &str) = ("sample", "");
const VIEW: (Resource, Action) = (Resource::Page, Action::View);
const EDIT: (Resource, Action) = (Resource::Page, Action::Edit);
const CREATE: (Resource, Action) = (Resource::Page, Action::Create);
const RATE_WIDGET: &str = r#"<div class="page-rate-widget-box">Rating: 3</div>"#;
const FORM: &str = "[[form]]\nfields:\n  name:\n    label: Name\n    type: text\n  place:\n    label: Place\n    type: pagepath\n    category: places\n[[/form]]";
const TEMPLATE_SOURCES: &str = r#""page"."latest_revision_id", "text"."contents""#;

/// A wiki whose page 10 has one revision with this source and saved render.
#[derive(Debug, Clone)]
struct Scene {
    site: site::Model,
    category: page_category::Model,
    page: PageModel,
    revision: PageRevisionModel,
    source: String,
    body: String,
    styles: Option<String>,
}

impl Scene {
    fn new(source: &str) -> Self {
        Scene {
            site: sample_site(),
            category: sample_category("_default"),
            page: sample_page(),
            revision: sample_revision(),
            source: source.to_owned(),
            body: "saved body".to_owned(),
            styles: None,
        }
    }

    fn revision(&self) -> PageRevisionModel {
        PageRevisionModel {
            wikitext_hash: sample_text(&self.source).hash,
            compiled_body_html_hash: sample_text(&self.body).hash,
            compiled_body_styles_hash: self
                .styles
                .as_deref()
                .map(|styles| sample_text(styles).hash),
            ..self.revision.clone()
        }
    }

    /// Stores this wiki behind the rules of `first`, which answer before it.
    fn stored_after(&self, first: TestDatabase) -> TestDatabase {
        let texts = [
            Some(self.source.as_str()),
            Some(self.body.as_str()),
            self.styles.as_deref(),
            Some("bar"),
        ];
        let page_slug = format!("\"slug\" = '{}'", self.page.slug);
        let category_slug = format!("\"slug\" = '{}'", self.category.slug);
        let first = first
            .rows("AS \"sum\"", [row([("sum", Value::from(3_i64))])])
            .rows(
                ["FROM \"page_revision\"", "\"revision_number\" ASC"],
                [row([
                    ("0", Value::from(7_i64)),
                    ("1", Value::from(OffsetDateTime::UNIX_EPOCH)),
                ])],
            )
            .rows(
                "\"user\".\"name\", \"user\".\"slug\" FROM \"user\"",
                [row([
                    ("0", Value::from(7_i64)),
                    ("1", Value::from("Page Founder")),
                    ("2", Value::from("page-founder")),
                ])],
            )
            .rows(
                ["FROM \"text\"", "ANY("],
                texts.into_iter().flatten().map(sample_text),
            )
            .rows(
                ["FROM \"page_revision\"", "\"page_id\" = 10"],
                [self.revision()],
            )
            .rows(["FROM \"page\"", page_slug.as_str()], [self.page.clone()])
            .rows(["FROM \"page\"", "\"page_id\" = 10"], [self.page.clone()])
            .rows(
                ["FROM \"page_category\"", "\"category_id\" = 5"],
                [self.category.clone()],
            )
            .rows(
                ["FROM \"page_category\"", category_slug.as_str()],
                [self.category.clone()],
            )
            .rows(
                ["SELECT \"site\".\"site_id\"", "\"site_id\" = 1"],
                [self.site.clone()],
            );
        store_text(store_text(first, "bar"), &self.source)
    }

    async fn start<const N: usize>(
        &self,
        permissions: [(Resource, Action); N],
    ) -> TestRuntime {
        self.stored_after(TestDatabase::new().grants(permissions))
            .start()
            .await
    }
}

fn store_text(database: TestDatabase, contents: &str) -> TestDatabase {
    let text = sample_text(contents);
    let hash = hex::encode_upper(&text.hash);
    database.rows(["FROM \"text\"", hash.as_str()], [text])
}

/// Stores another page than the one the scene is about.
fn store_page(
    database: TestDatabase,
    page_id: i64,
    slug: &str,
    source: &str,
) -> TestDatabase {
    let by_slug = format!("\"slug\" = '{slug}'");
    let by_id = format!("\"page_id\" = {page_id}");
    let page = PageModel {
        page_id,
        slug: slug.to_owned(),
        ..sample_page()
    };
    let revision = PageRevisionModel {
        page_id,
        wikitext_hash: sample_text(source).hash,
        ..sample_revision()
    };
    store_text(database, source)
        .rows(["FROM \"page\"", by_slug.as_str()], [page])
        .rows(["FROM \"page_revision\"", by_id.as_str()], [revision])
}

fn template_source(page_id: i64, source: &str) -> sea_orm::MockRow {
    row([
        ("0", Value::from(page_id)),
        ("1", Value::from(Some(60_i64))),
        ("2", Value::from(source)),
    ])
}

fn related(
    relation_type: RelationType,
    dest_type: RelationObjectType,
    metadata: Json,
) -> relation::Model {
    relation::Model {
        relation_id: 1,
        relation_type,
        dest_type,
        dest_id: 10,
        from_type: RelationObjectType::User,
        from_id: VIEWER,
        metadata,
        created_by: VIEWER,
        created_at: OffsetDateTime::UNIX_EPOCH,
        overwritten_by: None,
        overwritten_at: None,
        deleted_by: None,
        deleted_at: None,
    }
}

fn session_of(user: user::Model) -> UserSession {
    let session = session::Model {
        session_token: "token".to_owned(),
        user_id: user.user_id,
        created_at: OffsetDateTime::UNIX_EPOCH,
        expires_at: OffsetDateTime::UNIX_EPOCH,
        ip_address: IpNetwork::from(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        user_agent: "unit-test".to_owned(),
        restricted: false,
        mfa_failed_attempts: 0,
    };
    UserSession::new(session, user)
}

fn viewer() -> Option<UserSession> {
    Some(session_of(sample_user(VIEWER)))
}

async fn view(
    ctx: &ServiceContext<'_>,
    route: Option<(&str, &str)>,
    user_session: Option<UserSession>,
) -> Result<Json> {
    let input = GetPageView {
        site_id: 1,
        session_token: None,
        route: route.map(|(slug, extra)| PageRoute {
            slug: slug.to_owned(),
            extra: extra.to_owned(),
        }),
        locales: vec!["en".to_owned()],
    };
    let output = ViewService::page_with_session(ctx, input, user_session).await?;
    Ok(serde_json::to_value(output).unwrap())
}

/// Views a page, requires this kind of answer and returns what it holds.
async fn show(
    runtime: &TestRuntime,
    route: (&str, &str),
    user_session: Option<UserSession>,
    kind: &str,
) -> Json {
    let mut view = view(&runtime.ctx(), Some(route), user_session)
        .await
        .unwrap();
    assert_eq!(view["type"], kind);
    view["data"].take()
}

fn text<'a>(data: &'a Json, field: &str) -> &'a str {
    data[field].as_str().unwrap()
}

#[tokio::test]
async fn an_author_sees_the_page_with_its_metadata_overrides() {
    let scene = Scene {
        revision: PageRevisionModel {
            override_description: Some("New summary".to_owned()),
            override_noindex: true,
            override_primary_image: Some("/cover.png".to_owned()),
            secondary_title: Some(" Second ".to_owned()),
            ..sample_revision()
        },
        ..Scene::new("source")
    };
    let attribution = serde_json::to_value(PageAttributionMetadata {
        attribution_type: PageAttributionKind::Author,
        attribution_date: OffsetDateTime::UNIX_EPOCH.date(),
    })
    .unwrap();
    let first = TestDatabase::new()
        .grants([VIEW, EDIT])
        .rows(
            ["FROM \"relation\"", "'page-attribution'"],
            [related(
                RelationType::PageAttribution,
                RelationObjectType::Page,
                attribution,
            )],
        )
        .rows(
            ["FROM \"relation\"", "'site-member'"],
            [related(
                RelationType::SiteMember,
                RelationObjectType::Site,
                json!({}),
            )],
        )
        .rows(
            "FROM \"page_meta_tag\"",
            [page_meta_tag::Model {
                page_meta_tag_id: 1,
                site_id: 1,
                page_id: Some(10),
                name: "description".to_owned(),
                content: "Old summary".to_owned(),
                all_pages: false,
            }],
        );
    let runtime = scene.stored_after(first).start().await;

    let data = show(&runtime, SAMPLE, viewer(), "found").await;
    assert_eq!(data["page"]["page_id"], 10);
    assert_eq!(data["page_revision"]["revision_id"], 20);
    assert_eq!(data["wikitext"], "source");
    assert_eq!(data["compiled_body_html"], "saved body");
    assert_eq!(data["compiled_top_bar_html"], "bar");
    assert_eq!(data["compiled_side_bar_html"], "bar");
    assert_eq!(data["attributions"][0]["user_id"], VIEWER);
    assert_eq!(data["authorship"]["creator"]["username"], "Page Founder");
    assert_eq!(data["can_view_source"], true);
    assert_eq!(data["can_view_history"], true);
    assert_eq!(data["redirect_page"], Json::Null);
    assert_eq!(data["theme"], json!({"type": "built_in", "id": 1}));
    let tags = data["meta_tags"].as_array().unwrap();
    let tags = tags
        .iter()
        .map(|tag| (text(tag, "name"), text(tag, "content")))
        .collect::<Vec<_>>();
    assert_eq!(
        tags[1..],
        [
            ("description", "New summary"),
            ("robots", "noindex"),
            ("og:image", "/cover.png"),
            ("twitter:image", "/cover.png"),
            ("wikijump:secondary-title", "Second"),
        ],
    );
    assert_eq!(runtime.count("FROM \"page_connection\""), 1);

    let (tried, swallowed) = runtime
        .swallowed_failures(async |ctx| view(ctx, Some(SAMPLE), viewer()).await)
        .await;
    assert!(tried > 30, "{tried}");
    let staff_check_and_notices = [
        "'site-ban'",
        "FROM \"role\"",
        "FROM \"role\"",
        "'site-member'",
        "FROM \"role_permission\"",
        "FROM \"site\"",
        "FROM \"page_connection\"",
    ];
    assert_eq!(
        swallowed.len(),
        staff_check_and_notices.len(),
        "{swallowed:?}"
    );
    for (sql, expected) in swallowed.iter().zip(staff_check_and_notices) {
        assert!(sql.contains(expected), "{expected}: {sql}");
    }
}

#[tokio::test]
async fn a_visitor_without_a_route_gets_the_default_page() {
    let scene = Scene {
        site: site::Model {
            default_page: "sample".to_owned(),
            ..sample_site()
        },
        page: PageModel {
            rating_disabled: true,
            ..sample_page()
        },
        body: RATE_WIDGET.to_owned(),
        ..Scene::new("source")
    };
    let runtime = scene.start([VIEW]).await;
    let view = view(&runtime.ctx(), None, None).await.unwrap();
    assert_eq!(view["type"], "found");
    let data = &view["data"];
    assert_eq!(data["page"]["slug"], "sample");
    let body = text(data, "compiled_body_html");
    assert!(body.contains("Rating is disabled for this page."), "{body}");
    assert!(!body.contains("Rating: 3"), "{body}");
    assert_eq!(data["rate_actions"], Json::Null);
    assert_eq!(data["component_deprecations"], json!([]));
    assert_eq!(runtime.count("FROM \"page_connection\""), 0);
}

#[tokio::test]
async fn restricted_source_and_history_are_withheld_from_readers() {
    let scene = Scene {
        page: PageModel {
            source_restricted: true,
            history_restricted: true,
            ..sample_page()
        },
        body: RATE_WIDGET.to_owned(),
        ..Scene::new("source")
    };
    let runtime = scene.start([VIEW, EDIT]).await;
    let data = show(&runtime, SAMPLE, viewer(), "found").await;
    assert_eq!(data["wikitext"], "");
    assert_eq!(data["can_view_source"], false);
    assert_eq!(data["can_view_history"], false);
    assert_eq!(data["compiled_body_html"], RATE_WIDGET);
}

#[tokio::test]
async fn saved_styles_keep_their_navigation_part_when_the_body_is_rendered_live() {
    let link = crate::services::render::PageStylesheetLink {
        href: "https://cdn.example.test/extra.css".to_owned(),
        media: None,
        integrity: None,
        crossorigin: None,
    };
    let saved = encode_with_links(
        &["nav-rule".to_owned(), "old-body-rule".to_owned()],
        true,
        Some("https://themes.example.test/t.css"),
        &[link],
        1,
    )
    .unwrap();
    let source =
        "[[module CSS]]\n.live { color: red; }\n[[/module]]\n\nGot %%url_data%% here";
    let scene = Scene {
        styles: Some(saved),
        ..Scene::new("source")
    };
    let runtime = scene.start([VIEW]).await;
    let data = show(&runtime, SAMPLE, None, "found").await;
    assert_eq!(
        data["compiled_body_styles"],
        json!(["nav-rule", "old-body-rule"]),
    );
    assert_eq!(data["theme_previewer_blank"], true);
    assert_eq!(
        data["theme_previewer_url"],
        "https://themes.example.test/t.css",
    );
    assert_eq!(
        data["compiled_stylesheet_links"][0]["href"],
        "https://cdn.example.test/extra.css",
    );

    let live = Scene {
        source: source.to_owned(),
        ..scene
    };
    let runtime = live.start([VIEW]).await;
    let data = show(&runtime, ("sample", "/data/hello"), None, "found").await;
    let body = text(&data, "compiled_body_html");
    assert!(body.contains("Got hello here"), "{body}");
    let styles = data["compiled_body_styles"].to_string();
    assert_eq!(data["compiled_body_styles"][0], "nav-rule");
    assert!(styles.contains(".live"), "{styles}");
    assert!(!styles.contains("old-body-rule"), "{styles}");
}

#[tokio::test]
async fn a_misspelled_address_redirects_unless_a_page_has_that_exact_name() {
    for (stored_slug, redirect) in [
        ("sample-page", json!("sample-page")),
        ("sample--page", Json::Null),
    ] {
        let scene = Scene {
            page: PageModel {
                slug: stored_slug.to_owned(),
                ..sample_page()
            },
            ..Scene::new("source")
        };
        let runtime = scene.start([VIEW]).await;
        let data = show(&runtime, ("sample--page", ""), None, "found").await;
        assert_eq!(data["page"]["slug"], stored_slug);
        assert_eq!(data["redirect_page"], redirect, "{stored_slug}");
        assert_eq!(data["redirect_kind"], Json::Null);
    }
}

#[tokio::test]
async fn the_admin_page_is_closed_to_everyone_but_site_editors() {
    let scene = Scene::new("source");
    let runtime = scene.start([VIEW]).await;
    let data = show(&runtime, ("_admin", ""), viewer(), "permissions").await;
    assert_eq!(data["banned"], false);
    let body = text(&data, "compiled_body_html");
    assert!(
        body.contains("You do not have the permissions to access the admin panel."),
        "{body}",
    );
    assert_eq!(data["compiled_top_bar_html"], Json::Null);
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            view(ctx, Some(("_admin", "")), viewer()).await
        })
        .await;
    assert!(failed > 5, "{failed}");

    let runtime = scene.start([VIEW, (Resource::Site, Action::Edit)]).await;
    show(&runtime, ("_admin", ""), viewer(), "missing").await;
}

/// What a rerender asks and writes when the page links to nothing.
fn rerenderable() -> TestDatabase {
    TestDatabase::new()
        .rows(
            "AS missing",
            [row([
                ("present", Value::from(false)),
                ("missing", Value::from(false)),
                ("external", Value::from(false)),
            ])],
        )
        .rows("AS unchanged", [row([("unchanged", Value::from(true))])])
        .rows("UPDATE \"page_revision\"", [sample_revision()])
}

fn stale_revision() -> PageRevisionModel {
    PageRevisionModel {
        compiled_generator: "an older renderer".to_owned(),
        ..Scene::new("source").revision()
    }
}

/// Makes the revision stale for the view and for the rerender it asks for, and current after that.
fn stale_until_rerendered() -> TestDatabase {
    let whole_revision = ["\"compiled_generator\"", "FROM \"page_revision\""];
    rerenderable()
        .rows_once(whole_revision, [stale_revision()])
        .rows_once(whole_revision, [stale_revision()])
}

#[tokio::test]
async fn a_stale_render_is_refreshed_for_editors_and_never_served() {
    let rerenders = |runtime: &TestRuntime| runtime.count("UPDATE \"page_revision\"");
    let current = Scene::new("source");
    let stale = Scene {
        revision: stale_revision(),
        ..Scene::new("source")
    };

    let runtime = current
        .stored_after(stale_until_rerendered().grants([VIEW, EDIT]))
        .start()
        .await;
    let data = show(&runtime, SAMPLE, viewer(), "found").await;
    assert_eq!(data["compiled_body_html"], "saved body");
    assert_eq!(rerenders(&runtime), 1);

    for (user_session, expected_rerenders) in [(None, 0), (viewer(), 1)] {
        let runtime = stale
            .stored_after(rerenderable().grants([VIEW, EDIT]))
            .start()
            .await;
        let error = view(&runtime.ctx(), Some(SAMPLE), user_session)
            .await
            .unwrap_err();
        assert!(exn_any_error(&error, |error| matches!(
            error.error_type,
            ErrorType::GetView(ViewType::Page)
        )));
        assert_eq!(rerenders(&runtime), expected_rerenders);
    }
}

#[tokio::test]
async fn only_an_editor_can_ask_for_a_rerender() {
    let scene = Scene::new("source");
    let route = ("sample", "/rerender/true");
    let editor = scene
        .stored_after(rerenderable().grants([VIEW, EDIT]))
        .start()
        .await;
    let reader = scene
        .stored_after(rerenderable().grants([VIEW]))
        .start()
        .await;
    for (runtime, rerenders) in [(editor, 1), (reader, 0)] {
        let data = show(&runtime, route, viewer(), "found").await;
        assert_eq!(data["options"]["rerender"], true);
        assert_eq!(runtime.count("UPDATE \"page_revision\""), rerenders);
    }
}

#[tokio::test]
async fn a_local_mirror_refreshes_an_imported_page_for_a_visitor() {
    let scene = Scene {
        page: PageModel {
            from_wikidot: true,
            ..sample_page()
        },
        ..Scene::new("source")
    };
    let mut runtime = scene
        .stored_after(stale_until_rerendered().grants([VIEW]))
        .start()
        .await;
    Arc::get_mut(&mut runtime.state)
        .unwrap()
        .config
        .main_domain_no_dot = "wikijump.localhost".to_owned();
    let data = show(&runtime, SAMPLE, None, "found").await;
    assert_eq!(data["compiled_body_html"], "saved body");
    assert_eq!(runtime.count("UPDATE \"page_revision\""), 1);
}

#[tokio::test]
async fn private_sites_and_bans_hide_existing_and_missing_pages_alike() {
    let ban = related(
        RelationType::SiteBan,
        RelationObjectType::Site,
        json!({"banned_until": null, "public_reason": "", "private_reason": ""}),
    );
    let scene = Scene::new("source");
    let private = Scene {
        site: site::Model {
            access_policy: AccessPolicy::Private,
            ..sample_site()
        },
        ..scene.clone()
    };
    let cases = [
        (
            private.stored_after(TestDatabase::new().grants([VIEW])),
            None,
            "Private content",
        ),
        (
            scene.stored_after(TestDatabase::new().grants([])),
            viewer(),
            "Private content",
        ),
        (
            scene.stored_after(
                TestDatabase::new()
                    .grants([])
                    .rows(["FROM \"relation\"", "'site-ban'"], [ban]),
            ),
            viewer(),
            "You have been banned",
        ),
    ];
    for (database, user_session, heading) in cases {
        let runtime = database.start().await;
        for (slug, top_bar) in [("sample", json!("bar")), ("absent", Json::Null)] {
            let route = (slug, "");
            let data = show(&runtime, route, user_session.clone(), "permissions").await;
            let banned = heading.contains("banned");
            assert_eq!(data["banned"], banned, "{slug} {heading}");
            assert_eq!(data["compiled_top_bar_html"], top_bar);
            assert_eq!(data["compiled_side_bar_html"], top_bar);
            let body = text(&data, "compiled_body_html");
            assert!(body.contains(heading), "{body}");
            assert!(!data.to_string().contains("saved body"));

            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    view(ctx, Some(route), user_session.clone()).await
                })
                .await;
            assert!(failed > 3, "{failed}");
        }
    }
}

#[tokio::test]
async fn a_missing_page_shows_the_wiki_template_for_it_or_the_default_notice() {
    let scene = Scene::new("source");
    let runtime = scene.start([VIEW, CREATE]).await;
    let data = show(&runtime, ("absent", "/edit/true"), None, "missing").await;
    let body = text(&data, "compiled_body_html");
    assert!(body.contains("does not exist"), "{body}");
    assert_eq!(data["missing_template"], false);
    assert_eq!(data["can_create"], false);
    assert_eq!(data["page_templates"], json!([]));
    assert_eq!(data["new_page_wikitext"], Json::Null);

    let new_category = ("fresh:page", "/edit/true");
    let data = show(&runtime, new_category, viewer(), "missing").await;
    assert_eq!(data["can_create"], true);
    assert_eq!(data["data_form"], Json::Null);
    assert_eq!(data["page_templates"], json!([]));

    let first = TestDatabase::new().grants([VIEW, CREATE]);
    let runtime = scene
        .stored_after(store_page(first, 31, "_404", "Nothing is here"))
        .start()
        .await;
    let data = show(&runtime, ("absent", ""), viewer(), "missing").await;
    assert_eq!(data["wikitext"], "Nothing is here");
    assert_eq!(data["missing_template"], true);
    assert_eq!(data["can_create"], true);
}

#[tokio::test]
async fn the_editor_of_a_new_page_starts_from_the_chosen_or_category_template() {
    let template_page = |page_id: i64, slug: &str| PageModel {
        page_id,
        page_category_id: 8,
        slug: slug.to_owned(),
        ..sample_page()
    };
    let template_text = |page_id: i64, title: &str, contents: &str| {
        row([
            ("0", Value::from(page_id)),
            ("1", Value::from(title)),
            ("2", Value::from(contents)),
        ])
    };
    let templates = || {
        TestDatabase::new()
            .grants([VIEW, CREATE])
            .rows(TEMPLATE_SOURCES, [template_source(51, "Story text")])
            .rows(
                r#""page_revision"."title", "text"."contents""#,
                [
                    template_text(50, "Report", "Report text"),
                    template_text(51, "Story", "Story text"),
                ],
            )
            .rows(
                ["FROM \"page_category\"", "\"slug\" = 'template'"],
                [page_category::Model {
                    category_id: 8,
                    ..sample_category("template")
                }],
            )
            .rows(
                ["FROM \"page\"", "\"page_category_id\" = 8"],
                [
                    template_page(51, "template:story"),
                    template_page(50, "template:report"),
                ],
            )
    };
    for (extra, category_template, selected, wikitext) in [
        ("/edit/true/t/50", Some(51), json!(50), json!("Report text")),
        ("/edit/true/t/99", Some(51), json!(51), json!("Story text")),
        ("/edit/true/t/99", None, Json::Null, Json::Null),
    ] {
        let scene = Scene {
            category: page_category::Model {
                template_page_id: category_template,
                ..sample_category("news")
            },
            ..Scene::new("source")
        };
        let runtime = scene.stored_after(templates()).start().await;
        let route = ("news:fresh", extra);
        let data = show(&runtime, route, viewer(), "missing").await;
        assert_eq!(data["can_create"], true);
        assert_eq!(data["page_templates"][0]["slug"], "template:report");
        assert_eq!(data["page_templates"][1]["title"], "Story");
        assert_eq!(data["selected_template_page_id"], selected, "{extra}");
        assert_eq!(data["new_page_wikitext"], wikitext, "{extra}");
        assert_eq!(data["data_form"], Json::Null);

        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                view(ctx, Some(route), viewer()).await
            })
            .await;
        assert!(failed > 15, "{failed}");
    }
}

#[tokio::test]
async fn a_category_template_supplies_the_draft_or_the_form_of_a_new_page() {
    let route = ("news:fresh", "/edit/true");
    let open = |template: &str, template_page_id: Option<i64>| {
        let scene = Scene {
            category: page_category::Model {
                template_page_id,
                ..sample_category("news")
            },
            ..Scene::new("source")
        };
        let first = TestDatabase::new()
            .grants([VIEW, CREATE])
            .rows(TEMPLATE_SOURCES, [template_source(30, template)]);
        scene.stored_after(store_page(first, 30, "news:_template", template))
    };

    let runtime = open("%%content%%\n====\nFirst draft", None).start().await;
    let data = show(&runtime, route, viewer(), "missing").await;
    assert_eq!(data["new_page_wikitext"], "First draft");
    assert_eq!(data["data_form"], Json::Null);
    assert_eq!(data["page_templates"], json!([]));

    let runtime = open(FORM, Some(30)).start().await;
    let data = show(&runtime, route, viewer(), "missing").await;
    assert_eq!(data["new_page_wikitext"], Json::Null);
    assert_eq!(data["data_form"]["values"], json!({}));
    assert_eq!(data["data_form"]["pagepaths"], json!({"place": []}));
    let fields = &data["data_form"]["definition"]["fields"];
    assert_eq!(fields[0]["name"], "name");
    assert_eq!(fields[1]["name"], "place");
}

fn page_with_a_form() -> Scene {
    Scene {
        category: page_category::Model {
            template_page_id: Some(30),
            ..sample_category("_default")
        },
        ..Scene::new("name: Alice\nplace: library")
    }
}

#[tokio::test]
async fn a_form_page_shows_a_table_and_gives_its_values_only_to_an_editor() {
    let form = || TestDatabase::new().rows(TEMPLATE_SOURCES, [template_source(30, FORM)]);
    let scene = page_with_a_form();
    let runtime = scene
        .stored_after(form().grants([VIEW, EDIT]))
        .start()
        .await;

    let data = show(&runtime, SAMPLE, viewer(), "found").await;
    let body = text(&data, "compiled_body_html");
    assert!(body.contains("<table class=\"form-table\">"), "{body}");
    assert!(body.contains("Alice"), "{body}");
    assert_eq!(data["data_form"], Json::Null);

    let edit = ("sample", "/edit/true");
    let data = show(&runtime, edit, viewer(), "found").await;
    assert_eq!(data["compiled_body_html"], "saved body");
    assert_eq!(
        data["data_form"]["values"],
        json!({"name": "Alice", "place": "library"}),
    );
    assert_eq!(data["data_form"]["pagepaths"], json!({"place": []}));

    let reader = scene.stored_after(form().grants([VIEW])).start().await;
    let data = show(&reader, edit, viewer(), "found").await;
    assert_eq!(data["data_form"], Json::Null);
}

#[tokio::test]
async fn the_form_template_itself_is_an_ordinary_page() {
    let mut scene = page_with_a_form();
    scene.category.template_page_id = Some(10);
    let runtime = scene.start([VIEW]).await;
    let data = show(&runtime, SAMPLE, None, "found").await;
    assert_eq!(data["compiled_body_html"], "saved body");
    assert_eq!(runtime.count(TEMPLATE_SOURCES), 0);
}

#[tokio::test]
async fn a_page_without_a_stored_category_is_an_error() {
    let scene = Scene {
        page: PageModel {
            page_category_id: 0,
            layout: Some("wikidot".to_owned()),
            ..sample_page()
        },
        ..Scene::new("source")
    };
    let runtime = scene.start([VIEW]).await;
    let error = view(&runtime.ctx(), Some(SAMPLE), None).await.unwrap_err();
    assert!(exn_any_error(&error, |error| matches!(
        error.error_type,
        ErrorType::PageCategoryNotFound
    )));
}

fn redirecting_to(destination: &str) -> Scene {
    Scene {
        body: format!(
            "<p>[[module Redirect destination=&quot;{destination}&quot;]]</p><iframe src=\"/x\"></iframe>"
        ),
        ..Scene::new(&format!(
            "[[module Redirect destination=\"{destination}\"]]"
        ))
    }
}

#[tokio::test]
async fn a_redirect_module_navigates_unless_the_viewer_or_the_layout_prevents_it() {
    let runtime = redirecting_to("/target").start([VIEW]).await;
    let data = show(&runtime, SAMPLE, None, "found").await;
    assert_eq!(data["redirect_page"], "/target");
    assert_eq!(data["redirect_kind"], "wikidot_module");
    assert!(!text(&data, "compiled_body_html").contains("error-block"));

    let opted_out = session_of(user::Model {
        no_redirect: true,
        ..sample_user(VIEWER)
    });
    for (extra, user_session) in [("/noredirect/true", None), ("", Some(opted_out))] {
        let data = show(&runtime, ("sample", extra), user_session, "found").await;
        assert_eq!(data["options"]["no_redirect"], true, "{extra}");
        assert_eq!(data["redirect_page"], Json::Null, "{extra}");
        assert_eq!(data["redirect_kind"], Json::Null, "{extra}");
        let body = text(&data, "compiled_body_html");
        assert!(body.contains("error-block"), "{body}");
        assert!(body.contains("sandbox=\"allow-forms"), "{body}");
    }

    let runtime = redirecting_to("/sample").start([VIEW]).await;
    let data = show(&runtime, SAMPLE, None, "found").await;
    assert_eq!(data["redirect_page"], Json::Null);
    assert!(text(&data, "compiled_body_html").contains("error-block"));

    let mut scene = redirecting_to("/target");
    scene.category.layout = Some("wikijump".to_owned());
    let runtime = scene.start([VIEW]).await;
    let data = show(&runtime, SAMPLE, None, "found").await;
    assert_eq!(data["redirect_page"], Json::Null);
    assert_eq!(data["compiled_body_html"], scene.body.as_str());
}

#[tokio::test]
async fn a_category_can_forbid_redirects_or_only_those_that_leave_the_site() {
    const OFFSITE: &str = "https://elsewhere.example.test/page";
    for (policy, destination, offsite_roles, allowed) in [
        ("allow_all", OFFSITE, vec![], true),
        ("disable_all", "/target", vec![], false),
        ("restrict_offsite", "/target", vec![], true),
        ("restrict_offsite", OFFSITE, vec![], false),
        ("restrict_offsite", OFFSITE, vec![7], true),
        ("restrict_all", "/target", vec![], false),
        ("restrict_all", "/target", vec![7], true),
    ] {
        let mut scene = redirecting_to(destination);
        scene.category.redirect_policy = policy.to_owned();
        if policy == "restrict_all" {
            scene.category.redirect_allowed_role_ids = offsite_roles;
        } else {
            scene.category.offsite_redirect_allowed_role_ids = offsite_roles;
        }
        let runtime = scene.start([VIEW]).await;
        let data = show(&runtime, SAMPLE, None, "found").await;
        let (page, kind) = if allowed {
            (json!(destination), json!("wikidot_module"))
        } else {
            (Json::Null, Json::Null)
        };
        assert_eq!(data["redirect_page"], page, "{policy} {destination}");
        assert_eq!(data["redirect_kind"], kind, "{policy} {destination}");
        assert_eq!(
            text(&data, "compiled_body_html")
                .contains("Redirects are restricted in this category."),
            !allowed,
            "{policy} {destination}",
        );
    }
}

#[tokio::test]
async fn the_old_comments_address_leads_to_the_discussion_thread() {
    let thread = forum_thread::Model {
        forum_thread_id: 70,
        forum_category_id: 1,
        forum_group_id: 1,
        site_id: 1,
        page_id: Some(10),
        created_by: VIEWER,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
        updated_at: None,
        deleted_by: None,
        deleted_at: None,
        title: "Talk".to_owned(),
        description: String::new(),
        from_wikidot: false,
        sticky: false,
        pinned_author_post_id: None,
    };
    let scene = Scene::new("source");
    let discussed = TestDatabase::new()
        .grants([VIEW])
        .rows(["FROM \"forum_thread\"", "\"page_id\" = 10"], [thread]);
    for (first, redirect) in [
        (discussed, json!("/forum/t-70/sample")),
        (TestDatabase::new().grants([VIEW]), Json::Null),
    ] {
        let runtime = scene.stored_after(first).start().await;
        let data = show(&runtime, ("sample", "/comments/show"), None, "found").await;
        assert_eq!(data["redirect_page"], redirect);
        assert_eq!(data["redirect_kind"], Json::Null);
        assert_eq!(runtime.count("FROM \"forum_thread\""), 1);
    }
}

#[tokio::test]
async fn a_random_page_helper_redirects_to_another_page() {
    let helper = "[[module ListPages category=\"*\" order=\"random\" limit=\"1\"]]\n[[include :snippets:redirect url=%%link%%]]\n[[/module]]\n";
    let first = TestDatabase::new()
        .grants([VIEW])
        .rows("num_items", [row([("num_items", Value::from(1_i64))])])
        .rows(
            ["FROM \"page\"", "LIMIT 50000", "RANDOM()"],
            [PageModel {
                page_id: 12,
                slug: "old-tale".to_owned(),
                ..sample_page()
            }],
        );
    let runtime = Scene::new(helper).stored_after(first).start().await;
    let data = show(&runtime, SAMPLE, None, "found").await;
    assert_eq!(data["redirect_page"], "old-tale");
    assert_eq!(data["redirect_kind"], "random_helper");
}

#[tokio::test]
async fn a_manage_site_page_is_replaced_by_the_site_manager() {
    let runtime = Scene::new("[[module ManageSite]]").start([VIEW]).await;
    let data = show(&runtime, SAMPLE, None, "found").await;
    assert_eq!(data["manage_site_takeover"], true);
    let body = text(&data, "compiled_body_html");
    assert!(body.starts_with("<div class=\"row-fluid\">"), "{body}");
}

fn gated(first: TestDatabase, require_membership: bool) -> TestDatabase {
    first
        .rows(
            "FROM \"page_content_gate\"",
            [page_content_gate::Model {
                page_id: 10,
                content_gate_id: 3,
                applied_by_user_id: None,
                created_at: OffsetDateTime::UNIX_EPOCH,
            }],
        )
        .rows(
            "FROM \"site_content_gate\"",
            [site_content_gate::Model {
                content_gate_id: 3,
                site_id: 1,
                tag: "adult".to_owned(),
                label: "Adult".to_owned(),
                warning_message: "Adults only".to_owned(),
                min_age: None,
                require_membership,
                require_authenticated: true,
                allowed_editor_role_ids: Vec::new(),
                created_at: OffsetDateTime::UNIX_EPOCH,
                updated_at: None,
            }],
        )
}

#[tokio::test]
async fn a_content_gate_withholds_the_source_the_body_the_redirect_and_form_values() {
    let first = gated(TestDatabase::new().grants([VIEW]), false);
    let runtime = redirecting_to("/target").stored_after(first).start().await;
    let data = show(&runtime, SAMPLE, None, "found").await;
    assert_eq!(data["content_gate"]["decision"], "deny_authentication");
    assert_eq!(data["redirect_page"], Json::Null);
    assert_eq!(data["redirect_kind"], Json::Null);
    assert_eq!(data["wikitext"], "");
    assert!(text(&data, "compiled_body_html").contains("content-gate-blocked"));

    let first = TestDatabase::new()
        .grants([VIEW, EDIT])
        .rows(TEMPLATE_SOURCES, [template_source(30, FORM)]);
    let runtime = page_with_a_form()
        .stored_after(gated(first, true))
        .start()
        .await;
    let data = show(&runtime, ("sample", "/edit/true"), viewer(), "found").await;
    assert_eq!(data["content_gate"]["decision"], "deny_membership");
    assert_eq!(data["wikitext"], "");
    assert_eq!(data["data_form"], Json::Null);
    assert!(!data.to_string().contains("Alice"));
}

#[tokio::test]
async fn a_page_whose_buttons_take_too_long_to_read_is_a_timeout() {
    let scene = Scene::new(&"[[button edit]]\n".repeat(500));
    let mut runtime = scene.start([VIEW]).await;
    Arc::get_mut(&mut runtime.state)
        .unwrap()
        .config
        .render_timeout = std::time::Duration::ZERO;
    let error = view(&runtime.ctx(), Some(SAMPLE), None).await.unwrap_err();
    assert!(exn_any_error(&error, |error| matches!(
        error.error_type,
        ErrorType::RenderTimeout
    )));
    assert!(format!("{error:?}").contains("failed to build legacy actions"));
}
