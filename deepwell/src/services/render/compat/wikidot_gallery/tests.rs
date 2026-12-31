/*
 * services/render/compat/wikidot_gallery/tests.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::*;
use crate::models::page;
use crate::services::context::test_state::sample_page;
use crate::services::render::test_support::{MockViewer, SITE_ID};
use crate::services::render::wikidot_site;
use ftml::data::{PageInfo, PageRef, ScoreValue};
use ftml::layout::Layout;
use ftml::render::{Render, html::HtmlRender};
use ftml::settings::{WikitextMode, WikitextSettings};
use ftml::tree::{
    CollapsibleElement, ColorElement, DefinitionListItem, IncludeElement, ListItem,
    ListType, Tab, TabViewItem, Table, TableCell, TableRow, WikidotBlockFrameElement,
};
use regex::Regex;
use sea_orm::{DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow, Value};
use std::collections::BTreeMap;
use time::OffsetDateTime;

#[test]
fn gallery_dom_matches_the_frozen_static_thumbnail_shape_without_scripts() {
    let html = render_gallery_dom(
        &[ResolvedGalleryImage {
            alt: "A <caption>".to_owned(),
            target_blank: false,
            original_url: "https://site.wjfiles.test/local--files/page/image.png"
                .to_owned(),
            image_url:
                "https://site.wjfiles.test/local--resized-images/page/image.png/thumbnail.jpg"
                    .to_owned(),
        }],
        GalleryOptions {
            size: GallerySize::Thumbnail,
            order: GalleryOrder::NameAsc,
            viewer: true,
        },
        1,
    );

    assert_eq!(
        html,
        concat!(
            r#"<div class="gallery-box" id="gallery-box-1" data-gallery-viewer="true">"#,
            "\n<div class=\"gallery-item thumbnail\">",
            "\n<table>\n<tr>\n<td>",
            r#"<a href="https://site.wjfiles.test/local--files/page/image.png" class="with-lb">"#,
            r#"<img src="https://site.wjfiles.test/local--resized-images/page/image.png/thumbnail.jpg" alt="A &lt;caption&gt;" class="gallery-image-size-thumbnail" />"#,
            "</a></td>\n</tr>\n</table>\n</div>\n</div>",
        ),
    );
    assert!(!html.contains("<script"));
    assert!(!html.contains("data-wikijump"));

    let viewer_disabled = render_gallery_dom(
        &[ResolvedGalleryImage {
            alt: String::new(),
            target_blank: false,
            original_url: "https://site.wjfiles.test/local--files/page/image.png"
                .to_owned(),
            image_url:
                "https://site.wjfiles.test/local--resized-images/page/image.png/thumbnail.jpg"
                    .to_owned(),
        }],
        GalleryOptions {
            size: GallerySize::Thumbnail,
            order: GalleryOrder::NameAsc,
            viewer: false,
        },
        2,
    );
    assert!(viewer_disabled.contains(
        r#"<div class="gallery-box" id="gallery-box-2" data-gallery-viewer="false">"#
    ));
    assert!(viewer_disabled.contains(
        r#"<a href="https://site.wjfiles.test/local--files/page/image.png" class="with-lb">"#
    ));
    assert!(!viewer_disabled.contains("<script"));
    assert!(!viewer_disabled.contains("data-wikijump"));
}

#[test]
fn owned_file_path_encodes_each_identity_as_one_path_segment() {
    assert_eq!(
        owned_file_path("category:page", "資料 1/2.png"),
        "/local--files/category%3Apage/%E8%B3%87%E6%96%99%201%2F2.png",
    );
    assert_eq!(
        owned_resized_file_path_prefix("category:page", "資料 1/2.png"),
        "/local--resized-images/category%3Apage/%E8%B3%87%E6%96%99%201%2F2.png/",
    );
}

#[test]
fn gallery_dom_renders_a_blank_target_anchor_for_starred_images() {
    let html = render_gallery_dom(
        &[ResolvedGalleryImage {
            alt: String::new(),
            target_blank: true,
            original_url: "https://example.com/a.png".to_owned(),
            image_url: "https://example.com/a.png".to_owned(),
        }],
        GalleryOptions {
            size: GallerySize::Thumbnail,
            order: GalleryOrder::NameAsc,
            viewer: true,
        },
        3,
    );

    assert_eq!(
        html,
        concat!(
            r#"<div class="gallery-box" id="gallery-box-3" data-gallery-viewer="true">"#,
            "\n<div class=\"gallery-item thumbnail\">",
            "\n<table>\n<tr>\n<td>",
            r#"<a href="https://example.com/a.png" target="_blank">"#,
            r#"<img src="https://example.com/a.png" alt="" class="gallery-image-size-thumbnail" />"#,
            "</a></td>\n</tr>\n</table>\n</div>\n</div>",
        ),
    );
    assert!(!html.contains("with-lb"));
}

#[test]
fn gallery_original_size_uses_the_original_file_url() {
    assert_eq!(gallery_size(Some("original")), GallerySize::Original);
    assert_eq!(GallerySize::Original.css_value(), "original");
    assert_eq!(gallery_size(Some("thumbnail")), GallerySize::Thumbnail);
    assert_eq!(gallery_size(None), GallerySize::Thumbnail);
    assert_eq!(gallery_size(Some("large")), GallerySize::Thumbnail);
    assert_eq!(gallery_size(Some("")), GallerySize::Thumbnail);
    let file = VisibleGalleryFile {
        name: "photo.png".to_owned(),
        original_url: "https://files.test/local--files/page/photo.png".to_owned(),
        resized_url_prefix: "https://files.test/local--resized-images/page/photo.png/"
            .to_owned(),
        created_at: time::OffsetDateTime::UNIX_EPOCH,
    };
    assert_eq!(
        gallery_file_image_url(&file, GallerySize::Original),
        file.original_url,
    );
    assert_eq!(
        gallery_file_image_url(&file, GallerySize::Small),
        "https://files.test/local--resized-images/page/photo.png/small.jpg",
    );
}

#[test]
fn gallery_local_source_splits_cross_page_references() {
    assert_eq!(
        split_gallery_local_source("other-page/photo.png"),
        Some(("other-page", "photo.png")),
    );
    assert_eq!(
        split_gallery_local_source("/other-page/photo.png"),
        Some(("other-page", "photo.png")),
    );
    assert_eq!(
        split_gallery_local_source("category:page/photo.png"),
        Some(("category:page", "photo.png")),
    );
    assert_eq!(split_gallery_local_source("photo.png"), None);
    assert_eq!(split_gallery_local_source("//example.com/photo.png"), None,);
    assert_eq!(
        split_gallery_local_source("https://example.com/img.png"),
        None,
    );
    assert_eq!(
        split_gallery_local_source("*https://example.com/img.png"),
        None,
    );
}

#[test]
fn gallery_link_href_resolves_urls_pages_and_dangerous_schemes() {
    assert_eq!(
        gallery_link_href("https://example.org/"),
        Some(("https://example.org/".to_owned(), false)),
    );
    assert_eq!(
        gallery_link_href("*https://example.org/"),
        Some(("https://example.org/".to_owned(), true)),
    );
    assert_eq!(
        gallery_link_href("other-page"),
        Some(("/other-page".to_owned(), false)),
    );
    assert_eq!(
        gallery_link_href("/other-page"),
        Some(("/other-page".to_owned(), false)),
    );
    assert_eq!(
        gallery_link_href("//evil.com/x"),
        Some(("#".to_owned(), false)),
    );
    assert_eq!(
        gallery_link_href(r"\evil.com"),
        Some(("#".to_owned(), false)),
    );
    assert_eq!(gallery_link_href(r"foo\bar"), Some(("#".to_owned(), false)),);
    assert_eq!(
        gallery_link_href("javascript:alert(1)"),
        Some(("#".to_owned(), false)),
    );
    // Tab/control-obfuscated schemes must not slip past the check:
    // browsers strip tabs/newlines and leading C0 controls.
    for obfuscated in [
        "jav\tascript://alert(1)",
        "jav\tascript:alert(1)",
        "java\nscript:alert(1)",
        "\u{1}javascript:alert(1)",
        "  javascript:alert(1)",
        "file:///etc/passwd",
        "ftp://example.com/x.png",
    ] {
        assert_eq!(
            gallery_link_href(obfuscated),
            Some(("#".to_owned(), false)),
            "{obfuscated:?}",
        );
    }
    assert_eq!(
        gallery_link_href("HTTPS://example.org/"),
        Some(("https://example.org/".to_owned(), false)),
    );
    assert_eq!(gallery_link_href(""), None);
}

#[test]
fn gallery_external_and_inert_sources_follow_live_classification() {
    assert_eq!(
        external_gallery_url("https://example.com/a.png"),
        Some("https://example.com/a.png".to_owned()),
    );
    assert_eq!(
        external_gallery_url("http://example.com/a.png"),
        Some("http://example.com/a.png".to_owned()),
    );
    assert_eq!(
        external_gallery_url("\"https://example.com/a.png\""),
        Some("https://example.com/a.png".to_owned()),
    );
    assert_eq!(external_gallery_url("https://"), None);
    assert_eq!(external_gallery_url("a.png"), None);
    assert_eq!(
        external_gallery_url(
            "https://example.invalid/local--files/page/gallery%20image.png",
        ),
        None,
    );
    assert_eq!(
        external_gallery_url(
            "https://scp-jp.wdfiles.com/local--files/page/gallery%20image.png",
        ),
        None,
    );
    assert_eq!(
        inert_gallery_url("*https://example.com/a.png"),
        Some(("https://example.com/a.png".to_owned(), true)),
    );
    assert_eq!(
        inert_gallery_url("*https://example.invalid/local--files/page/a.png"),
        None,
    );
    assert_eq!(inert_gallery_url("https://example.com/a.png"), None);
    assert_eq!(inert_gallery_url("flickr:12345"), None);
    assert_eq!(inert_gallery_url("*a.png"), None);
    assert_eq!(starred_gallery_source("*a.png"), ("a.png", true));
    assert_eq!(starred_gallery_source("a.png"), ("a.png", false));
    assert_eq!(starred_gallery_source("\"*a.png\""), ("a.png", true));
}

#[test]
fn current_page_image_names_encode_url_segments_but_restore_alt_text() {
    let names = vec!["photo#1.png".to_owned()];
    assert_eq!(
        encode_current_page_image_names(&names),
        vec!["photo%231.png".to_owned()],
    );
    let mut html = String::from(
        r#"<a href="/local--files/page/photo%231.png"><img src="/local--resized-images/page/photo%231.png/thumbnail.jpg" alt="photo%231.png" class="image"></a>"#,
    );
    restore_current_page_image_alts(&mut html, &names);
    assert!(html.contains(r#"alt="photo#1.png""#), "{html}");
    assert!(!html.contains("photo%231.png\" alt"), "{html}");
    assert!(html.contains("/local--files/page/photo%231.png"), "{html}");
}

const PAGE_ID: i64 = 10;

fn page_info() -> PageInfo<'static> {
    PageInfo {
        page: Cow::Borrowed("sample"),
        category: None,
        site: Cow::Borrowed("sample-site"),
        title: Cow::Borrowed("Sample"),
        alt_title: None,
        score: ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("en"),
    }
}

/// Renders `source` the way the Wikidot pipeline does, with every gallery
/// already replaced by its marker.
fn rendered_with_markers(source: &str) -> (HtmlOutput, Vec<(String, Gallery<'static>)>) {
    let page_info = page_info();
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let tokens = ftml::tokenize(source);
    let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    let mut tree = tree.to_owned();
    let galleries = extract_wikidot_galleries(&mut tree.elements);
    (HtmlRender.render(&tree, &page_info, &settings), galleries)
}

fn gallery(source: &str) -> Gallery<'static> {
    rendered_with_markers(source).1.remove(0).1
}

fn marker(id: &str) -> String {
    format!(r#"<div class="wj-gallery" id="{id}"></div>"#)
}

struct Resolution {
    resolved: bool,
    body: String,
    statements: Vec<String>,
}

impl Resolution {
    /// Every image as `href | src | alt | same-window or blank`.
    fn images(&self) -> Vec<String> {
        Regex::new(
            r#"<a href="([^"]*)" (?:(class="with-lb")|target="_blank")><img src="([^"]*)" alt="([^"]*)""#,
        )
        .unwrap()
        .captures_iter(&self.body)
        .map(|image| {
            let window = image.get(2).map_or("blank", |_| "same");
            format!("{} | {} | {} | {window}", &image[1], &image[3], &image[4])
        })
        .collect()
    }
}

struct Resolver {
    viewer: MockViewer,
    page_id: Option<i64>,
    site_id: Option<i64>,
    trusted: bool,
}

impl Default for Resolver {
    fn default() -> Self {
        Self {
            viewer: MockViewer::default(),
            page_id: Some(PAGE_ID),
            site_id: Some(SITE_ID),
            trusted: false,
        }
    }
}

impl Resolver {
    async fn resolve(
        self,
        database: MockDatabase,
        mut output: HtmlOutput,
        galleries: &[(String, Gallery<'static>)],
    ) -> Result<Resolution> {
        let site = self.viewer.site.clone();
        let (resolved, statements) = self
            .viewer
            .run(database, async |ctx| {
                RenderService::resolve_wikidot_gallery_requirements(
                    ctx,
                    &mut output,
                    galleries,
                    self.site_id,
                    self.page_id,
                    None,
                    Some(&site),
                    self.trusted,
                )
                .await
            })
            .await;
        Ok(Resolution {
            resolved: resolved?,
            body: output.body,
            statements,
        })
    }

    async fn render(self, database: MockDatabase, source: &str) -> Resolution {
        let (output, galleries) = rendered_with_markers(source);
        self.resolve(database, output, &galleries).await.unwrap()
    }
}

fn no_queries() -> MockDatabase {
    MockDatabase::new(DbBackend::Postgres)
}

fn page(page_id: i64, slug: &str) -> page::Model {
    page::Model {
        page_id,
        slug: slug.to_owned(),
        ..sample_page()
    }
}

fn file_row(file_id: i64, name: &str, mime: &str, created_at: i64) -> MockRow {
    file_row_hiding(file_id, name, mime, created_at, &[])
}

fn file_row_hiding(
    file_id: i64,
    name: &str,
    mime: &str,
    created_at: i64,
    hidden: &[&str],
) -> MockRow {
    BTreeMap::from([
        ("file_id", Value::from(file_id)),
        (
            "created_at",
            Value::from(OffsetDateTime::from_unix_timestamp(created_at).unwrap()),
        ),
        ("name", Value::from(name)),
        ("revision_id", Value::from(file_id + 100)),
        ("mime", Value::from(mime)),
        ("size", Value::from(1_i64)),
        ("content_type_label", Value::from("Image")),
        ("content_type_description", Value::from("Image file")),
        (
            "hidden",
            Value::from(
                hidden
                    .iter()
                    .map(|field| (*field).to_owned())
                    .collect::<Vec<String>>(),
            ),
        ),
    ])
    .into_mock_row()
}

/// Answers the lookup of one viewable page and the listing of its files.
fn append_page_files(
    database: MockDatabase,
    page: &page::Model,
    files: Vec<MockRow>,
) -> MockDatabase {
    database
        .append_query_results([[page.clone()]])
        .append_query_results([[wikidot_site("sample-site", None)]])
        .append_query_results([[page.clone()]])
        .append_query_results([[wikidot_site("sample-site", None)]])
        .append_query_results([files])
}

fn missing_page(database: MockDatabase) -> MockDatabase {
    database.append_query_results([Vec::<page::Model>::new()])
}

type Wrap = fn(Element<'static>) -> Element<'static>;

/// One way to put an element inside each element that can hold others.
pub(in crate::services::render::compat) fn element_wrappers() -> [(&'static str, Wrap); 15]
{
    fn list(item: ListItem<'static>) -> Element<'static> {
        Element::List {
            ltype: ListType::Bullet,
            attributes: AttributeMap::new(),
            items: Box::new(vec![item]),
            wikidot_explicit_block: false,
            wikidot_unclosed: false,
            wikidot_marker_head_spawn: false,
        }
    }
    fn list_item(element: Element<'static>) -> ListItem<'static> {
        ListItem::Elements {
            attributes: AttributeMap::new(),
            elements: Box::new(vec![element]),
        }
    }
    fn definition(
        key: Vec<Element<'static>>,
        value: Vec<Element<'static>>,
    ) -> Element<'static> {
        Element::DefinitionList(vec![DefinitionListItem {
            key_string: Cow::Borrowed("key"),
            key_elements: key,
            value_elements: value,
        }])
    }
    fn collapsible(
        elements: Vec<Element<'static>>,
        open: Vec<Element<'static>>,
    ) -> Element<'static> {
        Element::Collapsible(Box::new(CollapsibleElement {
            elements,
            unfolded_tail_start: None,
            wikidot_label_spans: Vec::new(),
            wikidot_bottom_label_spans: None,
            wikidot_block_open_elements: open,
            attributes: AttributeMap::new(),
            start_open: false,
            show_text: None,
            hide_text: None,
            show_top: true,
            show_bottom: false,
        }))
    }
    [
        ("top level", |element| element),
        ("container", |element| {
            let mut attributes = AttributeMap::new();
            attributes.insert("class", Cow::Borrowed("frame"));
            Element::Container(Box::new(Container::new(
                ContainerType::Div,
                vec![Element::Text(Cow::Borrowed("before")), element],
                attributes,
            )))
        }),
        ("anchor", |element| Element::Anchor {
            target: None,
            attributes: AttributeMap::new(),
            elements: Box::new(vec![element]),
        }),
        ("color", |element| {
            Element::Color(Box::new(ColorElement {
                color: Cow::Borrowed("red"),
                background: false,
                elements: vec![element],
                attributes: AttributeMap::new(),
            }))
        }),
        ("include", |element| {
            Element::Include(Box::new(IncludeElement {
                paragraph_safe: false,
                variables: Default::default(),
                location: PageRef::page_only("component:box"),
                elements: vec![element],
            }))
        }),
        ("collapsible body", |element| {
            collapsible(vec![element], Vec::new())
        }),
        ("collapsible opening", |element| {
            collapsible(Vec::new(), vec![element])
        }),
        ("block frame", |element| {
            Element::WikidotBlockFrame(Box::new(WikidotBlockFrameElement {
                attributes: AttributeMap::new(),
                children: vec![element],
                collapsible_link: None,
                omit_close: false,
                outer_close_eof: false,
            }))
        }),
        ("tab", |element| {
            Element::TabView(vec![TabViewItem::Tab(Tab {
                label: Cow::Borrowed("One"),
                elements: vec![element],
                wikidot_label_spans: Vec::new(),
                wikidot_row_cut: None,
            })])
        }),
        ("text between tabs", |element| {
            Element::TabView(vec![TabViewItem::Content(vec![element])])
        }),
        ("table cell", |element| {
            Element::Table(Box::new(Table {
                table_type: Default::default(),
                attributes: AttributeMap::new(),
                rows: vec![TableRow {
                    attributes: AttributeMap::new(),
                    cells: vec![TableCell {
                        header: false,
                        column_span: std::num::NonZeroU32::MIN,
                        align: None,
                        attributes: AttributeMap::new(),
                        elements: vec![element],
                    }],
                }],
            }))
        }),
        ("list item", |element| list(list_item(element))),
        ("nested list", |element| {
            list(ListItem::SubList {
                element: Box::new(list(list_item(element))),
            })
        }),
        ("definition term", |element| {
            definition(vec![element], Vec::new())
        }),
        ("definition text", |element| {
            definition(Vec::new(), vec![element])
        }),
    ]
}

#[test]
fn a_gallery_inside_any_element_that_holds_others_becomes_a_marker() {
    let source = gallery("[[gallery size=\"small\"]]");

    for (place, wrap) in element_wrappers() {
        let mut elements = vec![
            Element::HorizontalRule,
            wrap(Element::Gallery(Box::new(source.clone()))),
            wrap(Element::Gallery(Box::new(source.clone()))),
        ];
        let extracted = extract_wikidot_galleries(&mut elements);

        let [(first, first_gallery), (second, second_gallery)] = extracted.as_slice()
        else {
            unreachable!("{place}: {extracted:?}")
        };
        assert_ne!(first, second, "{place}");
        assert_eq!([first_gallery, second_gallery], [&source; 2], "{place}");
        assert_eq!(
            elements,
            [
                Element::HorizontalRule,
                wrap(wikidot_gallery_marker_element(first.clone())),
                wrap(wikidot_gallery_marker_element(second.clone())),
            ],
            "{place}",
        );
    }
}

#[test]
fn a_gallery_marker_renders_as_the_placeholder_the_resolver_searches_for() {
    let (output, galleries) = rendered_with_markers("[[gallery]]");
    let (id, _) = &galleries[0];
    let suffix = id.strip_prefix("wj-gallery-").unwrap();
    assert_eq!(suffix.len(), 32, "{id}");
    assert_eq!(output.body, marker(id));
}

#[tokio::test]
async fn current_page_image_names_list_only_visible_images() {
    let sample = page(PAGE_ID, "sample");
    let load = async |database, permissions| {
        MockViewer {
            permissions,
            ..Default::default()
        }
        .run(database, async |ctx| {
            load_current_page_image_names(ctx, SITE_ID, "sample-site", PAGE_ID, None)
                .await
                .unwrap()
        })
        .await
    };
    let may_view = || MockViewer::default().permissions;

    let (names, statements) = load(
        append_page_files(
            no_queries(),
            &sample,
            vec![
                file_row(1, "A.JPG", "IMAGE/JPEG", 0),
                file_row(2, "notes.txt", "text/plain", 0),
                file_row(3, "photo.png", "image/png", 0),
            ],
        ),
        may_view(),
    )
    .await;
    assert_eq!(
        names,
        Some(vec!["A.JPG".to_owned(), "photo.png".to_owned()]),
    );
    let listing = statements.last().unwrap();
    assert!(listing.contains("f.page_id = 10"), "{listing}");
    assert!(listing.ends_with("LIMIT 501"), "{listing}");

    let (names, statements) = load(missing_page(no_queries()), may_view()).await;
    assert_eq!(names, None);
    assert_eq!(statements.len(), 1, "{statements:#?}");

    let (names, statements) = load(
        no_queries().append_query_results([[sample.clone()]]),
        Vec::new(),
    )
    .await;
    assert_eq!(names, None, "a page the viewer cannot read");
    assert_eq!(statements.len(), 1, "{statements:#?}");

    let (names, _) = load(
        append_page_files(
            no_queries(),
            &sample,
            vec![file_row_hiding(1, "a.png", "image/png", 0, &["name"])],
        ),
        may_view(),
    )
    .await;
    assert_eq!(names, None, "a page whose file list is partly hidden");
}

#[tokio::test]
async fn a_failed_page_lookup_surfaces_from_the_image_names() {
    let (error, _) = MockViewer::default()
        .run(
            no_queries().append_query_errors([DbErr::Custom("offline".to_owned())]),
            async |ctx| {
                load_current_page_image_names(ctx, SITE_ID, "sample-site", PAGE_ID, None)
                    .await
                    .unwrap_err()
            },
        )
        .await;
    assert!(error.to_string().contains("failed to get page"), "{error}");
}

#[tokio::test]
async fn a_page_gallery_lists_its_images_in_the_requested_order_and_size() {
    let files = || {
        vec![
            file_row(1, "a.png", "image/png", 300),
            file_row(2, "b.png", "image/png", 100),
            file_row(3, "c.png", "image/png", 300),
        ]
    };
    for (arguments, order, size) in [
        ("", ["a", "b", "c"], "thumbnail.jpg"),
        (r#" order="name""#, ["a", "b", "c"], "thumbnail.jpg"),
        (
            r#" order="name desc" size="square""#,
            ["c", "b", "a"],
            "square.jpg",
        ),
        (
            r#" order="nameDesc" size="small""#,
            ["c", "b", "a"],
            "small.jpg",
        ),
        (
            r#" order="created_at" size="medium""#,
            ["b", "a", "c"],
            "medium.jpg",
        ),
        (
            r#" order="created_at desc" size="huge""#,
            ["c", "a", "b"],
            "thumbnail.jpg",
        ),
    ] {
        let rendered = Resolver::default()
            .render(
                append_page_files(no_queries(), &page(PAGE_ID, "sample"), files()),
                &format!("before [[gallery{arguments}]]\n\n[[gallery{arguments}]]"),
            )
            .await;
        assert!(rendered.resolved, "{arguments}");
        let host = "https://sample-site.wjfiles.com";
        let expected = order.map(|name| {
            format!(
                "{host}/local--files/sample/{name}.png | {host}/local--resized-images/sample/{name}.png/{size} |  | same"
            )
        });
        assert_eq!(rendered.images(), expected, "{arguments}");
    }
}

#[tokio::test]
async fn galleries_of_one_page_share_its_file_listing_and_are_numbered_in_order() {
    let rendered = Resolver::default()
        .render(
            append_page_files(
                no_queries(),
                &page(PAGE_ID, "sample"),
                vec![file_row(1, "a.png", "image/png", 0)],
            ),
            "[[gallery size=\"original\"]]\n\nbetween\n\n[[gallery viewer=\"no\"]]",
        )
        .await;
    assert!(rendered.resolved);
    assert_eq!(rendered.statements.len(), 5, "{:#?}", rendered.statements);
    let first = rendered
        .body
        .find(r#"id="gallery-box-1" data-gallery-viewer="true">"#)
        .unwrap();
    let between = rendered.body.find("between").unwrap();
    let second = rendered
        .body
        .find(r#"id="gallery-box-2" data-gallery-viewer="false">"#)
        .unwrap();
    assert!(first < between && between < second, "{}", rendered.body);
    let host = "https://sample-site.wjfiles.com";
    assert_eq!(
        rendered.images(),
        [
            format!(
                "{host}/local--files/sample/a.png | {host}/local--files/sample/a.png |  | same"
            ),
            format!(
                "{host}/local--files/sample/a.png | {host}/local--resized-images/sample/a.png/thumbnail.jpg |  | same"
            ),
        ],
    );
}

#[tokio::test]
async fn a_page_gallery_without_images_explains_why() {
    let sample = page(PAGE_ID, "sample");
    let no_page = Resolver {
        page_id: None,
        ..Default::default()
    };
    let other_site = Resolver {
        site_id: Some(SITE_ID + 1),
        ..Default::default()
    };
    let no_site = Resolver {
        site_id: None,
        ..Default::default()
    };
    for (case, resolver, database, source, error) in [
        (
            "no image attached",
            Resolver::default(),
            append_page_files(
                no_queries(),
                &sample,
                vec![file_row(1, "a.txt", "text/plain", 0)],
            ),
            "[[gallery]]",
            WIKIDOT_GALLERY_EMPTY_ERROR,
        ),
        (
            "the page is gone",
            Resolver::default(),
            missing_page(no_queries()),
            "[[gallery]]",
            WIKIDOT_GALLERY_SELECTION_ERROR,
        ),
        (
            "a preview of a page that does not exist yet",
            no_page,
            no_queries(),
            "[[gallery]]",
            WIKIDOT_GALLERY_SELECTION_ERROR,
        ),
        (
            "the render belongs to another site",
            other_site,
            no_queries(),
            "[[gallery]]",
            WIKIDOT_GALLERY_SELECTION_ERROR,
        ),
        (
            "the render has no site",
            no_site,
            no_queries(),
            "[[gallery]]",
            WIKIDOT_GALLERY_SELECTION_ERROR,
        ),
        (
            "an unknown order",
            Resolver::default(),
            no_queries(),
            r#"[[gallery order="random"]]"#,
            WIKIDOT_GALLERY_SELECTION_ERROR,
        ),
        (
            "an unknown viewer setting",
            Resolver::default(),
            no_queries(),
            r#"[[gallery viewer="maybe"]]"#,
            WIKIDOT_GALLERY_SELECTION_ERROR,
        ),
    ] {
        let rendered = resolver.render(database, source).await;
        assert!(rendered.resolved, "{case}");
        assert_eq!(rendered.body, error, "{case}");
    }
}

#[test]
fn gallery_options_accept_every_wikidot_spelling() {
    let options = |arguments: &str| {
        gallery_options(gallery(&format!("[[gallery {arguments}]]")).arguments())
    };
    for (spelling, order) in [
        ("name", GalleryOrder::NameAsc),
        ("name desc", GalleryOrder::NameDesc),
        ("nameDesc", GalleryOrder::NameDesc),
        ("name desc desc", GalleryOrder::NameDesc),
        ("created_at", GalleryOrder::CreatedAtAsc),
        ("dateAdded", GalleryOrder::CreatedAtAsc),
        ("created_at desc", GalleryOrder::CreatedAtDesc),
        ("created_at desc desc", GalleryOrder::CreatedAtDesc),
        ("dateAddedDesc", GalleryOrder::CreatedAtDesc),
    ] {
        assert_eq!(
            options(&format!(r#"order="{spelling}""#)),
            Some(GalleryOptions {
                size: GallerySize::Thumbnail,
                order,
                viewer: true,
            }),
            "{spelling}",
        );
    }
    for (spelling, viewer) in [
        ("yes", true),
        ("true", true),
        ("no", false),
        ("false", false),
    ] {
        assert_eq!(
            options(&format!(r#"viewer="{spelling}""#)).map(|options| options.viewer),
            Some(viewer),
            "{spelling}",
        );
    }
    assert_eq!(options(r#"order="Name""#), None);
    assert_eq!(options(r#"viewer="1""#), None);
    assert_eq!(
        options(r#"size="small" size="medium""#).map(|options| options.size),
        Some(GallerySize::Medium),
        "the last of two equal arguments wins",
    );
}

#[tokio::test]
async fn an_explicit_gallery_resolves_each_kind_of_source() {
    let host = "https://sample-site.wjfiles.com";
    let database = append_page_files(
        no_queries(),
        &page(PAGE_ID, "sample"),
        vec![
            file_row(1, "a.png", "image/png", 0),
            file_row(2, "x y.png", "image/png", 0),
        ],
    );
    let database = append_page_files(
        database,
        &page(11, "other"),
        vec![file_row(3, "o.png", "image/png", 0)],
    );
    let database = append_page_files(
        database,
        &page(12, "box:part"),
        vec![file_row(4, "p.png", "image/png", 0)],
    );
    let rendered = Resolver::default()
        .render(
            missing_page(database),
            &[
                r#"[[gallery size="small"]]"#,
                r#": a.png alt="A cat" link="https://example.org/""#,
                r#": *a.png link="other""#,
                r#": "x y.png" link="*other""#,
                ": missing.png",
                ": other/o.png",
                ": *other/o.png",
                ": box:part/p.png link=\"/start\"",
                ": other/missing.png",
                ": https://example.com/remote.png alt=\"Remote\"",
                ": *https://example.com/remote.png",
                ": *https://sample-site.wikidot.com/local--files/other/o.png",
                ": https://other-site.wikidot.com/local--files/other/o.png",
                ": https://sample-site.wikidot.com/local--files/sample/x%20y.png",
                ": https://sample-site.wikidot.com/local--files/other/gone.png",
                ": https://sample-site.wikidot.com/local--files/nowhere/o.png",
                ": https://sample-site.wikidot.com/local--files/nowhere/p.png",
                ": flickr:12345",
                "[[/gallery]]",
            ]
            .join("\n"),
        )
        .await;

    assert!(rendered.resolved);
    let owned = |page: &str, name: &str| format!("{host}/local--files/{page}/{name}");
    let small = |page: &str, name: &str| {
        format!("{host}/local--resized-images/{page}/{name}/small.jpg")
    };
    let row = |href: &str, src: &str, alt: &str, window: &str| {
        format!("{href} | {src} | {alt} | {window}")
    };
    let remote = "https://example.com/remote.png";
    assert_eq!(
        rendered.images(),
        [
            row(
                "https://example.org/",
                &small("sample", "a.png"),
                "A cat",
                "same"
            ),
            row("/other", &small("sample", "a.png"), "", "blank"),
            row("/other", &small("sample", "x%20y.png"), "", "blank"),
            row(
                &owned("other", "o.png"),
                &small("other", "o.png"),
                "",
                "same"
            ),
            row(
                &owned("other", "o.png"),
                &small("other", "o.png"),
                "",
                "blank"
            ),
            row("/start", &small("box%3Apart", "p.png"), "", "same"),
            row(remote, remote, "Remote", "same"),
            row(remote, remote, "", "blank"),
            row(
                &owned("sample", "x%20y.png"),
                &owned("sample", "x%20y.png"),
                "",
                "same"
            ),
        ],
    );
    assert_eq!(rendered.statements.len(), 16, "{:#?}", rendered.statements);
}

#[tokio::test]
async fn a_starred_address_without_slashes_is_still_an_address() {
    let rendered = Resolver {
        page_id: None,
        ..Default::default()
    }
    .render(
        missing_page(no_queries()),
        &[
            "[[gallery]]",
            r#": *https:example.com/a.png alt="A""#,
            ": https:example.com/b.png",
            ": *javascript:alert(1)",
            "[[/gallery]]",
        ]
        .join("\n"),
    )
    .await;
    assert_eq!(
        rendered.images(),
        ["https:example.com/a.png | https:example.com/a.png | A | blank"],
    );
}

#[tokio::test]
async fn a_viewer_sees_no_file_of_a_page_they_cannot_read() {
    let sample = page(PAGE_ID, "sample");
    let rendered = Resolver {
        viewer: MockViewer {
            permissions: Vec::new(),
            ..Default::default()
        },
        ..Default::default()
    }
    .render(
        no_queries()
            .append_query_results([[sample.clone()]])
            .append_query_results([[sample]]),
        &[
            "[[gallery]]",
            ": a.png",
            ": sample/a.png",
            ": https://sample-site.wikidot.com/local--files/sample/a.png",
            "[[/gallery]]",
        ]
        .join("\n"),
    )
    .await;
    assert!(rendered.resolved);
    assert_eq!(rendered.body, WIKIDOT_GALLERY_SELECTION_ERROR);
    assert_eq!(rendered.statements.len(), 2, "{:#?}", rendered.statements);
}

#[tokio::test]
async fn a_new_page_preview_finds_other_pages_files_but_none_of_its_own() {
    let rendered = Resolver {
        page_id: None,
        ..Default::default()
    }
    .render(
        append_page_files(
            no_queries(),
            &page(11, "other"),
            vec![file_row(3, "o.png", "image/png", 0)],
        ),
        "[[gallery]]\n: a.png\n: other/o.png\n[[/gallery]]",
    )
    .await;
    let host = "https://sample-site.wjfiles.com";
    assert_eq!(
        rendered.images(),
        [format!(
            "{host}/local--files/other/o.png | {host}/local--resized-images/other/o.png/thumbnail.jpg |  | same"
        )],
    );
}

#[tokio::test]
async fn an_explicit_gallery_holds_at_most_five_hundred_entries() {
    let source = |entries: usize| {
        format!(
            "[[gallery]]\n{}[[/gallery]]",
            ": https://example.com/a.png\n".repeat(entries),
        )
    };
    let full = Resolver::default().render(no_queries(), &source(500)).await;
    assert_eq!(full.images().len(), 500);
    let over = Resolver::default().render(no_queries(), &source(501)).await;
    assert_eq!(over.body, WIKIDOT_GALLERY_SELECTION_ERROR);
}

#[tokio::test]
async fn public_renders_resolve_fewer_galleries_than_corpus_renders() {
    let source = "[[gallery order=\"random\"]]\n\n".repeat(33);
    let public = Resolver::default().render(no_queries(), &source).await;
    assert!(!public.resolved);
    assert_eq!(public.body.matches("wj-gallery\"").count(), 33);

    let corpus = Resolver {
        trusted: true,
        ..Default::default()
    }
    .render(no_queries(), &source)
    .await;
    assert!(corpus.resolved);
    assert_eq!(
        corpus.body.matches(WIKIDOT_GALLERY_SELECTION_ERROR).count(),
        33,
    );
}

/// FTML's own gallery requirement, which it emits when no gallery was extracted.
fn typed_gallery_output() -> (HtmlOutput, String) {
    let page_info = page_info();
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let tokens = ftml::tokenize("[[social reddit]]\n\n[[gallery order=\"random\"]]");
    let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    let output = HtmlRender.render(&tree, &page_info, &settings);
    let id = output
        .resource_requirements
        .iter()
        .find_map(|requirement| requirement.gallery_requirement())
        .unwrap()
        .id()
        .to_owned();
    (output, id)
}

#[tokio::test]
async fn a_gallery_requirement_of_ftml_is_resolved_beside_other_requirements() {
    let (output, id) = typed_gallery_output();
    assert_eq!(output.resource_requirements.len(), 2);
    let expected = output
        .body
        .replace(&marker(&id), WIKIDOT_GALLERY_SELECTION_ERROR);
    let resolution = Resolver::default()
        .resolve(no_queries(), output, &[])
        .await
        .unwrap();
    assert!(resolution.resolved);
    assert_eq!(resolution.body, expected);
    assert!(resolution.body.contains("wj-social"), "{expected}");
}

#[tokio::test]
async fn ambiguous_gallery_markers_leave_the_body_unresolved() {
    let (typed, typed_id) = typed_gallery_output();
    let extracted = |id: &str| (id.to_owned(), gallery("[[gallery]]"));
    let with_body = |body: String| HtmlOutput {
        body,
        ..typed.clone()
    };
    let plain = |body: String| HtmlOutput {
        resource_requirements: Vec::new(),
        ..with_body(body)
    };
    let repeated = HtmlOutput {
        resource_requirements: [
            typed.resource_requirements.clone(),
            typed.resource_requirements.clone(),
        ]
        .concat(),
        ..typed.clone()
    };
    let twice = |id: &str| marker(id).repeat(2);

    for (case, output, galleries) in [
        ("one requirement listed twice", repeated, Vec::new()),
        (
            "a requirement without its marker",
            with_body("<p>text</p>".to_owned()),
            Vec::new(),
        ),
        (
            "a requirement with two markers",
            with_body(twice(&typed_id)),
            Vec::new(),
        ),
        (
            "an extracted gallery that repeats a requirement",
            typed.clone(),
            vec![extracted(&typed_id)],
        ),
        (
            "an extracted gallery with two markers",
            plain(twice("one")),
            vec![extracted("one")],
        ),
        (
            "a marker nothing accounts for",
            plain(marker("stray")),
            Vec::new(),
        ),
    ] {
        let body = output.body.clone();
        let resolution = Resolver::default()
            .resolve(no_queries(), output, &galleries)
            .await
            .unwrap();
        assert!(!resolution.resolved, "{case}");
        assert_eq!(resolution.body, body, "{case}");
    }

    let suppressed = Resolver::default()
        .resolve(
            no_queries(),
            plain("<p>text</p>".to_owned()),
            &[extracted("one")],
        )
        .await
        .unwrap();
    assert!(
        suppressed.resolved,
        "a gallery whose marker was not rendered"
    );
    assert_eq!(suppressed.body, "<p>text</p>");
}

#[tokio::test]
async fn only_plain_addresses_of_the_sites_own_files_are_owned() {
    let ((), _) = MockViewer::default()
        .run(no_queries(), async |ctx| {
            let site = wikidot_site("sample-site", None);
            let owned = |source: &str| owned_gallery_url(source, &site, ctx);
            let file = |page: &str, name: &str| Some((page.to_owned(), name.to_owned()));
            let base = "https://sample-site.wikidot.com/local--files";
            assert_eq!(owned(&format!("{base}/a/b.png")), file("a", "b.png"));
            assert_eq!(
                owned(&format!("\"{base}/box:part/b%20c.png\"")),
                file("box:part", "b%20c.png"),
            );
            assert_eq!(
                owned("https://sample-site.wjfiles.com/local--files/a_~.x/b.png"),
                file("a_~.x", "b.png"),
            );
            for foreign in [
                "a/b.png".to_owned(),
                "http://sample-site.wikidot.com/local--files/a/b.png".to_owned(),
                "https://user@sample-site.wikidot.com/local--files/a/b.png".to_owned(),
                "https://:key@sample-site.wikidot.com/local--files/a/b.png".to_owned(),
                "https://sample-site.wikidot.com:8443/local--files/a/b.png".to_owned(),
                format!("{base}/a/b.png?x=1"),
                format!("{base}/a/b.png#x"),
                "https://other-site.wikidot.com/local--files/a/b.png".to_owned(),
                "https://example.com/local--files/a/b.png".to_owned(),
                "https://sample-site.wikidot.com/a/b.png".to_owned(),
                format!("{base}/a"),
                format!("{base}//b.png"),
                format!("{base}/a/"),
                format!("{base}/a/b/c.png"),
                format!("{base}/a%2Fb/c.png"),
                format!("{base}/a+b/c.png"),
            ] {
                assert_eq!(owned(&foreign), None, "{foreign}");
            }
        })
        .await;
}

#[test]
fn gallery_tokens_lose_only_a_matching_pair_of_quotes() {
    for (token, expected) in [
        ("'a.png'", "a.png"),
        ("\"a.png\"", "a.png"),
        ("'a.png\"", "'a.png\""),
        ("\"", "\""),
        ("''", ""),
        ("", ""),
        ("a.png", "a.png"),
    ] {
        assert_eq!(unquote_gallery_token(token), expected, "{token}");
    }
}

#[test]
fn files_with_equal_dates_keep_a_stable_order_by_name() {
    let file = |name: &str, created_at| VisibleGalleryFile {
        name: name.to_owned(),
        original_url: String::new(),
        resized_url_prefix: String::new(),
        created_at: OffsetDateTime::from_unix_timestamp(created_at).unwrap(),
    };
    for (order, expected) in [
        (GalleryOrder::NameAsc, "a1 a2 b0"),
        (GalleryOrder::NameDesc, "b0 a2 a1"),
        (GalleryOrder::CreatedAtAsc, "b0 a1 a2"),
        (GalleryOrder::CreatedAtDesc, "a2 a1 b0"),
    ] {
        let mut files = [file("a2", 5), file("b0", 1), file("a1", 5)];
        sort_gallery_files(&mut files, order);
        assert_eq!(files.map(|file| file.name).join(" "), expected, "{order:?}");
    }
    assert_eq!(reverse_ordering(Ordering::Equal), Ordering::Equal);
}

#[test]
fn extract_wikidot_galleries_replaces_boxed_gallery_nodes_with_markers() {
    let page_info = ftml::data::PageInfo::dummy();
    let settings = ftml::settings::WikitextSettings::from_mode(
        ftml::settings::WikitextMode::Page,
        ftml::layout::Layout::Wikidot,
    );
    let (mut tree, _) =
        ftml::parse_owned(ftml::tokenize("[[gallery]]"), &page_info, &settings).into();
    let extracted = extract_wikidot_galleries(&mut tree.elements);
    assert_eq!(extracted.len(), 1);
    let (id, _) = &extracted[0];
    assert!(matches!(
        &tree.elements[0],
        Element::Container(marker)
            if marker.ctype() == ContainerType::Div
                && marker.attributes().get().get("class").map(Cow::as_ref)
                    == Some(WIKIDOT_GALLERY_MARKER)
                && marker.attributes().get().get("id").map(Cow::as_ref)
                    == Some(id.as_str())
    ));
}

#[test]
fn an_encoded_image_name_reads_as_written_in_its_alternative_text() {
    let names = ["plain.png", "a b&c.png"].map(str::to_owned);
    let encoded = encode_current_page_image_names(&names);
    assert_eq!(encoded, ["plain.png", "a%20b%26c.png"]);
    let mut html = encoded
        .iter()
        .map(|name| format!("<img src=\"/{name}\" alt=\"{name}\" />"))
        .collect::<String>();
    restore_current_page_image_alts(&mut html, &names);
    assert_eq!(
        html,
        concat!(
            r#"<img src="/plain.png" alt="plain.png" />"#,
            r#"<img src="/a%20b%26c.png" alt="a b&amp;c.png" />"#,
        )
    );
}
