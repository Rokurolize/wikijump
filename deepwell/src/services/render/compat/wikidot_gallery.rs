/*
 * services/render/compat/wikidot_gallery.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use ftml::render::html::HtmlOutput;
use ftml::tree::{
    AttributeMap, Container, ContainerType, Element, Gallery, GalleryArgument,
    GalleryEntry, GalleryEntrySource, GallerySelection,
};
use reqwest::Url;
use uuid::Uuid;

use super::super::AuthorizedPageSelector;
use super::super::percent_encoding::percent_encode_path_segment;
use super::super::service::{RenderService, escape_list_pages_html_attr};
use super::super::wikidot_hosts::local_file_host_site_slug;
use crate::error::Result;
use crate::models::page::Model as PageModel;
use crate::models::site::Model as SiteModel;
use crate::services::{DomainService, FileService, PageService, ServiceContext};
use crate::types::Reference;

const WIKIDOT_GALLERY_MARKER: &str = "wj-gallery";
const WIKIDOT_GALLERY_SELECTION_ERROR: &str =
    r#"<div class="error-block">Error selecting page.</div>"#;
const WIKIDOT_GALLERY_EMPTY_ERROR: &str = r#"<div class="error-block">Sorry, we couldn't find any images attached to this page.</div>"#;
const MAX_GALLERY_FILES: u64 = 500;
const MAX_GALLERY_ENTRIES: usize = 500;
const LOCAL_FILES_PATH_PREFIX: &str = "/local--files/";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GallerySize {
    Square,
    Thumbnail,
    Small,
    Medium,
    Original,
}

impl GallerySize {
    fn css_value(self) -> &'static str {
        match self {
            Self::Square => "square",
            Self::Thumbnail => "thumbnail",
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Original => "original",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GalleryOrder {
    NameAsc,
    NameDesc,
    CreatedAtAsc,
    CreatedAtDesc,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct GalleryOptions {
    size: GallerySize,
    order: GalleryOrder,
    viewer: bool,
}

#[derive(Clone, Debug)]
struct VisibleGalleryFile {
    name: String,
    original_url: String,
    resized_url_prefix: String,
    created_at: time::OffsetDateTime,
}

#[derive(Clone, Debug)]
struct VisiblePageFiles {
    files: Vec<VisibleGalleryFile>,
}

#[derive(Clone, Debug)]
struct ResolvedGalleryImage {
    alt: String,
    target_blank: bool,
    original_url: String,
    image_url: String,
}

enum GalleryResolution {
    SelectionError,
    Empty,
    Images(Vec<ResolvedGalleryImage>),
}

struct VisibleFileLoader<'a, 'ctx> {
    ctx: &'a ServiceContext<'ctx>,
    site_id: i64,
    files_authority: String,
    authorized: AuthorizedPageSelector<'a, 'ctx>,
    page_ids_by_slug: HashMap<String, Option<i64>>,
    files_by_page_id: HashMap<i64, Option<VisiblePageFiles>>,
}

impl<'a, 'ctx> VisibleFileLoader<'a, 'ctx> {
    fn new(
        ctx: &'a ServiceContext<'ctx>,
        site_id: i64,
        site_slug: &str,
        viewer_user_id: Option<i64>,
    ) -> Self {
        Self {
            ctx,
            site_id,
            files_authority: DomainService::get_files_authority(ctx.config(), site_slug),
            authorized: AuthorizedPageSelector::new(ctx, viewer_user_id),
            page_ids_by_slug: HashMap::new(),
            files_by_page_id: HashMap::new(),
        }
    }

    async fn by_slug(&mut self, slug: &str) -> Result<Option<VisiblePageFiles>> {
        let page_id = match self.page_ids_by_slug.get(slug) {
            Some(page_id) => *page_id,
            None => {
                let page = PageService::get_optional(
                    self.ctx,
                    self.site_id,
                    Reference::Slug(slug.into()),
                )
                .await?;
                let page_id = page.as_ref().map(|page| page.page_id);
                self.page_ids_by_slug.insert(slug.to_owned(), page_id);
                if let Some(page) = page {
                    return self.load_page(page).await;
                }
                return Ok(None);
            }
        };
        match page_id {
            Some(page_id) => self.by_id(page_id).await,
            None => Ok(None),
        }
    }

    async fn by_id(&mut self, page_id: i64) -> Result<Option<VisiblePageFiles>> {
        if let Some(files) = self.files_by_page_id.get(&page_id) {
            return Ok(files.clone());
        }
        let Some(page) =
            PageService::get_optional(self.ctx, self.site_id, Reference::Id(page_id))
                .await?
        else {
            self.files_by_page_id.insert(page_id, None);
            return Ok(None);
        };
        self.load_page(page).await
    }

    async fn load_page(&mut self, page: PageModel) -> Result<Option<VisiblePageFiles>> {
        if let Some(files) = self.files_by_page_id.get(&page.page_id) {
            return Ok(files.clone());
        }
        if !self.authorized.check_page_viewability(&page).await? {
            self.files_by_page_id.insert(page.page_id, None);
            return Ok(None);
        }

        let Some(rows) = FileService::get_visible_rows(
            self.ctx,
            self.site_id,
            page.page_id,
            MAX_GALLERY_FILES,
        )
        .await?
        else {
            self.files_by_page_id.insert(page.page_id, None);
            return Ok(None);
        };
        let mut visible = Vec::with_capacity(rows.len());
        for row in rows {
            if !row.mime.to_ascii_lowercase().starts_with("image/") {
                continue;
            }
            visible.push(VisibleGalleryFile {
                name: row.name.clone(),
                original_url: format!(
                    "https://{}{}",
                    self.files_authority,
                    owned_file_path(&page.slug, &row.name),
                ),
                resized_url_prefix: format!(
                    "https://{}{}",
                    self.files_authority,
                    owned_resized_file_path_prefix(&page.slug, &row.name),
                ),
                created_at: row.created_at,
            });
        }
        let files = VisiblePageFiles { files: visible };
        self.files_by_page_id
            .insert(page.page_id, Some(files.clone()));
        self.page_ids_by_slug.insert(page.slug, Some(page.page_id));
        Ok(Some(files))
    }
}

fn wikidot_gallery_marker_element(id: String) -> Element<'static> {
    let mut attributes = AttributeMap::new();
    attributes.insert("class", Cow::Borrowed(WIKIDOT_GALLERY_MARKER));
    attributes.insert("id", Cow::Owned(id));
    Element::Container(Box::new(Container::new(
        ContainerType::Div,
        Vec::new(),
        attributes,
    )))
}

/// Replaces `[[gallery]]` nodes with unforgeable `wj-gallery` marker divs in
/// Wikidot layout so they flow through Deepwell's ACL-checked,
/// option-validated `resolve_wikidot_gallery_requirements` resolver instead of
/// FTML's stateless direct gallery renderer. This includes current-page
/// galleries so supplying `current_page_images()` for `[[image :first]]` does
/// not move gallery ownership into FTML.
pub(in crate::services::render) fn extract_wikidot_galleries(
    elements: &mut [Element<'static>],
) -> Vec<(String, Gallery<'static>)> {
    let mut extracted = Vec::new();
    extract_wikidot_galleries_into(elements, &mut extracted);
    extracted
}

fn extract_wikidot_galleries_into(
    elements: &mut [Element<'static>],
    extracted: &mut Vec<(String, Gallery<'static>)>,
) {
    for element in elements {
        match element {
            Element::Gallery(gallery) => {
                let id = format!("wj-gallery-{}", Uuid::new_v4().simple());
                let owned_gallery = gallery.as_ref().clone();
                *element = wikidot_gallery_marker_element(id.clone());
                extracted.push((id, owned_gallery));
            }
            Element::Container(container) => {
                let ctype = container.ctype();
                let attributes = container.attributes().clone();
                let mut children: Vec<Element<'static>> = std::mem::replace(
                    container.as_mut(),
                    Container::new(ctype, Vec::new(), AttributeMap::new()),
                )
                .into();
                extract_wikidot_galleries_into(&mut children, extracted);
                *container.as_mut() = Container::new(ctype, children, attributes);
            }
            Element::Anchor { elements, .. } => {
                extract_wikidot_galleries_into(elements, extracted);
            }
            Element::Color(color) => {
                extract_wikidot_galleries_into(&mut color.elements, extracted);
            }
            Element::Include(include) => {
                extract_wikidot_galleries_into(&mut include.elements, extracted);
            }
            Element::Collapsible(collapsible) => {
                extract_wikidot_galleries_into(&mut collapsible.elements, extracted);
                extract_wikidot_galleries_into(
                    &mut collapsible.wikidot_block_open_elements,
                    extracted,
                );
            }
            Element::WikidotBlockFrame(frame) => {
                extract_wikidot_galleries_into(&mut frame.children, extracted);
            }
            Element::TabView(tabs) => {
                for tab in tabs {
                    extract_wikidot_galleries_into(tab.elements_mut(), extracted);
                }
            }
            Element::Table(table) => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        extract_wikidot_galleries_into(&mut cell.elements, extracted);
                    }
                }
            }
            Element::List { items, .. } => {
                for item in items.iter_mut() {
                    match item {
                        ftml::tree::ListItem::Elements { elements, .. } => {
                            extract_wikidot_galleries_into(elements, extracted);
                        }
                        ftml::tree::ListItem::SubList { element } => {
                            extract_wikidot_galleries_into(
                                std::slice::from_mut(element.as_mut()),
                                extracted,
                            );
                        }
                    }
                }
            }
            Element::DefinitionList(items) => {
                for item in items {
                    extract_wikidot_galleries_into(&mut item.key_elements, extracted);
                    extract_wikidot_galleries_into(&mut item.value_elements, extracted);
                }
            }
            _ => {}
        }
    }
}

pub(in crate::services::render) async fn load_current_page_image_names(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    site_slug: &str,
    page_id: i64,
    viewer_user_id: Option<i64>,
) -> Result<Option<Vec<String>>> {
    let mut loader = VisibleFileLoader::new(ctx, site_id, site_slug, viewer_user_id);
    Ok(loader
        .by_id(page_id)
        .await?
        .map(|page_files| page_files.files.into_iter().map(|file| file.name).collect()))
}

pub(in crate::services::render) fn encode_current_page_image_names(
    image_names: &[String],
) -> Vec<String> {
    image_names
        .iter()
        .map(|name| percent_encode_path_segment(name))
        .collect()
}

pub(in crate::services::render) fn restore_current_page_image_alts(
    html: &mut String,
    image_names: &[String],
) {
    for name in image_names {
        let encoded = percent_encode_path_segment(name);
        if encoded == *name {
            continue;
        }
        let encoded = escape_list_pages_html_attr(&encoded);
        let raw = escape_list_pages_html_attr(name);
        *html = html.replace(&format!("alt=\"{encoded}\""), &format!("alt=\"{raw}\""));
    }
}

impl RenderService {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::services::render) async fn resolve_wikidot_gallery_requirements(
        ctx: &ServiceContext<'_>,
        html_output: &mut HtmlOutput,
        extracted_galleries: &[(String, Gallery<'static>)],
        current_site_id: Option<i64>,
        current_page_id: Option<i64>,
        viewer_user_id: Option<i64>,
        current_site: Option<&SiteModel>,
        trusted_corpus_render: bool,
    ) -> Result<bool> {
        let mut requirement_ids = HashSet::new();
        let mut requirements = Vec::new();
        for requirement in &html_output.resource_requirements {
            let Some(requirement) = requirement.gallery_requirement() else {
                continue;
            };
            if !requirement_ids.insert(requirement.id().to_owned()) {
                return Ok(false);
            }
            let marker = format!(
                r#"<div class="{WIKIDOT_GALLERY_MARKER}" id="{}"></div>"#,
                requirement.id(),
            );
            let mut matches = html_output.body.match_indices(&marker);
            let Some((position, _)) = matches.next() else {
                return Ok(false);
            };
            if matches.next().is_some() {
                return Ok(false);
            }
            requirements.push((position, marker, requirement.gallery().clone()));
        }
        for (id, gallery) in extracted_galleries {
            if !requirement_ids.insert(id.clone()) {
                return Ok(false);
            }
            let marker =
                format!(r#"<div class="{WIKIDOT_GALLERY_MARKER}" id="{id}"></div>"#,);
            let mut matches = html_output.body.match_indices(&marker);
            let Some((position, _)) = matches.next() else {
                continue;
            };
            if matches.next().is_some() {
                return Ok(false);
            }
            requirements.push((position, marker, gallery.clone()));
        }
        requirements.sort_by_key(|(position, _, _)| *position);

        let context = current_site_id
            .zip(current_site)
            .filter(|(site_id, site)| *site_id == site.site_id);
        let config = ctx.config();
        let max_requirements = if trusted_corpus_render {
            config.corpus_max_gallery_requirements
        } else {
            config.public_max_gallery_requirements
        };
        if requirements.len() > max_requirements {
            return Ok(false);
        }
        let mut loader = context.map(|(site_id, site)| {
            VisibleFileLoader::new(ctx, site_id, &site.slug, viewer_user_id)
        });
        let mut replacements = Vec::with_capacity(requirements.len());
        for (index, (_, marker, gallery)) in requirements.into_iter().enumerate() {
            let replacement = match (context, loader.as_mut()) {
                (Some((_, site)), Some(loader)) => {
                    render_gallery_requirement(
                        &gallery,
                        current_page_id,
                        site,
                        ctx,
                        loader,
                        index + 1,
                    )
                    .await?
                }
                _ => WIKIDOT_GALLERY_SELECTION_ERROR.to_owned(),
            };
            replacements.push((marker, replacement));
        }

        let mut resolved = html_output.body.clone();
        for (marker, replacement) in replacements {
            resolved = resolved.replacen(&marker, &replacement, 1);
        }
        let unresolved_marker_prefix =
            format!(r#"<div class="{WIKIDOT_GALLERY_MARKER}""#);
        if resolved.contains(&unresolved_marker_prefix) {
            return Ok(false);
        }
        html_output.body = resolved;
        Ok(true)
    }
}

async fn render_gallery_requirement(
    gallery: &Gallery<'_>,
    current_page_id: Option<i64>,
    site: &SiteModel,
    ctx: &ServiceContext<'_>,
    loader: &mut VisibleFileLoader<'_, '_>,
    box_id: usize,
) -> Result<String> {
    let Some(options) = gallery_options(gallery.arguments()) else {
        return Ok(WIKIDOT_GALLERY_SELECTION_ERROR.to_owned());
    };
    let resolution = match gallery.selection() {
        GallerySelection::CurrentPageFiles => {
            resolve_current_page_gallery(current_page_id, options, loader).await?
        }
        GallerySelection::Explicit(entries) => {
            resolve_explicit_gallery(
                entries,
                current_page_id,
                options.size,
                site,
                ctx,
                loader,
            )
            .await?
        }
    };
    Ok(match resolution {
        GalleryResolution::SelectionError => WIKIDOT_GALLERY_SELECTION_ERROR.to_owned(),
        GalleryResolution::Empty => WIKIDOT_GALLERY_EMPTY_ERROR.to_owned(),
        GalleryResolution::Images(images) => render_gallery_dom(&images, options, box_id),
    })
}

async fn resolve_current_page_gallery(
    current_page_id: Option<i64>,
    options: GalleryOptions,
    loader: &mut VisibleFileLoader<'_, '_>,
) -> Result<GalleryResolution> {
    let Some(page_id) = current_page_id else {
        return Ok(GalleryResolution::SelectionError);
    };
    let Some(mut page_files) = loader.by_id(page_id).await? else {
        return Ok(GalleryResolution::SelectionError);
    };
    sort_gallery_files(&mut page_files.files, options.order);
    if page_files.files.is_empty() {
        return Ok(GalleryResolution::Empty);
    }
    Ok(GalleryResolution::Images(
        page_files
            .files
            .into_iter()
            .map(|file| ResolvedGalleryImage {
                alt: String::new(),
                target_blank: false,
                image_url: gallery_file_image_url(&file, options.size),
                original_url: file.original_url,
            })
            .collect(),
    ))
}

async fn resolve_explicit_gallery(
    entries: &[GalleryEntry<'_>],
    current_page_id: Option<i64>,
    size: GallerySize,
    site: &SiteModel,
    ctx: &ServiceContext<'_>,
    loader: &mut VisibleFileLoader<'_, '_>,
) -> Result<GalleryResolution> {
    if entries.len() > MAX_GALLERY_ENTRIES {
        return Ok(GalleryResolution::SelectionError);
    }
    let mut images = Vec::new();
    for entry in entries {
        let link_href =
            gallery_argument(entry.arguments(), "link").and_then(gallery_link_href);
        let alt = gallery_argument(entry.arguments(), "alt")
            .unwrap_or_default()
            .to_owned();
        match entry.image() {
            GalleryEntrySource::HttpUrl(source) => {
                let (source, target_blank) = starred_gallery_source(source);
                if target_blank {
                    if let Some(url) = external_gallery_url(source) {
                        images.push(ResolvedGalleryImage {
                            alt,
                            target_blank: true,
                            image_url: url.clone(),
                            original_url: url,
                        });
                    }
                } else if let Some((page_slug, encoded_name)) =
                    owned_gallery_url(source, site, ctx)
                {
                    let Some(page_files) = loader.by_slug(&page_slug).await? else {
                        continue;
                    };
                    let Some(file) = page_files.files.into_iter().find(|file| {
                        percent_encode_path_segment(&file.name) == encoded_name
                    }) else {
                        continue;
                    };
                    images.push(ResolvedGalleryImage {
                        alt,
                        target_blank: false,
                        image_url: file.original_url.clone(),
                        original_url: file.original_url,
                    });
                } else if let Some(url) = external_gallery_url(source) {
                    images.push(ResolvedGalleryImage {
                        alt,
                        target_blank: false,
                        image_url: url.clone(),
                        original_url: url,
                    });
                }
            }
            GalleryEntrySource::File(source) => {
                let (name, target_blank) = starred_gallery_source(source);
                let Some(file) =
                    gallery_local_file(loader, name, current_page_id).await?
                else {
                    continue;
                };
                let mut image = ResolvedGalleryImage {
                    alt,
                    target_blank,
                    image_url: gallery_file_image_url(&file, size),
                    original_url: file.original_url.clone(),
                };
                apply_gallery_link(&mut image, link_href.as_ref());
                images.push(image);
            }
            GalleryEntrySource::Inert(source) => {
                // Categorized cross-page references (containing ':')
                // classify as inert in FTML but still name a local file.
                let (name, target_blank) = starred_gallery_source(source);
                let file = gallery_local_file(loader, name, current_page_id).await?;
                if let Some(file) = file {
                    let mut image = ResolvedGalleryImage {
                        alt,
                        target_blank,
                        image_url: gallery_file_image_url(&file, size),
                        original_url: file.original_url.clone(),
                    };
                    apply_gallery_link(&mut image, link_href.as_ref());
                    images.push(image);
                    continue;
                }
                let Some((url, target_blank)) = inert_gallery_url(source) else {
                    continue;
                };
                images.push(ResolvedGalleryImage {
                    alt,
                    target_blank,
                    image_url: url.clone(),
                    original_url: url,
                });
            }
        }
    }
    Ok(if images.is_empty() {
        GalleryResolution::SelectionError
    } else {
        GalleryResolution::Images(images)
    })
}

fn owned_gallery_url(
    source: &str,
    site: &SiteModel,
    ctx: &ServiceContext<'_>,
) -> Option<(String, String)> {
    let source = unquote_gallery_token(source);
    let url = Url::parse(source).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || local_file_host_site_slug(url.host_str()?, ctx.config())?.as_str()
            != site.slug.as_str()
    {
        return None;
    }
    let path = url.path().strip_prefix(LOCAL_FILES_PATH_PREFIX)?;
    let (page_slug, encoded_name) = path.split_once('/')?;
    if page_slug.is_empty()
        || encoded_name.is_empty()
        || encoded_name.contains('/')
        || page_slug.contains('%')
        || !page_slug.chars().all(|character| {
            character.is_ascii_alphanumeric()
                || matches!(character, '-' | '_' | '.' | ':' | '~')
        })
    {
        return None;
    }
    Some((page_slug.to_owned(), encoded_name.to_owned()))
}

fn external_gallery_url(source: &str) -> Option<String> {
    let source = unquote_gallery_token(source);
    let url = Url::parse(source).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || url.path().starts_with(LOCAL_FILES_PATH_PREFIX)
    {
        return None;
    }
    Some(source.to_owned())
}

fn starred_gallery_source(source: &str) -> (&str, bool) {
    let source = unquote_gallery_token(source);
    match source.strip_prefix('*') {
        Some(name) => (name, true),
        None => (source, false),
    }
}

fn inert_gallery_url(source: &str) -> Option<(String, bool)> {
    let (source, target_blank) = starred_gallery_source(source);
    if !target_blank {
        return None;
    }
    external_gallery_url(source).map(|url| (url, true))
}

fn unquote_gallery_token(value: &str) -> &str {
    let bytes = value.as_bytes();
    match (bytes.first(), bytes.last()) {
        (Some(first @ (b'\'' | b'"')), Some(last))
            if first == last && value.len() >= 2 =>
        {
            &value[1..value.len() - 1]
        }
        _ => value,
    }
}

fn owned_file_path(page_slug: &str, file_name: &str) -> String {
    format!(
        "/local--files/{}/{}",
        percent_encode_path_segment(page_slug),
        percent_encode_path_segment(file_name),
    )
}

fn owned_resized_file_path_prefix(page_slug: &str, file_name: &str) -> String {
    format!(
        "/local--resized-images/{}/{}/",
        percent_encode_path_segment(page_slug),
        percent_encode_path_segment(file_name),
    )
}

fn gallery_size(value: Option<&str>) -> GallerySize {
    match value {
        Some("square") => GallerySize::Square,
        Some("small") => GallerySize::Small,
        Some("medium") => GallerySize::Medium,
        Some("original") => GallerySize::Original,
        _ => GallerySize::Thumbnail,
    }
}

fn gallery_file_image_url(file: &VisibleGalleryFile, size: GallerySize) -> String {
    match size {
        GallerySize::Original => file.original_url.clone(),
        _ => format!("{}{}.jpg", file.resized_url_prefix, size.css_value()),
    }
}

fn split_gallery_local_source(value: &str) -> Option<(&str, &str)> {
    let value = value.strip_prefix('/').unwrap_or(value);
    if value.starts_with('/') {
        return None;
    }
    let (page_slug, file_name) = value.split_once('/')?;
    if page_slug.is_empty()
        || file_name.is_empty()
        || file_name.contains('/')
        || !page_slug.chars().all(|character| {
            character.is_ascii_alphanumeric()
                || matches!(character, '-' | '_' | '.' | ':' | '~')
        })
    {
        return None;
    }
    Some((page_slug, file_name))
}

fn gallery_link_href(value: &str) -> Option<(String, bool)> {
    let (value, target_blank) = starred_gallery_source(value);
    // Browsers strip ASCII tab/newline anywhere in a URL and trim
    // leading C0 controls, so scheme checks must run on the form a
    // browser would parse, never on the raw authored bytes.
    let normalized: String = value
        .chars()
        .filter(|character| !matches!(character, '\t' | '\n' | '\r'))
        .collect();
    let value = normalized.trim_matches(|character: char| character <= ' ');
    if value.is_empty() {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("data:")
    {
        return Some(("#".to_owned(), target_blank));
    }
    if value.contains("://") {
        return match Url::parse(value) {
            Ok(url) if matches!(url.scheme(), "http" | "https") => {
                Some((url.to_string(), target_blank))
            }
            _ => Some(("#".to_owned(), target_blank)),
        };
    }
    if value.starts_with("//") || value.contains('\\') {
        return Some(("#".to_owned(), target_blank));
    }
    let value = value.strip_prefix('/').unwrap_or(value);
    Some((format!("/{value}"), target_blank))
}

async fn gallery_local_file(
    loader: &mut VisibleFileLoader<'_, '_>,
    name: &str,
    current_page_id: Option<i64>,
) -> Result<Option<VisibleGalleryFile>> {
    // A source containing '/' names another page's file; resolve it
    // through the viewability-checked loader before the current page.
    if let Some((page_slug, file_name)) = split_gallery_local_source(name)
        && let Some(page_files) = loader.by_slug(page_slug).await?
        && let Some(file) = page_files
            .files
            .into_iter()
            .find(|file| file.name == file_name)
    {
        return Ok(Some(file));
    }
    match current_page_id {
        Some(page_id) => match loader.by_id(page_id).await? {
            Some(page_files) => {
                Ok(page_files.files.into_iter().find(|file| file.name == name))
            }
            None => Ok(None),
        },
        None => Ok(None),
    }
}

fn apply_gallery_link(image: &mut ResolvedGalleryImage, link: Option<&(String, bool)>) {
    if let Some((href, target_blank)) = link {
        image.original_url.clone_from(href);
        image.target_blank |= *target_blank;
    }
}

fn gallery_options(arguments: &[GalleryArgument<'_>]) -> Option<GalleryOptions> {
    let size = gallery_size(gallery_argument(arguments, "size"));
    let order = match gallery_argument(arguments, "order") {
        None | Some("name") => GalleryOrder::NameAsc,
        Some("name desc") | Some("nameDesc") | Some("name desc desc") => {
            GalleryOrder::NameDesc
        }
        Some("created_at") | Some("dateAdded") => GalleryOrder::CreatedAtAsc,
        Some("created_at desc")
        | Some("created_at desc desc")
        | Some("dateAddedDesc") => GalleryOrder::CreatedAtDesc,
        Some(_) => return None,
    };
    let viewer = match gallery_argument(arguments, "viewer") {
        None | Some("yes") | Some("true") => true,
        Some("no") | Some("false") => false,
        Some(_) => return None,
    };
    Some(GalleryOptions {
        size,
        order,
        viewer,
    })
}

fn gallery_argument<'a>(
    arguments: &'a [GalleryArgument<'_>],
    name: &str,
) -> Option<&'a str> {
    arguments
        .iter()
        .rev()
        .find(|argument| argument.name() == name)
        .map(|argument| argument.value())
}

fn sort_gallery_files(files: &mut [VisibleGalleryFile], order: GalleryOrder) {
    files.sort_by(|left, right| {
        let ordering = match order {
            GalleryOrder::NameAsc | GalleryOrder::NameDesc => left.name.cmp(&right.name),
            GalleryOrder::CreatedAtAsc | GalleryOrder::CreatedAtDesc => {
                left.created_at.cmp(&right.created_at)
            }
        };
        let ordering = ordering.then_with(|| left.name.cmp(&right.name));
        if matches!(order, GalleryOrder::NameDesc | GalleryOrder::CreatedAtDesc) {
            reverse_ordering(ordering)
        } else {
            ordering
        }
    });
}

fn reverse_ordering(ordering: Ordering) -> Ordering {
    match ordering {
        Ordering::Less => Ordering::Greater,
        Ordering::Equal => Ordering::Equal,
        Ordering::Greater => Ordering::Less,
    }
}

fn render_gallery_dom(
    images: &[ResolvedGalleryImage],
    options: GalleryOptions,
    box_id: usize,
) -> String {
    let size = options.size.css_value();
    let viewer = if options.viewer { "true" } else { "false" };
    let mut output = format!(
        r#"<div class="gallery-box" id="gallery-box-{box_id}" data-gallery-viewer="{viewer}">"#,
    );
    for image in images {
        let original_url = escape_list_pages_html_attr(&image.original_url);
        let image_url = escape_list_pages_html_attr(&image.image_url);
        let alt = escape_list_pages_html_attr(&image.alt);
        output.push_str("\n<div class=\"gallery-item ");
        output.push_str(size);
        output.push_str("\">\n<table>\n<tr>\n<td>");
        output.push_str("<a href=\"");
        output.push_str(&original_url);
        if image.target_blank {
            output.push_str("\" target=\"_blank\">");
        } else {
            output.push_str("\" class=\"with-lb\">");
        }
        output.push_str("<img src=\"");
        output.push_str(&image_url);
        output.push_str("\" alt=\"");
        output.push_str(&alt);
        output.push_str("\" class=\"gallery-image-size-");
        output.push_str(size);
        output.push_str("\" />");
        output.push_str("</a>");
        output.push_str("</td>\n</tr>\n</table>\n</div>");
    }
    output.push_str("\n</div>");
    output
}

#[cfg(test)]
mod tests {
    use super::*;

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
            resized_url_prefix:
                "https://files.test/local--resized-images/page/photo.png/".to_owned(),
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

    #[test]
    fn extract_wikidot_galleries_replaces_boxed_gallery_nodes_with_markers() {
        let page_info = ftml::data::PageInfo::dummy();
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            ftml::layout::Layout::Wikidot,
        );
        let (mut tree, _) =
            ftml::parse_owned(ftml::tokenize("[[gallery]]"), &page_info, &settings)
                .into();
        let extracted = extract_wikidot_galleries(&mut tree.elements);
        assert_eq!(extracted.len(), 1);
        let (id, _) = &extracted[0];
        let Element::Container(marker) = &tree.elements[0] else {
            panic!("expected marker div, got {:?}", tree.elements[0]);
        };
        assert_eq!(marker.ctype(), ContainerType::Div);
        assert_eq!(
            marker.attributes().get().get("class").map(Cow::as_ref),
            Some(WIKIDOT_GALLERY_MARKER)
        );
        assert_eq!(
            marker.attributes().get().get("id").map(Cow::as_ref),
            Some(id.as_str())
        );
    }
}
