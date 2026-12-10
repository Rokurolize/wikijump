/*
 * services/render/primary_image.rs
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

use crate::services::page_meta_tag::PageMetaTag;
use regex::Regex;
use std::sync::LazyLock;

static FIGURE_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<figure\b[^>]*>(?P<body>.*?)</figure>")
        .expect("figure block regex is valid")
});

static FIGCAPTION_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<figcaption\b[^>]*>.*?</figcaption>")
        .expect("figcaption regex is valid")
});

static SCP_IMAGE_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<div\b[^>]*\bclass\s*=\s*(?:"[^"]*\bscp-image-block\b[^"]*"|'[^']*\bscp-image-block\b[^']*')[^>]*>(?P<body>.*?)</div>\s*</div>"#,
    )
    .expect("scp-image-block regex is valid")
});

static SCP_IMAGE_CAPTION_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<div\b[^>]*\bclass\s*=\s*(?:"[^"]*\bscp-image-caption\b[^"]*"|'[^']*\bscp-image-caption\b[^']*')[^>]*>"#,
    )
    .expect("scp-image-caption regex is valid")
});

static IMG_TAG_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<img\b[^>]*>").expect("img tag regex is valid"));

static SRC_ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bsrc\s*=\s*(?:"([^"]+)"|'([^']+)')"#)
        .expect("src attribute regex is valid")
});

static CLASS_ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bclass\s*=\s*(?:"([^"]*)"|'([^']*)')"#)
        .expect("class attribute regex is valid")
});

fn unescape_html_attr(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn is_avatar_or_icon_image(img_tag: &str, src: &str) -> bool {
    let lower_src = src.to_ascii_lowercase();
    if lower_src.contains("avatar.php")
        || lower_src.contains("/avatar")
        || lower_src.starts_with("data:")
    {
        return true;
    }
    if let Some(caps) = CLASS_ATTR_REGEX.captures(img_tag) {
        let class_val = caps
            .get(1)
            .or_else(|| caps.get(2))
            .map_or("", |m| m.as_str())
            .to_ascii_lowercase();
        if class_val.split_whitespace().any(|tok| {
            tok == "avatar"
                || tok == "small"
                || tok == "user-avatar"
                || tok == "printuser-avatar"
        }) {
            return true;
        }
    }
    false
}

fn extract_non_avatar_img_src(fragment: &str) -> Option<String> {
    for img in IMG_TAG_REGEX.find_iter(fragment) {
        let tag = img.as_str();
        let Some(src_caps) = SRC_ATTR_REGEX.captures(tag) else {
            continue;
        };
        let raw_src = src_caps
            .get(1)
            .or_else(|| src_caps.get(2))
            .map_or("", |m| m.as_str())
            .trim();
        if raw_src.is_empty() {
            continue;
        }
        let src = unescape_html_attr(raw_src);
        if !is_avatar_or_icon_image(tag, &src) {
            return Some(src);
        }
    }
    None
}

pub fn extract_auto_primary_image_from_html(html: &str) -> Option<String> {
    let mut captioned_images: Vec<String> = Vec::new();

    for caps in FIGURE_BLOCK_REGEX.captures_iter(html) {
        let body = caps.name("body").map_or("", |m| m.as_str());
        if !FIGCAPTION_REGEX.is_match(body) {
            continue;
        }
        if let Some(src) = extract_non_avatar_img_src(body) {
            captioned_images.push(src);
        }
    }

    for caps in SCP_IMAGE_BLOCK_REGEX.captures_iter(html) {
        let body = caps.name("body").map_or("", |m| m.as_str());
        if !SCP_IMAGE_CAPTION_REGEX.is_match(body) {
            continue;
        }
        if let Some(src) = extract_non_avatar_img_src(body)
            && !captioned_images.contains(&src)
        {
            captioned_images.push(src);
        }
    }

    if captioned_images.len() == 1 {
        captioned_images.into_iter().next()
    } else {
        None
    }
}

pub fn resolve_primary_image(
    override_primary_image: Option<&str>,
    compiled_body_html: &str,
) -> Option<(String, bool)> {
    if let Some(explicit) = override_primary_image
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some((explicit.to_owned(), true));
    }
    extract_auto_primary_image_from_html(compiled_body_html)
        .map(|auto_src| (auto_src, false))
}

pub fn apply_primary_image_meta_tags(
    meta_tags: &mut Vec<PageMetaTag>,
    primary_image: &str,
    is_explicit_override: bool,
) {
    for tag_name in ["og:image", "twitter:image"] {
        if let Some(position) = meta_tags
            .iter()
            .position(|tag| tag.name.eq_ignore_ascii_case(tag_name))
        {
            if is_explicit_override {
                meta_tags[position].content = primary_image.to_owned();
            }
        } else {
            meta_tags.push(PageMetaTag {
                name: tag_name.to_owned(),
                content: primary_image.to_owned(),
                all_pages: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_user_avatars_and_uncaptioned_images() {
        let html = r#"
            <div class="creditRate">
                <span class="printuser avatarhover">
                    <img class="small" src="https://www.wikidot.com/avatar.php?userid=1234" alt="author">
                </span>
            </div>
            <p><img src="/local--files/scp-173/banner.png" alt="banner"></p>
        "#;
        assert_eq!(extract_auto_primary_image_from_html(html), None);
    }

    #[test]
    fn selects_only_captioned_figure_image() {
        let html = r#"
            <span class="printuser"><img class="small" src="https://www.wikidot.com/avatar.php?userid=1"></span>
            <figure class="wj-image-block">
                <img src="/local--files/scp-173/scp-173.jpg" alt="SCP-173">
                <figcaption>SCP-173 in containment</figcaption>
            </figure>
        "#;
        assert_eq!(
            extract_auto_primary_image_from_html(html).as_deref(),
            Some("/local--files/scp-173/scp-173.jpg")
        );
    }

    #[test]
    fn selects_only_scp_image_block_with_caption() {
        let html = r#"
            <div class="scp-image-block block-right" style="width:300px;">
                <img src="/local--files/scp-096/photo.png" style="width:300px;" alt="photo" class="image">
                <div class="scp-image-caption" style="width:300px;">
                    <p>Mountain photograph.</p>
                </div>
            </div>
        "#;
        assert_eq!(
            extract_auto_primary_image_from_html(html).as_deref(),
            Some("/local--files/scp-096/photo.png")
        );
    }

    #[test]
    fn returns_none_when_multiple_captioned_images_exist() {
        let html = r#"
            <figure><img src="/a.jpg"><figcaption>First</figcaption></figure>
            <figure><img src="/b.jpg"><figcaption>Second</figcaption></figure>
        "#;
        assert_eq!(extract_auto_primary_image_from_html(html), None);
    }

    #[test]
    fn explicit_override_takes_precedence_and_updates_existing_meta_tags() {
        let html = r#"
            <figure><img src="/a.jpg"><figcaption>First</figcaption></figure>
            <figure><img src="/b.jpg"><figcaption>Second</figcaption></figure>
        "#;
        let (src, explicit) =
            resolve_primary_image(Some("https://example.com/hero.png"), html)
                .expect("explicit override resolves");
        assert_eq!(src, "https://example.com/hero.png");
        assert!(explicit);

        let mut tags = vec![PageMetaTag {
            name: str!("og:image"),
            content: str!("https://example.com/old.png"),
            all_pages: false,
        }];
        apply_primary_image_meta_tags(&mut tags, &src, explicit);
        assert_eq!(tags.len(), 2);
        assert_eq!(tags[0].content, "https://example.com/hero.png");
        assert_eq!(tags[1].name, "twitter:image");
        assert_eq!(tags[1].content, "https://example.com/hero.png");
    }

    #[test]
    fn auto_primary_image_preserves_existing_og_image_tag() {
        let mut tags = vec![PageMetaTag {
            name: str!("og:image"),
            content: str!("https://example.com/manual-meta.png"),
            all_pages: false,
        }];
        apply_primary_image_meta_tags(&mut tags, "/local--files/p/auto.png", false);
        assert_eq!(tags[0].content, "https://example.com/manual-meta.png");
        assert_eq!(tags[1].name, "twitter:image");
        assert_eq!(tags[1].content, "/local--files/p/auto.png");
    }
}
