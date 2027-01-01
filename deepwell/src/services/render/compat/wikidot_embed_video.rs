/*
 * services/render/compat/wikidot_embed_video.rs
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

use super::super::LiteralRegionIndex;
use super::super::embed_settings::EmbedSourceSettings;
use super::super::service::{RenderService, escape_list_pages_html_attr};
use crate::services::render::ascii_search::contains_ignore_ascii_case;
use ftml::render::html::HtmlOutput;
use ftml::tree::{
    AttributeMap, Container, ContainerType, Element, Embed, EmbedCandidate,
    EmbedFallback, ListItem, PartialElement, SyntaxTree,
};
use quick_xml::{Reader, escape::resolve_html5_entity, events::Event};
use regex::Regex;
use reqwest::Url;
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::LazyLock;

#[path = "wikidot_bibliography_iframes.rs"]
mod bibliography_iframes;
pub(in crate::services::render) use bibliography_iframes::BibliographyIframeRewrites;

const WIKIDOT_EMBED_VIDEO_MARKER: &str = "wj-embed-video";
const WIKIDOT_EMBED_VIDEO_NO_MATCH: &str =
    r#"<div class="error-block">Sorry, no match for the embedded content.</div>"#;

static WIKIDOT_EMBED_VIDEO_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?is)(?P<open>\[\[\s*embedvideo\b[^\]]*\]\])(?P<body>.*?)(?P<close>\[\[\s*/embedvideo\s*\]\])",
    )
    .expect("wikidot embedvideo block regex is valid")
});

/// Rewrites `[[embedvideo]]` blocks whose iframe `src` uses a scheme that
/// FTML suppresses to empty output (`javascript:` / `vbscript:`) into an
/// explicit non-matching body so Deepwell's fail-closed error block is emitted.
pub(in crate::services::render) fn normalize_suppressed_wikidot_embed_videos(
    wikitext: &str,
) -> Cow<'_, str> {
    if !contains_ignore_ascii_case(wikitext, "embedvideo") {
        return Cow::Borrowed(wikitext);
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let mut out = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    let mut changed = false;

    for captures in WIKIDOT_EMBED_VIDEO_BLOCK_REGEX.captures_iter(wikitext) {
        let full = captures.get(0).expect("a match has a whole match group");
        if literal_regions.contains(full.start()) {
            continue;
        }
        let body = captures.name("body").map_or("", |m| m.as_str());
        let is_suppressed = parse_single_iframe(body).is_some_and(|attrs| {
            attrs
                .iter()
                .any(|(key, value)| key == "src" && is_suppressed_embed_script_src(value))
        });
        if !is_suppressed {
            continue;
        }
        let open = captures.name("open").map_or("", |m| m.as_str());
        let close = captures.name("close").map_or("", |m| m.as_str());
        out.push_str(&wikitext[cursor..full.start()]);
        out.push_str(open);
        out.push_str("\nunsupported\n");
        out.push_str(close);
        cursor = full.end();
        changed = true;
    }

    if !changed {
        return Cow::Borrowed(wikitext);
    }
    out.push_str(&wikitext[cursor..]);
    Cow::Owned(out)
}

fn is_suppressed_embed_script_src(value: &str) -> bool {
    let bytes = value
        .trim_matches(|ch: char| ch <= '\u{20}')
        .bytes()
        .filter(|&byte| !matches!(byte, b'\t' | b'\n' | b'\r'))
        .map(|byte| byte.to_ascii_lowercase());
    ["javascript:", "vbscript:"]
        .iter()
        .any(|prefix| bytes.clone().take(prefix.len()).eq(prefix.bytes()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MediaProvider {
    Acast,
    Vimeo,
    YouTube,
}

impl RenderService {
    pub(in crate::services::render) fn resolve_wikidot_embed_video_requirements(
        html_output: &mut HtmlOutput,
    ) -> bool {
        let mut requirement_ids = HashSet::new();
        let mut resolved = String::with_capacity(html_output.body.len());
        let mut cursor = 0;

        for requirement in &html_output.resource_requirements {
            let Some(requirement) = requirement.embed_video_requirement() else {
                continue;
            };
            let id = requirement.id();
            if !requirement_ids.insert(id) {
                return false;
            }

            let marker =
                format!(r#"<div class="{WIKIDOT_EMBED_VIDEO_MARKER}" id="{id}"></div>"#,);
            let Some(relative_start) = html_output.body[cursor..].find(&marker) else {
                return false;
            };
            let marker_start = cursor + relative_start;
            resolved.push_str(&html_output.body[cursor..marker_start]);
            let replacement =
                render_allowlisted_media(requirement.embed_video().payload())
                    .unwrap_or_else(|| WIKIDOT_EMBED_VIDEO_NO_MATCH.to_owned());
            resolved.push_str(&replacement);
            cursor = marker_start + marker.len();
        }

        resolved.push_str(&html_output.body[cursor..]);
        let unresolved_marker_prefix =
            format!(r#"<div class="{WIKIDOT_EMBED_VIDEO_MARKER}""#);
        if resolved.contains(&unresolved_marker_prefix) {
            return false;
        }

        html_output.body = resolved;
        true
    }
}

fn render_allowlisted_media(payload: &str) -> Option<String> {
    render_allowlisted_media_with_settings(payload, &EmbedSourceSettings::default())
}

pub(in crate::services::render) fn render_allowlisted_media_with_settings(
    payload: &str,
    embed_settings: &EmbedSourceSettings,
) -> Option<String> {
    let iframe = render_allowlisted_media_iframe_with_settings(payload, embed_settings)?;
    Some(format!("<p>{iframe}</p>"))
}

fn render_allowlisted_media_iframe(payload: &str) -> Option<String> {
    render_allowlisted_media_iframe_with_settings(
        payload,
        &EmbedSourceSettings::default(),
    )
}

fn render_allowlisted_media_iframe_with_settings(
    payload: &str,
    embed_settings: &EmbedSourceSettings,
) -> Option<String> {
    let attributes = parse_single_iframe(payload)?;
    let src = attributes
        .iter()
        .find_map(|(key, value)| (key == "src").then_some(value.as_str()))?;
    let url = Url::parse(src).ok()?;
    if url.as_str() != src {
        return None;
    }
    let provider = media_provider(&url)?;
    let provider_name = match provider {
        MediaProvider::YouTube => "youtube",
        MediaProvider::Vimeo => "vimeo",
        MediaProvider::Acast => "acast",
    };
    if !embed_settings.is_provider_enabled(provider_name)
        || embed_settings.matching_source(&url).is_none()
    {
        return None;
    }
    let attributes = validate_media_attributes(attributes, &url, provider)?;

    let mut iframe = String::from("<iframe");
    for (key, value) in attributes {
        iframe.push(' ');
        iframe.push_str(&key);
        iframe.push_str("=\"");
        iframe.push_str(&escape_list_pages_html_attr(&value));
        iframe.push('"');
    }
    iframe.push_str("></iframe>");
    Some(iframe)
}

fn wikidot_embed_no_match_element() -> Element<'static> {
    let mut attributes = AttributeMap::new();
    attributes.insert("class", Cow::Borrowed("error-block"));
    Element::Container(Box::new(Container::new(
        ContainerType::Div,
        vec![Element::Text(Cow::Borrowed(
            "Sorry, no match for the embedded content.",
        ))],
        attributes,
    )))
}

pub(in crate::services::render) fn enforce_wikidot_embed_iframe_allowlist_on_tree(
    tree: &mut SyntaxTree<'_>,
) {
    enforce_wikidot_embed_iframe_allowlist(&mut tree.elements);
    enforce_wikidot_embed_iframe_allowlist(&mut tree.table_of_contents);
    for footnote in &mut tree.footnotes {
        enforce_wikidot_embed_iframe_allowlist(footnote);
    }
}

fn render_embed_candidate_html(candidate: &EmbedCandidate<'_>) -> String {
    use ftml::data::{PageInfo, ScoreValue};
    use ftml::render::{Render, html::HtmlRender};
    use ftml::settings::{WikitextMode, WikitextSettings};

    let tree = SyntaxTree {
        elements: vec![Element::Embed(Box::new(Embed::Candidate(
            candidate.clone(),
        )))],
        ..SyntaxTree::default()
    };
    let page_info = PageInfo {
        page: Cow::Borrowed(""),
        category: None,
        site: Cow::Borrowed(""),
        title: Cow::Borrowed(""),
        alt_title: None,
        score: ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("default"),
    };
    let settings =
        WikitextSettings::from_mode(WikitextMode::Page, ftml::layout::Layout::Wikidot);
    HtmlRender.render(&tree, &page_info, &settings).body
}

fn embed_iframe_html<'a>(embed: &'a Embed<'_>) -> Option<Cow<'a, str>> {
    match embed {
        Embed::Iframe { html, .. } => Some(Cow::Borrowed(html.as_ref())),
        Embed::Candidate(candidate) if candidate.fallback == EmbedFallback::Iframe => {
            Some(Cow::Owned(render_embed_candidate_html(candidate)))
        }
        _ => None,
    }
}

pub(in crate::services::render) fn enforce_wikidot_embed_iframe_allowlist<'t>(
    elements: &mut [Element<'t>],
) {
    visit_iframe_elements_mut(elements, &mut |element| match element {
        Element::Container(container) => {
            let ctype = container.ctype();
            if ctype == ContainerType::Paragraph
                && container.elements().len() == 1
                && let Element::Embed(embed) = &container.elements()[0]
            {
                match embed.as_ref() {
                    Embed::Iframe { url, html } => {
                        let (url, raw_html) = (url.clone(), html.as_ref());
                        if let Some(sanitized) = render_allowlisted_media_iframe(raw_html)
                        {
                            let attributes = container.attributes().clone();
                            *container.as_mut() = Container::new(
                                ctype,
                                vec![Element::Embed(Box::new(Embed::Iframe {
                                    url,
                                    html: Cow::Owned(sanitized),
                                }))],
                                attributes,
                            );
                        } else {
                            *element = wikidot_embed_no_match_element();
                        }
                        return true;
                    }
                    Embed::Candidate(candidate)
                        if candidate.fallback == EmbedFallback::Iframe =>
                    {
                        if let Some(sanitized) =
                            render_allowlisted_media_iframe(candidate.body.as_ref())
                        {
                            let mut updated = candidate.clone();
                            updated.body = Cow::Owned(sanitized);
                            let attributes = container.attributes().clone();
                            *container.as_mut() = Container::new(
                                ctype,
                                vec![Element::Embed(Box::new(Embed::Candidate(updated)))],
                                attributes,
                            );
                        } else {
                            *element = wikidot_embed_no_match_element();
                        }
                        return true;
                    }
                    _ => {}
                }
            }

            false
        }
        Element::Embed(embed) => match embed.as_mut() {
            Embed::Iframe { html, .. } => {
                if let Some(sanitized) = render_allowlisted_media_iframe(html.as_ref()) {
                    *html = Cow::Owned(sanitized);
                } else {
                    *element = wikidot_embed_no_match_element();
                }
                true
            }
            Embed::Candidate(candidate)
                if candidate.fallback == EmbedFallback::Iframe =>
            {
                if let Some(sanitized) =
                    render_allowlisted_media_iframe(candidate.body.as_ref())
                {
                    candidate.body = Cow::Owned(sanitized);
                } else {
                    *element = wikidot_embed_no_match_element();
                }
                true
            }
            _ => false,
        },
        _ => false,
    });
}

fn visit_iframe_elements_mut<'t>(
    elements: &mut [Element<'t>],
    visitor: &mut impl FnMut(&mut Element<'t>) -> bool,
) {
    for element in elements {
        if visitor(element) {
            continue;
        }
        match element {
            Element::Container(container) => {
                let ctype = container.ctype();
                let attributes = container.attributes().clone();
                let mut children: Vec<Element<'t>> = std::mem::replace(
                    container.as_mut(),
                    Container::new(ctype, Vec::new(), AttributeMap::new()),
                )
                .into();
                visit_iframe_elements_mut(&mut children, visitor);
                *container.as_mut() = Container::new(ctype, children, attributes);
            }
            Element::Anchor { elements, .. } => {
                visit_iframe_elements_mut(elements, visitor);
            }
            Element::Color(color) => {
                visit_iframe_elements_mut(&mut color.elements, visitor);
            }
            Element::Include(include) => {
                visit_iframe_elements_mut(&mut include.elements, visitor);
            }
            Element::Collapsible(collapsible) => {
                visit_iframe_elements_mut(&mut collapsible.elements, visitor);
                visit_iframe_elements_mut(
                    &mut collapsible.wikidot_block_open_elements,
                    visitor,
                );
            }
            Element::WikidotBlockFrame(frame) => {
                visit_iframe_elements_mut(&mut frame.children, visitor);
            }
            Element::TabView(tabs) => {
                for tab in tabs {
                    visit_iframe_elements_mut(tab.elements_mut(), visitor);
                }
            }
            Element::Table(table) => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        visit_iframe_elements_mut(&mut cell.elements, visitor);
                    }
                }
            }
            Element::List { items, .. } => {
                for item in items.iter_mut() {
                    match item {
                        ListItem::Elements { elements, .. } => {
                            visit_iframe_elements_mut(elements, visitor);
                        }
                        ListItem::SubList { element } => {
                            visit_iframe_elements_mut(
                                std::slice::from_mut(element.as_mut()),
                                visitor,
                            );
                        }
                    }
                }
            }
            Element::DefinitionList(items) => {
                for item in items {
                    visit_iframe_elements_mut(&mut item.key_elements, visitor);
                    visit_iframe_elements_mut(&mut item.value_elements, visitor);
                }
            }
            Element::Code(code) => {
                visit_iframe_elements_mut(&mut code.wikidot_block_open_elements, visitor);
            }
            Element::Math(math) => {
                visit_iframe_elements_mut(&mut math.wikidot_block_open_elements, visitor);
            }
            Element::Partial(partial) => {
                visit_iframe_elements_in_partial_mut(partial, visitor);
            }
            Element::Module(_)
            | Element::Text(_)
            | Element::LiteralText(_)
            | Element::Raw(_)
            | Element::AngleRaw(_)
            | Element::Form(_)
            | Element::Variable(_)
            | Element::Email(_)
            | Element::EmailDescribed { .. }
            | Element::Delayed(_)
            | Element::ContentSeparator
            | Element::StandaloneButton(_)
            | Element::SocialButtons(_)
            | Element::EmbedVideo(_)
            | Element::Gallery(_)
            | Element::AnchorName(_)
            | Element::Link { .. }
            | Element::FileLink { .. }
            | Element::Image(_)
            | Element::Audio(_)
            | Element::Video(_)
            | Element::RadioButton { .. }
            | Element::CheckBox { .. }
            | Element::TableOfContents { .. }
            | Element::Footnote(_)
            | Element::FootnoteBlock { .. }
            | Element::BibliographyCite { .. }
            | Element::BibliographyBlock { .. }
            | Element::User { .. }
            | Element::Date { .. }
            | Element::MathInline { .. }
            | Element::EquationReference(_)
            | Element::Embed(_)
            | Element::Html { .. }
            | Element::Iframe { .. }
            | Element::Style(_)
            | Element::LineBreak
            | Element::LineBreaks(_)
            | Element::ClearFloat(_)
            | Element::HorizontalRule => {}
        }
    }
}

fn visit_iframe_elements_in_partial_mut<'t>(
    partial: &mut PartialElement<'t>,
    visitor: &mut impl FnMut(&mut Element<'t>) -> bool,
) {
    match partial {
        PartialElement::WikidotFoster(elements)
        | PartialElement::WikidotCollapsibleTail(elements)
        | PartialElement::WikidotEquationNumber(_, elements) => {
            visit_iframe_elements_mut(elements, visitor);
        }
        PartialElement::ListItem(ListItem::Elements { elements, .. }) => {
            visit_iframe_elements_mut(elements, visitor);
        }
        PartialElement::ListItem(ListItem::SubList { element }) => {
            visit_iframe_elements_mut(std::slice::from_mut(element.as_mut()), visitor);
        }
        PartialElement::TableRow(row) => {
            for cell in &mut row.cells {
                visit_iframe_elements_mut(&mut cell.elements, visitor);
            }
        }
        PartialElement::TableCell(cell) => {
            visit_iframe_elements_mut(&mut cell.elements, visitor);
        }
        PartialElement::Tab(tab) => {
            visit_iframe_elements_mut(&mut tab.elements, visitor);
        }
        PartialElement::RubyText(ruby) => {
            visit_iframe_elements_mut(&mut ruby.elements, visitor);
        }
        PartialElement::WikidotEmptyInlineOwner
        | PartialElement::WikidotEmptyRawSpan
        | PartialElement::WikidotBlockOpen(_)
        | PartialElement::WikidotBlockClose(_)
        | PartialElement::WikidotCollapsibleHeadingEnd
        | PartialElement::InlineSizeOpen(_)
        | PartialElement::InlineSizeClose(_)
        | PartialElement::InlineSpanOpen(..)
        | PartialElement::InlineSpanClose(_)
        | PartialElement::InlineFormatOpen(_)
        | PartialElement::InlineFormatClose(_)
        | PartialElement::InlineColorOpen(..)
        | PartialElement::InlineColorClose
        | PartialElement::InlineAnchorOpen(..)
        | PartialElement::InlineAnchorClose(_) => {}
    }
}

fn parse_single_iframe(payload: &str) -> Option<Vec<(String, String)>> {
    let mut reader = Reader::from_str(payload.trim());
    let Event::Start(start) = reader.read_event().ok()? else {
        return None;
    };
    if !start.name().as_ref().eq_ignore_ascii_case("iframe") {
        return None;
    }

    let mut attributes = Vec::new();
    for attribute in start.html_attributes() {
        let attribute = attribute.ok()?;
        let key = attribute.key.as_ref().to_ascii_lowercase();
        if key.starts_with("on") || attributes.iter().any(|(seen, _)| seen == &key) {
            return None;
        }
        let value = decode_html_attribute_entities(attribute.value.as_ref());
        attributes.push((key, value.into_owned()));
    }

    if !matches!(reader.read_event().ok()?, Event::End(_)) {
        return None;
    }
    if !matches!(reader.read_event().ok()?, Event::Eof) {
        return None;
    }
    Some(attributes)
}

const MAX_HTML_ENTITY_LEN: usize = 32;

fn decode_html_attribute_entities(raw: &str) -> Cow<'_, str> {
    let mut output = String::new();
    let mut cursor = 0;
    let mut decoded_any = false;
    while let Some(relative_start) = raw[cursor..].find('&') {
        let start = cursor + relative_start;
        let after_amp = start + 1;
        let Some(relative_end) = raw[after_amp..].find(['&', ';']) else {
            break;
        };
        let end = after_amp + relative_end;
        if raw.as_bytes()[end] == b'&' {
            if decoded_any {
                output.push_str(&raw[cursor..end]);
            }
            cursor = end;
            continue;
        }
        let body = &raw[after_amp..end];
        let decoded = if body.starts_with('#') {
            decode_numeric_html_entity(body)
        } else if body.len() <= MAX_HTML_ENTITY_LEN
            && body.bytes().all(|byte| byte.is_ascii_alphanumeric())
        {
            resolve_html5_entity(body)
                .filter(|value| value.chars().all(is_safe_html_entity_char))
                .map(Cow::Borrowed)
        } else {
            None
        };

        if let Some(decoded) = decoded {
            let copy_start = if decoded_any { cursor } else { 0 };
            output.push_str(&raw[copy_start..start]);
            output.push_str(&decoded);
            decoded_any = true;
        } else if decoded_any {
            output.push_str(&raw[cursor..=end]);
        }
        cursor = end + 1;
    }

    if !decoded_any {
        return Cow::Borrowed(raw);
    }
    output.push_str(&raw[cursor..]);
    Cow::Owned(output)
}

fn decode_numeric_html_entity(body: &str) -> Option<Cow<'static, str>> {
    let digits = body.strip_prefix('#')?;
    let (digits, radix) = match digits.strip_prefix(['x', 'X']) {
        Some(digits) => (digits, 16),
        None => (digits, 10),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| char::from(byte).is_digit(radix)) {
        return None;
    }
    let codepoint = u32::from_str_radix(digits, radix).ok()?;
    let codepoint = if (0x80..=0x9F).contains(&codepoint) {
        WINDOWS_1252_C1[(codepoint - 0x80) as usize]
    } else {
        codepoint
    };
    let ch = char::from_u32(codepoint).filter(|ch| is_safe_html_entity_char(*ch))?;
    Some(Cow::Owned(ch.to_string()))
}

const WINDOWS_1252_C1: [u32; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030,
    0x0160, 0x2039, 0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C,
    0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D,
    0x017E, 0x0178,
];

fn is_safe_html_entity_char(ch: char) -> bool {
    let codepoint = u32::from(ch);
    matches!(ch, '\t' | '\n')
        || (!ch.is_control()
            && !(0xFDD0..=0xFDEF).contains(&codepoint)
            && codepoint & 0xFFFE != 0xFFFE)
}

fn media_provider(url: &Url) -> Option<MediaProvider> {
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        return None;
    }

    match url.host_str() {
        Some("www.youtube.com") if valid_youtube_url(url) => Some(MediaProvider::YouTube),
        Some("player.vimeo.com") if valid_vimeo_url(url) => Some(MediaProvider::Vimeo),
        Some("embed.acast.com") if valid_acast_url(url) => Some(MediaProvider::Acast),
        _ => None,
    }
}

fn valid_youtube_url(url: &Url) -> bool {
    let Some(id) = url.path().strip_prefix("/embed/") else {
        return false;
    };
    id.len() == 11
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        && url.query().is_none()
}

fn valid_vimeo_url(url: &Url) -> bool {
    url.path()
        .strip_prefix("/video/")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
}

fn valid_acast_url(url: &Url) -> bool {
    let Some(path) = url.path().strip_prefix('/') else {
        return false;
    };
    let segments = path.split('/').collect::<Vec<_>>();
    if !(segments.len() == 1 || segments.len() == 2)
        || segments.iter().any(|segment| {
            segment.len() != 24
                || !segment
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        })
    {
        return false;
    }

    let query = url
        .query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect::<Vec<_>>();
    match query.as_slice() {
        [] => url.query().is_none(),
        [(order_key, order)] => {
            order_key == "episode-order" && matches!(order.as_str(), "asc" | "desc")
        }
        [(order_key, order), (feed_key, feed)] => {
            order_key == "episode-order"
                && matches!(order.as_str(), "asc" | "desc")
                && feed_key == "feed"
                && feed == "true"
        }
        _ => false,
    }
}

fn validate_media_attributes(
    attributes: Vec<(String, String)>,
    url: &Url,
    provider: MediaProvider,
) -> Option<Vec<(String, String)>> {
    let mut has_src = false;
    let mut has_width = false;
    let mut has_height = false;
    let mut has_frameborder = false;
    let mut has_allowfullscreen = false;
    let mut output = Vec::with_capacity(attributes.len());

    for (key, value) in attributes {
        let value = match key.as_str() {
            "src" => {
                has_src = true;
                url.as_str().to_owned()
            }
            "width" if safe_media_dimension(&value) => {
                has_width = true;
                value
            }
            "height" if safe_media_dimension(&value) => {
                has_height = true;
                value
            }
            "frameborder" if value == "0" => {
                has_frameborder = true;
                value
            }
            "allowfullscreen"
                if matches!(provider, MediaProvider::Vimeo | MediaProvider::YouTube)
                    && (value.is_empty()
                        || value.eq_ignore_ascii_case("allowfullscreen")) =>
            {
                has_allowfullscreen = true;
                "allowfullscreen".to_owned()
            }
            "title" => value,
            "allow" if valid_media_allow_list(&value) => value,
            "referrerpolicy" if valid_referrer_policy(&value) => value,
            _ => return None,
        };
        output.push((key, value));
    }

    if !has_src || !has_width || !has_height || !has_frameborder {
        return None;
    }
    if provider == MediaProvider::YouTube && !has_allowfullscreen {
        return None;
    }
    Some(output)
}

const MEDIA_ALLOW_FEATURES: &[&str] = &[
    "accelerometer",
    "autoplay",
    "clipboard-write",
    "encrypted-media",
    "fullscreen",
    "gyroscope",
    "modestbranding",
    "picture-in-picture",
    "rel",
    "web-share",
];

fn valid_media_allow_list(value: &str) -> bool {
    !value.is_empty()
        && value.split(';').all(|token| {
            let token = token.trim();
            let (feature, granted) = match token.split_once('=') {
                Some((feature, granted)) => (feature.trim(), Some(granted.trim())),
                None => (token, None),
            };
            !feature.is_empty()
                && MEDIA_ALLOW_FEATURES.contains(&feature)
                && granted.is_none_or(|granted| {
                    !granted.is_empty()
                        && granted.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric()
                                || matches!(byte, b'.' | b'-' | b'_')
                        })
                })
        })
}

fn valid_referrer_policy(value: &str) -> bool {
    matches!(
        value,
        "no-referrer"
            | "no-referrer-when-downgrade"
            | "origin"
            | "origin-when-cross-origin"
            | "same-origin"
            | "strict-origin"
            | "strict-origin-when-cross-origin"
            | "unsafe-url"
    )
}

fn safe_media_dimension(value: &str) -> bool {
    let (digits, maximum) = if let Some(digits) = value.strip_suffix("px") {
        (digits, 4096)
    } else if let Some(digits) = value.strip_suffix('%') {
        (digits, 100)
    } else {
        (value, 4096)
    };
    !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && digits
            .parse::<u16>()
            .is_ok_and(|dimension| (1..=maximum).contains(&dimension))
}

#[cfg(test)]
mod tests {
    use super::bibliography_iframes::collect_bibliography_embed_iframes;
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn suppressed_script_sources_are_replaced_in_any_case() {
        let block = |src: &str| {
            format!(r#"[[EmbedVideo]]<iframe src="{src}"></iframe>[[/embedvideo]]"#)
        };
        for src in ["JavaScript:alert(1)", "VBSCRIPT:x"] {
            assert_eq!(
                normalize_suppressed_wikidot_embed_videos(&block(src)),
                "[[EmbedVideo]]\nunsupported\n[[/embedvideo]]",
            );
        }
        let allowed = block("https://player.vimeo.com/video/76979871");
        assert_eq!(normalize_suppressed_wikidot_embed_videos(&allowed), allowed);
    }

    #[test]
    fn vimeo_player_iframe_matches_live_and_other_vimeo_urls_fail_closed() {
        let payload = |src: &str| {
            format!(
                r#"<iframe src="{src}" width="640" height="360" frameborder="0" allow="autoplay; fullscreen; picture-in-picture" allowfullscreen></iframe>"#
            )
        };
        assert_eq!(
            render_allowlisted_media(&payload(
                "https://player.vimeo.com/video/76979871?h=8272103f6e"
            ))
            .as_deref(),
            Some(
                r#"<p><iframe src="https://player.vimeo.com/video/76979871?h=8272103f6e" width="640" height="360" frameborder="0" allow="autoplay; fullscreen; picture-in-picture" allowfullscreen="allowfullscreen"></iframe></p>"#
            ),
        );
        for src in [
            "http://player.vimeo.com/video/76979871",
            "https://player.vimeo.com/video/",
            "https://player.vimeo.com/video/76979871/config",
            "https://player.vimeo.com.example.com/video/76979871",
            "https://vimeo.com/76979871",
        ] {
            assert_eq!(render_allowlisted_media(&payload(src)), None, "{src}");
        }
    }

    #[test]
    fn embed_iframe_allowlist_sanitizes_and_rejects_boxed_elements() {
        let allowed_html = r#"<iframe src="https://player.vimeo.com/video/76979871" width="640" height="360" frameborder="0"></iframe>"#;
        let blocked_html = r#"<iframe src="https://evil.example/embed"></iframe>"#;
        let make_iframe = |url: &'static str, html: &'static str| {
            Element::Embed(Box::new(Embed::Iframe {
                url: Cow::Borrowed(url),
                html: Cow::Borrowed(html),
            }))
        };
        let make_candidate = |body: &'static str, fallback: EmbedFallback| {
            Element::Embed(Box::new(Embed::Candidate(EmbedCandidate {
                kind: ftml::tree::EmbedKind::Video,
                attributes: AttributeMap::new(),
                source: Cow::Borrowed(body),
                body: Cow::Borrowed(body),
                fallback,
                error_spacing: ftml::tree::EmbedErrorSpacing::default(),
            })))
        };
        let mut elements = vec![
            Element::Container(Box::new(Container::new(
                ContainerType::Paragraph,
                vec![make_iframe(
                    "https://player.vimeo.com/video/76979871",
                    allowed_html,
                )],
                AttributeMap::new(),
            ))),
            Element::Container(Box::new(Container::new(
                ContainerType::Paragraph,
                vec![make_iframe("https://evil.example/embed", blocked_html)],
                AttributeMap::new(),
            ))),
            make_iframe("https://player.vimeo.com/video/76979871", allowed_html),
            make_iframe("https://evil.example/embed", blocked_html),
            Element::Embed(Box::new(Embed::Youtube {
                video_id: Cow::Borrowed("abc"),
            })),
            Element::Container(Box::new(Container::new(
                ContainerType::Paragraph,
                vec![make_candidate(allowed_html, EmbedFallback::Iframe)],
                AttributeMap::new(),
            ))),
            Element::Container(Box::new(Container::new(
                ContainerType::Paragraph,
                vec![make_candidate(blocked_html, EmbedFallback::Iframe)],
                AttributeMap::new(),
            ))),
            Element::Container(Box::new(Container::new(
                ContainerType::Paragraph,
                vec![make_candidate("unsupported", EmbedFallback::ErrorBlock)],
                AttributeMap::new(),
            ))),
        ];

        assert_eq!(
            embed_iframe_html(&Embed::Youtube {
                video_id: Cow::Borrowed("abc"),
            }),
            None
        );
        assert_eq!(
            embed_iframe_html(&Embed::Candidate(EmbedCandidate {
                kind: ftml::tree::EmbedKind::Video,
                attributes: AttributeMap::new(),
                source: Cow::Borrowed("unsupported"),
                body: Cow::Borrowed("unsupported"),
                fallback: EmbedFallback::ErrorBlock,
                error_spacing: ftml::tree::EmbedErrorSpacing::default(),
            })),
            None
        );

        enforce_wikidot_embed_iframe_allowlist(&mut elements);

        assert!(matches!(
            &elements[0],
            Element::Container(allowed_para)
                if matches!(
                    allowed_para.elements(),
                    [Element::Embed(allowed_embed)]
                        if matches!(
                            allowed_embed.as_ref(),
                            Embed::Iframe { html, .. }
                                if html.contains("https://player.vimeo.com/video/76979871")
                        )
                )
        ));

        let is_no_match = |element: &Element<'_>| {
            matches!(
                element,
                Element::Container(div)
                    if div.ctype() == ContainerType::Div
                        && div.elements()
                            == [Element::Text(Cow::Borrowed(
                                "Sorry, no match for the embedded content."
                            ))]
            )
        };
        assert!(is_no_match(&elements[1]));

        assert!(matches!(
            &elements[2],
            Element::Embed(top_allowed)
                if matches!(
                    top_allowed.as_ref(),
                    Embed::Iframe { html, .. }
                        if html.contains("https://player.vimeo.com/video/76979871")
                )
        ));

        assert!(is_no_match(&elements[3]));
        assert!(matches!(
            &elements[4],
            Element::Embed(embed) if matches!(embed.as_ref(), Embed::Youtube { .. })
        ));
        assert!(matches!(
            &elements[5],
            Element::Container(allowed_para)
                if matches!(
                    allowed_para.elements(),
                    [Element::Embed(allowed_embed)]
                        if matches!(
                            allowed_embed.as_ref(),
                            Embed::Candidate(candidate)
                                if candidate.body.contains("https://player.vimeo.com/video/76979871")
                        )
                )
        ));
        assert!(is_no_match(&elements[6]));
        assert!(matches!(
            &elements[7],
            Element::Container(para)
                if matches!(
                    para.elements(),
                    [Element::Embed(embed)]
                        if matches!(
                            embed.as_ref(),
                            Embed::Candidate(candidate)
                                if candidate.fallback == EmbedFallback::ErrorBlock
                        )
                )
        ));
    }

    const HEX_ID: &str = "0123456789abcdef01234567";

    fn iframe(src: &str, attributes: &str) -> String {
        format!(
            r#"<iframe src="{src}" width="640" height="360" frameborder="0"{attributes}></iframe>"#
        )
    }

    #[test]
    fn only_script_sources_outside_literal_text_are_suppressed() {
        let block = |attributes: &str| {
            format!("[[embedvideo]]<iframe {attributes}></iframe>[[/embedvideo]]")
        };
        let script = block(r#"title="x" src="javascript:x""#);
        for unchanged in [
            block(r#"title="javascript:x" src="https://example.com/""#),
            format!("[[code]]\n{script}\n[[/code]]"),
            "[[embedvideo]] javascript:x".to_owned(),
        ] {
            assert_eq!(
                normalize_suppressed_wikidot_embed_videos(&unchanged),
                unchanged,
            );
        }
        let allowed = block(r#"src="https://example.com/""#);
        assert_eq!(
            normalize_suppressed_wikidot_embed_videos(&format!("a{allowed}b{script}c")),
            format!("a{allowed}b[[embedvideo]]\nunsupported\n[[/embedvideo]]c"),
        );
    }

    #[test]
    fn each_provider_accepts_only_its_own_player_addresses() {
        let full = " allowfullscreen";
        let acast = format!("https://embed.acast.com/{HEX_ID}");
        for (src, attributes) in [
            ("https://www.youtube.com/embed/abc-DEF_123", full),
            ("https://player.vimeo.com/video/76979871", ""),
            (acast.as_str(), ""),
            (&format!("{acast}/{HEX_ID}"), ""),
            (&format!("{acast}?episode-order=desc"), ""),
        ] {
            let expected = iframe(
                src,
                &attributes
                    .replace("allowfullscreen", r#"allowfullscreen="allowfullscreen""#),
            );
            assert_eq!(
                render_allowlisted_media(&iframe(src, attributes)),
                Some(format!("<p>{expected}</p>")),
                "{src}",
            );
        }
        for (src, provider) in [
            (
                format!("{acast}?episode-order=asc&feed=true"),
                Some(MediaProvider::Acast),
            ),
            (format!("{acast}?episode-order=up"), None),
            (format!("{acast}?episode-order=asc&feed=false"), None),
            (format!("{acast}?episode-order=asc&feed=true&x=1"), None),
            (format!("{acast}?"), None),
            (format!("{acast}/{HEX_ID}/{HEX_ID}"), None),
            (
                format!("https://embed.acast.com/{}", HEX_ID.to_uppercase()),
                None,
            ),
            ("https://embed.acast.com/show".to_owned(), None),
            (
                "https://www.youtube.com/watch?v=abcdefghijk".to_owned(),
                None,
            ),
            ("https://www.youtube.com/embed/short".to_owned(), None),
            (
                "https://www.youtube.com/embed/abcdefghijk?rel=0".to_owned(),
                None,
            ),
            ("https://www.youtube.com/embed/abcdefgh.jk".to_owned(), None),
            ("https://user@player.vimeo.com/video/1".to_owned(), None),
            ("https://:key@player.vimeo.com/video/1".to_owned(), None),
            ("https://player.vimeo.com:8443/video/1".to_owned(), None),
            ("https://player.vimeo.com/video/1#x".to_owned(), None),
            ("data:text/html,x".to_owned(), None),
        ] {
            assert_eq!(
                media_provider(&Url::parse(&src).unwrap()),
                provider,
                "{src}"
            );
        }
        assert!(!valid_acast_url(&Url::parse("data:text").unwrap()));
    }

    #[test]
    fn a_player_needs_exactly_the_attributes_wikidot_allows() {
        let youtube = "https://www.youtube.com/embed/abcdefghijk";
        let rest = concat!(
            r#" title="A &quot;b&quot;" allow="accelerometer; rel=0; web-share""#,
            r#" referrerpolicy="origin" allowfullscreen="AllowFullScreen""#,
        );
        assert_eq!(
            render_allowlisted_media_iframe(&iframe(youtube, rest)),
            Some(iframe(
                youtube,
                &rest.replace("AllowFullScreen", "allowfullscreen")
            )),
        );

        let vimeo = "https://player.vimeo.com/video/1";
        let acast = format!("https://embed.acast.com/{HEX_ID}");
        for payload in [
            iframe(youtube, ""),
            iframe(&acast, " allowfullscreen"),
            iframe(vimeo, r#" allowfullscreen="yes""#),
            iframe(vimeo, r#" allow="camera""#),
            iframe(vimeo, r#" allow="""#),
            iframe(vimeo, r#" allow="rel=""#),
            iframe(vimeo, r#" allow="rel=a b""#),
            iframe(vimeo, r#" referrerpolicy="always""#),
            iframe(vimeo, r#" style="x""#),
            iframe("https://player.vimeo.com:443/video/1", ""),
            format!(r#"<iframe src="{vimeo}" width="640" frameborder="0"></iframe>"#),
            format!(r#"<iframe src="{vimeo}" height="360" frameborder="0"></iframe>"#),
            format!(r#"<iframe src="{vimeo}" width="640" height="360"></iframe>"#),
            r#"<iframe width="640"></iframe>"#.to_owned(),
            r#"<iframe src="/video/1"></iframe>"#.to_owned(),
        ] {
            assert_eq!(render_allowlisted_media_iframe(&payload), None, "{payload}");
        }
    }

    #[test]
    fn player_sizes_are_positive_pixels_or_percentages() {
        for size in ["1", "4096", "640px", "1%", "100%"] {
            assert!(safe_media_dimension(size), "{size}");
        }
        for size in [
            "", "px", "%", "0", "4097", "4097px", "0%", "101%", "99999", "1.5", "-1",
            "10em",
        ] {
            assert!(!safe_media_dimension(size), "{size}");
        }
    }

    #[test]
    fn a_payload_is_one_empty_iframe_without_event_handlers() {
        assert_eq!(
            parse_single_iframe(" <IFRAME SRC=\"a\" allowfullscreen></IFRAME>\n"),
            Some(vec![
                ("src".to_owned(), "a".to_owned()),
                ("allowfullscreen".to_owned(), String::new()),
            ]),
        );
        for payload in [
            "",
            "text",
            "<div></div>",
            "<iframe",
            "<iframe>",
            "<iframe/>",
            "<iframe>text</iframe>",
            "<iframe></div>",
            "<iframe></iframe>text",
            "<iframe></iframe><iframe></iframe>",
            "<iframe onload=\"x\"></iframe>",
            "<iframe src=\"a\" SRC=\"b\"></iframe>",
            "<iframe src=\"a></iframe>",
        ] {
            assert_eq!(parse_single_iframe(payload), None, "{payload}");
        }
    }

    #[test]
    fn a_provider_the_site_switched_off_is_not_rendered() {
        let vimeo = iframe("https://player.vimeo.com/video/1", "");
        let mut settings = EmbedSourceSettings::default();
        assert_eq!(
            render_allowlisted_media_with_settings(&vimeo, &settings),
            Some(format!("<p>{vimeo}</p>")),
        );
        for source in &mut settings.sources {
            source.enabled = source.name != "vimeo";
        }
        assert_eq!(
            render_allowlisted_media_with_settings(&vimeo, &settings),
            None
        );
    }

    #[test]
    fn a_blocked_player_is_replaced_inside_every_element() {
        let player = |src: &str| {
            Element::Embed(Box::new(Embed::Iframe {
                url: Cow::Owned(src.to_owned()),
                html: Cow::Owned(iframe(src, "")),
            }))
        };
        let blocked = player("https://media.example.com/player");
        let allowed = player("https://player.vimeo.com/video/1");
        for (place, wrap) in
            crate::services::render::compat::wikidot_gallery::tests::element_wrappers()
        {
            let mut elements = [wrap(blocked.clone()), wrap(allowed.clone())];
            assert_collects_only_blocked_bibliography_iframe(&elements);
            enforce_wikidot_embed_iframe_allowlist(&mut elements);
            assert_eq!(
                elements,
                [
                    wrap(wikidot_embed_no_match_element()),
                    wrap(allowed.clone())
                ],
                "{place}",
            );
        }
    }

    fn assert_collects_only_blocked_bibliography_iframe(elements: &[Element<'_>]) {
        let mut rewrites = HashMap::new();
        collect_bibliography_embed_iframes(elements, &mut rewrites);
        let blocked = iframe("https://media.example.com/player", "");
        assert_eq!(
            rewrites,
            HashMap::from([(Cow::Borrowed(blocked.as_str()), None)])
        );
    }

    #[test]
    fn colored_text_cannot_carry_a_blocked_player() {
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            ftml::layout::Layout::Wikidot,
        );
        let page_info = ftml::data::PageInfo::dummy();
        let source = concat!(
            r#"##red|a [[embedvideo]]<iframe src="https://media.example.com/player""#,
            r#" width="640" height="360" frameborder="0"></iframe>[[/embedvideo]] b##"#,
        );
        let (mut tree, _) =
            ftml::parse_owned(ftml::tokenize(source), &page_info, &settings).into();
        enforce_wikidot_embed_iframe_allowlist(&mut tree.elements);
        let html = ftml::render::Render::render(
            &ftml::render::html::HtmlRender,
            &tree,
            &page_info,
            &settings,
        )
        .body;
        assert!(html.contains("color: red"), "{html}");
        assert!(!html.contains("media.example.com"), "{html}");
    }

    fn typed_requirement(payload: &str) -> HtmlOutput {
        let source = format!("[[embedvideo]]{payload}[[/embedvideo]]");
        let digest =
            hex::encode(<sha2::Sha256 as sha2::Digest>::digest(source.as_bytes()));
        let video: ftml::tree::EmbedVideo<'static> =
            serde_json::from_value(serde_json::json!({
                "source": source,
                "payload": payload,
                "source-sha256": digest,
            }))
            .unwrap();
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            ftml::layout::Layout::Wikidot,
        );
        let page_info = ftml::data::PageInfo::dummy();
        let (mut tree, _) =
            ftml::parse_owned(ftml::tokenize(""), &page_info, &settings).into();
        tree.elements.push(Element::EmbedVideo(Box::new(video)));
        ftml::render::Render::render(
            &ftml::render::html::HtmlRender,
            &tree,
            &page_info,
            &settings,
        )
    }

    #[test]
    fn a_typed_player_becomes_its_iframe_or_an_error() {
        let vimeo = iframe("https://player.vimeo.com/video/1", "");
        for (payload, expected) in [
            (vimeo.as_str(), format!("<p>{vimeo}</p>")),
            ("nothing", WIKIDOT_EMBED_VIDEO_NO_MATCH.to_owned()),
        ] {
            let mut output = typed_requirement(payload);
            assert!(RenderService::resolve_wikidot_embed_video_requirements(
                &mut output,
            ));
            assert_eq!(output.body, expected);
        }
        let mut repeated = typed_requirement("nothing");
        repeated.body = repeated.body.repeat(2);
        repeated
            .resource_requirements
            .extend(repeated.resource_requirements.clone());
        let body = repeated.body.clone();
        assert!(!RenderService::resolve_wikidot_embed_video_requirements(
            &mut repeated,
        ));
        assert_eq!(repeated.body, body);
    }

    pub(super) fn parse_and_render_wikidot(source: &str) -> String {
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            ftml::layout::Layout::Wikidot,
        );
        let page_info = ftml::data::PageInfo::dummy();
        use crate::services::render::{
            compat::{CompatHtmlFragments, text_fragments::CompatTextFragments},
            ftml_render::{InnerPreparedRenderWikitext, ParsedFtmlRender},
            ftml_user_info::UserInfoSnapshot,
            service::RenderProtectionBundle,
        };

        let mut prepared = InnerPreparedRenderWikitext {
            wikitext: source.to_owned(),
            included_pages: Vec::new(),
            protection: RenderProtectionBundle::new(
                Vec::new(),
                CompatHtmlFragments::new(source),
                CompatTextFragments::new(source),
                Vec::new(),
            ),
            wikidot_embed_iframes: Vec::new(),
            image_captions: Vec::new(),
            timings: Default::default(),
        };
        ftml::preprocess_for_layout(&mut prepared.wikitext, settings.layout);
        let mut parsed = ParsedFtmlRender::parse(prepared, &page_info, &settings, None);
        parsed.prepared.protection.defuse_in_place();
        parsed
            .render(
                &page_info,
                &settings,
                None,
                &UserInfoSnapshot::default(),
                None,
                None,
            )
            .body
    }

    #[test]
    fn footnotes_and_bibliographies_cannot_carry_a_blocked_player() {
        let blocked = iframe("https://media.example.com/player", "");
        let allowed = iframe("https://player.vimeo.com/video/1", "");
        let embed = |payload: &str| format!("[[embedvideo]]{payload}[[/embedvideo]]");
        for source in [
            format!("A[[footnote]]\n{}\n[[/footnote]]", embed(&blocked)),
            format!(
                "[[bibliography]]\n+ Title\n{}\n[[/bibliography]]",
                embed(&blocked)
            ),
            format!("[[toc]]\n+ Head {}", embed(&blocked)),
        ] {
            let html = parse_and_render_wikidot(&source);
            assert!(!html.contains("media.example.com"), "{source}\n{html}");
            assert!(
                html.contains("Sorry, no match for the embedded content."),
                "{source}\n{html}",
            );
        }
        for source in [
            format!("A[[footnote]]\n{}\n[[/footnote]]", embed(&allowed)),
            format!(
                "[[bibliography]]\n+ Title\n{}\n[[/bibliography]]",
                embed(&allowed)
            ),
        ] {
            let html = parse_and_render_wikidot(&source);
            assert!(html.contains("https://player.vimeo.com/video/1"), "{html}");
            assert!(!html.contains("media.example.com"), "{html}");
        }
    }

    #[test]
    fn bibliography_embed_replacement_preserves_crossing_span_wrappers() {
        let blocked = iframe("https://media.example.com/player", "");
        let source = format!(
            "[[span]]\n[[bibliography]]\n: a : b [[embedvideo]]{blocked}[[/embedvideo]]\n[[/bibliography]]\n**\n[[ul]]\n[[li]]\n[[=]]\nx\n[[/=]]\n[[/li]]\n[[/ul]]\n**\n[[/span]]",
        );
        let page_info = ftml::data::PageInfo::dummy();
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            ftml::layout::Layout::Wikidot,
        );
        let (tree, _) =
            ftml::parse_owned(ftml::tokenize(&source), &page_info, &settings).into();
        assert_collects_only_blocked_bibliography_iframe(
            &tree.bibliographies.slice()[0].slice()[0].1,
        );
        assert_eq!(
            parse_and_render_wikidot(&source),
            concat!(
                r#"<div class="bibitems"><div class="title"><span>Bibliography</span></div>"#,
                r#"<div class="bibitem" id="bibitem-1"><span>1. b </span>"#,
                r#"<div class="error-block">Sorry, no match for the embedded content.</div>"#,
                "</div></div><p><span>**<br /></span></p><ul>\n",
                r#"<li><div style="text-align: center;"><span><br />"#,
                "\n<br /></span><p><span>x</span></p></div><span><br /></span></li>\n",
                "</ul><span>**<br /></span>",
            ),
        );
    }

    #[test]
    fn bibliography_rewrites_only_matching_iframe_tags_in_its_markup() {
        let blocked = iframe("https://media.example.com/player", "");
        let allowed =
            iframe("https://player.vimeo.com/video/1", r#" title='a &#150; b'"#);
        let allowed_output =
            iframe("https://player.vimeo.com/video/1", r#" title="a – b""#);
        let mut tree = SyntaxTree::default();
        let mut bibliography = ftml::tree::Bibliography::new();
        bibliography.add(
            Cow::Borrowed("label"),
            vec![
                Element::Embed(Box::new(Embed::Iframe {
                    url: Cow::Borrowed("https://media.example.com/player"),
                    html: Cow::Borrowed(&blocked),
                })),
                Element::Embed(Box::new(Embed::Iframe {
                    url: Cow::Borrowed("https://player.vimeo.com/video/1"),
                    html: Cow::Borrowed(&allowed),
                })),
                Element::Embed(Box::new(Embed::Iframe {
                    url: Cow::Borrowed("https://player.vimeo.com/video/1"),
                    html: Cow::Borrowed(&allowed_output),
                })),
                Element::Embed(Box::new(Embed::Iframe {
                    url: Cow::Borrowed(""),
                    html: Cow::Borrowed(""),
                })),
                Element::Iframe {
                    url: Box::new(Cow::Borrowed("about:blank")),
                    attributes: AttributeMap::new(),
                    source: None,
                },
                Element::Partial(PartialElement::WikidotEmptyInlineOwner),
            ],
        );
        tree.bibliographies.push(bibliography);

        use ftml::render::{Render, html::HtmlRender};

        let rewrites = BibliographyIframeRewrites::collect(&tree, "").unwrap();
        let apply = |body: &mut String| {
            let page = ftml::data::PageInfo::dummy();
            let settings = ftml::settings::WikitextSettings::from_mode(
                ftml::settings::WikitextMode::Page,
                ftml::layout::Layout::Wikidot,
            );
            rewrites.apply(&tree, body, |entry| {
                HtmlRender.render(entry, &page, &settings).body
            });
        };

        let unchanged = "<p><iframe></iframe></p>";
        let mut body = unchanged.to_owned();
        apply(&mut body);
        assert_eq!(body, unchanged);

        let surrounding = format!(
            r#"a < b<!-- {blocked} --><script>{blocked}</script><span title='{blocked} </div>'></span><iframe src="about:blank">text</iframe><iframe></iframe>"#
        );
        let opening = r#"<div class="bibitems"><div>"#;
        let mut body = format!(
            "{opening}{surrounding}<p>{blocked}</p><p>{allowed}</p>{allowed_output}</div></div>{blocked}<!--"
        );
        apply(&mut body);
        assert_eq!(
            body,
            format!(
                "{opening}{surrounding}{WIKIDOT_EMBED_VIDEO_NO_MATCH}<p>{allowed_output}</p>{allowed_output}</div></div>{blocked}<!--"
            ),
        );

        for wrapper in [
            r#"<div class="bibitems"></div>"#,
            r#"<div class="bibitems">"#,
        ] {
            let mut body = format!("{wrapper}{blocked}");
            apply(&mut body);
            assert_eq!(body, format!("{wrapper}{WIKIDOT_EMBED_VIDEO_NO_MATCH}"));
        }
    }

    #[test]
    fn iframe_allowlist_reaches_all_partial_children() {
        use ftml::tree::{RubyText, Tab, TableCell, TableRow};
        use std::num::{NonZeroU32, NonZeroUsize};

        let make_cell = |elements| TableCell {
            header: false,
            column_span: NonZeroU32::MIN,
            align: None,
            attributes: AttributeMap::new(),
            elements,
        };
        let player = |src: &'static str| {
            Element::Embed(Box::new(Embed::Iframe {
                url: Cow::Borrowed(src),
                html: Cow::Owned(iframe(src, "")),
            }))
        };
        let wrap = |elements: Vec<Element<'static>>| {
            let sublist_child = Element::Container(Box::new(Container::new(
                ContainerType::Span,
                elements.clone(),
                AttributeMap::new(),
            )));
            [
                PartialElement::ListItem(ListItem::Elements {
                    attributes: AttributeMap::new(),
                    elements: Box::new(elements.clone()),
                }),
                PartialElement::ListItem(ListItem::SubList {
                    element: Box::new(sublist_child),
                }),
                PartialElement::TableRow(Box::new(TableRow {
                    attributes: AttributeMap::new(),
                    cells: vec![make_cell(elements.clone()), make_cell(elements.clone())],
                })),
                PartialElement::TableCell(Box::new(make_cell(elements.clone()))),
                PartialElement::WikidotFoster(Box::new(elements.clone())),
                PartialElement::WikidotCollapsibleTail(Box::new(elements.clone())),
                PartialElement::Tab(Box::new(Tab {
                    label: Cow::Borrowed("Tab"),
                    elements: elements.clone(),
                    wikidot_label_spans: Vec::new(),
                    wikidot_row_cut: None,
                })),
                PartialElement::RubyText(Box::new(RubyText {
                    attributes: AttributeMap::new(),
                    elements: elements.clone(),
                })),
                PartialElement::WikidotEquationNumber(
                    NonZeroUsize::MIN,
                    Box::new(elements),
                ),
            ]
            .map(Element::Partial)
        };
        let blocked = player("https://media.example.com/player");
        let allowed = player("https://player.vimeo.com/video/1");
        let mut elements = wrap(vec![blocked, allowed.clone()]);
        for element in &elements {
            assert_collects_only_blocked_bibliography_iframe(std::slice::from_ref(
                element,
            ));
        }
        enforce_wikidot_embed_iframe_allowlist(&mut elements);
        assert_eq!(
            elements,
            wrap(vec![wikidot_embed_no_match_element(), allowed])
        );
    }

    #[test]
    fn malformed_list_renders_only_allowlisted_players() {
        let blocked = iframe("https://media.example.com/player", "");
        let allowed = iframe("https://player.vimeo.com/video/1", "");
        let source = format!(
            "* > [[ul]]\n* > [[li]]\n* > [[embedvideo]]{blocked}[[/embedvideo]]\n* > [[embedvideo]]{allowed}[[/embedvideo]]\n* > [[/li]]\n* > [[/ul]]\n",
        );
        let html = parse_and_render_wikidot(&source);
        assert!(!html.contains(&blocked), "{html}");
        assert!(html.contains(WIKIDOT_EMBED_VIDEO_NO_MATCH), "{html}");
        assert!(html.contains(&allowed), "{html}");
    }

    #[test]
    fn code_and_math_opening_elements_cannot_carry_a_blocked_player() {
        let player = |src: &str| {
            Element::Embed(Box::new(Embed::Iframe {
                url: Cow::Owned(src.to_owned()),
                html: Cow::Owned(iframe(src, "")),
            }))
        };
        let blocked = player("https://media.example.com/player");
        let allowed = player("https://player.vimeo.com/video/1");
        let wrap = |opening: Vec<Element<'static>>| {
            [
                Element::Math(Box::new(ftml::tree::MathElement {
                    name: None,
                    latex_source: Cow::Borrowed("x"),
                    environment: None,
                    wikidot_closer_line_br_prefix: false,
                    wikidot_block_open_elements: opening.clone(),
                    wikidot_label_spans: Vec::new(),
                    wikidot_capture_eq: false,
                })),
                Element::Code(Box::new(ftml::tree::CodeBlock {
                    wikidot_block_open_elements: opening,
                    ..Default::default()
                })),
            ]
        };
        let mut elements = wrap(vec![blocked, allowed.clone()]);
        for element in &elements {
            assert_collects_only_blocked_bibliography_iframe(std::slice::from_ref(
                element,
            ));
        }
        enforce_wikidot_embed_iframe_allowlist(&mut elements);
        assert_eq!(
            elements,
            wrap(vec![wikidot_embed_no_match_element(), allowed])
        );
    }

    #[test]
    fn attribute_entities_decode_tolerantly() {
        let vimeo = "https://player.vimeo.com/video/1";
        for (title, expected) in [
            (r#"a &amp; b & c"#, r#"a &amp; b &amp; c"#),
            ("a &nbsp; b &mdash; c", "a \u{a0} b \u{2014} c"),
            ("&#8212; &#x2014; &#38;", "\u{2014} \u{2014} &amp;"),
            ("a &#150; b &#x96; c &#128;", "a – b – c €"),
            ("a&#9;b&#xA;c&#X9;d", "a\tb\nc\td"),
            ("a&Tab;b&NewLine;c", "a\tb\nc"),
            ("&#129; &#13; &#31;", "&amp;#129; &amp;#13; &amp;#31;"),
            ("&unknown; &amp", "&amp;unknown; &amp;amp"),
            ("&a.b; &c-d;", "&amp;a.b; &amp;c-d;"),
            ("&AMP; &quot;q&quot; &apos;", "&amp; &quot;q&quot; '"),
            (
                "&#xD800; &#x110000; &#x; &#; &;",
                "&amp;#xD800; &amp;#x110000; &amp;#x; &amp;#; &amp;;",
            ),
        ] {
            assert_eq!(
                render_allowlisted_media_iframe(&iframe(
                    vimeo,
                    &format!(r#" title="{title}""#),
                )),
                Some(iframe(vimeo, &format!(r#" title="{expected}""#))),
                "{title}",
            );
        }

        let acast = format!("https://embed.acast.com/{HEX_ID}");
        for query in [
            "?episode-order=asc&amp;feed=true",
            "?episode-order=asc&feed=true",
        ] {
            let src = format!("{acast}{query}");
            assert_eq!(
                render_allowlisted_media_iframe(&iframe(&src, "")),
                Some(iframe(
                    &format!("{acast}?episode-order=asc&amp;feed=true"),
                    "",
                )),
                "{src}",
            );
        }
    }

    #[test]
    fn attribute_entities_skip_literal_ampersands() {
        let ampersands = "&".repeat(100_000);
        let literal = format!("{ampersands};");
        assert!(matches!(
            decode_html_attribute_entities(&literal),
            Cow::Borrowed(value) if value == literal
        ));
        assert_eq!(
            decode_html_attribute_entities(&format!("{ampersands}&amp;")),
            format!("{ampersands}&"),
        );
        for (raw, expected) in [
            ("&notanentity;&amp;", "&notanentity;&"),
            ("&foo&amp;", "&foo&"),
            ("&amp; &foo&amp; &notanentity;", "& &foo& &notanentity;"),
        ] {
            assert_eq!(decode_html_attribute_entities(raw), expected);
        }
    }

    #[test]
    fn encoded_and_literal_script_sources_are_suppressed() {
        for src in [
            "javascript&#58;x",
            "java&#9;script&#58;x",
            "vb&#10;script:x",
            "JaVa\tScRiPt:x",
            "VB\nSCRIPT:x",
            "\u{1f} \rjava\rscript:x\u{1f}",
            "\u{0b}vb&#10;script:x",
        ] {
            let script =
                format!(r#"[[embedvideo]]<iframe src="{src}"></iframe>[[/embedvideo]]"#);
            assert_eq!(
                normalize_suppressed_wikidot_embed_videos(&script),
                "[[embedvideo]]\nunsupported\n[[/embedvideo]]",
                "{src:?}",
            );
        }
    }
}
