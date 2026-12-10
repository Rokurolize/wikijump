/*
 * services/blob/tinyavatar.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use std::io::ErrorKind;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

pub const TINYAVATAR_MAX_DIMENSION: u32 = 32;
pub const TINYAVATAR_RESIZE_GEOMETRY: &str = "32x32>";
const TINYAVATAR_MEMORY_LIMIT: &str = "64MiB";
const TINYAVATAR_MAP_LIMIT: &str = "128MiB";
const TINYAVATAR_DISK_LIMIT: &str = "128MiB";
const TINYAVATAR_TIME_LIMIT_SECS: &str = "5";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TinyavatarOutput {
    pub bytes: Vec<u8>,
    pub mime: String,
}

pub fn normalize_mime(mime: &str) -> String {
    mime.split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

pub fn is_svg_mime(mime: &str) -> bool {
    normalize_mime(mime) == "image/svg+xml"
}

fn imagemagick_format_for_mime(mime: &str) -> Option<(&'static str, &'static str)> {
    match normalize_mime(mime).as_str() {
        "image/png" => Some(("png", "image/png")),
        "image/jpeg" => Some(("jpeg", "image/jpeg")),
        "image/webp" => Some(("webp", "image/webp")),
        "image/gif" => Some(("gif", "image/gif")),
        _ => None,
    }
}

pub fn is_shrinkable_avatar_mime(mime: &str) -> bool {
    imagemagick_format_for_mime(mime).is_some()
}

fn imagemagick_binary() -> &'static str {
    if std::path::Path::new("/usr/bin/magick").exists() {
        "magick"
    } else {
        "convert"
    }
}

pub async fn generate_tinyavatar_bytes(
    mime: &str,
    data: &[u8],
) -> Result<Option<TinyavatarOutput>> {
    if is_svg_mime(mime) {
        return Ok(None);
    }

    let Some((format, canonical_mime)) = imagemagick_format_for_mime(mime) else {
        return Ok(None);
    };

    if data.is_empty() {
        bail!(Error::new(
            "cannot generate tinyavatar from empty image data",
            ErrorType::Blob,
        ));
    }

    let make_error =
        || Error::new("failed to generate tinyavatar image", ErrorType::Blob);

    let input_spec = format!("{format}:-");
    let output_spec = format!("{format}:-");
    let mut command = Command::new(imagemagick_binary());
    command
        .arg("-limit")
        .arg("memory")
        .arg(TINYAVATAR_MEMORY_LIMIT)
        .arg("-limit")
        .arg("map")
        .arg(TINYAVATAR_MAP_LIMIT)
        .arg("-limit")
        .arg("disk")
        .arg(TINYAVATAR_DISK_LIMIT)
        .arg("-limit")
        .arg("time")
        .arg(TINYAVATAR_TIME_LIMIT_SECS)
        .arg("-limit")
        .arg("thread")
        .arg("1")
        .arg(&input_spec);

    if format == "gif" {
        command.arg("-coalesce");
    }

    command
        .arg("-strip")
        .arg("-resize")
        .arg(TINYAVATAR_RESIZE_GEOMETRY)
        .arg(&output_spec)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            warn!("ImageMagick binary is unavailable; falling back to original avatar");
            return Ok(None);
        }
        Err(error) => return Err(error).or_raise(make_error),
    };

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(data).await.or_raise(make_error)?;
        stdin.shutdown().await.or_raise(make_error)?;
    }

    let output = child.wait_with_output().await.or_raise(make_error)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(Error::new(
            format!("tinyavatar resize failed: {}", stderr.trim()),
            ErrorType::Blob,
        ));
    }

    if output.stdout.is_empty() {
        bail!(Error::new(
            "tinyavatar resize produced empty output",
            ErrorType::Blob,
        ));
    }

    Ok(Some(TinyavatarOutput {
        bytes: output.stdout,
        mime: canonical_mime.to_owned(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
        if bytes.len() < 24 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
            return None;
        }
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        Some((width, height))
    }

    async fn create_test_png(width: u32, height: u32) -> Option<Vec<u8>> {
        let output = Command::new(imagemagick_binary())
            .arg("-size")
            .arg(format!("{width}x{height}"))
            .arg("xc:#336699")
            .arg("png:-")
            .output()
            .await
            .ok()?;
        output.status.success().then_some(output.stdout)
    }

    #[tokio::test]
    async fn svg_avatars_skip_shrinking() {
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"128\" height=\"128\"></svg>";
        let result = generate_tinyavatar_bytes("image/svg+xml; charset=utf-8", svg)
            .await
            .expect("SVG tinyavatar check should succeed");
        assert_eq!(result, None);
    }

    #[tokio::test]
    async fn raster_png_avatar_is_resized_to_32x32_max() {
        let Some(png) = create_test_png(128, 64).await else {
            return;
        };
        assert_eq!(png_dimensions(&png), Some((128, 64)));

        let tiny = generate_tinyavatar_bytes("image/png; charset=binary", &png)
            .await
            .expect("tinyavatar generation should succeed")
            .expect("raster PNG should produce a tinyavatar");

        assert_eq!(tiny.mime, "image/png");
        let (width, height) =
            png_dimensions(&tiny.bytes).expect("output should be a valid PNG");
        assert!(width <= TINYAVATAR_MAX_DIMENSION);
        assert!(height <= TINYAVATAR_MAX_DIMENSION);
        assert_eq!((width, height), (32, 16));
    }

    #[tokio::test]
    async fn small_png_avatar_is_not_upscaled() {
        let Some(png) = create_test_png(16, 12).await else {
            return;
        };

        let tiny = generate_tinyavatar_bytes("image/png", &png)
            .await
            .expect("tinyavatar generation should succeed")
            .expect("raster PNG should produce a tinyavatar");

        assert_eq!(png_dimensions(&tiny.bytes), Some((16, 12)));
    }

    #[tokio::test]
    async fn corrupt_image_is_rejected() {
        if !std::path::Path::new("/usr/bin/magick").exists()
            && !std::path::Path::new("/usr/bin/convert").exists()
        {
            return;
        }
        let error = generate_tinyavatar_bytes("image/png", b"not-a-valid-png").await;
        assert!(error.is_err());
    }
}
