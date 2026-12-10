/*
 * services/media_proxy/service.rs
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

use super::structs::{MediaProxySignedUrl, MediaProxyVerifyOutput, ProxiedMediaOutput};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use data_encoding::BASE64URL_NOPAD;
use regex::{Captures, Regex};
use reqwest::Url;
use sha2::{Digest, Sha256};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::process::Stdio;
use std::sync::LazyLock;
use subtle::ConstantTimeEq;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

pub const DEFAULT_MEDIA_PROXY_PATH: &str = "/-/media-proxy";
pub const MEDIA_PROXY_MAX_DIMENSION: u32 = 1280;
pub const MEDIA_PROXY_MAX_INPUT_BYTES: usize = 10 * 1024 * 1024;
const MEDIA_PROXY_MEMORY_LIMIT: &str = "128MiB";
const MEDIA_PROXY_MAP_LIMIT: &str = "256MiB";
const MEDIA_PROXY_DISK_LIMIT: &str = "256MiB";
const MEDIA_PROXY_TIME_LIMIT_SECS: &str = "8";

static IMG_SRC_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(<img\b[^>]*?\bsrc\s*=\s*)(?:"([^"]*)"|'([^']*)')"#)
        .expect("img src regex is valid")
});

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut o_key_pad = [0x5cu8; BLOCK_SIZE];
    let mut i_key_pad = [0x36u8; BLOCK_SIZE];
    for index in 0..BLOCK_SIZE {
        o_key_pad[index] ^= key_block[index];
        i_key_pad[index] ^= key_block[index];
    }

    let mut inner = Sha256::new();
    inner.update(i_key_pad);
    inner.update(message);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(o_key_pad);
    outer.update(inner_hash);
    outer.finalize().into()
}

fn is_disallowed_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    let is_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 0b0100_0000;
    let is_benchmark = octets[0] == 198 && (octets[1] == 18 || octets[1] == 19);
    let is_reserved = octets[0] >= 240;
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || is_cgnat
        || is_benchmark
        || is_reserved
}

fn is_disallowed_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_disallowed_ipv4(mapped);
    }
    let first = ip.segments()[0];
    let is_ula = (first & 0xfe00) == 0xfc00;
    let is_link_local = (first & 0xffc0) == 0xfe80;
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || is_ula
        || is_link_local
}

fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_disallowed_ipv4(v4),
        IpAddr::V6(v6) => is_disallowed_ipv6(v6),
    }
}

fn is_disallowed_host(host: &str) -> bool {
    let normalized = host.trim_end_matches('.').to_ascii_lowercase();
    normalized.is_empty()
        || normalized == "localhost"
        || normalized.ends_with(".localhost")
        || normalized.ends_with(".local")
        || normalized.ends_with(".internal")
        || normalized == "metadata.google.internal"
}

pub fn validate_proxy_target_url(raw_url: &str) -> Result<String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|_| {
        Error::new("media proxy URL is not a valid URL", ErrorType::BadRequest)
    })?;

    match parsed.scheme() {
        "http" | "https" => {}
        _ => {
            bail!(Error::new(
                "media proxy only permits http and https URLs",
                ErrorType::BadRequest,
            ));
        }
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!(Error::new(
            "media proxy URLs must not contain embedded credentials",
            ErrorType::BadRequest,
        ));
    }

    let Some(host) = parsed.host_str() else {
        bail!(Error::new(
            "media proxy URL must include a host",
            ErrorType::BadRequest,
        ));
    };

    let host_unbracketed = host.trim_start_matches('[').trim_end_matches(']');
    if is_disallowed_host(host_unbracketed) {
        bail!(Error::new(
            "media proxy target host is not permitted",
            ErrorType::BadRequest,
        ));
    }
    if let Ok(ip) = host_unbracketed.parse::<IpAddr>()
        && is_disallowed_ip(ip)
    {
        bail!(Error::new(
            "media proxy target IP address is not permitted",
            ErrorType::BadRequest,
        ));
    }

    Ok(parsed.into())
}

fn percent_encode_query_value(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(char::from(byte));
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }
    encoded
}

pub fn sign_media_proxy_url(
    base_path: &str,
    raw_url: &str,
    secret: &[u8],
) -> Result<MediaProxySignedUrl> {
    let target_url = validate_proxy_target_url(raw_url)?;
    let mac = hmac_sha256(secret, target_url.as_bytes());
    let signature = BASE64URL_NOPAD.encode(&mac);
    let encoded_url = percent_encode_query_value(&target_url);
    let proxy_url = format!("{base_path}?url={encoded_url}&sig={signature}");
    Ok(MediaProxySignedUrl {
        proxy_url,
        target_url,
        signature,
    })
}

pub fn verify_media_proxy_token(
    raw_url: &str,
    signature: &str,
    secret: &[u8],
) -> Result<MediaProxyVerifyOutput> {
    let target_url = validate_proxy_target_url(raw_url)?;
    let expected = hmac_sha256(secret, target_url.as_bytes());
    let valid = match BASE64URL_NOPAD.decode(signature.as_bytes()) {
        Ok(provided) if provided.len() == expected.len() => {
            bool::from(provided.ct_eq(&expected))
        }
        _ => false,
    };
    Ok(MediaProxyVerifyOutput { valid, target_url })
}

fn decode_basic_html_entities(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn escape_html_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn extract_external_media_urls(html: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for captures in IMG_SRC_REGEX.captures_iter(html) {
        let raw = captures
            .get(2)
            .or_else(|| captures.get(3))
            .map(|matched| decode_basic_html_entities(matched.as_str()))
            .unwrap_or_default();
        if raw.starts_with("http://") || raw.starts_with("https://") {
            urls.push(raw);
        }
    }
    urls
}

pub fn rewrite_message_html_media(html: &str, base_path: &str, secret: &[u8]) -> String {
    IMG_SRC_REGEX
        .replace_all(html, |captures: &Captures<'_>| {
            let prefix = captures.get(1).map(|m| m.as_str()).unwrap_or("");
            let (quote, raw_attr) = if let Some(double_quoted) = captures.get(2) {
                ('"', double_quoted.as_str())
            } else if let Some(single_quoted) = captures.get(3) {
                ('\'', single_quoted.as_str())
            } else {
                return captures[0].to_owned();
            };

            let decoded = decode_basic_html_entities(raw_attr);
            if !(decoded.starts_with("http://") || decoded.starts_with("https://")) {
                return captures[0].to_owned();
            }

            match sign_media_proxy_url(base_path, &decoded, secret) {
                Ok(signed) => {
                    format!(
                        "{prefix}{quote}{}{quote}",
                        escape_html_attr(&signed.proxy_url)
                    )
                }
                Err(_) => format!("{prefix}{quote}{quote}"),
            }
        })
        .into_owned()
}

fn proxied_image_format(mime: &str) -> Option<(&'static str, &'static str)> {
    let normalized = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match normalized.as_str() {
        "image/png" => Some(("png", "image/png")),
        "image/jpeg" => Some(("jpeg", "image/jpeg")),
        "image/webp" => Some(("webp", "image/webp")),
        "image/gif" => Some(("gif", "image/gif")),
        _ => None,
    }
}

fn imagemagick_binary() -> &'static str {
    if std::path::Path::new("/usr/bin/magick").exists() {
        "magick"
    } else {
        "convert"
    }
}

pub async fn compress_proxied_image(
    mime: &str,
    data: &[u8],
    max_dimension: u32,
) -> Result<ProxiedMediaOutput> {
    let Some((format, canonical_mime)) = proxied_image_format(mime) else {
        bail!(Error::new(
            format!("media proxy does not support content type '{mime}'"),
            ErrorType::BadRequest,
        ));
    };

    if data.is_empty() {
        bail!(Error::new(
            "media proxy input image is empty",
            ErrorType::BadRequest,
        ));
    }

    if data.len() > MEDIA_PROXY_MAX_INPUT_BYTES {
        bail!(Error::new(
            format!(
                "media proxy input exceeds maximum size of {} bytes",
                MEDIA_PROXY_MAX_INPUT_BYTES
            ),
            ErrorType::BlobTooBig,
        ));
    }

    let make_error = || Error::new("failed to compress proxied media", ErrorType::Blob);
    let dimension = max_dimension.clamp(1, MEDIA_PROXY_MAX_DIMENSION);
    let geometry = format!("{dimension}x{dimension}>");
    let input_spec = format!("{format}:-");
    let output_spec = format!("{format}:-");

    let mut command = Command::new(imagemagick_binary());
    command
        .arg("-limit")
        .arg("memory")
        .arg(MEDIA_PROXY_MEMORY_LIMIT)
        .arg("-limit")
        .arg("map")
        .arg(MEDIA_PROXY_MAP_LIMIT)
        .arg("-limit")
        .arg("disk")
        .arg(MEDIA_PROXY_DISK_LIMIT)
        .arg("-limit")
        .arg("time")
        .arg(MEDIA_PROXY_TIME_LIMIT_SECS)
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
        .arg(&geometry)
        .arg(&output_spec)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(ProxiedMediaOutput {
                bytes: data.to_vec(),
                mime: canonical_mime.to_owned(),
            });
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
            format!("media proxy compression failed: {}", stderr.trim()),
            ErrorType::Blob,
        ));
    }

    if output.stdout.is_empty() {
        bail!(Error::new(
            "media proxy compression produced empty output",
            ErrorType::Blob,
        ));
    }

    Ok(ProxiedMediaOutput {
        bytes: output.stdout,
        mime: canonical_mime.to_owned(),
    })
}

#[derive(Debug)]
pub struct MediaProxyService;

impl MediaProxyService {
    pub fn signing_key(ctx: &ServiceContext<'_>) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(b"wikijump-media-proxy-v1:");
        if let Ok(secret) = std::env::var("DEEPWELL_MEDIA_PROXY_SECRET")
            && !secret.is_empty()
        {
            hasher.update(secret.as_bytes());
        } else if let Ok(rpc_token) = std::env::var("DEEPWELL_RPC_TOKEN")
            && !rpc_token.is_empty()
        {
            hasher.update(rpc_token.as_bytes());
        } else {
            hasher.update(ctx.config().main_domain.as_bytes());
        }
        hasher.finalize().into()
    }

    pub fn sign_url(
        ctx: &ServiceContext<'_>,
        raw_url: &str,
    ) -> Result<MediaProxySignedUrl> {
        let key = Self::signing_key(ctx);
        sign_media_proxy_url(DEFAULT_MEDIA_PROXY_PATH, raw_url, &key)
    }

    pub fn verify_url(
        ctx: &ServiceContext<'_>,
        raw_url: &str,
        signature: &str,
    ) -> Result<MediaProxyVerifyOutput> {
        let key = Self::signing_key(ctx);
        verify_media_proxy_token(raw_url, signature, &key)
    }

    pub fn rewrite_message_html(ctx: &ServiceContext<'_>, html: &str) -> String {
        let key = Self::signing_key(ctx);
        rewrite_message_html_media(html, DEFAULT_MEDIA_PROXY_PATH, &key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_SECRET: &[u8] = b"test-media-proxy-secret-key";

    #[test]
    fn validate_proxy_target_url_allows_public_http_and_https() {
        assert_eq!(
            validate_proxy_target_url("https://example.com/images/cat.png")
                .expect("public https URL should be allowed"),
            "https://example.com/images/cat.png"
        );
        assert_eq!(
            validate_proxy_target_url("http://cdn.example.org/pic.jpg?v=1")
                .expect("public http URL should be allowed"),
            "http://cdn.example.org/pic.jpg?v=1"
        );
    }

    #[test]
    fn validate_proxy_target_url_blocks_ssrf_and_non_http_schemes() {
        for blocked in [
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
            "file:///etc/passwd",
            "http://localhost/secret.png",
            "http://sub.localhost/secret.png",
            "http://127.0.0.1/secret.png",
            "http://10.0.0.5/internal.png",
            "http://172.16.0.1/internal.png",
            "http://192.168.1.1/internal.png",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]/secret.png",
            "http://[fe80::1]/secret.png",
            "http://[fc00::1]/secret.png",
            "https://user:pass@example.com/image.png",
            "http://metadata.google.internal/computeMetadata/v1/",
        ] {
            assert!(
                validate_proxy_target_url(blocked).is_err(),
                "expected URL to be rejected: {blocked}",
            );
        }
    }

    #[test]
    fn sign_and_verify_round_trip_and_reject_tampering() {
        let signed = sign_media_proxy_url(
            DEFAULT_MEDIA_PROXY_PATH,
            "https://example.com/photo.png?size=large",
            TEST_SECRET,
        )
        .expect("signing should succeed");

        assert!(signed.proxy_url.starts_with("/-/media-proxy?url="));
        assert!(signed.proxy_url.contains("&sig="));

        let verified =
            verify_media_proxy_token(&signed.target_url, &signed.signature, TEST_SECRET)
                .expect("verification should succeed");
        assert!(verified.valid);

        let tampered_url = verify_media_proxy_token(
            "https://example.com/other.png",
            &signed.signature,
            TEST_SECRET,
        )
        .expect("verification should return invalid");
        assert!(!tampered_url.valid);

        let wrong_secret = verify_media_proxy_token(
            &signed.target_url,
            &signed.signature,
            b"different-secret",
        )
        .expect("verification should return invalid");
        assert!(!wrong_secret.valid);
    }

    #[test]
    fn rewrite_message_html_proxies_external_images_only() {
        let html = concat!(
            r#"<p>External: <img src="https://example.com/a.png?x=1&amp;y=2" alt="a"></p>"#,
            r#"<p>Relative: <img src="/local--files/start/b.png" alt="b"></p>"#,
            r#"<p>Blocked: <img src="http://127.0.0.1/c.png" alt="c"></p>"#,
        );

        let extracted = extract_external_media_urls(html);
        assert_eq!(
            extracted,
            vec![
                "https://example.com/a.png?x=1&y=2".to_owned(),
                "http://127.0.0.1/c.png".to_owned(),
            ]
        );

        let rewritten =
            rewrite_message_html_media(html, DEFAULT_MEDIA_PROXY_PATH, TEST_SECRET);
        assert!(rewritten.contains(r#"src="/-/media-proxy?url=https%3A%2F%2Fexample.com%2Fa.png%3Fx%3D1%26y%3D2&amp;sig="#));
        assert!(rewritten.contains(r#"src="/local--files/start/b.png""#));
        assert!(!rewritten.contains("127.0.0.1"));
        assert!(rewritten.contains(r#"<img src="" alt="c">"#));
    }

    #[tokio::test]
    async fn compress_proxied_image_resizes_and_rejects_svg() {
        let svg_err = compress_proxied_image("image/svg+xml", b"<svg/>", 64).await;
        assert!(svg_err.is_err());

        let output = Command::new(imagemagick_binary())
            .arg("-size")
            .arg("200x100")
            .arg("xc:#123456")
            .arg("png:-")
            .output()
            .await
            .ok();
        let Some(output) = output.filter(|out| out.status.success()) else {
            return;
        };

        let compressed = compress_proxied_image("image/png", &output.stdout, 64)
            .await
            .expect("compression should succeed");
        assert_eq!(compressed.mime, "image/png");
        assert!(compressed.bytes.len() >= 24);
        let width = u32::from_be_bytes([
            compressed.bytes[16],
            compressed.bytes[17],
            compressed.bytes[18],
            compressed.bytes[19],
        ]);
        let height = u32::from_be_bytes([
            compressed.bytes[20],
            compressed.bytes[21],
            compressed.bytes[22],
            compressed.bytes[23],
        ]);
        assert_eq!((width, height), (64, 32));
    }
}
