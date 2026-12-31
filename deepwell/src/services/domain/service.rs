/*
 * services/domain/service.rs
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

use super::structs::{CreateCustomDomain, CustomDomainTlsEntry, DomainTlsCheckResult};
use crate::config::Config;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::site::{self, Entity as Site, Model as SiteModel};
use crate::models::site_domain::{self, Entity as SiteDomain, Model as SiteDomainModel};
use crate::services::ServiceContext;
use crate::utils::now;
use redis::AsyncCommands;
use sea_orm::QueryOrder;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DeleteResult, EntityTrait, JoinType, QueryFilter,
    QuerySelect, RelationTrait, Set,
};
use std::borrow::Cow;

pub const DEFAULT_SITE_SLUG: &str = "www";

#[derive(Debug)]
pub struct DomainService;

impl DomainService {
    pub async fn create_custom(
        ctx: &ServiceContext<'_>,
        CreateCustomDomain {
            domain,
            site_id,
            www_redirect,
        }: CreateCustomDomain,
    ) -> Result<()> {
        let domain = canonicalize_domain(&domain);
        info!("Creating custom domain '{domain}' (site ID {site_id})");

        let make_error = || {
            Error::new(
                format!("failed to create new custom domain for site ID {}", site_id),
                ErrorType::CustomDomain,
            )
        };

        if Self::custom_domain_exists(ctx, &domain)
            .await
            .or_raise(make_error)?
        {
            error!("Custom domain '{domain}' already exists, cannot create");
            bail!(Error::new(
                format!("cannot create domain '{}', already exists", domain),
                ErrorType::CustomDomainExists,
            ));
        }

        validate_domain(&domain).or_raise(make_error)?;

        let config = ctx.config();
        if is_platform_domain(config, &domain) {
            error!(
                "Custom domains cannot be the Wikijump main domain ('{}') or files domain ('{}'), or subdomains of them: {}",
                config.main_domain_no_dot, config.files_domain_no_dot, domain,
            );
            bail!(Error::new(
                format!(
                    "cannot create domain '{}', must not be the Wikijump main ('{}') or files domains ('{}') or a subdomain of them",
                    domain, config.main_domain_no_dot, config.files_domain_no_dot
                ),
                ErrorType::CustomDomainSubdomain,
            ));
        }

        let txn = ctx.transaction();
        let model = site_domain::ActiveModel {
            domain: Set(domain),
            site_id: Set(site_id),
            created_at: Set(now()),
            www_redirect: Set(www_redirect),
        };
        model.insert(txn).await.or_raise(make_error)?;
        Self::invalidate_site_domain_cache(ctx, site_id)
            .await
            .or_raise(make_error)?;
        Ok(())
    }

    pub async fn list_all_custom_domains(
        ctx: &ServiceContext<'_>,
    ) -> Result<Vec<CustomDomainTlsEntry>> {
        let txn = ctx.transaction();
        let rows = SiteDomain::find()
            .order_by_asc(site_domain::Column::Domain)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list custom domains for certificate provisioning",
                    ErrorType::CustomDomain,
                )
            })?;

        Ok(tls_entries(rows))
    }

    pub async fn check_domain_for_tls(
        ctx: &ServiceContext<'_>,
        raw_domain: &str,
    ) -> Result<DomainTlsCheckResult> {
        let domain = canonicalize_domain(raw_domain.trim());
        if validate_domain(&domain).is_err() {
            return Ok(DomainTlsCheckResult {
                domain,
                authorized: false,
                reason: "invalid_domain",
            });
        }

        let config = ctx.config();
        let custom_domains = Self::custom_domains_matching(ctx, &domain).await?;
        let (mut authorized, mut reason) =
            evaluate_tls_domain_authorization(config, &domain, &[], &custom_domains);
        if !authorized {
            let site_slugs = Self::live_site_slugs_matching(ctx, &domain).await?;
            (authorized, reason) = evaluate_tls_domain_authorization(
                config,
                &domain,
                &site_slugs,
                &custom_domains,
            );
        }

        Ok(DomainTlsCheckResult {
            domain,
            authorized,
            reason,
        })
    }

    /// Every custom domain that can authorize the canonical `domain`: rows whose
    /// canonical form is the domain itself or the domain without its `www.`.
    async fn custom_domains_matching(
        ctx: &ServiceContext<'_>,
        domain: &str,
    ) -> Result<Vec<CustomDomainTlsEntry>> {
        let spellings = [Some(domain), domain.strip_prefix("www.")]
            .into_iter()
            .flatten()
            .flat_map(|name| [name.to_owned(), format!("{name}.")])
            .collect::<Vec<_>>();
        let rows = SiteDomain::find()
            .filter(Expr::cust_with_values(
                "lower(domain COLLATE \"C\") = ANY($1::TEXT[])",
                [spellings],
            ))
            .order_by_asc(site_domain::Column::Domain)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load custom domains for TLS authorization check",
                    ErrorType::CustomDomain,
                )
            })?;
        Ok(tls_entries(rows))
    }

    /// Every live site slug that can authorize the canonical `domain` as the
    /// site's own hostname, with or without `www.`.
    async fn live_site_slugs_matching(
        ctx: &ServiceContext<'_>,
        domain: &str,
    ) -> Result<Vec<String>> {
        let slugs = [Some(domain), domain.strip_prefix("www.")]
            .into_iter()
            .flatten()
            .filter_map(|name| name.strip_suffix(ctx.config().main_domain.as_str()))
            .collect::<Vec<_>>();
        if slugs.is_empty() {
            return Ok(Vec::new());
        }
        Site::find()
            .select_only()
            .column(site::Column::Slug)
            .filter(site::Column::Slug.is_in(slugs))
            .filter(site::Column::DeletedAt.is_null())
            .into_tuple()
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site slugs for TLS authorization check",
                    ErrorType::CustomDomain,
                )
            })
    }

    pub async fn invalidate_site_domain_cache(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<()> {
        let mut redis = ctx.redis();
        let _: usize =
            redis
                .del(format!("site_domain:{site_id}"))
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to invalidate cached site domain for site {site_id}"
                        ),
                        ErrorType::RedisQuery,
                    )
                })?;
        Ok(())
    }

    pub async fn remove_custom(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        domain: String,
    ) -> Result<()> {
        let domain = canonicalize_domain(&domain);
        info!("Deleting custom domain '{domain}'");

        let make_error = || {
            Error::new(
                format!("failed to remove custom domain '{}'", domain),
                ErrorType::CustomDomain,
            )
        };

        let txn = ctx.transaction();

        let DeleteResult { rows_affected, .. } = SiteDomain::delete_by_id(&domain)
            .exec(txn)
            .await
            .or_raise(make_error)?;

        if rows_affected == 1 {
            ctx.invalidate_site_read_cache(site_id);
            Self::invalidate_site_domain_cache(ctx, site_id)
                .await
                .or_raise(make_error)?;
            Ok(())
        } else {
            bail!(Error::new(
                format!("cannot remove custom domain '{}', not found", domain),
                ErrorType::CustomDomainNotFound,
            ));
        }
    }

    pub async fn remove_all_custom(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<u64> {
        info!("Removing all custom domains for site ID {site_id}");

        let make_error = || {
            Error::new(
                format!("failed to remove custom domains for site ID {site_id}"),
                ErrorType::CustomDomain,
            )
        };

        let txn = ctx.transaction();
        let DeleteResult { rows_affected, .. } = SiteDomain::delete_many()
            .filter(site_domain::Column::SiteId.eq(site_id))
            .exec(txn)
            .await
            .or_raise(make_error)?;

        if rows_affected > 0 {
            ctx.invalidate_site_read_cache(site_id);
            Self::invalidate_site_domain_cache(ctx, site_id)
                .await
                .or_raise(make_error)?;
        }

        Ok(rows_affected)
    }

    pub async fn site_from_custom_domain_optional(
        ctx: &ServiceContext<'_>,
        domain: &str,
    ) -> Result<Option<SiteModel>> {
        info!("Getting site for custom domain {domain:?}");

        let make_error = || {
            Error::new(
                format!("failed to get site model from custom domain '{}'", domain),
                ErrorType::CustomDomain,
            )
        };

        let txn = ctx.transaction();
        let model = Site::find()
            .join(JoinType::Join, site::Relation::SiteDomain.def())
            .filter(site_domain::Column::Domain.eq(canonicalize_domain(domain)))
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(model)
    }

    #[inline]
    pub async fn custom_domain_exists(
        ctx: &ServiceContext<'_>,
        domain: &str,
    ) -> Result<bool> {
        Self::site_from_custom_domain_optional(ctx, domain)
            .await
            .map(|site| site.is_some())
    }

    #[inline]
    pub fn get_canonical(config: &Config, site_slug: &str) -> String {
        format!("{}{}", site_slug, config.main_domain)
    }

    #[inline]
    pub fn get_files_authority(config: &Config, site_slug: &str) -> String {
        config.public_authority(&format!("{}{}", site_slug, config.files_domain))
    }

    pub fn preferred_domain<'a>(config: &'a Config, site: &'a SiteModel) -> Cow<'a, str> {
        debug!(
            "Getting preferred domain for site '{}' (ID {})",
            site.slug, site.site_id,
        );

        match &site.preferred_domain {
            Some(domain) => cow!(domain),
            None if site.slug == DEFAULT_SITE_SLUG => Self::www_domain(config),
            None => Cow::Owned(Self::get_canonical(config, &site.slug)),
        }
    }

    pub fn preferred_https_origin(config: &Config, site: &SiteModel) -> String {
        Self::preferred_https_origin_for_domain(
            config,
            &Self::preferred_domain(config, site),
        )
    }

    pub fn preferred_authority(config: &Config, site: &SiteModel) -> String {
        config.public_authority(&Self::preferred_domain(config, site))
    }

    pub fn preferred_https_origin_for_domain(config: &Config, domain: &str) -> String {
        format!("https://{}", config.public_authority(domain))
    }

    #[inline]
    fn www_domain(config: &Config) -> Cow<'_, str> {
        Cow::Borrowed(&config.main_domain_no_dot)
    }

    pub async fn list_custom(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<SiteDomainModel>> {
        info!("Getting domains for site ID {site_id}");

        let make_error = || {
            Error::new(
                format!("failed to list all custom domains for site ID {}", site_id),
                ErrorType::CustomDomain,
            )
        };

        let txn = ctx.transaction();
        let models = SiteDomain::find()
            .filter(site_domain::Column::SiteId.eq(site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(models)
    }
}

#[cfg(test)]
mod tests {
    use super::{DomainService, canonicalize_domain, is_platform_domain};
    use crate::config::Config;
    use crate::error::ErrorType;
    use crate::models::site_domain;
    use crate::services::ServiceContext;
    use crate::services::context::test_state::state_with_database;
    use sea_orm::{DatabaseBackend, DbErr, MockDatabase, TransactionTrait, Value};
    use std::collections::BTreeMap;
    use time::OffsetDateTime;

    fn config_with_port(https_port: u16) -> Config {
        Config {
            https_port,
            ..Config::integration_testing()
        }
    }

    #[test]
    fn preferred_https_origin_omits_the_default_port_and_keeps_custom_ports() {
        assert_eq!(
            DomainService::preferred_https_origin_for_domain(
                &config_with_port(443),
                "platform.example.test",
            ),
            "https://platform.example.test",
        );
        assert_eq!(
            DomainService::preferred_https_origin_for_domain(
                &config_with_port(18445),
                "platform.example.test",
            ),
            "https://platform.example.test:18445",
        );
    }

    #[test]
    fn files_authority_carries_the_public_port_only_when_it_is_not_443() {
        let config = config_with_port(443);
        assert_eq!(
            DomainService::get_files_authority(&config, "scp-wiki"),
            format!("scp-wiki{}", config.files_domain),
        );

        let config = config_with_port(18443);
        assert_eq!(
            DomainService::get_files_authority(&config, "scp-wiki"),
            format!("scp-wiki{}:18443", config.files_domain),
        );
    }

    #[test]
    fn canonicalize_domain_lowercases_and_strips_one_trailing_dot() {
        assert_eq!(
            canonicalize_domain("W2C-ALPHA.example"),
            "w2c-alpha.example"
        );
        assert_eq!(
            canonicalize_domain("w2c-alpha.example."),
            "w2c-alpha.example"
        );
        assert_eq!(canonicalize_domain("Example.COM"), "example.com");
        assert_eq!(canonicalize_domain("example.com"), "example.com");
        assert_eq!(canonicalize_domain("example.com.."), "example.com.");
        assert_eq!(
            canonicalize_domain(&canonicalize_domain("A.B.Example.")),
            "a.b.example",
        );
    }

    #[test]
    fn platform_domain_covers_the_apex_and_subdomains() {
        let config = Config::integration_testing();

        for domain in [
            "wikijump.com",
            "wjfiles.com",
            "site.wikijump.com",
            "site.wjfiles.com",
            "deep.site.wikijump.com",
        ] {
            assert!(is_platform_domain(&config, domain), "{domain}");
        }

        for domain in [
            "example.com",
            "notwikijump.com",
            "wikijump.com.example.com",
            "mywjfiles.com",
        ] {
            assert!(!is_platform_domain(&config, domain), "{domain}");
        }
    }

    #[tokio::test]
    async fn tls_checks_load_only_rows_that_can_match() {
        let custom = |domain: &str| site_domain::Model {
            domain: domain.to_owned(),
            site_id: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            www_redirect: true,
        };
        let failure = || DbErr::Custom("domain query failed".to_owned());
        let none = Vec::<site_domain::Model>::new;
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[custom("Custom.example")]])
            .append_query_results([none()])
            .append_query_results([[BTreeMap::from([("0_slug", Value::from("wiki"))])]])
            .append_query_results([none()])
            .append_query_errors([failure()])
            .append_query_results([none()])
            .append_query_errors([failure()])
            .append_query_results([[custom("custom.example")]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let site_host = format!("www.wiki{}", ctx.config().main_domain);

        for (domain, authorized, reason) in [
            ("WWW.custom.example.", true, "custom_domain_www"),
            (site_host.as_str(), true, "canonical_site_domain"),
            ("unknown.example", false, "unregistered_domain"),
            ("", false, "invalid_domain"),
        ] {
            let result = DomainService::check_domain_for_tls(&ctx, domain)
                .await
                .unwrap();
            assert_eq!((result.authorized, result.reason), (authorized, reason));
        }
        for query in ["custom domains", "site slugs"] {
            let error = DomainService::check_domain_for_tls(&ctx, &site_host)
                .await
                .expect_err(query);
            assert_eq!(error.error_type, ErrorType::CustomDomain, "{query}");
        }
        let all = DomainService::list_all_custom_domains(&ctx).await.unwrap();
        assert_eq!(all[0].domain, "custom.example");
        drop(ctx);
        drop(transaction);

        let statements = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql.starts_with("SELECT"))
            .collect::<Vec<_>>();
        assert_eq!(statements.len(), 8, "{statements:?}");
        assert!(
            statements[0].contains(
                "['www.custom.example','www.custom.example.','custom.example','custom.example.']"
            ),
            "{}",
            statements[0],
        );
    }
}

fn tls_entries(rows: Vec<SiteDomainModel>) -> Vec<CustomDomainTlsEntry> {
    rows.into_iter()
        .map(|row| CustomDomainTlsEntry {
            site_id: row.site_id,
            domain: row.domain,
            www_redirect: row.www_redirect,
        })
        .collect()
}

pub(crate) fn canonicalize_domain(domain: &str) -> String {
    domain
        .strip_suffix('.')
        .unwrap_or(domain)
        .to_ascii_lowercase()
}

fn is_platform_domain(config: &Config, domain: &str) -> bool {
    domain == config.main_domain_no_dot
        || domain == config.files_domain_no_dot
        || domain.ends_with(&config.main_domain)
        || domain.ends_with(&config.files_domain)
}

pub fn evaluate_tls_domain_authorization(
    config: &Config,
    canonical_domain: &str,
    site_slugs: &[String],
    custom_domains: &[CustomDomainTlsEntry],
) -> (bool, &'static str) {
    if canonical_domain.is_empty() || validate_domain(canonical_domain).is_err() {
        return (false, "invalid_domain");
    }

    for entry in custom_domains {
        let entry_domain = canonicalize_domain(&entry.domain);
        if canonical_domain == entry_domain {
            return (true, "custom_domain");
        }
        if entry.www_redirect && canonical_domain == format!("www.{entry_domain}") {
            return (true, "custom_domain_www");
        }
    }

    for slug in site_slugs {
        let main_host = format!("{slug}{}", config.main_domain);
        if canonical_domain == main_host || canonical_domain == format!("www.{main_host}")
        {
            return (true, "canonical_site_domain");
        }
    }

    (false, "unregistered_domain")
}

fn validate_domain(domain: &str) -> Result<()> {
    const PUNYCODE_PREFIX: &str = "xn--";
    const DOMAIN_MAX_BYTES: usize = 253;

    let has_unicode = !domain.is_ascii();
    if !domain.starts_with(PUNYCODE_PREFIX) && has_unicode {
        error!(
            "Custom domain '{}' has non-ASCII characters but is not using punycode",
            domain,
        );
        bail!(Error::new(
            format!(
                "domain should use punycode to convey non-ASCII characters: {}",
                domain,
            ),
            ErrorType::CustomDomainUsePunycode {
                domain: str!(domain),
            }
        ));
    }

    macro_rules! raise_error {
        ($($arg:tt)*) => {{
            let message = format!($($arg)*);
            error!("Custom domain verification failed, {message}: {domain}");
            bail!(Error::new(message, ErrorType::InvalidDomainValue { domain: str!(domain) }));
        }};
    }

    if domain.is_empty() {
        raise_error!("domain cannot be empty");
    }

    if has_unicode {
        raise_error!("punycode domain '{}' has non-ASCII characters", domain);
    }

    if domain.len() > DOMAIN_MAX_BYTES {
        raise_error!(
            "domain '{}' is too long ({} > {})",
            domain,
            domain.len(),
            DOMAIN_MAX_BYTES,
        );
    }

    let domain_regex = regex!(r"^[A-Za-z0-9\-\.]{1,253}$");
    if !domain_regex.is_match(domain) {
        raise_error!("domain '{}' contains invalid characters", domain);
    }

    Ok(())
}

#[test]
fn test_validate_domain() {
    macro_rules! test_ok {
        ($domain:expr $(,)?) => {
            validate_domain($domain).expect("domain was detected as invalid")
        };
    }

    macro_rules! test_err {
        ($domain:expr $(,)?) => {
            validate_domain($domain).expect_err("domain was detected as valid")
        };
    }

    test_err!("");
    test_ok!("example.com");
    test_ok!("ftp.example.com");
    test_ok!("foo.bar.baz.example.com");
    test_err!(
        "this.domain.is.far.far.too.long.and.not.permitted.by.the.dns.standard.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.xxxxxxxx.example.net",
    );
    test_ok!("alpha1.beta2.my-host.wikijump.dev");
    test_ok!("ALLUPPERCASEANDABITLONG.COM");
    test_ok!("foo.bar.somesite.co.uk");
    test_err!("this has whitespace in it");
    test_err!(" this-has-whitespace-too ");
    test_err!("site1\n.com");
    test_err!("ascii$but^not_valid.net");

    test_err!("bücher.tld");
    test_err!("xn--bücher.tld");
    test_ok!("xn--bcher-kva.tld");
    test_err!("例.tld");
    test_ok!("xn--fsq.tld");
    test_err!("🦘.tld");
    test_ok!("xn--ot9h.tld");
    test_err!("правда.ru");
    test_ok!("xn--80aafi6cg.ru");
    test_err!("ความสงบสุข.th");
    test_ok!("xn--22cdj0f7a9awc1e5c.th");
    test_err!("도메인.or.kr");
    test_ok!("xn--hq1bm8jm9l.or.kr");
    test_err!("ドメイン名例.co.jp");
    test_ok!("xn--eckwd4c7cu47r2wf.co.jp");
    test_err!("MajiでKoiする5秒前.co.jp");
    test_ok!("xn--MajiKoi5-783gue6qz075azm5e.co.jp");
}

#[test]
fn test_evaluate_tls_domain_authorization() {
    let mut config = Config::integration_testing();
    config.main_domain = str!(".wikijump.com");
    config.main_domain_no_dot = str!("wikijump.com");
    config.files_domain = str!(".wjfiles.com");
    config.files_domain_no_dot = str!("wjfiles.com");

    let site_slugs = vec![str!("scp-wiki"), str!("wanderers-library")];
    let custom_domains = vec![
        CustomDomainTlsEntry {
            site_id: 1,
            domain: str!("scpwiki.com"),
            www_redirect: true,
        },
        CustomDomainTlsEntry {
            site_id: 2,
            domain: str!("wandererslibrary.com"),
            www_redirect: false,
        },
    ];

    assert_eq!(
        evaluate_tls_domain_authorization(
            &config,
            "scpwiki.com",
            &site_slugs,
            &custom_domains
        ),
        (true, "custom_domain")
    );
    assert_eq!(
        evaluate_tls_domain_authorization(
            &config,
            "www.scpwiki.com",
            &site_slugs,
            &custom_domains
        ),
        (true, "custom_domain_www")
    );
    assert_eq!(
        evaluate_tls_domain_authorization(
            &config,
            "www.wandererslibrary.com",
            &site_slugs,
            &custom_domains
        ),
        (false, "unregistered_domain")
    );
    assert_eq!(
        evaluate_tls_domain_authorization(
            &config,
            "scp-wiki.wikijump.com",
            &site_slugs,
            &custom_domains
        ),
        (true, "canonical_site_domain")
    );
    assert_eq!(
        evaluate_tls_domain_authorization(
            &config,
            "evil.example",
            &site_slugs,
            &custom_domains
        ),
        (false, "unregistered_domain")
    );
    assert_eq!(
        evaluate_tls_domain_authorization(
            &config,
            "bad domain!",
            &site_slugs,
            &custom_domains
        ),
        (false, "invalid_domain")
    );
}
