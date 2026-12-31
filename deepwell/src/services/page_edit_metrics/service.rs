use std::collections::{BTreeMap, HashSet};

use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set,
};
use time::Duration;

use super::structs::{
    PageEditDeniedAttemptView, PageEditTargetMetric, PageEditTargetMetricsQuery,
    RecordPageEditDeniedInput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::hash::{k12_hash, text_hash_to_hex};
use crate::models::page_edit_denied_attempt::{self, Entity as PageEditDeniedAttempt};
use crate::services::ServiceContext;
use crate::utils::now;

const DEFAULT_LOOKBACK_DAYS: u32 = 30;
const MAX_LOOKBACK_DAYS: u32 = 365;
const DEFAULT_METRIC_LIMIT: usize = 50;
const MAX_METRIC_LIMIT: usize = 200;

/// Aggregates raw denied page-edit attempts into per-page moderation metrics sorted by
/// descending total attempt count so site admins can see which locked pages remain active
/// vandalism targets vs which can safely be unlocked.
pub fn aggregate_denied_targets(
    attempts: &[page_edit_denied_attempt::Model],
    limit: usize,
) -> Vec<PageEditTargetMetric> {
    struct Acc {
        page_id: Option<i64>,
        total_attempts: u64,
        users: HashSet<i64>,
        reason_counts: BTreeMap<String, u64>,
        last_attempted_at: time::OffsetDateTime,
    }

    let mut map: BTreeMap<String, Acc> = BTreeMap::new();
    for row in attempts {
        let entry = map.entry(row.slug.clone()).or_insert_with(|| Acc {
            page_id: row.page_id,
            total_attempts: 0,
            users: HashSet::new(),
            reason_counts: BTreeMap::new(),
            last_attempted_at: row.attempted_at,
        });
        entry.total_attempts += 1;
        if entry.page_id.is_none() && row.page_id.is_some() {
            entry.page_id = row.page_id;
        }
        if let Some(uid) = row.user_id {
            entry.users.insert(uid);
        }
        *entry.reason_counts.entry(row.reason.clone()).or_insert(0) += 1;
        if row.attempted_at > entry.last_attempted_at {
            entry.last_attempted_at = row.attempted_at;
        }
    }

    let mut out: Vec<PageEditTargetMetric> = map
        .into_iter()
        .map(|(slug, acc)| PageEditTargetMetric {
            slug,
            page_id: acc.page_id,
            total_attempts: acc.total_attempts,
            unique_users: acc.users.len() as u64,
            reason_counts: acc.reason_counts,
            last_attempted_at: acc.last_attempted_at,
        })
        .collect();

    out.sort_by(|a, b| {
        b.total_attempts
            .cmp(&a.total_attempts)
            .then_with(|| b.last_attempted_at.cmp(&a.last_attempted_at))
            .then_with(|| a.slug.cmp(&b.slug))
    });
    out.truncate(limit);
    out
}

#[derive(Debug)]
pub struct PageEditMetricsService;

impl PageEditMetricsService {
    /// Records an unsuccessful/unauthorized attempt to edit a page.
    pub async fn record_denied_attempt(
        ctx: &ServiceContext<'_>,
        input: RecordPageEditDeniedInput,
    ) -> Result<PageEditDeniedAttemptView> {
        let slug = input.slug.trim();
        if slug.is_empty() || slug.len() > 256 {
            bail!(Error::new(
                "slug must be between 1 and 256 bytes",
                ErrorType::BadRequest,
            ));
        }
        let source_ip_hash = input.source_ip.map(|ip| {
            text_hash_to_hex(k12_hash(ip.to_string().as_bytes()).as_slice()).to_string()
        });

        let txn = ctx.transaction();
        let row = page_edit_denied_attempt::ActiveModel {
            site_id: Set(input.site_id),
            page_id: Set(input.page_id),
            slug: Set(slug.to_owned()),
            user_id: Set(input.user_id),
            reason: Set(input.reason.as_str().to_owned()),
            source_ip_hash: Set(source_ip_hash),
            attempted_at: Set(now()),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to record denied page edit attempt",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(PageEditDeniedAttemptView {
            attempt_id: row.attempt_id,
            site_id: row.site_id,
            page_id: row.page_id,
            slug: row.slug,
            user_id: row.user_id,
            reason: row.reason,
            attempted_at: row.attempted_at,
        })
    }

    /// Returns aggregated vandalism-target metrics for a site's administrators.
    pub async fn site_target_metrics(
        ctx: &ServiceContext<'_>,
        query: PageEditTargetMetricsQuery,
    ) -> Result<Vec<PageEditTargetMetric>> {
        let lookback_days = query
            .lookback_days
            .unwrap_or(DEFAULT_LOOKBACK_DAYS)
            .clamp(1, MAX_LOOKBACK_DAYS);
        let limit = query
            .limit
            .unwrap_or(DEFAULT_METRIC_LIMIT)
            .clamp(1, MAX_METRIC_LIMIT);
        let cutoff = now() - Duration::days(i64::from(lookback_days));
        let txn = ctx.transaction();

        let rows = PageEditDeniedAttempt::find()
            .filter(page_edit_denied_attempt::Column::SiteId.eq(query.site_id))
            .filter(page_edit_denied_attempt::Column::AttemptedAt.gte(cutoff))
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query denied page edit attempts",
                    ErrorType::DatabaseQuery,
                )
            })?;

        Ok(aggregate_denied_targets(&rows, limit))
    }

    /// Lists recent denied edit attempts for a site, optionally filtered by page slug.
    pub async fn list_recent_attempts(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        slug: Option<&str>,
        limit: Option<u64>,
    ) -> Result<Vec<PageEditDeniedAttemptView>> {
        let limit = limit.unwrap_or(50).clamp(1, 200);
        let txn = ctx.transaction();
        let mut q = PageEditDeniedAttempt::find()
            .filter(page_edit_denied_attempt::Column::SiteId.eq(site_id));
        if let Some(s) = slug.map(str::trim).filter(|s| !s.is_empty()) {
            q = q.filter(page_edit_denied_attempt::Column::Slug.eq(s));
        }
        let rows = q
            .order_by_desc(page_edit_denied_attempt::Column::AttemptId)
            .limit(limit)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list recent denied page edit attempts",
                    ErrorType::DatabaseQuery,
                )
            })?;
        Ok(rows
            .into_iter()
            .map(|r| PageEditDeniedAttemptView {
                attempt_id: r.attempt_id,
                site_id: r.site_id,
                page_id: r.page_id,
                slug: r.slug,
                user_id: r.user_id,
                reason: r.reason,
                attempted_at: r.attempted_at,
            })
            .collect())
    }
}

#[cfg(test)]
mod attempt_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    fn mk(
        id: i64,
        slug: &str,
        uid: Option<i64>,
        reason: &str,
        ts: i64,
    ) -> page_edit_denied_attempt::Model {
        page_edit_denied_attempt::Model {
            attempt_id: id,
            site_id: 1,
            page_id: Some(10),
            slug: slug.to_owned(),
            user_id: uid,
            reason: reason.to_owned(),
            source_ip_hash: None,
            attempted_at: OffsetDateTime::from_unix_timestamp(ts).unwrap(),
        }
    }

    #[test]
    fn aggregates_and_ranks_vandalism_targets() {
        let rows = vec![
            mk(1, "scp-173", Some(101), "page_locked", 1000),
            mk(2, "scp-173", Some(102), "page_locked", 1200),
            mk(3, "scp-173", Some(101), "permission_denied", 1300),
            mk(4, "main", Some(105), "page_locked", 1500),
        ];
        let metrics = aggregate_denied_targets(&rows, 10);
        assert_eq!(metrics.len(), 2);
        assert_eq!(metrics[0].slug, "scp-173");
        assert_eq!(metrics[0].total_attempts, 3);
        assert_eq!(metrics[0].unique_users, 2);
        assert_eq!(metrics[0].reason_counts.get("page_locked"), Some(&2));
        assert_eq!(metrics[0].reason_counts.get("permission_denied"), Some(&1));
        assert_eq!(metrics[1].slug, "main");
        assert_eq!(metrics[1].total_attempts, 1);
    }
}
