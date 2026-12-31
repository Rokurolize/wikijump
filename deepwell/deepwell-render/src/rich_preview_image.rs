/*
 * services/render/rich_preview_image.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use serde::{Deserialize, Serialize};

pub const PREVIEW_IMAGE_WIDTH: u32 = 1200;
pub const PREVIEW_IMAGE_HEIGHT: u32 = 630;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RichPreviewThemeOverride {
    pub background_color: Option<String>,
    pub accent_color: Option<String>,
    pub text_color: Option<String>,
    pub muted_color: Option<String>,
    pub badge_label: Option<String>,
    pub logo_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RichPreviewImageInput {
    pub site_name: String,
    pub page_title: String,
    pub secondary_title: Option<String>,
    pub slug: String,
    pub author: Option<String>,
    pub rating: Option<i64>,
    pub tags: Vec<String>,
    pub excerpt: Option<String>,
    pub site_logo_url: Option<String>,
    pub theme_override: Option<RichPreviewThemeOverride>,
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn sanitize_color(value: Option<&str>, fallback: &str) -> String {
    let Some(raw) = value else {
        return fallback.to_owned();
    };
    let trimmed = raw.trim();
    let is_hex = trimmed.starts_with('#')
        && matches!(trimmed.len(), 4 | 7 | 9)
        && trimmed[1..].chars().all(|c| c.is_ascii_hexdigit());
    if is_hex {
        trimmed.to_owned()
    } else {
        fallback.to_owned()
    }
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in value.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

pub fn render_rich_preview_svg(input: &RichPreviewImageInput) -> String {
    let theme = input.theme_override.as_ref();
    let bg = sanitize_color(theme.and_then(|t| t.background_color.as_deref()), "#16181d");
    let accent = sanitize_color(theme.and_then(|t| t.accent_color.as_deref()), "#b01");
    let text = sanitize_color(theme.and_then(|t| t.text_color.as_deref()), "#f5f7fa");
    let muted = sanitize_color(theme.and_then(|t| t.muted_color.as_deref()), "#a3adbd");

    let site_name = escape_xml(&truncate_chars(&input.site_name, 48));
    let title = escape_xml(&truncate_chars(&input.page_title, 56));
    let subtitle = input
        .secondary_title
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| escape_xml(&truncate_chars(s, 78)));
    let slug = escape_xml(&truncate_chars(&input.slug, 64));
    let badge = theme
        .and_then(|t| t.badge_label.as_deref())
        .filter(|s| !s.trim().is_empty())
        .map(|s| escape_xml(&truncate_chars(s, 28)));

    let mut meta_parts = Vec::new();
    if let Some(author) = input.author.as_deref().filter(|a| !a.trim().is_empty()) {
        meta_parts.push(format!("By {}", truncate_chars(author, 32)));
    }
    if let Some(rating) = input.rating {
        let prefix = if rating >= 0 { "+" } else { "" };
        meta_parts.push(format!("Rating {prefix}{rating}"));
    }
    let meta_line = escape_xml(&meta_parts.join("  •  "));

    let mut tag_markup = String::new();
    let mut x = 72u32;
    for tag in input.tags.iter().take(5) {
        let clean = truncate_chars(tag, 20);
        let width = (clean.chars().count() as u32 * 11 + 28).clamp(64, 240);
        if x + width > 1128 {
            break;
        }
        let escaped = escape_xml(&clean);
        tag_markup.push_str(&format!(
            r##"<rect x="{x}" y="510" width="{width}" height="38" rx="19" fill="{accent}" fill-opacity="0.18" stroke="{accent}" stroke-opacity="0.55" /><text x="{tx}" y="534" fill="{text}" font-family="system-ui, -apple-system, sans-serif" font-size="18" font-weight="600">{escaped}</text>"##,
            tx = x + 14
        ));
        x += width + 12;
    }

    let subtitle_markup = subtitle
        .map(|s| {
            format!(
                r##"<text x="72" y="302" fill="{muted}" font-family="system-ui, -apple-system, sans-serif" font-size="28" font-weight="500">{s}</text>"##
            )
        })
        .unwrap_or_default();

    let badge_markup = badge
        .map(|b| {
            format!(
                r##"<rect x="920" y="54" width="208" height="40" rx="8" fill="{accent}" /><text x="1024" y="80" text-anchor="middle" fill="#ffffff" font-family="system-ui, -apple-system, sans-serif" font-size="18" font-weight="700">{b}</text>"##
            )
        })
        .unwrap_or_default();

    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{PREVIEW_IMAGE_WIDTH}" height="{PREVIEW_IMAGE_HEIGHT}" viewBox="0 0 {PREVIEW_IMAGE_WIDTH} {PREVIEW_IMAGE_HEIGHT}" role="img" aria-label="{title} — {site_name}"><rect width="{PREVIEW_IMAGE_WIDTH}" height="{PREVIEW_IMAGE_HEIGHT}" fill="{bg}" /><rect x="0" y="0" width="18" height="{PREVIEW_IMAGE_HEIGHT}" fill="{accent}" /><text x="72" y="84" fill="{accent}" font-family="system-ui, -apple-system, sans-serif" font-size="26" font-weight="700">{site_name}</text>{badge_markup}<text x="72" y="236" fill="{text}" font-family="system-ui, -apple-system, sans-serif" font-size="58" font-weight="800">{title}</text>{subtitle_markup}<text x="72" y="392" fill="{muted}" font-family="ui-monospace, SFMono-Regular, monospace" font-size="22">/{slug}</text><text x="72" y="456" fill="{text}" font-family="system-ui, -apple-system, sans-serif" font-size="24" font-weight="600">{meta_line}</text>{tag_markup}</svg>"##
    )
}

pub fn rich_preview_meta_tags(
    origin: &str,
    slug: &str,
    title: &str,
) -> Vec<(String, String)> {
    let base = origin.trim_end_matches('/');
    let clean_slug = slug.trim_start_matches('/');
    let image_url = format!("{base}/{clean_slug}/preview-image.svg");
    vec![
        ("og:image".to_owned(), image_url.clone()),
        ("og:image:type".to_owned(), "image/svg+xml".to_owned()),
        ("og:image:width".to_owned(), PREVIEW_IMAGE_WIDTH.to_string()),
        (
            "og:image:height".to_owned(),
            PREVIEW_IMAGE_HEIGHT.to_string(),
        ),
        ("og:image:alt".to_owned(), title.to_owned()),
        ("twitter:card".to_owned(), "summary_large_image".to_owned()),
        ("twitter:image".to_owned(), image_url),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_escaped_svg_with_theme_overrides() {
        let svg = render_rich_preview_svg(&RichPreviewImageInput {
            site_name: "SCP Foundation".to_owned(),
            page_title: "SCP-173 <Sculpture>".to_owned(),
            secondary_title: Some("The Original".to_owned()),
            slug: "scp-173".to_owned(),
            author: Some("Moto42".to_owned()),
            rating: Some(920),
            tags: vec!["euclid".to_owned(), "scp".to_owned()],
            excerpt: None,
            site_logo_url: None,
            theme_override: Some(RichPreviewThemeOverride {
                background_color: Some("#112233".to_owned()),
                accent_color: Some("#00aa88".to_owned()),
                text_color: None,
                muted_color: None,
                badge_label: Some("GoI Format".to_owned()),
                logo_url: None,
            }),
        });
        assert!(svg.starts_with("<svg "));
        assert!(svg.contains("SCP-173 &lt;Sculpture&gt;"));
        assert!(svg.contains("#112233"));
        assert!(svg.contains("#00aa88"));
        assert!(svg.contains("GoI Format"));
        assert!(svg.contains("Rating +920"));
        assert!(svg.contains("euclid"));
    }

    #[test]
    fn rejects_invalid_theme_colors() {
        let svg = render_rich_preview_svg(&RichPreviewImageInput {
            site_name: "Wiki".to_owned(),
            page_title: "Test".to_owned(),
            secondary_title: None,
            slug: "test".to_owned(),
            author: None,
            rating: None,
            tags: vec![],
            excerpt: None,
            site_logo_url: None,
            theme_override: Some(RichPreviewThemeOverride {
                background_color: Some("red;\" onload=\"alert(1)".to_owned()),
                accent_color: None,
                text_color: None,
                muted_color: None,
                badge_label: None,
                logo_url: None,
            }),
        });
        assert!(!svg.contains("onload"));
        assert!(svg.contains("#16181d"));
    }

    #[test]
    fn builds_open_graph_and_twitter_meta_tags() {
        let tags = rich_preview_meta_tags(
            "https://scp-wiki.wikijump.com/",
            "scp-173",
            "SCP-173",
        );
        assert!(tags.iter().any(|(k, v)| k == "og:image"
            && v == "https://scp-wiki.wikijump.com/scp-173/preview-image.svg"));
        assert!(
            tags.iter()
                .any(|(k, v)| k == "twitter:card" && v == "summary_large_image")
        );
    }

    #[test]
    fn long_values_are_shortened_and_tags_stop_at_the_edge() {
        let svg = render_rich_preview_svg(&RichPreviewImageInput {
            site_name: "Site".to_owned(),
            page_title: "T".repeat(57),
            slug: "slug".to_owned(),
            tags: (0..5)
                .map(|index| format!("{index}{}", "t".repeat(24)))
                .collect(),
            secondary_title: None,
            author: None,
            rating: None,
            excerpt: None,
            site_logo_url: None,
            theme_override: None,
        });

        assert!(svg.contains(&format!(">{}…<", "T".repeat(56))), "{svg}");
        assert!(svg.contains(&format!(">0{}…<", "t".repeat(19))), "{svg}");
        assert_eq!(svg.matches(r#"y="510""#).count(), 4, "{svg}");
    }
}
