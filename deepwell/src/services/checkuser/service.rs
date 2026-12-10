use std::collections::{BTreeMap, HashSet};
use std::net::IpAddr;

use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set,
};
use time::Duration;

use super::structs::{
    CheckUserGrantInput, CheckUserGrantView, CheckUserIpMatch, CheckUserLogEntry,
    CheckUserLogQuery, CheckUserRevokeGrantInput, CheckUserUnmaskIpInput,
    CheckUserUnmaskIpOutput, CheckUserUnmaskUserInput, CheckUserUnmaskUserOutput,
    CheckUserUserIpActivity,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::hash::{k12_hash, text_hash_to_hex};
use crate::models::checkuser_grant::{self, Entity as CheckUserGrant};
use crate::models::checkuser_log::{self, Entity as CheckUserLog};
use crate::models::login_history::{self, Entity as LoginHistory};
use crate::services::audit::AuditEvent;
use crate::services::{AuditService, ServiceContext};
use crate::utils::now;

const MIN_PUBLIC_REASON_LEN: usize = 5;
const MAX_PUBLIC_REASON_LEN: usize = 1000;
const MIN_ACK_LEN: usize = 10;
const MAX_ACK_LEN: usize = 1000;
const DEFAULT_LOOKBACK_DAYS: u32 = 90;
const MAX_LOOKBACK_DAYS: u32 = 365;
const DEFAULT_LOG_LIMIT: u64 = 50;
const MAX_LOG_LIMIT: u64 = 200;
const UNMASK_LOG_NOTICE: &str = "This unmask lookup is a sensitive privacy action and has been permanently recorded in the public CheckUser log.";

pub fn validate_public_reason(reason: &str) -> Result<String> {
    let trimmed = reason.trim();
    let len = trimmed.chars().count();
    if !(MIN_PUBLIC_REASON_LEN..=MAX_PUBLIC_REASON_LEN).contains(&len) {
        bail!(Error::new(
            format!(
                "CheckUser public_reason must be between {MIN_PUBLIC_REASON_LEN} and {MAX_PUBLIC_REASON_LEN} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn validate_acknowledgment_text(text: &str) -> Result<String> {
    let trimmed = text.trim();
    let len = trimmed.chars().count();
    if !(MIN_ACK_LEN..=MAX_ACK_LEN).contains(&len) {
        bail!(Error::new(
            format!(
                "CheckUser NDA/policy acknowledgment_text must be between {MIN_ACK_LEN} and {MAX_ACK_LEN} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(trimmed.to_owned())
}

/// Produces a privacy-preserving redacted label for an IP address so the public CheckUser
/// accountability log records that an IP lookup occurred without leaking the raw IP.
pub fn redact_ip_for_public_log(ip: IpAddr) -> String {
    let canonical = match ip {
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(v6)),
        IpAddr::V4(v4) => IpAddr::V4(v4),
    };
    let hash_hex =
        text_hash_to_hex(k12_hash(canonical.to_string().as_bytes()).as_slice());
    let prefix = &hash_hex[..12];
    match canonical {
        IpAddr::V4(_) => format!("ipv4:{prefix}"),
        IpAddr::V6(_) => format!("ipv6:{prefix}"),
    }
}

fn grant_to_view(m: checkuser_grant::Model) -> CheckUserGrantView {
    CheckUserGrantView {
        grant_id: m.grant_id,
        site_id: m.site_id,
        user_id: m.user_id,
        granted_by: m.granted_by,
        acknowledgment_text: m.acknowledgment_text,
        reason: m.reason,
        granted_at: m.granted_at,
        revoked_at: m.revoked_at,
        revoked_by: m.revoked_by,
    }
}

#[derive(Debug)]
pub struct CheckUserService;

impl CheckUserService {
    /// Platform-administrator action to grant CheckUser ("unmask") capability to a trusted user.
    /// Site admins do not receive this capability by default.
    pub async fn grant_unmask(
        ctx: &ServiceContext<'_>,
        input: CheckUserGrantInput,
    ) -> Result<CheckUserGrantView> {
        let ack = validate_acknowledgment_text(&input.acknowledgment_text)?;
        let reason = validate_public_reason(&input.reason)?;
        let txn = ctx.transaction();

        let row = checkuser_grant::ActiveModel {
            site_id: Set(input.site_id),
            user_id: Set(input.user_id),
            granted_by: Set(input.actor_user_id),
            acknowledgment_text: Set(ack),
            reason: Set(reason.clone()),
            granted_at: Set(now()),
            revoked_at: Set(None),
            revoked_by: Set(None),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(|| {
            Error::new("failed to create CheckUser grant", ErrorType::DatabaseQuery)
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::CheckUserGrantCreated {
                site_id: row.site_id,
                grant_id: row.grant_id,
                target_user_id: row.user_id,
                actor_user_id: input.actor_user_id,
                reason: &reason,
            },
        )
        .await
        .or_raise(|| {
            Error::new("failed to audit CheckUser grant", ErrorType::DatabaseQuery)
        })?;

        Ok(grant_to_view(row))
    }

    /// Revoke an active CheckUser ("unmask") grant.
    pub async fn revoke_unmask(
        ctx: &ServiceContext<'_>,
        input: CheckUserRevokeGrantInput,
    ) -> Result<CheckUserGrantView> {
        let txn = ctx.transaction();
        let existing = CheckUserGrant::find_by_id(input.grant_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to fetch CheckUser grant", ErrorType::DatabaseQuery)
            })?
            .ok_or_else(|| {
                Error::new("CheckUser grant not found", ErrorType::BadRequest)
            })?;

        if existing.revoked_at.is_some() {
            return Ok(grant_to_view(existing));
        }

        let mut active: checkuser_grant::ActiveModel = existing.clone().into();
        active.revoked_at = Set(Some(now()));
        active.revoked_by = Set(Some(input.actor_user_id));
        let updated = active.update(txn).await.or_raise(|| {
            Error::new("failed to revoke CheckUser grant", ErrorType::DatabaseQuery)
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::CheckUserGrantRevoked {
                site_id: updated.site_id,
                grant_id: updated.grant_id,
                target_user_id: updated.user_id,
                actor_user_id: input.actor_user_id,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit CheckUser revocation",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(grant_to_view(updated))
    }

    /// Checks whether `user_id` holds an active CheckUser grant covering `site_id`
    /// (either a platform-wide grant where `site_id IS NULL` or a matching site grant).
    pub async fn require_active_grant(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        site_id: Option<i64>,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let grants = CheckUserGrant::find()
            .filter(checkuser_grant::Column::UserId.eq(user_id))
            .filter(checkuser_grant::Column::RevokedAt.is_null())
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to check CheckUser grants", ErrorType::DatabaseQuery)
            })?;

        let authorized = grants
            .iter()
            .any(|g| g.site_id.is_none() || (site_id.is_some() && g.site_id == site_id));

        if !authorized {
            bail!(Error::new(
                "unmask requires an explicit platform-granted CheckUser authorization",
                ErrorType::PermissionDenied,
            ));
        }
        Ok(())
    }

    /// Lists CheckUser grants (optionally filtered by site).
    pub async fn list_grants(
        ctx: &ServiceContext<'_>,
        site_id: Option<i64>,
        include_revoked: bool,
    ) -> Result<Vec<CheckUserGrantView>> {
        let txn = ctx.transaction();
        let mut q = CheckUserGrant::find();
        if let Some(sid) = site_id {
            q = q.filter(checkuser_grant::Column::SiteId.eq(sid));
        }
        if !include_revoked {
            q = q.filter(checkuser_grant::Column::RevokedAt.is_null());
        }
        let rows = q
            .order_by_desc(checkuser_grant::Column::GrantId)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to list CheckUser grants", ErrorType::DatabaseQuery)
            })?;
        Ok(rows.into_iter().map(grant_to_view).collect())
    }

    /// Investigates recent IP/user-agent history for a target user and finds accounts sharing
    /// any of those IPs within the lookback window. Requires an active CheckUser grant and a
    /// non-empty public reason, and records an immutable entry in `checkuser_log`.
    pub async fn unmask_user(
        ctx: &ServiceContext<'_>,
        input: CheckUserUnmaskUserInput,
    ) -> Result<CheckUserUnmaskUserOutput> {
        Self::require_active_grant(ctx, input.actor_user_id, input.site_id).await?;
        let public_reason = validate_public_reason(&input.public_reason)?;
        let lookback_days = input
            .lookback_days
            .unwrap_or(DEFAULT_LOOKBACK_DAYS)
            .clamp(1, MAX_LOOKBACK_DAYS);
        let cutoff = now() - Duration::days(i64::from(lookback_days));
        let txn = ctx.transaction();

        let target_rows = LoginHistory::find()
            .filter(login_history::Column::UserId.eq(input.target_user_id))
            .filter(login_history::Column::CreatedAt.gte(cutoff))
            .order_by_desc(login_history::Column::CreatedAt)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query login history for unmask",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let mut grouped: BTreeMap<(String, String), CheckUserUserIpActivity> =
            BTreeMap::new();
        let mut observed_ips: HashSet<String> = HashSet::new();
        for row in target_rows {
            let ip_str = row.ip_address.ip().to_string();
            observed_ips.insert(ip_str.clone());
            let key = (ip_str.clone(), row.user_agent.clone());
            grouped
                .entry(key)
                .and_modify(|entry| {
                    entry.event_count += 1;
                    if row.created_at < entry.first_seen_at {
                        entry.first_seen_at = row.created_at;
                    }
                    if row.created_at > entry.last_seen_at {
                        entry.last_seen_at = row.created_at;
                    }
                })
                .or_insert(CheckUserUserIpActivity {
                    ip_address: ip_str,
                    user_agent: row.user_agent,
                    event_count: 1,
                    first_seen_at: row.created_at,
                    last_seen_at: row.created_at,
                });
        }

        let mut correlated: BTreeMap<(i64, String), CheckUserIpMatch> = BTreeMap::new();
        if !observed_ips.is_empty() {
            let recent_all = LoginHistory::find()
                .filter(login_history::Column::CreatedAt.gte(cutoff))
                .filter(login_history::Column::UserId.is_not_null())
                .all(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to correlate IP activity for unmask",
                        ErrorType::DatabaseQuery,
                    )
                })?;
            for row in recent_all {
                let Some(uid) = row.user_id else {
                    continue;
                };
                if uid == input.target_user_id {
                    continue;
                }
                let ip_str = row.ip_address.ip().to_string();
                if !observed_ips.contains(&ip_str) {
                    continue;
                }
                correlated
                    .entry((uid, ip_str.clone()))
                    .and_modify(|m| {
                        m.event_count += 1;
                        if row.created_at > m.last_seen_at {
                            m.last_seen_at = row.created_at;
                        }
                    })
                    .or_insert(CheckUserIpMatch {
                        user_id: uid,
                        ip_address: ip_str,
                        event_count: 1,
                        last_seen_at: row.created_at,
                    });
            }
        }

        let ip_activity: Vec<CheckUserUserIpActivity> = grouped.into_values().collect();
        let correlated_users: Vec<CheckUserIpMatch> = correlated.into_values().collect();
        let result_count =
            i32::try_from(ip_activity.len() + correlated_users.len()).unwrap_or(i32::MAX);

        let log_row = checkuser_log::ActiveModel {
            site_id: Set(input.site_id),
            investigator_id: Set(input.actor_user_id),
            target_type: Set("user".to_owned()),
            target_user_id: Set(Some(input.target_user_id)),
            target_ip_label: Set(None),
            public_reason: Set(public_reason.clone()),
            result_count: Set(result_count),
            created_at: Set(now()),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to write CheckUser public log",
                ErrorType::DatabaseQuery,
            )
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::CheckUserUnmask {
                site_id: input.site_id,
                log_id: log_row.log_id,
                target_user_id: Some(input.target_user_id),
                actor_user_id: input.actor_user_id,
                public_reason: &public_reason,
            },
        )
        .await
        .or_raise(|| {
            Error::new("failed to audit CheckUser lookup", ErrorType::DatabaseQuery)
        })?;

        Ok(CheckUserUnmaskUserOutput {
            log_id: log_row.log_id,
            target_user_id: input.target_user_id,
            public_reason,
            ip_activity,
            correlated_users,
            notice: UNMASK_LOG_NOTICE.to_owned(),
        })
    }

    /// Investigates which accounts were observed on a specific IP address within the lookback
    /// window. Requires an active CheckUser grant and public reason; the public log stores a
    /// redacted hash label rather than the raw IP.
    pub async fn unmask_ip(
        ctx: &ServiceContext<'_>,
        input: CheckUserUnmaskIpInput,
    ) -> Result<CheckUserUnmaskIpOutput> {
        Self::require_active_grant(ctx, input.actor_user_id, input.site_id).await?;
        let public_reason = validate_public_reason(&input.public_reason)?;
        let lookback_days = input
            .lookback_days
            .unwrap_or(DEFAULT_LOOKBACK_DAYS)
            .clamp(1, MAX_LOOKBACK_DAYS);
        let cutoff = now() - Duration::days(i64::from(lookback_days));
        let target_ip_str = input.target_ip.to_string();
        let txn = ctx.transaction();

        let rows = LoginHistory::find()
            .filter(login_history::Column::CreatedAt.gte(cutoff))
            .filter(login_history::Column::UserId.is_not_null())
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query login history by IP",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let mut matched: BTreeMap<i64, CheckUserIpMatch> = BTreeMap::new();
        for row in rows {
            let Some(uid) = row.user_id else {
                continue;
            };
            if row.ip_address.ip() != input.target_ip {
                continue;
            }
            matched
                .entry(uid)
                .and_modify(|m| {
                    m.event_count += 1;
                    if row.created_at > m.last_seen_at {
                        m.last_seen_at = row.created_at;
                    }
                })
                .or_insert(CheckUserIpMatch {
                    user_id: uid,
                    ip_address: target_ip_str.clone(),
                    event_count: 1,
                    last_seen_at: row.created_at,
                });
        }

        let matched_users: Vec<CheckUserIpMatch> = matched.into_values().collect();
        let result_count = i32::try_from(matched_users.len()).unwrap_or(i32::MAX);
        let redacted_label = redact_ip_for_public_log(input.target_ip);

        let log_row = checkuser_log::ActiveModel {
            site_id: Set(input.site_id),
            investigator_id: Set(input.actor_user_id),
            target_type: Set("ip".to_owned()),
            target_user_id: Set(None),
            target_ip_label: Set(Some(redacted_label)),
            public_reason: Set(public_reason.clone()),
            result_count: Set(result_count),
            created_at: Set(now()),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to write CheckUser public log",
                ErrorType::DatabaseQuery,
            )
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::CheckUserUnmask {
                site_id: input.site_id,
                log_id: log_row.log_id,
                target_user_id: None,
                actor_user_id: input.actor_user_id,
                public_reason: &public_reason,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit CheckUser IP lookup",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(CheckUserUnmaskIpOutput {
            log_id: log_row.log_id,
            target_ip: target_ip_str,
            public_reason,
            matched_users,
            notice: UNMASK_LOG_NOTICE.to_owned(),
        })
    }

    /// Publicly readable transparency log of all CheckUser ("unmask") invocations.
    pub async fn list_public_log(
        ctx: &ServiceContext<'_>,
        query: CheckUserLogQuery,
    ) -> Result<Vec<CheckUserLogEntry>> {
        let limit = query
            .limit
            .unwrap_or(DEFAULT_LOG_LIMIT)
            .clamp(1, MAX_LOG_LIMIT);
        let txn = ctx.transaction();
        let mut q = CheckUserLog::find();
        if let Some(site_id) = query.site_id {
            q = q.filter(checkuser_log::Column::SiteId.eq(site_id));
        }
        let rows = q
            .order_by_desc(checkuser_log::Column::LogId)
            .limit(limit)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list CheckUser public log",
                    ErrorType::DatabaseQuery,
                )
            })?;

        Ok(rows
            .into_iter()
            .map(|r| CheckUserLogEntry {
                log_id: r.log_id,
                site_id: r.site_id,
                investigator_id: r.investigator_id,
                target_type: r.target_type,
                target_user_id: r.target_user_id,
                target_ip_label: r.target_ip_label,
                public_reason: r.public_reason,
                result_count: r.result_count,
                created_at: r.created_at,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn validates_public_reason_and_nda_acknowledgment() {
        assert!(validate_public_reason("   ").is_err());
        assert!(validate_public_reason("test").is_err());
        assert_eq!(
            validate_public_reason("  Investigating suspected sockpuppet cluster #19  ")
                .unwrap(),
            "Investigating suspected sockpuppet cluster #19"
        );

        assert!(validate_acknowledgment_text("short").is_err());
        assert!(
            validate_acknowledgment_text(
                "I am a legal adult and agree to the CheckUser confidentiality NDA."
            )
            .is_ok()
        );
    }

    #[test]
    fn redact_ip_is_deterministic_and_normalizes_v4_mapped_v6() {
        let v4 = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 42));
        let v4_mapped = IpAddr::V6(Ipv4Addr::new(203, 0, 113, 42).to_ipv6_mapped());
        let r1 = redact_ip_for_public_log(v4);
        let r2 = redact_ip_for_public_log(v4_mapped);
        assert_eq!(r1, r2);
        assert!(r1.starts_with("ipv4:"));
        assert!(!r1.contains("203"));

        let v6 = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1));
        let r6 = redact_ip_for_public_log(v6);
        assert!(r6.starts_with("ipv6:"));
        assert!(!r6.contains("2001"));
    }
}
