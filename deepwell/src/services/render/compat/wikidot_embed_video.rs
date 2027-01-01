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

use super::super::embed_settings::EmbedSourceSettings;
use super::super::service::escape_list_pages_html_attr;
use quick_xml::{Reader, escape::resolve_html5_entity, events::Event};
use reqwest::Url;
use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MediaProvider {
    Acast,
    Vimeo,
    YouTube,
}

const WIKIDOT_EMBED_NO_MATCH_BLOCK: &str =
    r#"<div class="error-block">Sorry, no match for the embedded content.</div>"#;
const WIKIDOT_EMBED_NO_MATCH_INLINE: &str =
    r#"<span class="error-inline">Sorry, no match for the embedded content.</span>"#;

pub(in crate::services::render) fn normalize_wikidot_embed_no_match_html(
    html: &mut String,
) {
    if html.contains(WIKIDOT_EMBED_NO_MATCH_INLINE) {
        *html = html.replace(WIKIDOT_EMBED_NO_MATCH_INLINE, WIKIDOT_EMBED_NO_MATCH_BLOCK);
    }
    let wrapped = format!("<p>{WIKIDOT_EMBED_NO_MATCH_BLOCK}</p>");
    if html.contains(&wrapped) {
        *html = html.replace(&wrapped, WIKIDOT_EMBED_NO_MATCH_BLOCK);
    }
}

pub(in crate::services::render) fn render_allowlisted_media(
    payload: &str,
) -> Option<String> {
    render_allowlisted_media_with_settings(payload, &EmbedSourceSettings::default())
}

pub(in crate::services::render) fn render_allowlisted_media_with_settings(
    payload: &str,
    embed_settings: &EmbedSourceSettings,
) -> Option<String> {
    let iframe = render_allowlisted_media_iframe_with_settings(payload, embed_settings)?;
    Some(format!("<p>{iframe}</p>"))
}

pub(in crate::services::render) fn render_allowlisted_media_iframe(
    payload: &str,
) -> Option<String> {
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

pub(in crate::services::render) fn decode_html_attribute_entities(
    raw: &str,
) -> Cow<'_, str> {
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
    use super::*;

    const WIKIDOT_EMBED_VIDEO_NO_MATCH: &str = WIKIDOT_EMBED_NO_MATCH_BLOCK;

    #[test]
    fn blocked_embed_errors_use_unwrapped_error_blocks() {
        let mut html = format!(
            "<p>{WIKIDOT_EMBED_NO_MATCH_INLINE}</p>{WIKIDOT_EMBED_NO_MATCH_INLINE}<p>{WIKIDOT_EMBED_NO_MATCH_BLOCK}</p>"
        );
        normalize_wikidot_embed_no_match_html(&mut html);
        assert_eq!(
            html,
            format!(
                "{WIKIDOT_EMBED_NO_MATCH_BLOCK}{WIKIDOT_EMBED_NO_MATCH_BLOCK}{WIKIDOT_EMBED_NO_MATCH_BLOCK}"
            )
        );
        let preview = parse_and_render_wikidot(concat!(
            "[[embedvideo]]\n",
            r#"<iframe src="https://example.com/" width="320" height="180"></iframe>"#,
            "\n[[/embedvideo]]",
        ));
        assert_eq!(preview, WIKIDOT_EMBED_VIDEO_NO_MATCH, "{preview}");
    }

    #[test]
    fn suppressed_script_sources_fail_closed_in_any_case() {
        let block = |src: &str| {
            format!(
                r#"[[EmbedVideo]]<iframe src="{src}" width="640" height="360" frameborder="0"></iframe>[[/embedvideo]]"#
            )
        };
        for src in ["JavaScript:alert(1)", "VBSCRIPT:x"] {
            let html = parse_and_render_wikidot(&block(src));
            assert!(!html.to_ascii_lowercase().contains("javascript:"), "{html}");
            assert!(!html.to_ascii_lowercase().contains("vbscript:"), "{html}");
            assert!(html.contains(WIKIDOT_EMBED_VIDEO_NO_MATCH), "{html}");
        }
        let allowed = block("https://player.vimeo.com/video/76979871");
        let html = parse_and_render_wikidot(&allowed);
        assert!(
            html.contains("https://player.vimeo.com/video/76979871"),
            "{html}"
        );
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
        let code = parse_and_render_wikidot(&format!("[[code]]\n{script}\n[[/code]]"));
        assert!(code.contains("javascript:x"), "{code}");
        assert!(!code.contains(WIKIDOT_EMBED_VIDEO_NO_MATCH), "{code}");
        let rendered = parse_and_render_wikidot(&script);
        assert!(!rendered.contains("javascript:"), "{rendered}");
        assert!(
            rendered.contains(WIKIDOT_EMBED_VIDEO_NO_MATCH),
            "{rendered}"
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

    fn parse_and_render_wikidot(source: &str) -> String {
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            ftml::layout::Layout::Wikidot,
        );
        let page_info = ftml::data::PageInfo::dummy();
        use crate::services::render::{
            compat::{CompatHtmlFragments, text_fragments::CompatTextFragments},
            ftml_render::{InnerPreparedRenderWikitext, ParsedFtmlRender},
            resource_handle::DeepwellRenderHandle,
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
            image_captions: Vec::new(),
            timings: Default::default(),
        };
        ftml::preprocess_for_layout(&mut prepared.wikitext, settings.layout);
        let mut parsed = ParsedFtmlRender::parse(prepared, &page_info, &settings, None);
        parsed.prepared.protection.defuse_in_place();
        let handle =
            DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[]);
        parsed
            .render(&page_info, &settings, &handle, None, None)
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
            let html = parse_and_render_wikidot(&script);
            assert!(
                html.contains(WIKIDOT_EMBED_VIDEO_NO_MATCH),
                "{src:?}: {html}",
            );
            assert!(!html.contains("<iframe"), "{src:?}: {html}");
        }
    }
}
