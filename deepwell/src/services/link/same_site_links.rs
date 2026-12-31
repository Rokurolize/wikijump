/*
 * services/link/same_site_links.rs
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

use ftml::data::{Backlinks, PageRef};
use std::collections::BTreeSet;

const NON_PAGE_FIRST_SEGMENTS: &[&str] = &[
    "-",
    "account",
    "ajax-module-connector.php",
    "feed",
    "forum",
    "quickmodule.php",
];

const WIKIDOT_URL_MODIFIERS: &[&str] = &[
    "category",
    "comments",
    "created_by",
    "date",
    "lang",
    "noredirect",
    "offset",
    "order",
    "p",
    "parent",
    "rating",
    "tags",
    "theme_url",
];

fn normalize_host(host: &str) -> String {
    let host = host.trim().to_ascii_lowercase();
    let host = host.split(':').next().unwrap_or(&host);
    host.trim_end_matches('.').to_owned()
}

fn build_same_site_hosts(site_slug: &str, site_domains: &[String]) -> BTreeSet<String> {
    let mut hosts = BTreeSet::new();
    let slug = site_slug.trim().to_ascii_lowercase();
    if !slug.is_empty() {
        hosts.insert(format!("{slug}.wikidot.com"));
        hosts.insert(format!("www.{slug}.wikidot.com"));
    }
    for domain in site_domains {
        let normalized = normalize_host(domain);
        if normalized.is_empty() {
            continue;
        }
        if let Some(stripped) = normalized.strip_prefix("www.") {
            hosts.insert(stripped.to_owned());
        } else {
            hosts.insert(format!("www.{normalized}"));
        }
        hosts.insert(normalized);
    }
    hosts
}

fn unescape_html_href(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn percent_decode_segment(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

fn extract_page_slug_from_path(raw_path: &str) -> Option<String> {
    let without_fragment = raw_path.split('#').next().unwrap_or("");
    let without_query = without_fragment.split('?').next().unwrap_or("");
    let trimmed = without_query.trim().trim_matches('/');
    if trimmed.is_empty() {
        return None;
    }

    let mut segments = trimmed.split('/').filter(|segment| !segment.is_empty());
    let first = segments.next()?;
    let first_lower = first.to_ascii_lowercase();

    if first_lower.starts_with("local--")
        || first_lower.starts_with("common--")
        || first_lower.starts_with("printer--")
        || NON_PAGE_FIRST_SEGMENTS.contains(&first_lower.as_str())
    {
        return None;
    }

    if let Some(second) = segments.next() {
        let second_lower = second.to_ascii_lowercase();
        if !WIKIDOT_URL_MODIFIERS.contains(&second_lower.as_str()) {
            return None;
        }
    }

    let decoded = percent_decode_segment(first);
    let slug = decoded.trim().to_ascii_lowercase();
    if slug.is_empty() || slug.contains(char::is_whitespace) {
        return None;
    }
    Some(slug)
}

pub fn extract_same_site_page_slug(
    href: &str,
    same_site_hosts: &BTreeSet<String>,
) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }

    if let Some(rest) = href.strip_prefix("//") {
        let idx = rest.find(['/', '?', '#'])?;
        let (authority, path) = (&rest[..idx], &rest[idx..]);
        let host = normalize_host(authority.rsplit('@').next().unwrap_or(authority));
        if !same_site_hosts.contains(&host) {
            return None;
        }
        return extract_page_slug_from_path(path);
    }

    if href.starts_with('/') {
        return extract_page_slug_from_path(href);
    }

    let lower = href.to_ascii_lowercase();
    let after_scheme = if lower.starts_with("http://") {
        &href["http://".len()..]
    } else if lower.starts_with("https://") {
        &href["https://".len()..]
    } else {
        return None;
    };

    let idx = after_scheme.find(['/', '?', '#'])?;
    let (authority, path) = (&after_scheme[..idx], &after_scheme[idx..]);
    let host = normalize_host(authority.rsplit('@').next().unwrap_or(authority));
    if !same_site_hosts.contains(&host) {
        return None;
    }
    extract_page_slug_from_path(path)
}

pub fn extract_anchor_hrefs_from_html(html: &str) -> Vec<String> {
    let mut hrefs = Vec::new();
    let bytes = html.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<'
            && html[i..].starts_with(r#"<div class="error-block">"#)
            && let Some(rel_end) = html[i..].find("</div>")
        {
            i += rel_end + "</div>".len();
            continue;
        }
        if bytes[i] == b'<'
            && i + 2 < bytes.len()
            && bytes[i + 1].eq_ignore_ascii_case(&b'a')
            && (bytes[i + 2].is_ascii_whitespace() || bytes[i + 2] == b'>')
        {
            let tag_start = i + 2;
            if let Some(rel_end) = html[tag_start..].find('>') {
                let tag_attrs = &html[tag_start..tag_start + rel_end];
                if let Some(href) = extract_href_attr(tag_attrs) {
                    hrefs.push(unescape_html_href(&href));
                }
                i = tag_start + rel_end + 1;
                continue;
            }
        }
        i += 1;
    }

    hrefs
}

fn extract_href_attr(attrs: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name = &attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            if i < bytes.len() && bytes[i] == b'/' {
                i += 1;
            }
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let value = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let val = &attrs[val_start..i];
            if i < bytes.len() {
                i += 1;
            }
            val
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            &attrs[val_start..i]
        };

        if name.eq_ignore_ascii_case("href") {
            return Some(value.to_owned());
        }
    }

    None
}

pub fn promote_same_site_backlinks(
    backlinks: &mut Backlinks,
    site_slug: &str,
    site_domains: &[String],
    html_body: &str,
) {
    let hosts = build_same_site_hosts(site_slug, site_domains);
    let mut discovered_slugs = BTreeSet::new();

    let mut remaining_external = Vec::with_capacity(backlinks.external_links.len());
    for url in backlinks.external_links.drain(..) {
        if let Some(slug) = extract_same_site_page_slug(&url, &hosts) {
            discovered_slugs.insert(slug);
        } else {
            remaining_external.push(url);
        }
    }
    backlinks.external_links = remaining_external;

    for href in extract_anchor_hrefs_from_html(html_body) {
        if let Some(slug) = extract_same_site_page_slug(&href, &hosts) {
            discovered_slugs.insert(slug);
        }
    }

    for slug in discovered_slugs {
        let page_ref = PageRef::page_only(slug);
        if !backlinks.internal_links.contains(&page_ref) {
            backlinks.internal_links.push(page_ref);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotes_ordinary_same_site_links_from_html_and_external_links() {
        use std::borrow::Cow;

        let mut backlinks = Backlinks {
            internal_links: vec![PageRef::page_only("scp-001")],
            external_links: vec![
                Cow::Borrowed("http://scpwiki.com/scp-173"),
                Cow::Borrowed("https://example.com/scp-999"),
            ],
            ..Default::default()
        };
        let domains = vec!["scpwiki.com".to_owned(), "scp-wiki.wikidot.com".to_owned()];
        let html = concat!(
            r#"<p><a href="/scp-682">682</a> "#,
            r#"<a class="link" href="https://www.scpwiki.com/component:theme#top">Theme</a> "#,
            r#"<a href="//scp-wiki.wikidot.com/scp-173/noredirect/true">173</a> "#,
            r#"<a href="/local--files/scp-173/image.png">img</a> "#,
            r#"<a href="/forum/t-1234/">forum</a> "#,
            r#"<a href="javascript:;">js</a> "#,
            r#"<a href="mailto:test@example.com">mail</a></p>"#,
        );

        promote_same_site_backlinks(&mut backlinks, "scp-wiki", &domains, html);

        assert_eq!(
            backlinks.external_links,
            vec![Cow::Borrowed("https://example.com/scp-999")]
        );
        assert!(
            backlinks
                .internal_links
                .contains(&PageRef::page_only("scp-001"))
        );
        assert!(
            backlinks
                .internal_links
                .contains(&PageRef::page_only("scp-173"))
        );
        assert!(
            backlinks
                .internal_links
                .contains(&PageRef::page_only("scp-682"))
        );
        assert!(
            backlinks
                .internal_links
                .contains(&PageRef::page_only("component:theme"))
        );
        assert_eq!(backlinks.internal_links.len(), 4);
    }

    #[test]
    fn ignores_non_page_and_unknown_multi_segment_paths() {
        let hosts = build_same_site_hosts("scp-wiki", &["scpwiki.com".to_owned()]);
        for href in [
            "/",
            "/#toc",
            "/local--files/scp-173/pic.jpg",
            "/common--theme/base/css/style.css",
            "/-/admin",
            "/forum/t-100/#post-5",
            "/ajax-module-connector.php",
            "https://scpwiki.com/some/random/nested/path",
            "https://other-wiki.wikidot.com/scp-173",
            "https://scp-wiki.wikidot.com/fixture-missing-page/edit/true",
            "/scp-173/edit/true",
        ] {
            assert_eq!(
                extract_same_site_page_slug(href, &hosts),
                None,
                "expected None for {href}"
            );
        }
    }

    #[test]
    fn strips_wikidot_modifiers_and_decodes_percent_escapes() {
        let hosts = build_same_site_hosts("scp-wiki", &[]);
        assert_eq!(
            extract_same_site_page_slug(
                "https://scp-wiki.wikidot.com/scp-173/offset/1?foo=bar#sec",
                &hosts
            ),
            Some("scp-173".to_owned())
        );
        assert_eq!(
            extract_same_site_page_slug("/component%3Atheme", &hosts),
            Some("component:theme".to_owned())
        );
    }
    #[test]
    fn site_hosts_cover_both_www_spellings_and_skip_blank_domains() {
        let domains = ["", " www.Example.com:8080 ", "example.net."].map(str::to_owned);
        assert_eq!(
            build_same_site_hosts("  ", &domains),
            BTreeSet::from(
                [
                    "example.com",
                    "example.net",
                    "www.example.com",
                    "www.example.net",
                ]
                .map(str::to_owned)
            )
        );
    }

    #[test]
    fn hrefs_without_a_usable_same_site_page_are_ignored() {
        let hosts = build_same_site_hosts("scp-wiki", &[]);
        for href in [
            "",
            "#toc",
            "//other-wiki.wikidot.com/scp-173",
            "/%20",
            "/scp%20173",
        ] {
            assert_eq!(extract_same_site_page_slug(href, &hosts), None, "{href}");
        }
    }

    #[test]
    fn anchor_hrefs_are_read_in_every_attribute_spelling() {
        for (html, expected) in [
            (r#"<a href="/double">x</a>"#, Some("/double")),
            ("<a href='/single'>x</a>", Some("/single")),
            ("<a href=/bare class=x>x</a>", Some("/bare")),
            (r#"<A HREF = "/spaced">x</A>"#, Some("/spaced")),
            (
                r#"<a download href="/after-flag">x</a>"#,
                Some("/after-flag"),
            ),
            (r#"<a / href="/after-slash">x</a>"#, Some("/after-slash")),
            (r#"<a href="/unterminated>x</a>"#, Some("/unterminated")),
            (r#"<a href="/x?a=1&amp;b=2">x</a>"#, Some("/x?a=1&b=2")),
            (r#"<a name="anchor">x</a>"#, None),
            ("<a download>x</a>", None),
            ("<a href=>x</a>", None),
            (r#"<a href="/never-closed""#, None),
            (r#"<abbr href="/other-tag">x</abbr>"#, None),
        ] {
            let hrefs = extract_anchor_hrefs_from_html(html);
            assert_eq!(hrefs, Vec::from_iter(expected), "{html}");
        }
    }

    #[test]
    fn links_inside_an_error_block_are_not_backlinks() {
        let html = concat!(
            r#"<div class="error-block"><a href="/broken">x</a></div>"#,
            r#"<a href="/kept">y</a>"#,
        );
        assert_eq!(extract_anchor_hrefs_from_html(html), ["/kept"]);
    }

    #[test]
    fn a_page_already_linked_is_not_added_again() {
        let mut backlinks = Backlinks {
            internal_links: vec![PageRef::page_only("scp-173")],
            ..Default::default()
        };
        promote_same_site_backlinks(
            &mut backlinks,
            "scp-wiki",
            &[],
            r#"<a href="/scp-173">173</a>"#,
        );
        assert_eq!(backlinks.internal_links, [PageRef::page_only("scp-173")]);
    }
}
