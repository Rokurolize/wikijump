/*
 * services/file/image_limits.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::error::prelude::{Error, ErrorType, Result};
use crate::services::render::LiteralRegionIndex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageSizeLimits {
    pub max_file_size_bytes: Option<i64>,
    pub max_width: Option<i32>,
    pub max_height: Option<i32>,
}

impl ImageSizeLimits {
    pub fn is_configured(&self) -> bool {
        self.max_file_size_bytes.is_some()
            || self.max_width.is_some()
            || self.max_height.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageDimensions {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddedImageRef {
    pub source: String,
    pub is_external: bool,
    pub declared_width: Option<u32>,
    pub declared_height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageSizeViolation {
    pub source: String,
    pub is_external: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalImageMetadata {
    pub file_size_bytes: Option<i64>,
    pub dimensions: Option<ImageDimensions>,
}

static WIKIDOT_IMAGE_DIRECTIVE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[(?:f[<>]|[=<>])?image[ \t]+(?P<body>[^\]]+)\]\]")
        .expect("image directive regex is valid")
});

static IMAGE_ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?P<key>width|height)\s*=\s*(?:"(?P<dq>[^"]*)"|'(?P<sq>[^']*)'|(?P<bare>[^\s\]]+))"#)
        .expect("image attribute regex is valid")
});

static IMAGE_STYLE_DIM_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?P<key>width|height)\s*:\s*(?P<val>[0-9]+)(?:\.[0-9]+)?px\b")
        .expect("image style dimension regex is valid")
});

pub fn is_image_mime_type(content_type: &str) -> bool {
    content_type
        .split(';')
        .next()
        .map(str::trim)
        .is_some_and(|mime| mime.to_ascii_lowercase().starts_with("image/"))
}

/// Parses pixel dimensions from common raster image headers (PNG, GIF, JPEG,
/// WebP, BMP) without external dependencies or unsafe code.
pub fn parse_image_dimensions(bytes: &[u8]) -> Option<ImageDimensions> {
    parse_png(bytes)
        .or_else(|| parse_gif(bytes))
        .or_else(|| parse_jpeg(bytes))
        .or_else(|| parse_webp(bytes))
        .or_else(|| parse_bmp(bytes))
}

fn parse_png(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.len() < 24
        || &bytes[..8] != b"\x89PNG\r\n\x1a\n"
        || &bytes[12..16] != b"IHDR"
    {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (width > 0 && height > 0).then_some(ImageDimensions { width, height })
}

fn parse_gif(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.len() < 10 || (&bytes[..6] != b"GIF87a" && &bytes[..6] != b"GIF89a") {
        return None;
    }
    let width = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
    let height = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    (width > 0 && height > 0).then_some(ImageDimensions { width, height })
}

fn parse_bmp(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.len() < 26 || &bytes[..2] != b"BM" {
        return None;
    }
    let width =
        i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs();
    let height =
        i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
    (width > 0 && height > 0).then_some(ImageDimensions { width, height })
}

fn parse_jpeg(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 1 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        // Standalone markers without length
        if marker == 0xD8
            || marker == 0xD9
            || marker == 0x01
            || (0xD0..=0xD7).contains(&marker)
        {
            continue;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        // SOF0..SOF3, SOF5..SOF7, SOF9..SOF11, SOF13..SOF15
        let is_sof = matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        );
        if is_sof && seg_len >= 7 {
            let height = u32::from(u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]));
            let width = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
            return (width > 0 && height > 0)
                .then_some(ImageDimensions { width, height });
        }
        i += seg_len;
    }
    None
}

fn parse_webp(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.len() < 30 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    match &bytes[12..16] {
        b"VP8X" => {
            let width = 1
                + (u32::from(bytes[24])
                    | (u32::from(bytes[25]) << 8)
                    | (u32::from(bytes[26]) << 16));
            let height = 1
                + (u32::from(bytes[27])
                    | (u32::from(bytes[28]) << 8)
                    | (u32::from(bytes[29]) << 16));
            Some(ImageDimensions { width, height })
        }
        b"VP8 " => {
            if bytes.len() < 30 || &bytes[23..26] != b"\x9d\x01\x2a" {
                return None;
            }
            let width = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF);
            let height = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF);
            (width > 0 && height > 0).then_some(ImageDimensions { width, height })
        }
        b"VP8L" => {
            if bytes.len() < 25 || bytes[20] != 0x2F {
                return None;
            }
            let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
            let width = (bits & 0x3FFF) + 1;
            let height = ((bits >> 14) & 0x3FFF) + 1;
            Some(ImageDimensions { width, height })
        }
        _ => None,
    }
}

pub fn validate_uploaded_image(
    bytes: &[u8],
    content_type: &str,
    limits: ImageSizeLimits,
    force_override: bool,
    actor_is_moderator: bool,
) -> Result<Option<ImageDimensions>> {
    if !is_image_mime_type(content_type) {
        return Ok(None);
    }

    let dimensions = parse_image_dimensions(bytes);
    if !limits.is_configured() || (force_override && actor_is_moderator) {
        return Ok(dimensions);
    }

    let mut reasons = Vec::new();
    if let Some(max_bytes) = limits.max_file_size_bytes
        && bytes.len() as i64 > max_bytes
    {
        reasons.push(format!(
            "image file size {} bytes exceeds site limit of {} bytes",
            bytes.len(),
            max_bytes
        ));
    }

    if let Some(dims) = dimensions {
        if let Some(max_w) = limits.max_width
            && dims.width > max_w as u32
        {
            reasons.push(format!(
                "image width {}px exceeds site limit of {}px",
                dims.width, max_w
            ));
        }
        if let Some(max_h) = limits.max_height
            && dims.height > max_h as u32
        {
            reasons.push(format!(
                "image height {}px exceeds site limit of {}px",
                dims.height, max_h
            ));
        }
    }

    if !reasons.is_empty() {
        bail!(Error::new(
            reasons.join("; "),
            ErrorType::ImageSizeLimitExceeded { reasons },
        ));
    }

    Ok(dimensions)
}

fn parse_px_value(raw: &str) -> Option<u32> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let number_part = trimmed.strip_suffix("px").unwrap_or(&trimmed).trim();
    if number_part.ends_with('%')
        || number_part.ends_with("em")
        || number_part.ends_with("rem")
        || number_part.ends_with("vw")
        || number_part.ends_with("vh")
    {
        return None;
    }
    number_part.parse::<u32>().ok()
}

pub fn extract_embedded_images(wikitext: &str) -> Vec<EmbeddedImageRef> {
    let literals = LiteralRegionIndex::new_wikidot_module_recognition(wikitext);
    let mut refs = Vec::new();

    for captures in WIKIDOT_IMAGE_DIRECTIVE_REGEX.captures_iter(wikitext) {
        let Some(matched) = captures.get(0) else {
            continue;
        };
        if literals.contains(matched.start()) {
            continue;
        }
        let body = captures["body"].trim();
        let mut parts = body.splitn(2, char::is_whitespace);
        let Some(raw_src) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let attrs = parts.next().unwrap_or("");
        let source = raw_src.trim_matches('"').trim_matches('\'').to_owned();
        let lower = source.to_ascii_lowercase();
        let is_external = lower.starts_with("http://") || lower.starts_with("https://");

        let mut declared_width = None;
        let mut declared_height = None;

        for attr in IMAGE_ATTR_REGEX.captures_iter(attrs) {
            let value = attr
                .name("dq")
                .or_else(|| attr.name("sq"))
                .or_else(|| attr.name("bare"))
                .map(|m| m.as_str())
                .unwrap_or("");
            if let Some(px) = parse_px_value(value) {
                if attr["key"].eq_ignore_ascii_case("width") {
                    declared_width = Some(px);
                } else {
                    declared_height = Some(px);
                }
            }
        }

        for style_dim in IMAGE_STYLE_DIM_REGEX.captures_iter(attrs) {
            if let Ok(px) = style_dim["val"].parse::<u32>() {
                if style_dim["key"].eq_ignore_ascii_case("width")
                    && declared_width.is_none()
                {
                    declared_width = Some(px);
                } else if style_dim["key"].eq_ignore_ascii_case("height")
                    && declared_height.is_none()
                {
                    declared_height = Some(px);
                }
            }
        }

        refs.push(EmbeddedImageRef {
            source,
            is_external,
            declared_width,
            declared_height,
        });
    }

    refs
}

/// Checks embedded images in page or forum-post wikitext against site limits.
/// `external_metadata` can supply probed byte sizes and dimensions for external
/// URLs (e.g. from a cache or caller-provided probe).
pub fn check_embedded_image_limits(
    wikitext: &str,
    limits: ImageSizeLimits,
    external_metadata: &HashMap<String, ExternalImageMetadata>,
) -> Vec<ImageSizeViolation> {
    if !limits.is_configured() {
        return Vec::new();
    }

    let mut violations = Vec::new();
    for img in extract_embedded_images(wikitext) {
        if let (Some(max_w), Some(w)) = (limits.max_width, img.declared_width)
            && w > max_w as u32
        {
            violations.push(ImageSizeViolation {
                source: img.source.clone(),
                is_external: img.is_external,
                reason: format!(
                    "embedded image '{}' width {}px exceeds site limit of {}px",
                    img.source, w, max_w
                ),
            });
        }
        if let (Some(max_h), Some(h)) = (limits.max_height, img.declared_height)
            && h > max_h as u32
        {
            violations.push(ImageSizeViolation {
                source: img.source.clone(),
                is_external: img.is_external,
                reason: format!(
                    "embedded image '{}' height {}px exceeds site limit of {}px",
                    img.source, h, max_h
                ),
            });
        }

        if let Some(meta) = external_metadata.get(&img.source) {
            if let (Some(max_bytes), Some(size)) =
                (limits.max_file_size_bytes, meta.file_size_bytes)
                && size > max_bytes
            {
                violations.push(ImageSizeViolation {
                    source: img.source.clone(),
                    is_external: img.is_external,
                    reason: format!(
                        "external image '{}' file size {} bytes exceeds site limit of {} bytes",
                        img.source, size, max_bytes
                    ),
                });
            }
            if let Some(dims) = meta.dimensions {
                if let Some(max_w) = limits.max_width
                    && dims.width > max_w as u32
                {
                    violations.push(ImageSizeViolation {
                        source: img.source.clone(),
                        is_external: img.is_external,
                        reason: format!(
                            "external image '{}' intrinsic width {}px exceeds site limit of {}px",
                            img.source, dims.width, max_w
                        ),
                    });
                }
                if let Some(max_h) = limits.max_height
                    && dims.height > max_h as u32
                {
                    violations.push(ImageSizeViolation {
                        source: img.source.clone(),
                        is_external: img.is_external,
                        reason: format!(
                            "external image '{}' intrinsic height {}px exceeds site limit of {}px",
                            img.source, dims.height, max_h
                        ),
                    });
                }
            }
        }
    }

    violations
}

pub fn enforce_embedded_image_limits(
    wikitext: &str,
    limits: ImageSizeLimits,
    external_metadata: &HashMap<String, ExternalImageMetadata>,
    force_override: bool,
    actor_is_moderator: bool,
) -> Result<()> {
    if !limits.is_configured() || (force_override && actor_is_moderator) {
        return Ok(());
    }
    let violations = check_embedded_image_limits(wikitext, limits, external_metadata);
    if !violations.is_empty() {
        let reasons = violations.into_iter().map(|v| v.reason).collect::<Vec<_>>();
        bail!(Error::new(
            reasons.join("; "),
            ErrorType::ImageSizeLimitExceeded { reasons },
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_png(width: u32, height: u32) -> Vec<u8> {
        let mut buf = Vec::with_capacity(24);
        buf.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        buf.extend_from_slice(&13u32.to_be_bytes());
        buf.extend_from_slice(b"IHDR");
        buf.extend_from_slice(&width.to_be_bytes());
        buf.extend_from_slice(&height.to_be_bytes());
        buf
    }

    fn minimal_gif(width: u16, height: u16) -> Vec<u8> {
        let mut buf = Vec::with_capacity(10);
        buf.extend_from_slice(b"GIF89a");
        buf.extend_from_slice(&width.to_le_bytes());
        buf.extend_from_slice(&height.to_le_bytes());
        buf
    }

    fn minimal_jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut buf = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08];
        buf.extend_from_slice(&height.to_be_bytes());
        buf.extend_from_slice(&width.to_be_bytes());
        buf.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);
        buf
    }

    fn minimal_webp_vp8x(width: u32, height: u32) -> Vec<u8> {
        let mut buf = vec![0u8; 30];
        buf[0..4].copy_from_slice(b"RIFF");
        buf[8..12].copy_from_slice(b"WEBP");
        buf[12..16].copy_from_slice(b"VP8X");
        let w = width - 1;
        let h = height - 1;
        buf[24] = (w & 0xFF) as u8;
        buf[25] = ((w >> 8) & 0xFF) as u8;
        buf[26] = ((w >> 16) & 0xFF) as u8;
        buf[27] = (h & 0xFF) as u8;
        buf[28] = ((h >> 8) & 0xFF) as u8;
        buf[29] = ((h >> 16) & 0xFF) as u8;
        buf
    }

    #[test]
    fn parses_png_gif_jpeg_and_webp_headers() {
        assert_eq!(
            parse_image_dimensions(&minimal_png(1920, 1080)),
            Some(ImageDimensions {
                width: 1920,
                height: 1080
            })
        );
        assert_eq!(
            parse_image_dimensions(&minimal_gif(640, 480)),
            Some(ImageDimensions {
                width: 640,
                height: 480
            })
        );
        assert_eq!(
            parse_image_dimensions(&minimal_jpeg(800, 600)),
            Some(ImageDimensions {
                width: 800,
                height: 600
            })
        );
        assert_eq!(
            parse_image_dimensions(&minimal_webp_vp8x(1200, 900)),
            Some(ImageDimensions {
                width: 1200,
                height: 900
            })
        );
    }

    #[test]
    fn upload_validation_enforces_limits_and_moderator_override() {
        let png = minimal_png(2000, 1500);
        let limits = ImageSizeLimits {
            max_file_size_bytes: Some(1024),
            max_width: Some(1000),
            max_height: Some(1000),
        };

        let err = validate_uploaded_image(&png, "image/png", limits, false, false)
            .expect_err("oversized upload should fail");
        assert!(matches!(
            err.error_type,
            ErrorType::ImageSizeLimitExceeded { .. }
        ));

        // Non-moderator cannot force override
        let err = validate_uploaded_image(&png, "image/png", limits, true, false)
            .expect_err("non-moderator override must fail");
        assert!(matches!(
            err.error_type,
            ErrorType::ImageSizeLimitExceeded { .. }
        ));

        // Moderator with force override succeeds
        let dims = validate_uploaded_image(&png, "image/png", limits, true, true)
            .expect("moderator override should succeed");
        assert_eq!(
            dims,
            Some(ImageDimensions {
                width: 2000,
                height: 1500
            })
        );

        // Non-images bypass image limits
        assert_eq!(
            validate_uploaded_image(
                &vec![0u8; 5000],
                "application/pdf",
                limits,
                false,
                false
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn embedded_wikitext_checker_catches_oversized_and_external_images() {
        let wikitext = r#"
[[image https://cdn.example.com/huge.png width="1600px" height="900px"]]
[[f>image local.jpg style="width: 500px;"]]
[[code]]
[[image https://ignored.example.com/code.png width="9999px"]]
[[/code]]
"#;
        let limits = ImageSizeLimits {
            max_file_size_bytes: Some(500_000),
            max_width: Some(1200),
            max_height: Some(800),
        };
        let mut ext = HashMap::new();
        ext.insert(
            "https://cdn.example.com/huge.png".to_owned(),
            ExternalImageMetadata {
                file_size_bytes: Some(900_000),
                dimensions: Some(ImageDimensions {
                    width: 2400,
                    height: 1200,
                }),
            },
        );

        let violations = check_embedded_image_limits(wikitext, limits, &ext);
        assert!(violations.iter().any(|v| v.reason.contains("width 1600px")));
        assert!(violations.iter().any(|v| v.reason.contains("height 900px")));
        assert!(violations.iter().any(|v| v.reason.contains("900000 bytes")));
        assert!(
            violations
                .iter()
                .any(|v| v.reason.contains("intrinsic width 2400px"))
        );
        assert!(
            !violations
                .iter()
                .any(|v| v.source.contains("ignored.example.com"))
        );

        // Moderator can force post
        assert!(
            enforce_embedded_image_limits(wikitext, limits, &ext, true, true).is_ok()
        );
        assert!(
            enforce_embedded_image_limits(wikitext, limits, &ext, false, false).is_err()
        );
    }
}
