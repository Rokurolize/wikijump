/*
 * services/site/service/validation.rs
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

use super::SiteService;
use crate::error::prelude::{Error, ErrorType, Result};
use crate::services::PageService;
use crate::services::ServiceContext;
use crate::types::Reference;
use wikidot_normalize::normalize;

const RESERVED_PLATFORM_HOSTNAME_SLUGS: &[&str] = &["acme", "dns", "ech"];
const RESERVED_PLATFORM_SITE_SLUGS: &[&str] = &[
    "abuse",
    "account",
    "accounts",
    "admin",
    "api",
    "app",
    "assets",
    "auth",
    "billing",
    "blog",
    "cdn",
    "dashboard",
    "developer",
    "developers",
    "docs",
    "files",
    "ftp",
    "git",
    "help",
    "imap",
    "internal",
    "localhost",
    "login",
    "mail",
    "metrics",
    "mx",
    "ns1",
    "ns2",
    "official",
    "ops",
    "platform",
    "pop",
    "privacy",
    "register",
    "root",
    "security",
    "settings",
    "signup",
    "smtp",
    "staff",
    "static",
    "status",
    "support",
    "system",
    "terms",
    "uploads",
    "webmaster",
    "www",
];

const LOCAL_FILE_SOURCE_PREFIX: &str = "/local--files/";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(in crate::services::site) enum SiteIconSourceKind {
    Favicon,
    Ios,
    Windows,
}

impl SiteIconSourceKind {
    fn name(self) -> &'static str {
        match self {
            Self::Favicon => "favicon",
            Self::Ios => "iOS icon",
            Self::Windows => "Windows tile",
        }
    }

    pub(in crate::services::site) fn parse(kind: &str) -> Option<Self> {
        match kind {
            "favicon" => Some(Self::Favicon),
            "ios" => Some(Self::Ios),
            "windows" => Some(Self::Windows),
            _ => None,
        }
    }

    pub(in crate::services::site) fn as_str(self) -> &'static str {
        match self {
            Self::Favicon => "favicon",
            Self::Ios => "ios",
            Self::Windows => "windows",
        }
    }

    fn wikidot_route_prefix(self) -> Option<&'static str> {
        match self {
            Self::Favicon => Some("/local--favicon/"),
            Self::Ios => Some("/local--iosicon/"),
            Self::Windows => Some("/local--wp8icon/"),
        }
    }
}

fn source_has_unsafe_text(source: &str) -> bool {
    source
        .chars()
        .any(|character| character.is_control() || character == '\\')
        || source.to_ascii_lowercase().contains("%0a")
        || source.to_ascii_lowercase().contains("%0d")
}

fn is_safe_site_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
        })
}

/// Maximum length of a site slug, in bytes.
///
/// A site slug becomes the leftmost label of the site's hostname
/// (for instance `<slug>.wikijump.com`), so it must fit within the
/// 63-byte limit for a single DNS label.
pub(crate) const SITE_SLUG_MAX_BYTES: usize = 63;

/// Checks whether a slug is safe to use as a site slug.
///
/// Site slugs are used verbatim as DNS labels in site hostnames, so
/// they must be non-empty, at most `SITE_SLUG_MAX_BYTES` bytes, and
/// consist solely of lowercase ASCII letters, digits, and hyphens,
/// with no leading or trailing hyphen. Anything else (colons,
/// underscores, whitespace, uppercase, non-ASCII text) cannot form a
/// valid hostname.
pub(crate) fn is_valid_site_slug(slug: &str) -> bool {
    if slug.is_empty() || slug.len() > SITE_SLUG_MAX_BYTES {
        return false;
    }

    let bytes = slug.as_bytes();
    let is_edge = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();

    is_edge(bytes[0])
        && is_edge(bytes[bytes.len() - 1])
        && bytes.iter().all(|&byte| is_edge(byte) || byte == b'-')
}

/// Validates a site slug, returning an error if it is not DNS-safe.
///
/// See `is_valid_site_slug` for the exact rules.
pub(crate) fn validate_site_slug(slug: &str) -> Result<()> {
    if slug.is_empty() {
        error!("Cannot use a site with an empty slug");
        bail!(Error::new(
            "empty site slugs are not allowed",
            ErrorType::SiteSlugEmpty
        ));
    }

    if !is_valid_site_slug(slug) {
        error!("Cannot use site slug '{slug}', it is not DNS-safe");
        bail!(Error::new(
            format!(
                "site slug '{}' is invalid: only lowercase letters, digits, and hyphens are allowed, with no leading or trailing hyphen, up to {} bytes",
                slug, SITE_SLUG_MAX_BYTES,
            ),
            ErrorType::BadRequest
        ));
    }

    Ok(())
}

fn path_has_content(path: &str, prefix: &str) -> bool {
    path.starts_with(prefix) && path.len() > prefix.len()
}

fn is_safe_local_file_source(source: &str) -> bool {
    if !source.starts_with(LOCAL_FILE_SOURCE_PREFIX) {
        return false;
    }
    let Ok(base) = reqwest::Url::parse("https://wikijump.invalid") else {
        return false;
    };
    let Ok(url) = base.join(source) else {
        return false;
    };
    path_has_content(url.path(), LOCAL_FILE_SOURCE_PREFIX)
        && url.query().is_none()
        && url.fragment().is_none()
}

pub(super) fn is_site_owned_icon_source(
    site_slug: &str,
    from_wikidot: bool,
    source: &str,
    kind: SiteIconSourceKind,
) -> bool {
    if source.is_empty()
        || source.chars().count() > 2048
        || source_has_unsafe_text(source)
    {
        return false;
    }
    if is_safe_local_file_source(source) {
        return true;
    }
    if !from_wikidot || !is_safe_site_slug(site_slug) {
        return false;
    }

    let Ok(url) = reqwest::Url::parse(source) else {
        return false;
    };
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return false;
    }

    let slug = site_slug.to_ascii_lowercase();
    let Some(host) = url.host_str() else {
        return false;
    };
    if host == format!("{slug}.wdfiles.com") {
        return path_has_content(url.path(), LOCAL_FILE_SOURCE_PREFIX);
    }

    kind.wikidot_route_prefix().is_some_and(|prefix| {
        host == format!("{slug}.wikidot.com") && path_has_content(url.path(), prefix)
    })
}

pub(in crate::services::site) fn validate_site_icon_source(
    site_slug: &str,
    from_wikidot: bool,
    source: &Option<String>,
    kind: SiteIconSourceKind,
) -> Result<()> {
    if source.as_deref().is_none_or(|source| {
        is_site_owned_icon_source(site_slug, from_wikidot, source, kind)
    }) {
        return Ok(());
    }

    bail!(Error::new(
        format!(
            "{} source must be a site-local file or a site-owned imported resource",
            kind.name(),
        ),
        ErrorType::BadRequest,
    ));
}

pub(super) async fn validate_settings_page(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_slug: &str,
    field_name: &str,
) -> Result<()> {
    if !page_slug.is_empty()
        && PageService::get_optional(ctx, site_id, Reference::from(page_slug))
            .await?
            .is_some()
    {
        Ok(())
    } else {
        Err(Error::new(
            format!("{field_name} must reference a live page in the same site"),
            ErrorType::BadRequest,
        )
        .into())
    }
}

pub(crate) fn is_reserved_platform_site_slug(slug: &str) -> bool {
    let mut canonical = slug.to_owned();
    normalize(&mut canonical);
    let canonical = canonical.trim_end_matches('.');
    RESERVED_PLATFORM_SITE_SLUGS
        .iter()
        .any(|reserved| canonical.eq_ignore_ascii_case(reserved))
}

pub(crate) fn is_reserved_platform_hostname_slug(slug: &str) -> bool {
    let mut canonical = slug.to_owned();
    normalize(&mut canonical);
    let canonical = canonical.trim_end_matches('.');
    RESERVED_PLATFORM_HOSTNAME_SLUGS
        .iter()
        .any(|reserved| canonical.eq_ignore_ascii_case(reserved))
}

pub(super) const MAX_PAGE_TAGS_HELP_COPY_CHARS: usize = 4000;

pub(super) fn normalize_page_tags_help_copy(raw: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_PAGE_TAGS_HELP_COPY_CHARS {
        return Err(Error::new(
            format!(
                "page tags help copy must be at most {MAX_PAGE_TAGS_HELP_COPY_CHARS} characters"
            ),
            ErrorType::BadRequest,
        )
        .into());
    }
    Ok(Some(trimmed.to_owned()))
}

impl SiteService {
    pub(crate) fn is_reserved_platform_hostname_slug(slug: &str) -> bool {
        is_reserved_platform_hostname_slug(slug)
    }

    pub(crate) fn is_valid_site_slug(slug: &str) -> bool {
        is_valid_site_slug(slug)
    }

    pub(crate) fn validate_site_slug(slug: &str) -> Result<()> {
        validate_site_slug(slug)
    }
}

#[cfg(test)]
mod tests;
