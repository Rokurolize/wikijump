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
    use crate::services::user::test_support::Script;
    use crate::types::LoginAttemptOutcome;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use time::OffsetDateTime;
    use time::macros::format_description;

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

    const INVESTIGATOR_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));
    const ACKNOWLEDGMENT: &str = "I agree to the CheckUser policy.";
    const REASON: &str = "sockpuppet report 19";
    const TARGET_IP: &str = "203.0.113.9";

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn at(second: i64) -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + Duration::seconds(second)
    }

    type Validator = fn(&str) -> Result<String>;

    #[test]
    fn reasons_and_acknowledgments_are_limited_by_trimmed_characters() {
        let limits: [(Validator, usize); 2] = [
            (validate_public_reason, 5),
            (validate_acknowledgment_text, 10),
        ];
        for (validate, shortest) in limits {
            for length in [shortest, 1000] {
                let text = "\u{3042}".repeat(length);
                assert_eq!(validate(&format!(" {text} ")).unwrap(), text);
            }
            for length in [0, shortest - 1, 1001] {
                let text = format!(" {} ", "a".repeat(length));
                let error = validate(&text).unwrap_err();
                assert_eq!(error.error_type, ErrorType::BadRequest);
            }
        }
    }

    fn grant(site_id: Option<i64>) -> checkuser_grant::Model {
        checkuser_grant::Model {
            grant_id: 3,
            site_id,
            user_id: 42,
            granted_by: -1,
            acknowledgment_text: str!(ACKNOWLEDGMENT),
            reason: str!("trusted investigator"),
            granted_at: OffsetDateTime::UNIX_EPOCH,
            revoked_at: None,
            revoked_by: None,
        }
    }

    fn revoked_grant() -> checkuser_grant::Model {
        checkuser_grant::Model {
            revoked_at: Some(OffsetDateTime::UNIX_EPOCH),
            revoked_by: Some(-1),
            ..grant(Some(1))
        }
    }

    fn grant_input() -> CheckUserGrantInput {
        CheckUserGrantInput {
            site_id: Some(1),
            user_id: 42,
            acknowledgment_text: format!(" {ACKNOWLEDGMENT} "),
            reason: str!(" trusted investigator "),
            actor_user_id: -1,
            ip_address: INVESTIGATOR_IP,
        }
    }

    async fn give_grant(ctx: &ServiceContext<'_>) -> Result<CheckUserGrantView> {
        CheckUserService::grant_unmask(ctx, grant_input()).await
    }

    #[tokio::test]
    async fn a_grant_is_stored_with_its_acknowledgment_and_audited() {
        let script = Script::default()
            .rows([grant(Some(1))])
            .value("event_id", 1i64);
        let (view, sql) = script.run(give_grant).await;
        assert_eq!(view.unwrap(), grant_to_view(grant(Some(1))));
        assert!(sql[0].starts_with(r#"INSERT INTO "checkuser_grant""#));
        assert!(sql[0].contains(
            "(1, 42, -1, 'I agree to the CheckUser policy.', 'trusted investigator', '",
        ));
        assert!(sql[0].contains("', NULL, NULL)"));
        assert!(sql[1].contains(
            "('checkuser.grant_created', '192.0.2.10/32', -1, 1, NULL, 3, 42, 'trusted investigator', NULL, NULL)",
        ));
        script
            .assert_failures_surface(ErrorType::DatabaseQuery, give_grant)
            .await;
    }

    #[tokio::test]
    async fn a_grant_without_an_acknowledgment_or_a_reason_is_never_stored() {
        for input in [
            CheckUserGrantInput {
                acknowledgment_text: str!("I agree"),
                ..grant_input()
            },
            CheckUserGrantInput {
                reason: str!("    "),
                ..grant_input()
            },
        ] {
            let (view, _) = Script::default()
                .run(async |ctx| CheckUserService::grant_unmask(ctx, input).await)
                .await;
            assert_eq!(view.unwrap_err().error_type, ErrorType::BadRequest);
        }
    }

    async fn revoke(ctx: &ServiceContext<'_>) -> Result<CheckUserGrantView> {
        let input = CheckUserRevokeGrantInput {
            grant_id: 3,
            actor_user_id: -1,
            ip_address: INVESTIGATOR_IP,
        };
        CheckUserService::revoke_unmask(ctx, input).await
    }

    #[tokio::test]
    async fn revoking_ends_only_that_grant_and_is_audited() {
        let script = Script::default()
            .rows([grant(Some(1))])
            .rows([revoked_grant()])
            .value("event_id", 1i64);
        let (view, sql) = script.run(revoke).await;
        assert_eq!(view.unwrap(), grant_to_view(revoked_grant()));
        assert!(sql[0].contains(r#""checkuser_grant"."grant_id" = 3"#));
        let (changes, predicate) = sql[1].split_once(" WHERE ").unwrap();
        assert!(changes.starts_with(r#"UPDATE "checkuser_grant" SET "revoked_at" = '"#));
        assert!(changes.ends_with(r#"', "revoked_by" = -1"#));
        assert!(predicate.starts_with(r#""checkuser_grant"."grant_id" = 3"#));
        assert!(sql[2].contains(
            "('checkuser.grant_revoked', '192.0.2.10/32', -1, 1, NULL, 3, 42, NULL, NULL, NULL)",
        ));
        script
            .assert_failures_surface(ErrorType::DatabaseQuery, revoke)
            .await;
    }

    #[tokio::test]
    async fn a_revoked_or_unknown_grant_is_not_revoked_again() {
        let (view, _) = Script::default().rows([revoked_grant()]).run(revoke).await;
        assert_eq!(view.unwrap(), grant_to_view(revoked_grant()));

        let (view, _) = Script::default().no_rows().run(revoke).await;
        assert_eq!(view.unwrap_err().error_type, ErrorType::BadRequest);
    }

    #[tokio::test]
    async fn a_grant_covers_its_own_site_or_the_whole_platform() {
        for (held, site_id, authorized) in [
            (vec![], None, false),
            (vec![], Some(1), false),
            (vec![None], None, true),
            (vec![None], Some(1), true),
            (vec![Some(1)], Some(1), true),
            (vec![Some(1)], Some(2), false),
            (vec![Some(1)], None, false),
            (vec![Some(2), Some(1)], Some(1), true),
        ] {
            let require = async |ctx: &ServiceContext<'_>| {
                CheckUserService::require_active_grant(ctx, 42, site_id).await
            };
            let script = Script::default().rows(held.iter().copied().map(grant));
            let (allowed, sql) = script.run(require).await;
            let refusal = allowed.err().map(|error| error.error_type.clone());
            let expected = (!authorized).then_some(ErrorType::PermissionDenied);
            assert_eq!(refusal, expected, "{held:?} on {site_id:?}");
            assert!(sql[0].ends_with(
                r#"WHERE "checkuser_grant"."user_id" = 42 AND "checkuser_grant"."revoked_at" IS NULL"#,
            ));
        }
        Script::default()
            .rows([grant(None)])
            .assert_failures_surface(ErrorType::DatabaseQuery, async |ctx| {
                CheckUserService::require_active_grant(ctx, 42, None).await
            })
            .await;
    }

    #[tokio::test]
    async fn a_grant_listing_hides_revoked_grants_unless_asked() {
        for (site_id, include_revoked, tail) in [
            (None, true, r#"FROM "checkuser_grant" ORDER BY"#),
            (
                None,
                false,
                r#"WHERE "checkuser_grant"."revoked_at" IS NULL ORDER BY"#,
            ),
            (
                Some(1),
                true,
                r#"WHERE "checkuser_grant"."site_id" = 1 ORDER BY"#,
            ),
            (
                Some(1),
                false,
                r#"WHERE "checkuser_grant"."site_id" = 1 AND "checkuser_grant"."revoked_at" IS NULL ORDER BY"#,
            ),
        ] {
            let list = async |ctx: &ServiceContext<'_>| {
                CheckUserService::list_grants(ctx, site_id, include_revoked).await
            };
            let script = Script::default().rows([revoked_grant(), grant(None)]);
            let (views, sql) = script.run(list).await;
            assert_eq!(
                views.unwrap(),
                [revoked_grant(), grant(None)].map(grant_to_view)
            );
            assert!(sql[0].contains(tail));
            assert!(sql[0].ends_with(r#""checkuser_grant"."grant_id" DESC"#));
            script
                .assert_failures_surface(ErrorType::DatabaseQuery, list)
                .await;
        }
    }

    fn login(
        user_id: Option<i64>,
        address: &str,
        user_agent: &str,
        second: i64,
    ) -> login_history::Model {
        login_history::Model {
            login_history_id: 1,
            user_id,
            attempted_identifier: None,
            outcome: LoginAttemptOutcome::Succeeded,
            session_token: None,
            ip_address: ip(address).into(),
            user_agent: user_agent.to_owned(),
            created_at: at(second),
        }
    }

    fn public_log(target_type: &str) -> checkuser_log::Model {
        checkuser_log::Model {
            log_id: 12,
            site_id: Some(1),
            investigator_id: 42,
            target_type: target_type.to_owned(),
            target_user_id: None,
            target_ip_label: None,
            public_reason: str!(REASON),
            result_count: 0,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn user_input() -> CheckUserUnmaskUserInput {
        CheckUserUnmaskUserInput {
            site_id: Some(1),
            target_user_id: 7,
            public_reason: format!(" {REASON} "),
            lookback_days: None,
            actor_user_id: 42,
            ip_address: INVESTIGATOR_IP,
        }
    }

    fn ip_input() -> CheckUserUnmaskIpInput {
        CheckUserUnmaskIpInput {
            site_id: Some(1),
            target_ip: ip(TARGET_IP),
            public_reason: format!(" {REASON} "),
            lookback_days: None,
            actor_user_id: 42,
            ip_address: INVESTIGATOR_IP,
        }
    }

    async fn unmask_user(ctx: &ServiceContext<'_>) -> Result<CheckUserUnmaskUserOutput> {
        CheckUserService::unmask_user(ctx, user_input()).await
    }

    async fn unmask_ip(ctx: &ServiceContext<'_>) -> Result<CheckUserUnmaskIpOutput> {
        CheckUserService::unmask_ip(ctx, ip_input()).await
    }

    fn seen(
        user_id: i64,
        address: &str,
        event_count: u64,
        second: i64,
    ) -> CheckUserIpMatch {
        CheckUserIpMatch {
            user_id,
            ip_address: address.to_owned(),
            event_count,
            last_seen_at: at(second),
        }
    }

    /// The grant, the user's own logins, everyone's logins, the public log entry and the audit event.
    fn user_lookup() -> Script {
        Script::default()
            .rows([grant(Some(1))])
            .rows([
                login(Some(7), TARGET_IP, "curl", 30),
                login(Some(7), TARGET_IP, "curl", 20),
                login(Some(7), TARGET_IP, "curl", 40),
                login(Some(7), "2001:db8::9", "firefox", 10),
            ])
            .rows([
                login(Some(7), TARGET_IP, "curl", 30),
                login(None, TARGET_IP, "curl", 30),
                login(Some(8), "198.51.100.1", "curl", 90),
                login(Some(8), TARGET_IP, "curl", 50),
                login(Some(8), TARGET_IP, "edge", 60),
                login(Some(8), TARGET_IP, "curl", 55),
                login(Some(9), "2001:db8::9", "curl", 5),
            ])
            .rows([public_log("user")])
            .value("event_id", 1i64)
    }

    #[tokio::test]
    async fn a_user_lookup_groups_logins_and_finds_accounts_on_the_same_addresses() {
        let (output, sql) = user_lookup().run(unmask_user).await;
        let output = output.unwrap();
        let activity = |ip_address: &str, user_agent: &str, event_count, first, last| {
            CheckUserUserIpActivity {
                ip_address: ip_address.to_owned(),
                user_agent: user_agent.to_owned(),
                event_count,
                first_seen_at: at(first),
                last_seen_at: at(last),
            }
        };
        assert_eq!(
            output.ip_activity,
            [
                activity("2001:db8::9", "firefox", 1, 10, 10),
                activity(TARGET_IP, "curl", 3, 20, 40),
            ]
        );
        assert_eq!(
            output.correlated_users,
            [seen(8, TARGET_IP, 3, 60), seen(9, "2001:db8::9", 1, 5)]
        );
        assert_eq!((output.log_id, output.target_user_id), (12, 7));
        assert_eq!(output.public_reason, REASON);
        assert!(output.notice.contains("permanently recorded"));
        assert!(sql[1].contains(r#"WHERE "login_history"."user_id" = 7 AND "#));
        assert!(sql[2].contains(r#""login_history"."user_id" IS NOT NULL"#));
    }

    #[tokio::test]
    async fn a_user_lookup_is_logged_and_audited_without_the_addresses_it_found() {
        let (output, sql) = user_lookup().run(unmask_user).await;
        output.unwrap();
        let (log, audit) = (&sql[3], &sql[4]);
        assert!(log.starts_with(r#"INSERT INTO "checkuser_log""#));
        assert!(log.contains("(1, 42, 'user', 7, NULL, 'sockpuppet report 19', 4, '"));
        assert!(audit.contains(
            "('checkuser.unmask', '192.0.2.10/32', 42, 1, NULL, 12, 7, 'sockpuppet report 19', NULL, NULL)",
        ));
        assert!(!log.contains(TARGET_IP) && !audit.contains(TARGET_IP));
    }

    #[tokio::test]
    async fn a_user_lookup_that_finds_nothing_is_still_logged_and_audited() {
        let (output, sql) = Script::default()
            .rows([grant(None)])
            .no_rows()
            .rows([public_log("user")])
            .value("event_id", 1i64)
            .run(unmask_user)
            .await;
        let output = output.unwrap();
        assert!(output.ip_activity.is_empty() && output.correlated_users.is_empty());
        assert!(sql[2].contains("(1, 42, 'user', 7, NULL, 'sockpuppet report 19', 0, '"));
        assert!(sql[3].contains("('checkuser.unmask', "));
    }

    /// The grant, everyone's logins, the public log entry and the audit event.
    fn ip_lookup() -> Script {
        Script::default()
            .rows([grant(Some(1))])
            .rows([
                login(None, TARGET_IP, "curl", 30),
                login(Some(8), "198.51.100.1", "curl", 90),
                login(Some(8), TARGET_IP, "curl", 50),
                login(Some(8), TARGET_IP, "edge", 60),
                login(Some(8), TARGET_IP, "curl", 55),
                login(Some(7), TARGET_IP, "curl", 5),
            ])
            .rows([public_log("ip")])
            .value("event_id", 1i64)
    }

    #[tokio::test]
    async fn an_ip_lookup_lists_its_accounts_and_logs_only_a_redacted_label() {
        let (output, sql) = ip_lookup().run(unmask_ip).await;
        let output = output.unwrap();
        assert_eq!(
            output.matched_users,
            [seen(7, TARGET_IP, 1, 5), seen(8, TARGET_IP, 3, 60)]
        );
        assert_eq!((output.log_id, output.target_ip.as_str()), (12, TARGET_IP));
        assert_eq!(output.public_reason, REASON);
        assert!(output.notice.contains("permanently recorded"));

        let label = redact_ip_for_public_log(ip(TARGET_IP));
        assert!(sql[1].contains(r#""login_history"."user_id" IS NOT NULL"#));
        assert!(sql[2].starts_with(r#"INSERT INTO "checkuser_log""#));
        assert!(sql[2].contains(&format!(
            "(1, 42, 'ip', NULL, '{label}', 'sockpuppet report 19', 2, '",
        )));
        assert!(sql[3].contains(
            "('checkuser.unmask', '192.0.2.10/32', 42, 1, NULL, 12, NULL, 'sockpuppet report 19', NULL, NULL)",
        ));
        assert!(!sql[2].contains(TARGET_IP) && !sql[3].contains(TARGET_IP));
    }

    #[tokio::test]
    async fn a_lookup_that_cannot_be_logged_or_audited_reveals_nothing() {
        user_lookup()
            .assert_failures_surface(ErrorType::DatabaseQuery, unmask_user)
            .await;
        ip_lookup()
            .assert_failures_surface(ErrorType::DatabaseQuery, unmask_ip)
            .await;
    }

    #[tokio::test]
    async fn a_lookup_without_a_covering_grant_reads_no_login_history() {
        for held in [vec![], vec![grant(Some(2))]] {
            let script = Script::default().rows(held);
            let (by_user, user_sql) = script.run(unmask_user).await;
            let (by_ip, ip_sql) = script.run(unmask_ip).await;
            assert_eq!(by_user.unwrap_err().error_type, ErrorType::PermissionDenied);
            assert_eq!(by_ip.unwrap_err().error_type, ErrorType::PermissionDenied);
            for sql in [user_sql, ip_sql] {
                assert!(sql[0].starts_with("SELECT"));
                assert!(sql[0].contains(r#""checkuser_grant"."user_id" = 42 AND"#));
            }
        }
    }

    #[tokio::test]
    async fn a_lookup_without_a_public_reason_reads_no_login_history() {
        let script = Script::default().rows([grant(None)]);
        for reason in ["", "    ", "test", &"a".repeat(1001)] {
            let user = CheckUserUnmaskUserInput {
                public_reason: str!(reason),
                ..user_input()
            };
            let address = CheckUserUnmaskIpInput {
                public_reason: str!(reason),
                ..ip_input()
            };
            let (by_user, _) = script
                .run(async |ctx| CheckUserService::unmask_user(ctx, user).await)
                .await;
            let (by_ip, _) = script
                .run(async |ctx| CheckUserService::unmask_ip(ctx, address).await)
                .await;
            assert_eq!(by_user.unwrap_err().error_type, ErrorType::BadRequest);
            assert_eq!(by_ip.unwrap_err().error_type, ErrorType::BadRequest);
        }
    }

    /// How many whole days before now a login query starts.
    fn days_searched(sql: &str) -> i64 {
        let format = format_description!(
            "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:6] [offset_hour sign:mandatory]:[offset_minute]"
        );
        let start = r#""login_history"."created_at" >= '"#;
        let (_, rest) = sql.split_once(start).unwrap();
        let (cutoff, _) = rest.split_once('\'').unwrap();
        (now() - OffsetDateTime::parse(cutoff, format).unwrap()).whole_days()
    }

    #[tokio::test]
    async fn a_lookup_searches_90_days_unless_told_otherwise_and_365_at_most() {
        for (lookback_days, expected) in [
            (None, 90),
            (Some(0), 1),
            (Some(1), 1),
            (Some(365), 365),
            (Some(366), 365),
        ] {
            let user = CheckUserUnmaskUserInput {
                lookback_days,
                ..user_input()
            };
            let (_, sql) = user_lookup()
                .run(async |ctx| CheckUserService::unmask_user(ctx, user).await)
                .await;
            assert_eq!(days_searched(&sql[1]), expected);
            assert_eq!(days_searched(&sql[2]), expected);

            let address = CheckUserUnmaskIpInput {
                lookback_days,
                ..ip_input()
            };
            let (_, sql) = ip_lookup()
                .run(async |ctx| CheckUserService::unmask_ip(ctx, address).await)
                .await;
            assert_eq!(days_searched(&sql[1]), expected);
        }
    }

    #[tokio::test]
    async fn the_public_log_is_newest_first_and_limited_to_200_entries() {
        let stored = checkuser_log::Model {
            target_ip_label: Some(str!("ipv4:0123456789ab")),
            result_count: 2,
            ..public_log("ip")
        };
        let expected = CheckUserLogEntry {
            log_id: 12,
            site_id: Some(1),
            investigator_id: 42,
            target_type: str!("ip"),
            target_user_id: None,
            target_ip_label: Some(str!("ipv4:0123456789ab")),
            public_reason: str!(REASON),
            result_count: 2,
            created_at: OffsetDateTime::UNIX_EPOCH,
        };
        let script = Script::default().rows([stored]);
        for (site_id, scope) in [
            (None, r#"FROM "checkuser_log""#),
            (Some(1), r#"WHERE "checkuser_log"."site_id" = 1"#),
        ] {
            for (limit, applied) in
                [(None, 50), (Some(0), 1), (Some(200), 200), (Some(201), 200)]
            {
                let query = CheckUserLogQuery { site_id, limit };
                let (entries, sql) = script
                    .run(async |ctx| CheckUserService::list_public_log(ctx, query).await)
                    .await;
                assert_eq!(entries.unwrap(), std::slice::from_ref(&expected));
                assert!(sql[0].ends_with(&format!(
                    r#"{scope} ORDER BY "checkuser_log"."log_id" DESC LIMIT {applied}"#,
                )));
            }
        }
        script
            .assert_failures_surface(ErrorType::DatabaseQuery, async |ctx| {
                let query = CheckUserLogQuery {
                    site_id: None,
                    limit: None,
                };
                CheckUserService::list_public_log(ctx, query).await
            })
            .await;
    }
}
