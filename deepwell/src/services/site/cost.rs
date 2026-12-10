/*
 * services/site/cost.rs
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
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use crate::types::Reference;
use sea_orm::{DatabaseBackend, FromQueryResult, Statement};
use serde::{Deserialize, Serialize};

pub const BYTES_PER_GIB: f64 = 1_073_741_824.0;
pub const DEFAULT_STORAGE_USD_PER_GIB_MONTH: f64 = 0.023;
pub const DEFAULT_BANDWIDTH_USD_PER_GIB: f64 = 0.09;
pub const DEFAULT_BASE_MONTHLY_USD: f64 = 0.0;
pub const DEFAULT_ESTIMATED_BANDWIDTH_MULTIPLIER: u64 = 4;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq)]
#[serde(default)]
pub struct SiteCostRates {
    pub storage_usd_per_gib_month: f64,
    pub bandwidth_usd_per_gib: f64,
    pub base_monthly_usd: f64,
}

impl Default for SiteCostRates {
    fn default() -> Self {
        Self {
            storage_usd_per_gib_month: DEFAULT_STORAGE_USD_PER_GIB_MONTH,
            bandwidth_usd_per_gib: DEFAULT_BANDWIDTH_USD_PER_GIB,
            base_monthly_usd: DEFAULT_BASE_MONTHLY_USD,
        }
    }
}

impl SiteCostRates {
    pub fn validate(&self) -> Result<()> {
        for (name, value) in [
            ("storage_usd_per_gib_month", self.storage_usd_per_gib_month),
            ("bandwidth_usd_per_gib", self.bandwidth_usd_per_gib),
            ("base_monthly_usd", self.base_monthly_usd),
        ] {
            if !value.is_finite() || value < 0.0 {
                bail!(Error::new(
                    format!("{name} must be a finite non-negative number"),
                    ErrorType::BadRequest,
                ));
            }
        }
        Ok(())
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct EstimateSiteCost<'a> {
    pub site: Reference<'a>,
    #[serde(default)]
    pub monthly_bandwidth_bytes: Option<u64>,
    #[serde(default)]
    pub rates: Option<SiteCostRates>,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq)]
pub struct SiteStorageBreakdown {
    pub active_file_count: u64,
    pub active_file_bytes: u64,
    pub total_file_revision_count: u64,
    pub total_file_revision_bytes: u64,
    pub active_page_count: u64,
    pub page_revision_count: u64,
    pub page_text_bytes: u64,
    pub total_storage_bytes: u64,
    pub total_storage_gib: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SiteCostEstimate {
    pub site_id: i64,
    pub site_slug: String,
    pub storage: SiteStorageBreakdown,
    pub monthly_bandwidth_bytes: u64,
    pub monthly_bandwidth_gib: f64,
    pub bandwidth_is_estimated: bool,
    pub rates: SiteCostRates,
    pub estimated_storage_monthly_usd: f64,
    pub estimated_bandwidth_monthly_usd: f64,
    pub estimated_total_monthly_usd: f64,
    pub estimated_annual_usd: f64,
    pub platform_storage_share: f64,
}

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct SiteStorageMetrics {
    pub active_file_count: u64,
    pub active_file_bytes: u64,
    pub total_file_revision_count: u64,
    pub total_file_revision_bytes: u64,
    pub active_page_count: u64,
    pub page_revision_count: u64,
    pub page_text_bytes: u64,
    pub platform_total_storage_bytes: u64,
}

fn round_usd(amount: f64) -> f64 {
    (amount * 10_000.0).round() / 10_000.0
}

pub fn calculate_site_cost_estimate(
    site_id: i64,
    site_slug: String,
    metrics: SiteStorageMetrics,
    monthly_bandwidth_bytes: Option<u64>,
    rates: SiteCostRates,
) -> Result<SiteCostEstimate> {
    rates.validate()?;

    let total_storage_bytes = metrics
        .total_file_revision_bytes
        .saturating_add(metrics.page_text_bytes);
    let total_storage_gib = total_storage_bytes as f64 / BYTES_PER_GIB;

    let (effective_bandwidth_bytes, bandwidth_is_estimated) =
        match monthly_bandwidth_bytes {
            Some(bytes) => (bytes, false),
            None => {
                let active_footprint = metrics
                    .active_file_bytes
                    .saturating_add(metrics.page_text_bytes);
                (
                    active_footprint
                        .saturating_mul(DEFAULT_ESTIMATED_BANDWIDTH_MULTIPLIER),
                    true,
                )
            }
        };
    let monthly_bandwidth_gib = effective_bandwidth_bytes as f64 / BYTES_PER_GIB;

    let estimated_storage_monthly_usd =
        round_usd(total_storage_gib * rates.storage_usd_per_gib_month);
    let estimated_bandwidth_monthly_usd =
        round_usd(monthly_bandwidth_gib * rates.bandwidth_usd_per_gib);
    let estimated_total_monthly_usd = round_usd(
        rates.base_monthly_usd
            + estimated_storage_monthly_usd
            + estimated_bandwidth_monthly_usd,
    );
    let estimated_annual_usd = round_usd(estimated_total_monthly_usd * 12.0);

    let platform_storage_share = if metrics.platform_total_storage_bytes == 0 {
        0.0
    } else {
        (total_storage_bytes as f64 / metrics.platform_total_storage_bytes as f64)
            .clamp(0.0, 1.0)
    };

    Ok(SiteCostEstimate {
        site_id,
        site_slug,
        storage: SiteStorageBreakdown {
            active_file_count: metrics.active_file_count,
            active_file_bytes: metrics.active_file_bytes,
            total_file_revision_count: metrics.total_file_revision_count,
            total_file_revision_bytes: metrics.total_file_revision_bytes,
            active_page_count: metrics.active_page_count,
            page_revision_count: metrics.page_revision_count,
            page_text_bytes: metrics.page_text_bytes,
            total_storage_bytes,
            total_storage_gib,
        },
        monthly_bandwidth_bytes: effective_bandwidth_bytes,
        monthly_bandwidth_gib,
        bandwidth_is_estimated,
        rates,
        estimated_storage_monthly_usd,
        estimated_bandwidth_monthly_usd,
        estimated_total_monthly_usd,
        estimated_annual_usd,
        platform_storage_share,
    })
}

#[derive(Debug, FromQueryResult)]
struct SiteCostMetricsRow {
    active_file_count: i64,
    active_file_bytes: i64,
    total_file_revision_count: i64,
    total_file_revision_bytes: i64,
    active_page_count: i64,
    page_revision_count: i64,
    page_text_bytes: i64,
    platform_total_storage_bytes: i64,
}

impl SiteService {
    pub async fn estimate_cost(
        ctx: &ServiceContext<'_>,
        input: EstimateSiteCost<'_>,
    ) -> Result<SiteCostEstimate> {
        let make_error = || Error::new("failed to estimate site cost", ErrorType::Site);

        let rates = input.rates.unwrap_or_default();
        rates.validate()?;

        let site = Self::get(ctx, input.site).await.or_raise(make_error)?;
        let txn = ctx.transaction();

        let statement = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r#"
            WITH latest_active_files AS (
                SELECT DISTINCT ON (fr.file_id) fr.file_id, fr.size
                FROM file_revision fr
                JOIN file f ON f.file_id = fr.file_id
                WHERE f.site_id = $1 AND f.deleted_at IS NULL
                ORDER BY fr.file_id, fr.revision_number DESC
            ),
            site_text_hashes AS (
                SELECT DISTINCT pr.wikitext_hash AS hash
                FROM page_revision pr
                WHERE pr.site_id = $1
                UNION
                SELECT DISTINCT pr.compiled_body_html_hash AS hash
                FROM page_revision pr
                WHERE pr.site_id = $1
            )
            SELECT
                COALESCE((SELECT COUNT(*) FROM latest_active_files), 0)::BIGINT AS active_file_count,
                COALESCE((SELECT SUM(size) FROM latest_active_files), 0)::BIGINT AS active_file_bytes,
                COALESCE((SELECT COUNT(*) FROM file_revision WHERE site_id = $1), 0)::BIGINT AS total_file_revision_count,
                COALESCE((SELECT SUM(size) FROM file_revision WHERE site_id = $1), 0)::BIGINT AS total_file_revision_bytes,
                COALESCE((SELECT COUNT(*) FROM page WHERE site_id = $1 AND deleted_at IS NULL), 0)::BIGINT AS active_page_count,
                COALESCE((SELECT COUNT(*) FROM page_revision WHERE site_id = $1), 0)::BIGINT AS page_revision_count,
                COALESCE((SELECT SUM(octet_length(t.contents)) FROM text t JOIN site_text_hashes h ON h.hash = t.hash), 0)::BIGINT AS page_text_bytes,
                (
                    COALESCE((SELECT SUM(size) FROM file_revision), 0)
                    + COALESCE((SELECT SUM(octet_length(contents)) FROM text), 0)
                )::BIGINT AS platform_total_storage_bytes
            "#,
            vec![site.site_id.into()],
        );

        let row = SiteCostMetricsRow::find_by_statement(statement)
            .one(txn)
            .await
            .or_raise(make_error)?
            .unwrap_or(SiteCostMetricsRow {
                active_file_count: 0,
                active_file_bytes: 0,
                total_file_revision_count: 0,
                total_file_revision_bytes: 0,
                active_page_count: 0,
                page_revision_count: 0,
                page_text_bytes: 0,
                platform_total_storage_bytes: 0,
            });

        let metrics = SiteStorageMetrics {
            active_file_count: u64::try_from(row.active_file_count.max(0)).unwrap_or(0),
            active_file_bytes: u64::try_from(row.active_file_bytes.max(0)).unwrap_or(0),
            total_file_revision_count: u64::try_from(
                row.total_file_revision_count.max(0),
            )
            .unwrap_or(0),
            total_file_revision_bytes: u64::try_from(
                row.total_file_revision_bytes.max(0),
            )
            .unwrap_or(0),
            active_page_count: u64::try_from(row.active_page_count.max(0)).unwrap_or(0),
            page_revision_count: u64::try_from(row.page_revision_count.max(0))
                .unwrap_or(0),
            page_text_bytes: u64::try_from(row.page_text_bytes.max(0)).unwrap_or(0),
            platform_total_storage_bytes: u64::try_from(
                row.platform_total_storage_bytes.max(0),
            )
            .unwrap_or(0),
        };

        calculate_site_cost_estimate(
            site.site_id,
            site.slug,
            metrics,
            input.monthly_bandwidth_bytes,
            rates,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_cost_with_explicit_bandwidth_and_platform_share() {
        let gib = 1_073_741_824_u64;
        let estimate = calculate_site_cost_estimate(
            42,
            String::from("scp-wiki"),
            SiteStorageMetrics {
                active_file_count: 100,
                active_file_bytes: 5 * gib,
                total_file_revision_count: 140,
                total_file_revision_bytes: 8 * gib,
                active_page_count: 500,
                page_revision_count: 2500,
                page_text_bytes: 2 * gib,
                platform_total_storage_bytes: 40 * gib,
            },
            Some(100 * gib),
            SiteCostRates {
                storage_usd_per_gib_month: 0.025,
                bandwidth_usd_per_gib: 0.08,
                base_monthly_usd: 5.0,
            },
        )
        .expect("cost estimate succeeds");

        assert_eq!(estimate.site_id, 42);
        assert_eq!(estimate.site_slug, "scp-wiki");
        assert_eq!(estimate.storage.total_storage_bytes, 10 * gib);
        assert_eq!(estimate.storage.total_storage_gib, 10.0);
        assert!(!estimate.bandwidth_is_estimated);
        assert_eq!(estimate.monthly_bandwidth_gib, 100.0);
        assert_eq!(estimate.estimated_storage_monthly_usd, 0.25);
        assert_eq!(estimate.estimated_bandwidth_monthly_usd, 8.0);
        assert_eq!(estimate.estimated_total_monthly_usd, 13.25);
        assert_eq!(estimate.estimated_annual_usd, 159.0);
        assert_eq!(estimate.platform_storage_share, 0.25);
    }

    #[test]
    fn estimates_bandwidth_from_active_footprint_when_omitted() {
        let gib = 1_073_741_824_u64;
        let estimate = calculate_site_cost_estimate(
            7,
            String::from("wanderers"),
            SiteStorageMetrics {
                active_file_count: 10,
                active_file_bytes: 2 * gib,
                total_file_revision_count: 15,
                total_file_revision_bytes: 3 * gib,
                active_page_count: 20,
                page_revision_count: 40,
                page_text_bytes: gib,
                platform_total_storage_bytes: 0,
            },
            None,
            SiteCostRates::default(),
        )
        .expect("estimated bandwidth succeeds");

        assert!(estimate.bandwidth_is_estimated);
        assert_eq!(estimate.monthly_bandwidth_bytes, 12 * gib);
        assert_eq!(estimate.monthly_bandwidth_gib, 12.0);
        assert_eq!(estimate.platform_storage_share, 0.0);
        assert!(estimate.estimated_total_monthly_usd > 0.0);
        assert_eq!(
            estimate.estimated_annual_usd,
            round_usd(estimate.estimated_total_monthly_usd * 12.0)
        );
    }

    #[test]
    fn rejects_negative_or_non_finite_rates() {
        for bad in [
            SiteCostRates {
                storage_usd_per_gib_month: -0.01,
                ..Default::default()
            },
            SiteCostRates {
                bandwidth_usd_per_gib: f64::NAN,
                ..Default::default()
            },
            SiteCostRates {
                base_monthly_usd: f64::INFINITY,
                ..Default::default()
            },
        ] {
            assert!(bad.validate().is_err());
        }
    }
}
