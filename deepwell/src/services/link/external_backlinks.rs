/*
 * services/link/external_backlinks.rs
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
use crate::models::site;
use crate::models::site_domain::{self, Entity as SiteDomain};
use crate::services::ServiceContext;
use crate::utils::trim_default;
use ftml::data::PageRef;
use sea_orm::{
    ColumnTrait, EntityTrait, JoinType, QueryFilter, QuerySelect, RelationTrait,
};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedExternalWikiUrl {
    pub host: String,
    pub page_slug: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteDomainTarget {
    pub site_id: i64,
    pub site_slug: String,
    pub www_redirect: bool,
}

fn is_non_page_path_segment(segment: &str) -> bool {
    segment.is_empty()
        || segment == "-"
        || segment.eq_ignore_ascii_case("ajax-module-connector.php")
        || segment.eq_ignore_ascii_case("api")
        || segment.eq_ignore_ascii_case("forum")
        || segment.starts_with("local--")
        || segment.starts_with("common--")
}

/// Extracts a lowercase host and normalized wiki page slug from an absolute
/// `http://` or `https://` URL when its path points to a wiki page.
pub fn parse_wiki_page_url(raw_url: &str) -> Option<ParsedExternalWikiUrl> {
    let trimmed = raw_url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;

    let authority_end = without_scheme
        .find(['/', '?', '#'])
        .unwrap_or(without_scheme.len());
    let authority = &without_scheme[..authority_end];
    if authority.is_empty() {
        return None;
    }

    let host_port = match authority.rsplit_once('@') {
        Some((_, host_part)) => host_part,
        None => authority,
    };
    if host_port.starts_with('[') {
        return None;
    }
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() || (!host.contains('.') && host != "localhost") {
        return None;
    }

    let rest = &without_scheme[authority_end..];
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let path_trimmed = path.trim_start_matches('/');
    if path_trimmed.is_empty() {
        return None;
    }

    let first_segment = path_trimmed.split('/').next().unwrap_or("").trim();
    if is_non_page_path_segment(first_segment) {
        return None;
    }

    let mut segments = path_trimmed.split('/');
    let _ = segments.next();
    if segments
        .next()
        .is_some_and(|segment| segment.eq_ignore_ascii_case("edit"))
        && segments
            .next()
            .is_some_and(|segment| segment.eq_ignore_ascii_case("true"))
    {
        return None;
    }

    let mut normalized = first_segment.to_owned();
    wikidot_normalize::normalize(&mut normalized);
    let canonical_slug = trim_default(&normalized);
    if canonical_slug.is_empty() {
        return None;
    }

    Some(ParsedExternalWikiUrl {
        host,
        page_slug: canonical_slug.to_owned(),
    })
}

fn lookup_domain_target<'a>(
    host: &str,
    domains: &'a HashMap<String, SiteDomainTarget>,
) -> Option<&'a SiteDomainTarget> {
    if let Some(target) = domains.get(host) {
        return Some(target);
    }
    if let Some(bare) = host.strip_prefix("www.")
        && let Some(target) = domains.get(bare)
        && target.www_redirect
    {
        return Some(target);
    }
    let with_www = format!("www.{host}");
    if let Some(target) = domains.get(&with_www)
        && target.www_redirect
    {
        return Some(target);
    }
    None
}

/// Maps external URLs pointing at any known wiki domain (same-wiki or cross-wiki)
/// into `PageRef`s suitable for backlink resolution.
pub fn resolve_external_links_to_page_refs(
    external_links: &[Cow<'_, str>],
    source_site_id: i64,
    domains: &HashMap<String, SiteDomainTarget>,
) -> Vec<PageRef> {
    let mut resolved = Vec::new();
    for url in external_links {
        let Some(parsed) = parse_wiki_page_url(url.as_ref()) else {
            continue;
        };
        let Some(target) = lookup_domain_target(&parsed.host, domains) else {
            continue;
        };
        let site = if target.site_id == source_site_id {
            None
        } else {
            Some(target.site_slug.clone())
        };
        resolved.push(PageRef {
            site,
            page: parsed.page_slug,
            extra: None,
        });
    }
    resolved
}

/// Queries `site_domain` for all candidate hosts found in `external_links` and
/// returns matching same-wiki and cross-wiki `PageRef`s.
pub(super) async fn resolve_external_wiki_backlinks(
    ctx: &ServiceContext<'_>,
    source_site_id: i64,
    external_links: &[Cow<'_, str>],
) -> Result<Vec<PageRef>> {
    if external_links.is_empty() {
        return Ok(Vec::new());
    }

    let mut candidate_hosts = HashSet::new();
    for url in external_links {
        if let Some(parsed) = parse_wiki_page_url(url.as_ref()) {
            if let Some(bare) = parsed.host.strip_prefix("www.") {
                candidate_hosts.insert(bare.to_owned());
            } else {
                candidate_hosts.insert(format!("www.{}", parsed.host));
            }
            candidate_hosts.insert(parsed.host);
        }
    }

    if candidate_hosts.is_empty() {
        return Ok(Vec::new());
    }

    let make_error = || {
        Error::new(
            format!(
                "failed to resolve external wiki backlinks for site ID {source_site_id}"
            ),
            ErrorType::PageLink,
        )
    };

    let rows = SiteDomain::find()
        .select_only()
        .column(site_domain::Column::Domain)
        .column(site_domain::Column::SiteId)
        .column(site_domain::Column::WwwRedirect)
        .column(site::Column::Slug)
        .join(JoinType::InnerJoin, site_domain::Relation::Site.def())
        .filter(site_domain::Column::Domain.is_in(candidate_hosts))
        .filter(site::Column::DeletedAt.is_null())
        .into_tuple::<(String, i64, bool, String)>()
        .all(ctx.transaction())
        .await
        .or_raise(make_error)?;

    let domains = rows
        .into_iter()
        .map(|(domain, site_id, www_redirect, site_slug)| {
            (
                domain.to_ascii_lowercase(),
                SiteDomainTarget {
                    site_id,
                    site_slug,
                    www_redirect,
                },
            )
        })
        .collect::<HashMap<_, _>>();

    Ok(resolve_external_links_to_page_refs(
        external_links,
        source_site_id,
        &domains,
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        ParsedExternalWikiUrl, SiteDomainTarget, parse_wiki_page_url,
        resolve_external_links_to_page_refs, resolve_external_wiki_backlinks,
    };
    use crate::services::context::test_database::{TestDatabase, row};
    use ftml::data::PageRef;
    use sea_orm::Value;
    use std::borrow::Cow;
    use std::collections::HashMap;

    #[test]
    fn parses_wiki_page_urls_and_skips_non_page_paths() {
        assert_eq!(
            parse_wiki_page_url("https://scp-wiki.wikidot.com/SCP-173/offset/1#toc"),
            Some(ParsedExternalWikiUrl {
                host: "scp-wiki.wikidot.com".to_owned(),
                page_slug: "scp-173".to_owned(),
            })
        );
        assert_eq!(
            parse_wiki_page_url("http://scp-jp.wikidot.com/_default:scp-040-jp?foo=bar"),
            Some(ParsedExternalWikiUrl {
                host: "scp-jp.wikidot.com".to_owned(),
                page_slug: "scp-040-jp".to_owned(),
            })
        );
        assert_eq!(
            parse_wiki_page_url("https://scp-wiki.wikidot.com/component:theme"),
            Some(ParsedExternalWikiUrl {
                host: "scp-wiki.wikidot.com".to_owned(),
                page_slug: "component:theme".to_owned(),
            })
        );
        assert_eq!(parse_wiki_page_url("https://scp-wiki.wikidot.com/"), None);
        assert_eq!(
            parse_wiki_page_url(
                "https://scp-wiki.wikidot.com/local--files/scp-173/a.png"
            ),
            None
        );
        assert_eq!(
            parse_wiki_page_url("https://scp-wiki.wikidot.com/-/admin"),
            None
        );
        assert_eq!(parse_wiki_page_url("mailto:user@example.com"), None);
        assert_eq!(
            parse_wiki_page_url(
                "https://test.wikidot.com/fixture-missing-page/edit/true"
            ),
            None
        );
    }

    #[test]
    fn resolves_same_wiki_and_cross_wiki_external_links_to_page_refs() {
        let mut domains = HashMap::new();
        domains.insert(
            "scp-wiki.wikidot.com".to_owned(),
            SiteDomainTarget {
                site_id: 1,
                site_slug: "scp-wiki".to_owned(),
                www_redirect: true,
            },
        );
        domains.insert(
            "scp-jp.wikidot.com".to_owned(),
            SiteDomainTarget {
                site_id: 2,
                site_slug: "scp-jp".to_owned(),
                www_redirect: false,
            },
        );

        let links = vec![
            Cow::Borrowed("https://www.scp-wiki.wikidot.com/scp-173"),
            Cow::Borrowed("https://scp-jp.wikidot.com/scp-040-jp"),
            Cow::Borrowed("https://www.scp-jp.wikidot.com/ignored-no-www-redirect"),
            Cow::Borrowed("https://example.com/unrelated"),
        ];

        let resolved = resolve_external_links_to_page_refs(&links, 1, &domains);
        assert_eq!(
            resolved,
            vec![
                PageRef {
                    site: None,
                    page: "scp-173".to_owned(),
                    extra: None,
                },
                PageRef {
                    site: Some("scp-jp".to_owned()),
                    page: "scp-040-jp".to_owned(),
                    extra: None,
                },
            ]
        );
    }
    #[test]
    fn urls_without_a_wiki_host_or_page_name_are_not_pages() {
        for url in [
            "https:///scp-173",
            "https://[::1]/scp-173",
            "https://intranet/scp-173",
            "https://./scp-173",
            "https://scp-wiki.wikidot.com/!!!",
        ] {
            assert_eq!(parse_wiki_page_url(url), None, "{url}");
        }
    }

    #[test]
    fn credentials_and_port_are_not_part_of_the_host() {
        assert_eq!(
            parse_wiki_page_url("https://user:secret@SCP-Wiki.wikidot.com:8443/scp-173"),
            Some(ParsedExternalWikiUrl {
                host: "scp-wiki.wikidot.com".to_owned(),
                page_slug: "scp-173".to_owned(),
            })
        );
    }

    #[test]
    fn a_www_domain_answers_for_the_bare_host_only_when_it_redirects() {
        let links = [
            Cow::Borrowed("https://example.com/scp-173"),
            Cow::Borrowed("mailto:user@example.com"),
        ];
        for (www_redirect, expected) in
            [(true, vec![PageRef::page_only("scp-173")]), (false, vec![])]
        {
            let domains = HashMap::from([(
                "www.example.com".to_owned(),
                SiteDomainTarget {
                    site_id: 1,
                    site_slug: "example".to_owned(),
                    www_redirect,
                },
            )]);
            assert_eq!(
                resolve_external_links_to_page_refs(&links, 1, &domains),
                expected
            );
        }
    }

    #[tokio::test]
    async fn links_to_known_domains_become_page_references() {
        let domain = |domain: &str, site_id: i64, slug: &str| {
            row([
                ("0", Value::from(domain)),
                ("1", Value::from(site_id)),
                ("2", Value::from(true)),
                ("3", Value::from(slug)),
            ])
        };
        let runtime = TestDatabase::new()
            .rows(
                "FROM \"site_domain\"",
                [
                    domain("Own.example.com", 1, "own"),
                    domain("other.example.com", 2, "other"),
                ],
            )
            .start()
            .await;
        let links = [
            Cow::Borrowed("https://own.example.com/scp-1"),
            Cow::Borrowed("https://www.other.example.com/scp-2"),
            Cow::Borrowed("https://unknown.example.com/scp-3"),
            Cow::Borrowed("mailto:user@example.com"),
        ];

        let resolved = resolve_external_wiki_backlinks(&runtime.ctx(), 1, &links)
            .await
            .unwrap();
        assert_eq!(
            resolved,
            [
                PageRef::page_only("scp-1"),
                PageRef::page_and_site("other", "scp-2"),
            ]
        );
        assert_eq!(
            runtime.count([
                "'own.example.com'",
                "'www.own.example.com'",
                "'other.example.com'",
                "'www.other.example.com'",
                "\"deleted_at\" IS NULL",
            ]),
            1
        );

        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                resolve_external_wiki_backlinks(ctx, 1, &links).await
            })
            .await;
        assert_eq!(failed, 1);
    }

    #[tokio::test]
    async fn no_domain_is_looked_up_without_a_link_to_a_page() {
        let runtime = TestDatabase::new().start().await;
        let not_pages = [Cow::Borrowed("https://example.com/")];
        for links in [&[] as &[Cow<'_, str>], &not_pages] {
            let resolved = resolve_external_wiki_backlinks(&runtime.ctx(), 1, links)
                .await
                .unwrap();
            assert!(resolved.is_empty());
        }
        assert_eq!(runtime.statements(), ["BEGIN"]);
    }
}
