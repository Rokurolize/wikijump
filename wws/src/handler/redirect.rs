/*
 * handler/redirect.rs
 *
 * Wilson's Web Server - Serves a zoo of user-generated content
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

use super::get_site_id;
use crate::path::get_path;
use crate::state::ServerState;
use axum::extract::{Path, State};
use axum::http::Uri;
use axum::http::header::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};

pub async fn redirect_to_main(
    State(state): State<ServerState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if let Some(destination) = local_code_underscore_redirect(uri.path()) {
        return Redirect::permanent(&destination).into_response();
    }
    let site_id = require_internal_header!(get_site_id(&headers));
    let path = get_path(&uri);
    let domain = try_response!(state.get_site_domain_or_response(site_id));
    let destination = format!("https://{domain}{path}");
    Redirect::permanent(&destination).into_response()
}

/// Wikidot serves hosted code blocks under two spellings of the same
/// route: `/local--code/<page>/<n>`, which the router registers, and
/// `/local--code_/<page>/<n>`, the spelling theme stylesheets use in
/// `@import` rules and page scripts use in `fetch()` calls (observed live
/// 2026-11-01: `GET https://scp-jp.wdfiles.com/local--code_/credit%3Astyle/1`
/// answers 200 with the block's CSS).
///
/// Maps the underscore spelling onto the internal code route the plain
/// spelling's handler redirects to, preserving both path segments
/// verbatim; the code route decodes them the same way for either
/// spelling, so both spellings resolve to the same block. Only the exact
/// two-segment shape is mapped, mirroring the registered route. No other
/// `local--*_` spelling is mapped: the Standing corpora contain no
/// authored use of one (the only `local--files_` occurrences are
/// percent-encoding artifacts), so there is nothing to map them to.
fn local_code_underscore_redirect(path: &str) -> Option<String> {
    let rest = path.strip_prefix("/local--code_/")?;
    let (page_slug, index) = rest.split_once('/')?;
    if page_slug.is_empty() || index.is_empty() || index.contains('/') {
        return None;
    }
    Some(format!("/-/code/{page_slug}/{index}"))
}

/// Percent-encodes the non-ASCII bytes of a path segment so a redirect
/// `Location` stays a valid header value. Axum's `Path` extractor decodes
/// percent escapes before the handler runs, so a Unicode page slug or code
/// name arrives here as raw UTF-8, which `HeaderValue` rejects; the encoded
/// form is the same one FTML emits. ASCII bytes are left untouched, which
/// keeps already-valid paths (such as a decoded `category:page`) identical.
fn encode_location_segment(segment: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    let mut output = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii() {
            output.push(byte as char);
        } else {
            output.push('%');
            output.push(HEX[(byte >> 4) as usize] as char);
            output.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    output
}

pub async fn handle_code_redirect(
    Path((page_slug, index)): Path<(String, String)>,
) -> Redirect {
    let destination = format!(
        "/-/code/{}/{}",
        encode_location_segment(&page_slug),
        encode_location_segment(&index),
    );
    Redirect::permanent(&destination)
}

pub async fn handle_default_code_redirect(Path(page_slug): Path<String>) -> Redirect {
    let destination = format!("/-/code/{}/1", encode_location_segment(&page_slug));
    Redirect::permanent(&destination)
}

pub async fn handle_html_redirect(
    Path((page_slug, id)): Path<(String, String)>,
) -> Redirect {
    let destination = format!(
        "/-/html/{}/{}",
        encode_location_segment(&page_slug),
        encode_location_segment(&id),
    );
    Redirect::permanent(&destination)
}

pub async fn handle_file_redirect(
    Path((page_slug, filename)): Path<(String, String)>,
) -> Redirect {
    let destination = format!(
        "/-/file/{}/{}",
        encode_location_segment(&page_slug),
        encode_location_segment(&filename),
    );
    Redirect::permanent(&destination)
}

pub async fn handle_download_redirect(
    Path((page_slug, filename)): Path<(String, String)>,
) -> Redirect {
    let destination = format!(
        "/-/download/{}/{}",
        encode_location_segment(&page_slug),
        encode_location_segment(&filename),
    );
    Redirect::permanent(&destination)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use axum::http::header::LOCATION;

    fn assert_permanent_redirect(response: Response, destination: &str) {
        assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(response.headers().get(LOCATION).unwrap(), destination);
    }

    #[tokio::test]
    async fn default_code_redirect_targets_code_block_one() {
        assert_permanent_redirect(
            handle_default_code_redirect(Path("theme:shushusoin".into()))
                .await
                .into_response(),
            "/-/code/theme:shushusoin/1",
        );
    }

    #[tokio::test]
    async fn code_redirect_targets_internal_code_route() {
        assert_permanent_redirect(
            handle_code_redirect(Path(("scp-173".into(), "2".into())))
                .await
                .into_response(),
            "/-/code/scp-173/2",
        );
    }

    #[tokio::test]
    async fn html_redirect_targets_internal_html_route() {
        assert_permanent_redirect(
            handle_html_redirect(Path(("scp-173".into(), "4".into())))
                .await
                .into_response(),
            "/-/html/scp-173/4",
        );
    }

    #[tokio::test]
    async fn file_redirect_targets_internal_file_route() {
        assert_permanent_redirect(
            handle_file_redirect(Path(("scp-173".into(), "image.png".into())))
                .await
                .into_response(),
            "/-/file/scp-173/image.png",
        );
    }

    #[tokio::test]
    async fn unicode_code_redirects_encode_location_segments() {
        assert_permanent_redirect(
            handle_code_redirect(Path(("some-page".into(), "été".into())))
                .await
                .into_response(),
            "/-/code/some-page/%C3%A9t%C3%A9",
        );
        assert_permanent_redirect(
            handle_code_redirect(Path(("日本".into(), "1".into())))
                .await
                .into_response(),
            "/-/code/%E6%97%A5%E6%9C%AC/1",
        );
        assert_permanent_redirect(
            handle_default_code_redirect(Path("日本".into()))
                .await
                .into_response(),
            "/-/code/%E6%97%A5%E6%9C%AC/1",
        );
    }

    #[tokio::test]
    async fn unicode_file_and_html_redirects_encode_location_segments() {
        assert_permanent_redirect(
            handle_html_redirect(Path(("日本".into(), "1".into())))
                .await
                .into_response(),
            "/-/html/%E6%97%A5%E6%9C%AC/1",
        );
        assert_permanent_redirect(
            handle_file_redirect(Path(("日本".into(), "画像.png".into())))
                .await
                .into_response(),
            "/-/file/%E6%97%A5%E6%9C%AC/%E7%94%BB%E5%83%8F.png",
        );
        assert_permanent_redirect(
            handle_download_redirect(Path(("日本".into(), "画像.png".into())))
                .await
                .into_response(),
            "/-/download/%E6%97%A5%E6%9C%AC/%E7%94%BB%E5%83%8F.png",
        );
    }

    #[test]
    fn encode_location_segment_leaves_ascii_bytes_untouched() {
        assert_eq!(encode_location_segment("category:page"), "category:page");
        assert_eq!(
            encode_location_segment("simple-slug_1.2~x"),
            "simple-slug_1.2~x"
        );
        assert_eq!(encode_location_segment(""), "");
    }

    #[test]
    fn local_code_underscore_redirect_maps_the_underscore_spelling() {
        assert_eq!(
            local_code_underscore_redirect("/local--code_/credit%3Astyle/1").as_deref(),
            Some("/-/code/credit%3Astyle/1"),
        );
        assert_eq!(
            local_code_underscore_redirect("/local--code_/scp-173/2").as_deref(),
            Some("/-/code/scp-173/2"),
        );
    }

    #[test]
    fn local_code_underscore_redirect_leaves_other_paths_to_the_main_redirect() {
        assert_eq!(
            local_code_underscore_redirect("/local--code/scp-173/2"),
            None
        );
        assert_eq!(
            local_code_underscore_redirect("/local--files_/scp-173/a.png"),
            None
        );
        assert_eq!(
            local_code_underscore_redirect("/local--html_/scp-173/1"),
            None
        );
        assert_eq!(
            local_code_underscore_redirect("/local--code_/scp-173"),
            None
        );
        assert_eq!(
            local_code_underscore_redirect("/local--code_/scp-173/"),
            None
        );
        assert_eq!(local_code_underscore_redirect("/local--code_//1"), None);
        assert_eq!(
            local_code_underscore_redirect("/local--code_/scp-173/1/extra"),
            None
        );
        assert_eq!(local_code_underscore_redirect("/scp-173"), None);
    }

    #[tokio::test]
    async fn download_redirect_targets_internal_download_route() {
        assert_permanent_redirect(
            handle_download_redirect(Path(("scp-173".into(), "image.png".into())))
                .await
                .into_response(),
            "/-/download/scp-173/image.png",
        );
    }
}
