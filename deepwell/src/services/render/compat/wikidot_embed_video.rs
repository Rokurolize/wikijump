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
use crate::services::render::ascii_search::{
    contains_any_ignore_ascii_case, contains_ignore_ascii_case,
};
use ftml::render::html::HtmlOutput;
use ftml::tree::{AttributeMap, Container, ContainerType, Element, Embed};
use quick_xml::{Reader, events::Event};
use regex::Regex;
use reqwest::Url;
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::LazyLock;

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
    if !contains_ignore_ascii_case(wikitext, "embedvideo")
        || !contains_any_ignore_ascii_case(wikitext, &["javascript:", "vbscript:"])
    {
        return Cow::Borrowed(wikitext);
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let mut out = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    let mut changed = false;

    for captures in WIKIDOT_EMBED_VIDEO_BLOCK_REGEX.captures_iter(wikitext) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let body = captures.name("body").map_or("", |m| m.as_str());
        let is_suppressed = parse_single_iframe(body).is_some_and(|attrs| {
            attrs.iter().any(|(key, value)| {
                if key != "src" {
                    return false;
                }
                let trimmed = value.trim();
                trimmed
                    .get(.."javascript:".len())
                    .is_some_and(|p| p.eq_ignore_ascii_case("javascript:"))
                    || trimmed
                        .get(.."vbscript:".len())
                        .is_some_and(|p| p.eq_ignore_ascii_case("vbscript:"))
            })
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

/// Enforces Deepwell's fail-closed media provider allowlist and attribute
/// escaping on direct `Embed::Iframe` nodes emitted by FTML in Wikidot layout.
pub(in crate::services::render) fn enforce_wikidot_embed_iframe_allowlist(
    elements: &mut [Element<'static>],
) {
    for element in elements {
        match element {
            Element::Container(container) => {
                let ctype = container.ctype();
                if ctype == ContainerType::Paragraph
                    && container.elements().len() == 1
                    && let Element::Embed(embed) = &container.elements()[0]
                    && let Embed::Iframe { url, html } = embed.as_ref()
                {
                    let (url, raw_html) = (url.clone(), html.as_ref());
                    if let Some(sanitized) = render_allowlisted_media_iframe(raw_html) {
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
                    continue;
                }

                let attributes = container.attributes().clone();
                let mut children: Vec<Element<'static>> = std::mem::replace(
                    container.as_mut(),
                    Container::new(ctype, Vec::new(), AttributeMap::new()),
                )
                .into();
                enforce_wikidot_embed_iframe_allowlist(&mut children);
                *container.as_mut() = Container::new(ctype, children, attributes);
            }
            Element::Embed(embed) => {
                if let Embed::Iframe { html, .. } = embed.as_mut() {
                    if let Some(sanitized) =
                        render_allowlisted_media_iframe(html.as_ref())
                    {
                        *html = Cow::Owned(sanitized);
                    } else {
                        *element = wikidot_embed_no_match_element();
                    }
                }
            }
            Element::Anchor { elements, .. } => {
                enforce_wikidot_embed_iframe_allowlist(elements);
            }
            Element::Collapsible(collapsible) => {
                enforce_wikidot_embed_iframe_allowlist(&mut collapsible.elements);
                enforce_wikidot_embed_iframe_allowlist(
                    &mut collapsible.wikidot_block_open_elements,
                );
            }
            Element::WikidotBlockFrame(frame) => {
                enforce_wikidot_embed_iframe_allowlist(&mut frame.children);
            }
            Element::TabView(tabs) => {
                for tab in tabs {
                    enforce_wikidot_embed_iframe_allowlist(tab.elements_mut());
                }
            }
            Element::Table(table) => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        enforce_wikidot_embed_iframe_allowlist(&mut cell.elements);
                    }
                }
            }
            Element::List { items, .. } => {
                for item in items.iter_mut() {
                    match item {
                        ftml::tree::ListItem::Elements { elements, .. } => {
                            enforce_wikidot_embed_iframe_allowlist(elements);
                        }
                        ftml::tree::ListItem::SubList { element } => {
                            enforce_wikidot_embed_iframe_allowlist(std::slice::from_mut(
                                element.as_mut(),
                            ));
                        }
                    }
                }
            }
            Element::DefinitionList(items) => {
                for item in items {
                    enforce_wikidot_embed_iframe_allowlist(&mut item.key_elements);
                    enforce_wikidot_embed_iframe_allowlist(&mut item.value_elements);
                }
            }
            _ => {}
        }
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
        let value = attribute.value.as_ref().to_owned();
        attributes.push((key, value));
    }

    let Event::End(end) = reader.read_event().ok()? else {
        return None;
    };
    if !end.name().as_ref().eq_ignore_ascii_case("iframe") {
        return None;
    }
    if !matches!(reader.read_event().ok()?, Event::Eof) {
        return None;
    }
    Some(attributes)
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

    match url.host_str()? {
        "www.youtube.com" if valid_youtube_url(url) => Some(MediaProvider::YouTube),
        "player.vimeo.com" if valid_vimeo_url(url) => Some(MediaProvider::Vimeo),
        "embed.acast.com" if valid_acast_url(url) => Some(MediaProvider::Acast),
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
    use super::*;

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
        ];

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
    }
}
