/*
 * services/caddy/test.rs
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

use super::service::RenderCache;
use super::structs::{CaddyfileOptions, CustomDomainData, SiteData, SiteDomainData};
use crate::config::Config;
use crate::services::context::test_state::state_with_database;
use crate::services::{CaddyService, ServiceContext};
use log::Level;
use maplit::hashmap;
use pretty_assertions::assert_eq;
use sea_orm::{DatabaseBackend, MockDatabase, TransactionTrait, Value};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};

fn build_config(main_domain: &str, files_domain: &str) -> Config {
    assert!(!main_domain.starts_with('.'));
    assert!(!files_domain.starts_with('.'));

    let mut config = Config::integration_testing();
    config.main_domain_no_dot = str!(main_domain);
    config.main_domain = format!(".{main_domain}");
    config.files_domain_no_dot = str!(files_domain);
    config.files_domain = format!(".{files_domain}");
    config
}

fn build_site_data() -> (SiteData, SiteData) {
    macro_rules! domain {
        ($domain:expr $(,)?) => {
            domain!($domain, true)
        };

        ($domain:expr, $www_redirect:expr $(,)?) => {
            CustomDomainData {
                domain: str!($domain),
                www_redirect: $www_redirect,
            }
        };
    }

    let basic = SiteData {
        sites: vec![
            (1, str!("foo"), None),
            (2, str!("bar"), Some(str!("example.com"))),
        ],
        domains: hashmap! {
            1 => SiteDomainData::default(),
            2 => SiteDomainData {
                aliases: vec![],
                custom_domains: vec![domain!("example.com")],
            },
        },
    };

    let full = SiteData {
        sites: vec![
            (1, str!("www"), None),
            (2, str!("empty"), None),
            (3, str!("mytest"), None),
            (
                4,
                str!("wanderers-library"),
                Some(str!("wandererslibrary.com")),
            ),
            (5, str!("scp-wiki"), Some(str!("scpwiki.com"))),
        ],
        domains: hashmap! {
            1 => SiteDomainData::default(),
            2 => SiteDomainData::default(),
            3 => SiteDomainData {
                aliases: vec![str!("check")],
                custom_domains: vec![domain!("example.com"), domain!("example.net", false)],
            },
            4 => SiteDomainData {
                aliases: vec![],
                custom_domains: vec![domain!("wandererslibrary.com")],
            },
            5 => SiteDomainData {
                aliases: vec![str!("scpwiki")],
                custom_domains: vec![
                    domain!("scpwiki.com"),
                    domain!("scp-wiki.net", false),
                    domain!("foundation.scp", false),
                    domain!("scp.foundation"),
                ],
            },
        },
    };

    (basic, full)
}

macro_rules! test_file_path {
    ($suffix:expr) => {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/services/caddy/testdata/Caddyfile.",
            $suffix,
        )
    };
}

const CADDYFILE_BASIC_PROD: &str = test_file_path!("basic_prod");
const CADDYFILE_BASIC_LOCAL: &str = test_file_path!("basic_local");
const CADDYFILE_BASIC_LOCAL_DEV: &str = test_file_path!("basic_localdev");
const CADDYFILE_BASIC_DIFFERENT_PROXIES: &str = test_file_path!("proxies");
const CADDYFILE_FULL_PROD: &str = test_file_path!("full_prod");
const CADDYFILE_LONG_DOMAIN: &str = test_file_path!("long");
const CADDYFILE_DEV_LOCALHOST: &str = test_file_path!("dev_localhost");

const UPDATE_TEST_FILES: bool = false;

fn trim_string(s: &mut String) {
    while s.ends_with('\n') {
        s.pop();
    }
}

fn snippet_body<'a>(caddyfile: &'a str, name: &str) -> &'a str {
    let marker = format!("({name}) {{");
    let marker_start = caddyfile
        .find(&marker)
        .unwrap_or_else(|| panic!("Caddy snippet {name:?} was not generated"));
    let body = &caddyfile[marker_start + marker.len()..];
    let mut depth = 1;

    for (offset, character) in body.char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &body[..offset];
                }
            }
            _ => {}
        }
    }

    panic!("Caddy snippet {name:?} was not closed");
}

#[test]
fn single_upstream_proxies_do_not_eject_their_only_backend() {
    const FRAMERAIL_HOST: &str = "framerail:3393";
    const WWS_HOST: &str = "wws:3466";

    let config = build_config("wikijump.test", "wjfiles.test");
    let (sites, _) = build_site_data();
    let caddyfile = CaddyService::generate_with_data(
        &config,
        &CaddyfileOptions {
            debug: false,
            local: false,
            http_port: None,
            https_port: None,
            wildcard_cert: None,
            deploy_host: None,
            framerail_host: cow!(FRAMERAIL_HOST),
            wws_host: cow!(WWS_HOST),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
        &sites,
    )
    .expect("failed to generate Caddyfile");

    for (snippet_name, expected_upstream) in [
        ("reverse_proxy_framerail", FRAMERAIL_HOST),
        ("reverse_proxy_wws", WWS_HOST),
    ] {
        let snippet = snippet_body(&caddyfile, snippet_name);
        let upstreams = snippet
            .lines()
            .map(str::trim)
            .find_map(|line| line.strip_prefix("to "))
            .unwrap_or_else(|| panic!("Caddy snippet {snippet_name:?} has no upstream"))
            .split_whitespace()
            .collect::<Vec<_>>();

        assert_eq!(
            upstreams,
            [expected_upstream],
            "Caddy snippet {snippet_name:?} must keep exactly one direct upstream",
        );

        for line in snippet.lines() {
            let Some(directive) = line.split_whitespace().next() else {
                continue;
            };
            let is_health_directive = directive.starts_with("health_")
                || matches!(
                    directive,
                    "fail_duration"
                        | "max_fails"
                        | "unhealthy_status"
                        | "unhealthy_latency"
                        | "unhealthy_request_count"
                );

            assert!(
                !is_health_directive,
                "single-upstream Caddy snippet {snippet_name:?} must not contain health-ejection directive {directive:?}",
            );
        }
    }
}

#[test]
fn generated_caddyfile_routes_exact_default_code_path_to_files_domain() {
    let config = build_config("wikijump.test", "wjfiles.test");
    let (sites, _) = build_site_data();
    let caddyfile = CaddyService::generate_with_data(
        &config,
        &CaddyfileOptions {
            debug: false,
            local: false,
            http_port: None,
            https_port: None,
            wildcard_cert: None,
            deploy_host: None,
            framerail_host: cow!("framerail:3393"),
            wws_host: cow!("wws:3466"),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
        &sites,
    )
    .expect("failed to generate Caddyfile");
    let serve_main = snippet_body(&caddyfile, "serve_main");
    let redirect_matcher = serve_main
        .split_once("@redirect {")
        .expect("serve_main has no redirect matcher")
        .1
        .split_once('}')
        .expect("redirect matcher was not closed")
        .0;
    let code_paths = redirect_matcher
        .lines()
        .map(str::trim)
        .filter_map(|line| line.strip_prefix("path "))
        .filter(|path| path.starts_with("/*/code"))
        .collect::<Vec<_>>();

    assert_eq!(code_paths, ["/*/code", "/*/code/*"]);
    for redirect in [
        "redir @page_code https://{vars.site_slug}.wjfiles.test/local--{re.page_code.2}/{re.page_code.1}{re.page_code.3} 302",
        "redir @category_code https://{vars.site_slug}.wjfiles.test/local--{re.category_code.3}/{re.category_code.1}%3A{re.category_code.2}{re.category_code.4} 302",
        "redir @page_html https://{vars.site_slug}.wjfiles.test/local--html/{re.page_html.1}/{re.page_html.2}/{host}/ 302",
        "redir @category_html https://{vars.site_slug}.wjfiles.test/local--html/{re.category_html.1}%3A{re.category_html.2}/{re.category_html.3}/{host}/ 302",
    ] {
        assert!(serve_main.contains(redirect), "{redirect}");
    }
    assert!(
        serve_main.contains("redir @redirect https://{vars.site_slug}.wjfiles.test{uri}"),
        "exact code path must use the files-domain redirect",
    );
}

#[test]
fn redirects_stay_on_the_configured_public_https_port() {
    let mut config = build_config("wikijump.dev.localhost", "wjfiles.dev.localhost");
    config.https_port = 18443;
    let (sites, _) = build_site_data();
    let caddyfile = CaddyService::generate_with_data(
        &config,
        &CaddyfileOptions {
            debug: false,
            local: true,
            http_port: Some(18080),
            https_port: Some(18443),
            wildcard_cert: None,
            deploy_host: Some(cow!("komodo:9120")),
            framerail_host: cow!("framerail:3393"),
            wws_host: cow!("wws:3466"),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
        &sites,
    )
    .expect("failed to generate Caddyfile");

    let redirects = caddyfile
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("redir "))
        .collect::<Vec<_>>();
    assert!(
        redirects.contains(&"redir https://example.com:18443{uri}"),
        "canonical-to-custom redirect lost the public port: {redirects:#?}",
    );
    assert!(
        redirects.contains(&"redir https://deploy.wikijump.dev.localhost:18443"),
        "deploy redirect lost the public port: {redirects:#?}",
    );
    assert!(
        redirects.contains(
            &"redir @redirect https://{vars.site_slug}.wjfiles.dev.localhost:18443{uri}"
        ),
        "files redirect lost the public port: {redirects:#?}",
    );
    assert!(
        redirects.iter().all(|line| line.contains(":18443")),
        "every redirect must stay on the public port: {redirects:#?}",
    );
}

#[test]
fn generated_caddyfiles_do_not_use_unsupported_push_directive() {
    let config = build_config("wikijump.test", "wjfiles.test");
    let (sites, _) = build_site_data();
    let caddyfile = CaddyService::generate_with_data(
        &config,
        &CaddyfileOptions {
            debug: false,
            local: false,
            http_port: None,
            https_port: None,
            wildcard_cert: None,
            deploy_host: None,
            framerail_host: cow!("framerail:3393"),
            wws_host: cow!("wws:3466"),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
        &sites,
    )
    .expect("failed to generate Caddyfile");

    assert!(
        !caddyfile.lines().any(|line| line.trim() == "push"),
        "generated Caddyfiles must not contain the removed HTTP/2 push directive",
    );
}

fn read_test_file(path: &str) -> String {
    let mut file = File::open(path).expect("Unable to open test file");
    let mut caddyfile = String::new();
    file.read_to_string(&mut caddyfile)
        .expect("Unable to read test file");

    trim_string(&mut caddyfile);
    caddyfile
}

fn write_test_file(path: &str, caddyfile: &str) {
    let mut file = File::create(path).expect("Unable to open test file");
    file.write_all(caddyfile.as_bytes())
        .expect("Unable to write to test file");
    file.write_all(b"\n")
        .expect("Unable to write final newline");
}

#[test]
fn deploy_proxies_strip_internal_headers_in_generated_and_provisional_configs() {
    let configs = [
        (
            "basic production fixture",
            read_test_file(CADDYFILE_BASIC_PROD),
        ),
        (
            "full production fixture",
            read_test_file(CADDYFILE_FULL_PROD),
        ),
        (
            "proxy fixture",
            read_test_file(CADDYFILE_BASIC_DIFFERENT_PROXIES),
        ),
        (
            "development provisional Caddyfile",
            String::from(include_str!("../../../../install/dev/caddy/Caddyfile")),
        ),
        (
            "production provisional Caddyfile",
            String::from(include_str!("../../../../install/prod/caddy/Caddyfile")),
        ),
    ];

    for (name, caddyfile) in configs {
        let deploy_block = caddyfile
            .split_once("deploy.")
            .unwrap_or_else(|| panic!("{name} has no deploy host block"))
            .1
            .split_once('}')
            .unwrap_or_else(|| panic!("{name} has an unterminated deploy host block"))
            .0;

        assert!(
            deploy_block.contains("import strip_headers")
                || deploy_block.contains("request_header -X-Wikijump-*"),
            "{name} does not strip client-supplied Wikijump headers before proxying",
        );
        assert!(
            deploy_block.contains("reverse_proxy"),
            "{name} canary did not select the deploy proxy block",
        );
    }
}

#[test]
fn generate_caddyfiles() {
    const DEPLOY_HOST: &str = "localhost:9120";
    const FRAMERAIL_HOST: &str = "framerail:3393";
    const WWS_HOST: &str = "wws:3466";
    const DNS_WILDCARD: &str = "digitalocean token123";

    let config_basic = build_config("wikijump.test", "wjfiles.test");
    let config_local = build_config("wikijump.localhost", "wjfiles.localhost");
    let config_long = build_config(
        "site.wikijump.com",
        "wjfiles.host.site.somedomain.example.com",
    );
    let config_dev_localhost = {
        let mut config = build_config("wikijump.dev.localhost", "wjfiles.dev.localhost");
        config.https_port = 18443;
        config
    };
    let (sites_basic, sites_full) = build_site_data();

    macro_rules! check {
        ($path:expr, $config:expr, $sites:expr, $options:expr $(,)?) => {{
            let expected = read_test_file($path);
            let actual = {
                let mut caddyfile =
                    CaddyService::generate_with_data(&$config, &$options, &$sites)
                        .expect("failed to generate Caddyfile");

                trim_string(&mut caddyfile);
                caddyfile
            };

            if UPDATE_TEST_FILES {
                write_test_file($path, &actual);
            } else {
                assert_eq!(
                    expected,
                    actual,
                    "\
Generated Caddy file did not match!


UNIT TEST INFO:
* Expected output: {}
* Main domain: {}
* Files domain: {}
* Site data: {}
* Options: {:#?}
",
                    expected,
                    $config.main_domain_no_dot,
                    $config.files_domain_no_dot,
                    stringify!($sites),
                    $options,
                );
            }
        }};
    }

    check!(
        CADDYFILE_BASIC_PROD,
        config_basic,
        sites_basic,
        CaddyfileOptions {
            debug: false,
            local: false,
            http_port: None,
            https_port: None,
            wildcard_cert: Some(cow!(DNS_WILDCARD)),
            deploy_host: Some(cow!(DEPLOY_HOST)),
            framerail_host: cow!(FRAMERAIL_HOST),
            wws_host: cow!(WWS_HOST),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
    );

    check!(
        CADDYFILE_BASIC_LOCAL,
        config_local,
        sites_basic,
        CaddyfileOptions {
            debug: false,
            local: true,
            http_port: None,
            https_port: None,
            wildcard_cert: None,
            deploy_host: None,
            framerail_host: cow!(FRAMERAIL_HOST),
            wws_host: cow!(WWS_HOST),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
    );

    check!(
        CADDYFILE_BASIC_LOCAL_DEV,
        config_local,
        sites_basic,
        CaddyfileOptions {
            debug: true,
            local: true,
            http_port: Some(8000),
            https_port: Some(8443),
            wildcard_cert: None,
            deploy_host: None,
            framerail_host: cow!(FRAMERAIL_HOST),
            wws_host: cow!(WWS_HOST),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
    );

    check!(
        CADDYFILE_BASIC_DIFFERENT_PROXIES,
        config_basic,
        sites_basic,
        CaddyfileOptions {
            debug: false,
            local: false,
            http_port: None,
            https_port: None,
            wildcard_cert: None,
            deploy_host: Some(cow!("komodo_host")),
            framerail_host: cow!("web_proxy_host"),
            wws_host: cow!("wws_proxy_host"),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
    );

    check!(
        CADDYFILE_FULL_PROD,
        config_basic,
        sites_full,
        CaddyfileOptions {
            debug: false,
            local: false,
            http_port: None,
            https_port: None,
            wildcard_cert: Some(cow!(DNS_WILDCARD)),
            deploy_host: Some(cow!(DEPLOY_HOST)),
            framerail_host: cow!(FRAMERAIL_HOST),
            wws_host: cow!(WWS_HOST),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
    );

    check!(
        CADDYFILE_LONG_DOMAIN,
        config_long,
        sites_basic,
        CaddyfileOptions {
            debug: false,
            local: false,
            http_port: None,
            https_port: None,
            wildcard_cert: None,
            deploy_host: None,
            framerail_host: cow!(FRAMERAIL_HOST),
            wws_host: cow!(WWS_HOST),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
    );

    check!(
        CADDYFILE_DEV_LOCALHOST,
        config_dev_localhost,
        sites_basic,
        CaddyfileOptions {
            debug: false,
            local: true,
            http_port: Some(18080),
            https_port: Some(18443),
            wildcard_cert: None,
            deploy_host: None,
            framerail_host: cow!(FRAMERAIL_HOST),
            wws_host: cow!(WWS_HOST),
            https_only: false,
            acme_email: None,
            on_demand_tls_ask: None,
        },
    );

    if UPDATE_TEST_FILES {
        panic!(
            "UPDATE_TEST_FILES is set to true! Disable this flag before attempting to run CI"
        );
    }
}

#[test]
fn caddyfile_options_debug_redacts_wildcard_cert() {
    const DNS_WILDCARD_CANARY: &str = "provider WILDCARD_DEBUG_CANARY_12345";

    let options = CaddyfileOptions {
        debug: false,
        local: false,
        http_port: None,
        https_port: None,
        wildcard_cert: Some(cow!(DNS_WILDCARD_CANARY)),
        deploy_host: Some(cow!("localhost:9120")),
        framerail_host: cow!("framerail:3393"),
        wws_host: cow!("wws:3466"),
        https_only: false,
        acme_email: None,
        on_demand_tls_ask: None,
    };

    let debug = format!("{options:#?}");

    assert!(!debug.contains(DNS_WILDCARD_CANARY));
    assert!(!debug.contains("WILDCARD_DEBUG_CANARY_12345"));
    assert!(debug.contains("wildcard_cert"));
    assert!(debug.contains("[redacted]"));
}

#[test]
fn caddyfile_version_is_deterministic() {
    let (basic, full) = build_site_data();

    assert_eq!(
        CaddyService::hash_site_data(&basic),
        CaddyService::hash_site_data(&basic),
    );
    assert_ne!(
        CaddyService::hash_site_data(&basic),
        CaddyService::hash_site_data(&full),
    );

    let mut reordered = basic.clone();
    reordered.sites.reverse();
    assert_eq!(
        CaddyService::hash_site_data(&basic),
        CaddyService::hash_site_data(&reordered),
    );
}

#[test]
fn caddyfile_version_tracks_routing_inputs() {
    let (mut data, _) = build_site_data();
    let mut previous = CaddyService::hash_site_data(&data);

    macro_rules! assert_changed {
        () => {{
            let current = CaddyService::hash_site_data(&data);
            assert_ne!(previous, current, "routing version did not change");
            previous = current;
        }};
    }

    data.sites.push((3, str!("baz"), None));
    data.domains.insert(3, SiteDomainData::default());
    assert_changed!();

    data.sites[0].1 = str!("foo-renamed");
    assert_changed!();

    data.sites[1].2 = Some(str!("other.example.com"));
    assert_changed!();

    data.domains
        .get_mut(&1)
        .unwrap()
        .aliases
        .push(str!("foo-alias"));
    assert_changed!();

    data.domains.get_mut(&1).unwrap().aliases.clear();
    assert_changed!();

    data.domains
        .get_mut(&1)
        .unwrap()
        .custom_domains
        .push(CustomDomainData {
            domain: str!("foo.example.com"),
            www_redirect: true,
        });
    assert_changed!();

    data.domains.get_mut(&1).unwrap().custom_domains.clear();
    assert_changed!();

    data.domains
        .get_mut(&2)
        .unwrap()
        .custom_domains
        .push(CustomDomainData {
            domain: str!("other.example.com"),
            www_redirect: true,
        });
    data.domains.get_mut(&2).unwrap().custom_domains[0].www_redirect = false;
    assert_ne!(
        previous,
        CaddyService::hash_site_data(&data),
        "www_redirect change did not change the routing version",
    );
}

fn test_options() -> CaddyfileOptions<'static> {
    CaddyfileOptions {
        debug: false,
        local: false,
        http_port: None,
        https_port: None,
        wildcard_cert: None,
        deploy_host: None,
        framerail_host: cow!("framerail:3393"),
        wws_host: cow!("wws:3466"),
        https_only: false,
        acme_email: None,
        on_demand_tls_ask: None,
    }
}

fn generate(
    config: &Config,
    options: &CaddyfileOptions<'static>,
    data: &SiteData,
) -> String {
    CaddyService::generate_with_data(config, options, data)
        .expect("failed to generate Caddyfile")
}

#[test]
fn poisoned_sites_are_skipped() {
    let config = build_config("wikijump.test", "wjfiles.test");
    let (basic, _) = build_site_data();

    // The shapes that once broke Caddyfile generation in production:
    // a slug with a colon (parsed as host:port), an empty slug, and a
    // non-ASCII slug. None of them may alter the output for the
    // healthy sites.
    let mut poisoned = basic.clone();
    for (site_id, slug) in [(3, "pentest:x"), (4, ""), (5, "サイト")] {
        poisoned.sites.push((site_id, str!(slug), None));
        poisoned.domains.insert(site_id, SiteDomainData::default());
    }

    let local_options = CaddyfileOptions {
        local: true,
        ..test_options()
    };

    for options in [test_options(), local_options] {
        assert_eq!(
            generate(&config, &options, &basic),
            generate(&config, &options, &poisoned),
            "poisoned sites must not alter the generated Caddyfile",
        );
    }
}

#[test]
fn duplicate_aliases_are_skipped() {
    let config = build_config("wikijump.test", "wjfiles.test");

    let clean = SiteData {
        sites: vec![(1, str!("tenant"), None), (2, str!("other"), None)],
        domains: hashmap! {
            1 => SiteDomainData::default(),
            2 => SiteDomainData::default(),
        },
    };

    // An alias equal to its own site's slug duplicates the canonical
    // address ("ambiguous site definition"); another site claiming
    // the same alias duplicates it as well. Both must be dropped.
    let poisoned = SiteData {
        sites: vec![(1, str!("tenant"), None), (2, str!("other"), None)],
        domains: hashmap! {
            1 => SiteDomainData {
                aliases: vec![str!("tenant")],
                custom_domains: vec![],
            },
            2 => SiteDomainData {
                aliases: vec![str!("tenant"), str!("other")],
                custom_domains: vec![],
            },
        },
    };

    assert_eq!(
        generate(&config, &test_options(), &clean),
        generate(&config, &test_options(), &poisoned),
        "duplicate aliases must not alter the generated Caddyfile",
    );
}

#[test]
fn invalid_alias_slugs_are_skipped() {
    let config = build_config("wikijump.test", "wjfiles.test");

    let clean = SiteData {
        sites: vec![(1, str!("tenant"), None)],
        domains: hashmap! {
            1 => SiteDomainData::default(),
        },
    };

    let poisoned = SiteData {
        sites: vec![(1, str!("tenant"), None)],
        domains: hashmap! {
            1 => SiteDomainData {
                aliases: vec![str!("bad:slug"), str!("サイト")],
                custom_domains: vec![],
            },
        },
    };

    assert_eq!(
        generate(&config, &test_options(), &clean),
        generate(&config, &test_options(), &poisoned),
        "invalid aliases must not alter the generated Caddyfile",
    );
}

#[test]
fn invalid_and_duplicate_custom_domains_are_skipped() {
    let config = build_config("wikijump.test", "wjfiles.test");

    macro_rules! custom {
        ($domain:expr) => {
            CustomDomainData {
                domain: str!($domain),
                www_redirect: true,
            }
        };
    }

    // Site 1 keeps "dup.example.com" (first claim wins); site 2's
    // copy of it, and both sites' invalid domains, are dropped.
    let clean = SiteData {
        sites: vec![(1, str!("first"), None), (2, str!("second"), None)],
        domains: hashmap! {
            1 => SiteDomainData {
                aliases: vec![],
                custom_domains: vec![custom!("dup.example.com")],
            },
            2 => SiteDomainData::default(),
        },
    };

    let poisoned = SiteData {
        sites: vec![(1, str!("first"), None), (2, str!("second"), None)],
        domains: hashmap! {
            1 => SiteDomainData {
                aliases: vec![],
                custom_domains: vec![
                    custom!("bad!.example.com"),
                    custom!("dup.example.com"),
                ],
            },
            2 => SiteDomainData {
                aliases: vec![],
                custom_domains: vec![
                    custom!("dup.example.com"),
                    custom!("bad:port.example.com"),
                ],
            },
        },
    };

    assert_eq!(
        generate(&config, &test_options(), &clean),
        generate(&config, &test_options(), &poisoned),
        "invalid or duplicate custom domains must not alter the generated Caddyfile",
    );
}

#[test]
fn missing_preferred_domain_falls_back_to_canonical() {
    let config = build_config("wikijump.test", "wjfiles.test");

    // A preferred domain with no matching custom domain used to panic
    // during generation. It must now fall back to the canonical
    // domain, producing exactly the output for no preferred domain.
    let with_missing = SiteData {
        sites: vec![(1, str!("foo"), Some(str!("missing.example.com")))],
        domains: hashmap! {
            1 => SiteDomainData::default(),
        },
    };
    let without = SiteData {
        sites: vec![(1, str!("foo"), None)],
        domains: hashmap! {
            1 => SiteDomainData::default(),
        },
    };

    assert_eq!(
        generate(&config, &test_options(), &with_missing),
        generate(&config, &test_options(), &without),
        "missing preferred domain must fall back to the canonical domain",
    );
}

#[test]
fn https_only_enforces_http_redirect_and_hsts() {
    let config = build_config("wikijump.test", "wjfiles.test");
    let data = SiteData {
        sites: vec![(1, str!("foo"), None)],
        domains: hashmap! {
            1 => SiteDomainData::default(),
        },
    };
    let mut options = test_options();
    options.https_only = true;

    let rendered = generate(&config, &options, &data);
    assert!(
        rendered.contains("http:// {\n\tredir https://{host}{uri} permanent\n}"),
        "expected HTTP-to-HTTPS permanent redirect block in Caddyfile:\n{rendered}",
    );
    assert!(
        rendered.contains(
            r#"header Strict-Transport-Security "max-age=31536000; includeSubDomains""#
        ),
        "expected HSTS header in HTTPS-only Caddyfile:\n{rendered}",
    );
}

#[test]
fn on_demand_tls_configures_acme_and_custom_domains() {
    let config = build_config("wikijump.test", "wjfiles.test");
    let data = SiteData {
        sites: vec![(1, str!("scp-wiki"), Some(str!("scpwiki.com")))],
        domains: hashmap! {
            1 => SiteDomainData {
                aliases: vec![],
                custom_domains: vec![CustomDomainData {
                    domain: str!("scpwiki.com"),
                    www_redirect: true,
                }],
            },
        },
    };
    let mut options = test_options();
    options.local = false;
    options.acme_email = Some(cow!("ops@wikijump.com"));
    options.on_demand_tls_ask = Some(cow!("http://deepwell:2747/tls-check"));

    let rendered = generate(&config, &options, &data);
    assert!(rendered.contains("email ops@wikijump.com"));
    assert!(
        rendered.contains("on_demand_tls {\n\t\task http://deepwell:2747/tls-check\n\t}")
    );
    assert!(rendered.contains(
        "scpwiki.com {\n\ttls {\n\t\ton_demand\n\t\timport edge_tls_settings\n\t}"
    ));
}

#[test]
fn hsts_header_respects_config_and_local_flag() {
    let mut config = build_config("wikijump.test", "wjfiles.test");
    let data = SiteData {
        sites: vec![(1, str!("foo"), None)],
        domains: hashmap! {
            1 => SiteDomainData::default(),
        },
    };

    config.enable_hsts = false;
    let disabled = generate(&config, &test_options(), &data);
    assert!(!disabled.contains("Strict-Transport-Security"));

    config.enable_hsts = true;
    let enabled = generate(&config, &test_options(), &data);
    assert!(enabled.contains(
        r#"header Strict-Transport-Security "max-age=31536000; includeSubDomains""#
    ));

    let mut local_opts = test_options();
    local_opts.local = true;
    let local = generate(&config, &local_opts, &data);
    assert!(!local.contains("Strict-Transport-Security"));
}

fn custom_domain(domain: &str, www_redirect: bool) -> CustomDomainData {
    CustomDomainData {
        domain: str!(domain),
        www_redirect,
    }
}

fn site_with_domains(custom_domains: Vec<CustomDomainData>) -> SiteData {
    SiteData {
        sites: vec![(1, str!("tenant"), None)],
        domains: hashmap! {
            1 => SiteDomainData {
                aliases: vec![],
                custom_domains,
            },
        },
    }
}

#[test]
fn trailing_dot_custom_domains_are_skipped_without_being_rewritten() {
    let config = build_config("wikijump.localhost", "wjfiles.localhost");
    let options = test_options();
    let clean = site_with_domains(vec![custom_domain("kept.example.com", false)]);
    let stored = site_with_domains(vec![
        custom_domain("dotted.example.com.", false),
        custom_domain("kept.example.com", false),
        custom_domain("pentest.wikijump.localhost.", false),
        custom_domain("two-dots.example.com..", false),
        custom_domain("wikijump.localhost.", false),
    ]);

    let mut cache = RenderCache::default();
    let rendered = cache.render(&config, &options, &stored).unwrap();
    assert_eq!(rendered, generate(&config, &options, &clean));

    for (domain, reason) in [
        (
            "wikijump.localhost.",
            "not in canonical form (stored with a trailing dot)",
        ),
        (
            "dotted.example.com.",
            "not in canonical form (stored with a trailing dot)",
        ),
        ("two-dots.example.com..", "not a valid hostname"),
    ] {
        let message = format!(
            "Skipping custom domain '{domain}' for site ID 1 in Caddyfile: {reason}",
        );
        assert_eq!(cache.skip_log_level(&message), Level::Debug, "{message}");
    }
}

#[test]
fn duplicate_site_and_www_addresses_are_skipped() {
    let config = build_config("wikijump.test", "wjfiles.test");
    let options = test_options();
    let mut duplicated = site_with_domains(vec![
        custom_domain("a.example.com", true),
        custom_domain("www.b.example.com", false),
        custom_domain("b.example.com", true),
    ]);
    duplicated.sites.push((2, str!("tenant"), None));

    let clean = site_with_domains(vec![
        custom_domain("a.example.com", true),
        custom_domain("www.b.example.com", false),
    ]);
    assert_eq!(
        generate(&config, &options, &duplicated),
        generate(&config, &options, &clean),
    );
}

#[test]
fn skip_messages_are_errors_only_until_they_repeat() {
    const INVALID: &str = "Skipping custom domain 'bad!.example.com' for site ID 1 in Caddyfile: not a valid hostname";

    let config = build_config("wikijump.test", "wjfiles.test");
    let options = test_options();
    let mut cache = RenderCache::default();
    assert_eq!(cache.skip_log_level(INVALID), Level::Error);

    let invalid = custom_domain("bad!.example.com", false);
    let first = site_with_domains(vec![invalid.clone()]);
    cache.render(&config, &options, &first).unwrap();
    assert_eq!(cache.skip_log_level(INVALID), Level::Debug);

    let grown = site_with_domains(vec![invalid, custom_domain("new.example.com", false)]);
    cache.render(&config, &options, &grown).unwrap();
    assert_eq!(cache.skip_log_level(INVALID), Level::Debug);

    let fixed = site_with_domains(vec![custom_domain("new.example.com", false)]);
    cache.render(&config, &options, &fixed).unwrap();
    assert_eq!(cache.skip_log_level(INVALID), Level::Error);
}

#[test]
fn render_cache_follows_every_input() {
    let config = build_config("wikijump.test", "wjfiles.test");
    let (basic, full) = build_site_data();
    let options = test_options();
    let mut cache = RenderCache::default();

    let mut check = |config: &Config, options: &CaddyfileOptions<'static>, data| {
        let expected = generate(config, options, data);
        for _ in 0..2 {
            assert_eq!(cache.render(config, options, data).unwrap(), expected);
        }
        expected
    };

    let mut hsts = config.clone();
    hsts.enable_hsts = !config.enable_hsts;
    let mut port = config.clone();
    port.https_port = 18443;
    let debug = CaddyfileOptions {
        debug: true,
        ..test_options()
    };

    let rendered = [
        check(&config, &options, &basic),
        check(&config, &options, &full),
        check(&config, &debug, &full),
        check(&hsts, &options, &full),
        check(&port, &options, &full),
        check(&build_config("other.test", "wjfiles.test"), &options, &full),
        check(
            &build_config("wikijump.test", "other.test"),
            &options,
            &full,
        ),
    ];
    for pair in rendered.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }
}

#[tokio::test]
async fn site_data_loads_in_three_queries_for_any_number_of_sites() {
    // MockDatabase reads tuple columns by sorted key order, so the keys are positions.
    fn row<const N: usize>(values: [Value; N]) -> BTreeMap<String, Value> {
        values
            .into_iter()
            .enumerate()
            .map(|(index, value)| (index.to_string(), value))
            .collect()
    }

    let database = MockDatabase::new(DatabaseBackend::Postgres)
        .append_query_results([
            vec![
                row([1_i64.into(), "foo".into(), None::<String>.into()]),
                row([2_i64.into(), "bar".into(), Some("example.com").into()]),
                row([3_i64.into(), "baz".into(), None::<String>.into()]),
            ],
            vec![
                row([3_i64.into(), "baz-two".into()]),
                row([9_i64.into(), "orphan".into()]),
                row([3_i64.into(), "baz-one".into()]),
            ],
            vec![
                row([2_i64.into(), "example.com".into(), true.into()]),
                row([9_i64.into(), "orphan.example.com".into(), false.into()]),
            ],
        ])
        .into_connection();
    let state = state_with_database(database.clone()).await;
    let transaction = database.begin().await.unwrap();
    let ctx = ServiceContext::new(&state, &transaction);
    let options = test_options();

    let generated = CaddyService::generate(&ctx, &options).await.unwrap();
    drop(ctx);
    transaction.commit().await.unwrap();

    let expected = SiteData {
        sites: vec![
            (1, str!("foo"), None),
            (2, str!("bar"), Some(str!("example.com"))),
            (3, str!("baz"), None),
        ],
        domains: hashmap! {
            1 => SiteDomainData::default(),
            2 => SiteDomainData {
                aliases: vec![],
                custom_domains: vec![custom_domain("example.com", true)],
            },
            3 => SiteDomainData {
                aliases: vec![str!("baz-two"), str!("baz-one")],
                custom_domains: vec![],
            },
        },
    };
    assert_eq!(generated, generate(&state.config, &options, &expected));

    let queries = database
        .into_transaction_log()
        .iter()
        .flat_map(|transaction| transaction.statements())
        .filter(|statement| statement.sql.starts_with("SELECT"))
        .count();
    assert_eq!(queries, 3);
}
