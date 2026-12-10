/*
 * services/media_proxy/mod.rs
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

mod service;
mod structs;

pub use self::service::{
    DEFAULT_MEDIA_PROXY_PATH, MEDIA_PROXY_MAX_DIMENSION, MEDIA_PROXY_MAX_INPUT_BYTES,
    MediaProxyService, compress_proxied_image, extract_external_media_urls,
    rewrite_message_html_media, sign_media_proxy_url, validate_proxy_target_url,
    verify_media_proxy_token,
};
pub use self::structs::{
    MediaProxySignInput, MediaProxySignedUrl, MediaProxyVerifyInput,
    MediaProxyVerifyOutput, ProxiedMediaOutput,
};
