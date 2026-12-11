/*
 * services/render/wikidot_hosts.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program.  If not, see <http://www.gnu.org/licenses/>.
 */

use crate::config::Config;

pub(super) fn preferred_domain_wikidot_slug(preferred_domain: &str) -> Option<String> {
    let host = preferred_domain_host(preferred_domain)?;
    let wikidot_slug = host.strip_suffix(".wikidot.com")?;

    (!wikidot_slug.is_empty()).then(|| wikidot_slug.to_owned())
}

pub(super) fn preferred_domain_host(preferred_domain: &str) -> Option<String> {
    let trimmed = preferred_domain.trim().trim_end_matches('.');
    let host = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed)
        .split('/')
        .next()
        .unwrap_or(trimmed)
        .split(':')
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches('.');

    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

pub(super) fn local_file_host_site_slug(host: &str, config: &Config) -> Option<String> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();

    [".wikidot.com", ".wdfiles.com", ".wjfiles.com"]
        .iter()
        .find_map(|suffix| host.strip_suffix(suffix).map(ToOwned::to_owned))
        .filter(|slug| !slug.is_empty())
        .or_else(|| {
            let suffix = config.files_domain.to_ascii_lowercase();
            host.strip_suffix(&suffix)
                .map(ToOwned::to_owned)
                .filter(|slug| !slug.is_empty())
        })
}

pub(super) fn is_wikidot_www_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();

    matches!(host.as_str(), "www.wikidot.com" | "www.wdfiles.com")
}

pub(super) fn direct_wdfiles_local_file_url(host: &str, path: &str) -> Option<String> {
    if !path.starts_with("/local--files/") || is_wikidot_www_host(host) {
        return None;
    }

    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let site_slug = host.strip_suffix(".wikidot.com")?;
    if site_slug.is_empty()
        || !site_slug
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
        || !site_slug
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !site_slug
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
    {
        return None;
    }

    Some(format!("https://{site_slug}.wdfiles.com{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn preferred_domain_host_normalizes_schemes_ports_paths_and_dots() {
        assert_eq!(
            preferred_domain_host("  HTTPS://SCP-Wiki.Wikidot.COM:8443/scp-173  "),
            Some("https".to_owned())
        );
        assert_eq!(
            preferred_domain_host("https://SCP-Wiki.Wikidot.COM:8443/scp-173"),
            Some("scp-wiki.wikidot.com".to_owned())
        );
        assert_eq!(
            preferred_domain_host("http://Example.Org./path"),
            Some("example.org".to_owned())
        );
        assert_eq!(preferred_domain_host("   ...  "), None);
        assert_eq!(preferred_domain_host(""), None);
    }

    #[test]
    fn preferred_domain_wikidot_slug_extracts_non_empty_subdomains_only() {
        assert_eq!(
            preferred_domain_wikidot_slug("https://scp-jp.wikidot.com/start"),
            Some("scp-jp".to_owned())
        );
        assert_eq!(preferred_domain_wikidot_slug(".wikidot.com"), None);
        assert_eq!(preferred_domain_wikidot_slug("wikidot.com"), None);
        assert_eq!(preferred_domain_wikidot_slug("example.com"), None);
    }

    #[test]
    fn local_file_host_site_slug_handles_known_and_configured_domains() {
        let mut config = Config::integration_testing();
        config.files_domain = ".files.wikijump.test".to_owned();

        assert_eq!(
            local_file_host_site_slug("SCP-Wiki.wikidot.com.", &config),
            Some("scp-wiki".to_owned())
        );
        assert_eq!(
            local_file_host_site_slug("scp-jp.wdfiles.com", &config),
            Some("scp-jp".to_owned())
        );
        assert_eq!(
            local_file_host_site_slug("sandbox.wjfiles.com", &config),
            Some("sandbox".to_owned())
        );
        assert_eq!(
            local_file_host_site_slug("alpha.FILES.wikijump.test", &config),
            Some("alpha".to_owned())
        );
        assert_eq!(local_file_host_site_slug(".wikidot.com", &config), None);
        assert_eq!(
            local_file_host_site_slug(".files.wikijump.test", &config),
            None
        );
        assert_eq!(
            local_file_host_site_slug("unrelated.example", &config),
            None
        );
    }

    #[test]
    fn is_wikidot_www_host_matches_exact_www_hosts_case_insensitively() {
        assert!(is_wikidot_www_host("www.wikidot.com"));
        assert!(is_wikidot_www_host(" WWW.WDFILES.COM. "));
        assert!(!is_wikidot_www_host("scp-wiki.wikidot.com"));
        assert!(!is_wikidot_www_host("sub.www.wikidot.com"));
    }

    #[test]
    fn direct_wdfiles_local_file_url_enforces_path_host_and_slug_boundaries() {
        assert_eq!(
            direct_wdfiles_local_file_url(
                "SCP-Wiki.wikidot.com.",
                "/local--files/scp-173/a.png"
            ),
            Some("https://scp-wiki.wdfiles.com/local--files/scp-173/a.png".to_owned())
        );
        assert_eq!(
            direct_wdfiles_local_file_url(
                "scp-wiki.wikidot.com",
                "/not-local-files/a.png"
            ),
            None
        );
        assert_eq!(
            direct_wdfiles_local_file_url("www.wikidot.com", "/local--files/start/a.png"),
            None
        );
        assert_eq!(
            direct_wdfiles_local_file_url(
                "scp-wiki.wdfiles.com",
                "/local--files/start/a.png"
            ),
            None
        );
        assert_eq!(
            direct_wdfiles_local_file_url(
                "-bad.wikidot.com",
                "/local--files/start/a.png"
            ),
            None
        );
        assert_eq!(
            direct_wdfiles_local_file_url(
                "bad-.wikidot.com",
                "/local--files/start/a.png"
            ),
            None
        );
        assert_eq!(
            direct_wdfiles_local_file_url(
                "bad_slug.wikidot.com",
                "/local--files/start/a.png"
            ),
            None
        );
        assert_eq!(
            direct_wdfiles_local_file_url(".wikidot.com", "/local--files/start/a.png"),
            None
        );
    }
}
