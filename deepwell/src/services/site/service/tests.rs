/*
 * services/site/service/tests.rs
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

use super::validation::{
    SITE_SLUG_MAX_BYTES, SiteIconSourceKind, is_reserved_platform_hostname_slug,
    is_reserved_platform_site_slug, is_site_owned_icon_source, is_valid_site_slug,
    validate_site_slug,
};
use wikidot_normalize::normalize;

#[test]
fn dns_related_platform_hostnames_are_reserved() {
    for slug in ["acme", "dns", "ech", "ACME", "Dns", "ECh"] {
        assert!(
            is_reserved_platform_hostname_slug(slug),
            "{slug} should be reserved",
        );
    }
}

#[test]
fn squatted_and_platform_site_slugs_are_reserved() {
    for slug in [
        "support", "help", "admin", "api", "blog", "mail", "staff", "official", "login",
        "register", "static", "app", "cdn", "security", "abuse", "www", "files",
        "SUPPORT", "Admin", "api.",
    ] {
        assert!(
            is_reserved_platform_site_slug(slug),
            "{slug} should be a reserved platform site slug",
        );
    }
}

#[test]
fn ordinary_site_slugs_are_not_reserved() {
    for slug in [
        "scp-wiki",
        "my-wiki",
        "support-group",
        "helpdesk",
        "admins",
        "static-site",
        "example",
        "test",
    ] {
        assert!(
            !is_reserved_platform_site_slug(slug),
            "{slug} should not be a reserved platform site slug",
        );
    }
}

#[test]
fn unrelated_site_slugs_are_not_reserved_hostnames() {
    for slug in ["example", "secure", "static", "service"] {
        assert!(
            !is_reserved_platform_hostname_slug(slug),
            "{slug} should not be reserved by the DNS hostname guard",
        );
    }
}

#[test]
fn canonical_dns_hostname_variants_are_reserved_after_slug_normalization() {
    let mut slug = String::from("ｄｎｓ");
    normalize(&mut slug);

    assert_eq!(slug, "dns");
    assert!(is_reserved_platform_hostname_slug(&slug));
}

#[test]
fn wikidot_windows_tile_source_is_site_owned() {
    // Refs #2086: Wikidot sites declare their Windows tile under
    // /local--wp8icon/ (msapplication-TileImage); an imported site's
    // tile source on its own Wikidot host is a site-owned imported
    // resource, like the favicon and iOS routes.
    assert!(is_site_owned_icon_source(
        "scp-jp",
        true,
        "https://scp-jp.wikidot.com/local--wp8icon/wp8icon.png",
        SiteIconSourceKind::Windows,
    ));
    assert!(!is_site_owned_icon_source(
        "scp-jp",
        true,
        "https://scp-wiki.wikidot.com/local--wp8icon/wp8icon.png",
        SiteIconSourceKind::Windows,
    ));
    assert!(!is_site_owned_icon_source(
        "scp-jp",
        true,
        "https://scp-jp.wikidot.com/local--files/wp8icon.png",
        SiteIconSourceKind::Windows,
    ));
    assert!(!is_site_owned_icon_source(
        "scp-jp",
        false,
        "https://scp-jp.wikidot.com/local--wp8icon/wp8icon.png",
        SiteIconSourceKind::Windows,
    ));
}

#[test]
fn valid_site_slugs_are_dns_safe() {
    for slug in [
        "a",
        "0",
        "www",
        "scp-wiki",
        "my-site-2",
        "a1-b2",
        "wanderers-library",
    ] {
        assert!(
            is_valid_site_slug(slug),
            "{slug} should be a valid site slug"
        );
        validate_site_slug(slug).expect("valid site slug should validate");
    }

    let max_slug = "a".repeat(SITE_SLUG_MAX_BYTES);
    assert!(
        is_valid_site_slug(&max_slug),
        "63-byte slug should be valid"
    );
}

#[test]
fn invalid_site_slugs_are_not_dns_safe() {
    for slug in [
        "",
        "pentest:x",
        "Pentest",
        "PENTEST-X",
        "white space",
        "-leading-hyphen",
        "trailing-hyphen-",
        "under_score",
        "_leading-underscore",
        "dot.name",
        "slash/name",
        "site--name?",
        "サイト",
        "ｻｲﾄ",
        "emoji-🎉",
    ] {
        assert!(
            !is_valid_site_slug(slug),
            "{slug} should not be a valid site slug",
        );
        validate_site_slug(slug).expect_err("invalid site slug should not validate");
    }

    let too_long = "a".repeat(SITE_SLUG_MAX_BYTES + 1);
    assert!(
        !is_valid_site_slug(&too_long),
        "64-byte slug should be invalid"
    );
}

#[test]
fn page_tags_help_copy_normalization_trims_and_bounds_length() {
    assert_eq!(
        super::validation::normalize_page_tags_help_copy(None).unwrap(),
        None
    );
    assert_eq!(
        super::validation::normalize_page_tags_help_copy(Some("   \n  ")).unwrap(),
        None
    );
    assert_eq!(
        super::validation::normalize_page_tags_help_copy(Some("  Use lowercase tags.  "))
            .unwrap(),
        Some("Use lowercase tags.".to_owned())
    );
    let too_long = "x".repeat(super::validation::MAX_PAGE_TAGS_HELP_COPY_CHARS + 1);
    assert!(super::validation::normalize_page_tags_help_copy(Some(&too_long)).is_err());
}
