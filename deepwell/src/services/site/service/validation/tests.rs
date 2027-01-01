/*
 * services/site/service/validation/tests.rs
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

use super::*;
use crate::services::context::test_state::sample_page;
use crate::services::user::test_support::Script;

const KINDS: [SiteIconSourceKind; 3] = [
    SiteIconSourceKind::Favicon,
    SiteIconSourceKind::Ios,
    SiteIconSourceKind::Windows,
];

#[test]
fn icon_kinds_keep_their_stored_names() {
    let names = KINDS.map(SiteIconSourceKind::as_str);
    assert_eq!(names, ["favicon", "ios", "windows"]);
    for kind in KINDS {
        assert_eq!(SiteIconSourceKind::parse(kind.as_str()), Some(kind));
    }
}

#[test]
fn local_files_serve_as_icons_on_every_site() {
    let owned = |source: &str| {
        KINDS.map(|kind| is_site_owned_icon_source("test-site", false, source, kind))
    };
    assert_eq!(owned("/local--files/start/icon.png"), [true; 3]);

    let longest = format!("/local--files/{}", "a".repeat(2048 - 14));
    assert_eq!(owned(&longest), [true; 3]);
    assert_eq!(owned(&format!("{longest}a")), [false; 3]);

    for source in [
        "",
        "/local--files/",
        "/local--files/../account",
        "/local--files/%2e%2e/account",
        "/local--files/start/icon.png?size=1",
        "/local--files/start/icon.png#top",
        "/local--files/start\\icon.png",
        "/local--files/start/icon.png%0A",
        "/local--files/start/icon.png%0d",
        "/local--files/start/icon\n.png",
        "/files/icon.png",
        "https://test-site.wikidot.com/local--files/start/icon.png",
    ] {
        assert_eq!(owned(source), [false; 3], "{source}");
    }
}

#[test]
fn imported_sites_keep_icons_on_their_own_wikidot_hosts() {
    let owned = |source: &str| {
        KINDS.map(|kind| is_site_owned_icon_source("test-site", true, source, kind))
    };
    for (source, expected) in [
        (
            "https://test-site.wikidot.com/local--favicon/favicon.gif",
            [true, false, false],
        ),
        (
            "https://test-site.wikidot.com/local--iosicon/iosicon.png",
            [false, true, false],
        ),
        (
            "https://test-site.wikidot.com/local--wp8icon/wp8icon.png",
            [false, false, true],
        ),
        (
            "https://test-site.wdfiles.com/local--files/start/icon.png",
            [true; 3],
        ),
        ("https://test-site.wdfiles.com/local--files/", [false; 3]),
        ("https://test-site.wikidot.com/local--favicon/", [false; 3]),
        (
            "https://other-site.wdfiles.com/local--files/start/icon.png",
            [false; 3],
        ),
        (
            "http://test-site.wdfiles.com/local--files/start/icon.png",
            [false; 3],
        ),
        (
            "https://user@test-site.wdfiles.com/local--files/start/icon.png",
            [false; 3],
        ),
        (
            "https://:secret@test-site.wdfiles.com/local--files/start/icon.png",
            [false; 3],
        ),
        (
            "https://test-site.wdfiles.com:8443/local--files/start/icon.png",
            [false; 3],
        ),
        (
            "https://test-site.wdfiles.com/local--files/start/icon.png?size=1",
            [false; 3],
        ),
        (
            "https://test-site.wdfiles.com/local--files/start/icon.png#top",
            [false; 3],
        ),
        ("icon.png", [false; 3]),
    ] {
        assert_eq!(owned(source), expected, "{source}");
    }
    assert!(!is_site_owned_icon_source(
        "evil.example/",
        true,
        "https://evil.example/.wdfiles.com/local--files/start/icon.png",
        SiteIconSourceKind::Favicon,
    ));
}

#[test]
fn refused_icon_source_names_the_icon() {
    let source = Some(str!("https://example.com/icon.png"));
    for (kind, name) in KINDS
        .into_iter()
        .zip(["favicon", "iOS icon", "Windows tile"])
    {
        validate_site_icon_source("test-site", true, &None, kind).unwrap();
        let error =
            validate_site_icon_source("test-site", true, &source, kind).unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.message.starts_with(name), "{}", error.message);
    }
}

#[tokio::test]
async fn settings_page_must_be_a_live_page_of_the_site() {
    let live = Script::default().rows([sample_page()]);
    let (result, sql) = live
        .run(async |ctx| validate_settings_page(ctx, 1, "sample", "welcome page").await)
        .await;
    result.unwrap();
    assert!(sql[0].contains(
        r#""page"."slug" = 'sample' AND "page"."site_id" = 1 AND "page"."deleted_at" IS NULL"#
    ));

    for (script, slug) in [
        (Script::default().no_rows(), "missing"),
        (Script::default(), ""),
    ] {
        let (result, _) = script
            .run(async |ctx| validate_settings_page(ctx, 1, slug, "welcome page").await)
            .await;
        let error = result.unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.message.starts_with("welcome page must"));
    }

    live.assert_failures_surface(ErrorType::Page, async |ctx| {
        validate_settings_page(ctx, 1, "sample", "welcome page").await
    })
    .await;
}

#[test]
fn service_exposes_the_same_slug_rules() {
    for slug in ["dns", "test-site", "Bad Slug", ""] {
        assert_eq!(
            SiteService::is_reserved_platform_hostname_slug(slug),
            slug == "dns",
        );
        assert_eq!(
            SiteService::validate_site_slug(slug).is_ok(),
            SiteService::is_valid_site_slug(slug),
        );
    }
    assert!(SiteService::is_valid_site_slug("test-site"));
    assert!(!SiteService::is_valid_site_slug("Bad Slug"));
}
