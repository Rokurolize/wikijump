use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};

use super::structs::{
    CheckIpBanInput, CheckIpBanOutput, CreateCidrIpBanInput, CreateHashedIpBanInput,
    IpBanMode, IpBanView, ListIpBansInput, RevokeIpBanInput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::hash::{k12_hash, text_hash_to_hex};
use crate::models::site_ip_ban::{self, Entity as SiteIpBan};
use crate::services::audit::AuditEvent;
use crate::services::{AuditService, ServiceContext};
use crate::utils::now;

/// Safety floor for CIDR range bans so an accidental `/0` or `/8` cannot take down the internet.
const MIN_IPV4_CIDR_PREFIX: u8 = 16;
const MIN_IPV6_CIDR_PREFIX: u8 = 32;

/// Canonicalizes IPv4-mapped IPv6 addresses (e.g. `::ffff:203.0.113.5`) into IPv4.
pub fn canonicalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(v6)),
        IpAddr::V4(v4) => IpAddr::V4(v4),
    }
}

/// Computes the privacy-preserving hashed match key and display label for an IP address.
/// Site admins can ban exact IPs or fixed `/24` (IPv4) / `/48` (IPv6) subnet buckets without
/// ever storing or exposing raw IP addresses.
pub fn compute_hashed_match_key(
    ip: IpAddr,
    subnet_bucket: bool,
) -> (IpBanMode, String, String) {
    let canonical = canonicalize_ip(ip);
    let (mode, bucket_input, suffix) = match (canonical, subnet_bucket) {
        (IpAddr::V4(v4), false) => {
            (IpBanMode::HashedExact, format!("v4:exact:{v4}"), "exact")
        }
        (IpAddr::V6(v6), false) => {
            (IpBanMode::HashedExact, format!("v6:exact:{v6}"), "exact")
        }
        (IpAddr::V4(v4), true) => {
            let octets = v4.octets();
            let masked = Ipv4Addr::new(octets[0], octets[1], octets[2], 0);
            (
                IpBanMode::HashedSubnetV4_24,
                format!("v4:24:{masked}/24"),
                "/24",
            )
        }
        (IpAddr::V6(v6), true) => {
            let segs = v6.segments();
            let masked = Ipv6Addr::new(segs[0], segs[1], segs[2], 0, 0, 0, 0, 0);
            (
                IpBanMode::HashedSubnetV6_48,
                format!("v6:48:{masked}/48"),
                "/48",
            )
        }
    };

    let hash_hex =
        text_hash_to_hex(k12_hash(bucket_input.as_bytes()).as_slice()).to_string();
    let display_label = format!("hashed:{} ({suffix})", &hash_hex[..12]);
    (mode, hash_hex, display_label)
}

/// Parses and normalizes an IPv4 or IPv6 CIDR string, enforcing safe minimum prefix lengths.
pub fn parse_and_validate_cidr(raw: &str) -> Result<(IpAddr, u8, String)> {
    let trimmed = raw.trim();
    let (addr_part, prefix_part) = match trimmed.split_once('/') {
        Some((a, p)) => (a, Some(p)),
        None => (trimmed, None),
    };
    let parsed_ip: IpAddr = addr_part.parse().map_err(|_| {
        Error::new(
            format!("invalid IP address in CIDR '{raw}'"),
            ErrorType::BadRequest,
        )
    })?;
    let canonical = canonicalize_ip(parsed_ip);
    match canonical {
        IpAddr::V4(v4) => {
            let prefix = match prefix_part {
                Some(p) => p.parse::<u8>().map_err(|_| {
                    Error::new("invalid IPv4 CIDR prefix length", ErrorType::BadRequest)
                })?,
                None => 32,
            };
            if !(MIN_IPV4_CIDR_PREFIX..=32).contains(&prefix) {
                bail!(Error::new(
                    format!(
                        "IPv4 CIDR prefix must be between /{MIN_IPV4_CIDR_PREFIX} and /32"
                    ),
                    ErrorType::BadRequest,
                ));
            }
            let mask = if prefix == 0 {
                0u32
            } else {
                u32::MAX << (32 - prefix)
            };
            let network = Ipv4Addr::from(u32::from(v4) & mask);
            Ok((IpAddr::V4(network), prefix, format!("{network}/{prefix}")))
        }
        IpAddr::V6(v6) => {
            let prefix = match prefix_part {
                Some(p) => p.parse::<u8>().map_err(|_| {
                    Error::new("invalid IPv6 CIDR prefix length", ErrorType::BadRequest)
                })?,
                None => 128,
            };
            if !(MIN_IPV6_CIDR_PREFIX..=128).contains(&prefix) {
                bail!(Error::new(
                    format!(
                        "IPv6 CIDR prefix must be between /{MIN_IPV6_CIDR_PREFIX} and /128"
                    ),
                    ErrorType::BadRequest,
                ));
            }
            let mask = if prefix == 0 {
                0u128
            } else {
                u128::MAX << (128 - prefix)
            };
            let network = Ipv6Addr::from(u128::from(v6) & mask);
            Ok((IpAddr::V6(network), prefix, format!("{network}/{prefix}")))
        }
    }
}

/// Checks whether a canonical CIDR string contains `ip`.
pub fn cidr_contains_ip(cidr: &str, ip: IpAddr) -> bool {
    let Ok((net, prefix, _)) = parse_and_validate_cidr(cidr) else {
        return false;
    };
    let candidate = canonicalize_ip(ip);
    match (net, candidate) {
        (IpAddr::V4(net4), IpAddr::V4(cand4)) => {
            let mask = u32::MAX << (32 - prefix);
            (u32::from(cand4) & mask) == u32::from(net4)
        }
        (IpAddr::V6(net6), IpAddr::V6(cand6)) => {
            let mask = u128::MAX << (128 - prefix);
            (u128::from(cand6) & mask) == u128::from(net6)
        }
        _ => false,
    }
}

fn validate_reason(reason: &str) -> Result<String> {
    let trimmed = reason.trim();
    let len = trimmed.chars().count();
    if !(3..=1000).contains(&len) {
        bail!(Error::new(
            "IP ban reason must be between 3 and 1000 characters",
            ErrorType::BadRequest,
        ));
    }
    Ok(trimmed.to_owned())
}

fn model_to_view(m: site_ip_ban::Model) -> Result<IpBanView> {
    let ban_mode = IpBanMode::parse(&m.ban_mode).ok_or_else(|| {
        Error::new(
            format!("unknown IP ban mode '{}'", m.ban_mode),
            ErrorType::BadRequest,
        )
    })?;
    Ok(IpBanView {
        ip_ban_id: m.ip_ban_id,
        site_id: m.site_id,
        ban_mode,
        display_label: m.display_label,
        reason: m.reason,
        created_by: m.created_by,
        expires_at: m.expires_at,
        revoked_at: m.revoked_at,
        revoked_by: m.revoked_by,
        created_at: m.created_at,
    })
}

#[derive(Debug)]
pub struct IpBanService;

impl IpBanService {
    /// Creates a privacy-preserving hashed IP or subnet-bucket (`/24` or `/48`) ban.
    pub async fn create_hashed_ban(
        ctx: &ServiceContext<'_>,
        input: CreateHashedIpBanInput,
    ) -> Result<IpBanView> {
        let reason = validate_reason(&input.reason)?;
        let (mode, match_key, display_label) =
            compute_hashed_match_key(input.target_ip, input.subnet_bucket);
        let txn = ctx.transaction();

        let row = site_ip_ban::ActiveModel {
            site_id: Set(input.site_id),
            ban_mode: Set(mode.as_str().to_owned()),
            match_key: Set(match_key),
            display_label: Set(display_label),
            reason: Set(reason.clone()),
            created_by: Set(input.actor_user_id),
            expires_at: Set(input.expires_at),
            revoked_at: Set(None),
            revoked_by: Set(None),
            created_at: Set(now()),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(|| {
            Error::new("failed to create hashed IP ban", ErrorType::DatabaseQuery)
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::IpBanCreated {
                site_id: row.site_id,
                ip_ban_id: row.ip_ban_id,
                actor_user_id: input.actor_user_id,
                ban_mode: mode.as_str(),
                reason: &reason,
            },
        )
        .await
        .or_raise(|| {
            Error::new("failed to audit IP ban creation", ErrorType::DatabaseQuery)
        })?;

        model_to_view(row)
    }

    /// Creates an explicit CIDR range ban (platform-admin / CheckUser scope).
    pub async fn create_cidr_ban(
        ctx: &ServiceContext<'_>,
        input: CreateCidrIpBanInput,
    ) -> Result<IpBanView> {
        let reason = validate_reason(&input.reason)?;
        let (_, _, canonical_cidr) = parse_and_validate_cidr(&input.cidr)?;
        let txn = ctx.transaction();

        let row = site_ip_ban::ActiveModel {
            site_id: Set(input.site_id),
            ban_mode: Set(IpBanMode::CidrRange.as_str().to_owned()),
            match_key: Set(canonical_cidr.clone()),
            display_label: Set(canonical_cidr),
            reason: Set(reason.clone()),
            created_by: Set(input.actor_user_id),
            expires_at: Set(input.expires_at),
            revoked_at: Set(None),
            revoked_by: Set(None),
            created_at: Set(now()),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(|| {
            Error::new("failed to create CIDR IP ban", ErrorType::DatabaseQuery)
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::IpBanCreated {
                site_id: row.site_id,
                ip_ban_id: row.ip_ban_id,
                actor_user_id: input.actor_user_id,
                ban_mode: IpBanMode::CidrRange.as_str(),
                reason: &reason,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit CIDR IP ban creation",
                ErrorType::DatabaseQuery,
            )
        })?;

        model_to_view(row)
    }

    /// Revokes an active IP ban.
    pub async fn revoke_ban(
        ctx: &ServiceContext<'_>,
        input: RevokeIpBanInput,
    ) -> Result<IpBanView> {
        let txn = ctx.transaction();
        let existing = SiteIpBan::find_by_id(input.ip_ban_id)
            .one(txn)
            .await
            .or_raise(|| Error::new("failed to load IP ban", ErrorType::DatabaseQuery))?
            .ok_or_else(|| Error::new("IP ban not found", ErrorType::BadRequest))?;

        if existing.revoked_at.is_some() {
            return model_to_view(existing);
        }

        let mut active: site_ip_ban::ActiveModel = existing.into();
        active.revoked_at = Set(Some(now()));
        active.revoked_by = Set(Some(input.actor_user_id));
        let updated = active.update(txn).await.or_raise(|| {
            Error::new("failed to revoke IP ban", ErrorType::DatabaseQuery)
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::IpBanRevoked {
                site_id: updated.site_id,
                ip_ban_id: updated.ip_ban_id,
                actor_user_id: input.actor_user_id,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit IP ban revocation",
                ErrorType::DatabaseQuery,
            )
        })?;

        model_to_view(updated)
    }

    /// Lists IP bans (either platform-wide when `site_id` is None, or for a specific site).
    pub async fn list_bans(
        ctx: &ServiceContext<'_>,
        input: ListIpBansInput,
    ) -> Result<Vec<IpBanView>> {
        let txn = ctx.transaction();
        let mut q = SiteIpBan::find();
        match input.site_id {
            Some(sid) => q = q.filter(site_ip_ban::Column::SiteId.eq(sid)),
            None => q = q.filter(site_ip_ban::Column::SiteId.is_null()),
        }
        if !input.include_revoked {
            q = q.filter(site_ip_ban::Column::RevokedAt.is_null());
        }
        let rows = q
            .order_by_desc(site_ip_ban::Column::IpBanId)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to list IP bans", ErrorType::DatabaseQuery)
            })?;

        rows.into_iter().map(model_to_view).collect()
    }

    /// Checks whether `ip_address` is currently banned on `site_id` (or platform-wide).
    pub async fn check_ip(
        ctx: &ServiceContext<'_>,
        input: CheckIpBanInput,
    ) -> Result<CheckIpBanOutput> {
        let current_time = now();
        let (_, exact_hash, _) = compute_hashed_match_key(input.ip_address, false);
        let (_, subnet_hash, _) = compute_hashed_match_key(input.ip_address, true);

        let txn = ctx.transaction();
        let mut scope = Condition::any().add(site_ip_ban::Column::SiteId.is_null());
        if let Some(sid) = input.site_id {
            scope = scope.add(site_ip_ban::Column::SiteId.eq(sid));
        }

        let candidates = SiteIpBan::find()
            .filter(scope)
            .filter(site_ip_ban::Column::RevokedAt.is_null())
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to check IP bans", ErrorType::DatabaseQuery)
            })?;

        for ban in candidates {
            if ban.expires_at.is_some_and(|exp| exp <= current_time) {
                continue;
            }
            let matched = match ban.ban_mode.as_str() {
                "hashed_exact" => ban.match_key == exact_hash,
                "hashed_subnet_v4_24" | "hashed_subnet_v6_48" => {
                    ban.match_key == subnet_hash
                }
                "cidr_range" => cidr_contains_ip(&ban.match_key, input.ip_address),
                _ => false,
            };
            if matched {
                return Ok(CheckIpBanOutput {
                    banned: true,
                    matched_ban: Some(model_to_view(ban)?),
                });
            }
        }

        Ok(CheckIpBanOutput {
            banned: false,
            matched_ban: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashed_subnet_buckets_group_same_prefix_and_hide_raw_ip() {
        let ip1 = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 10));
        let ip2 = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 200));
        let ip3 = IpAddr::V4(Ipv4Addr::new(198, 51, 101, 10));

        let (m1, k1, l1) = compute_hashed_match_key(ip1, true);
        let (m2, k2, _) = compute_hashed_match_key(ip2, true);
        let (_, k3, _) = compute_hashed_match_key(ip3, true);

        assert_eq!(m1, IpBanMode::HashedSubnetV4_24);
        assert_eq!(m2, IpBanMode::HashedSubnetV4_24);
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert!(!l1.contains("198.51"));
        assert!(l1.ends_with("(/24)"));
    }

    #[test]
    fn hashed_exact_normalizes_ipv4_mapped_ipv6() {
        let v4 = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7));
        let v6_mapped = IpAddr::V6(Ipv4Addr::new(203, 0, 113, 7).to_ipv6_mapped());
        let (_, k1, _) = compute_hashed_match_key(v4, false);
        let (_, k2, _) = compute_hashed_match_key(v6_mapped, false);
        assert_eq!(k1, k2);
    }

    #[test]
    fn cidr_validation_enforces_safety_floors_and_matches() {
        assert!(parse_and_validate_cidr("0.0.0.0/0").is_err());
        assert!(parse_and_validate_cidr("10.0.0.0/8").is_err());
        assert!(parse_and_validate_cidr("2001:db8::/16").is_err());

        let (_, prefix, canonical) = parse_and_validate_cidr("203.0.113.42/24").unwrap();
        assert_eq!(prefix, 24);
        assert_eq!(canonical, "203.0.113.0/24");
        assert!(cidr_contains_ip(
            &canonical,
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 99))
        ));
        assert!(!cidr_contains_ip(
            &canonical,
            IpAddr::V4(Ipv4Addr::new(203, 0, 114, 1))
        ));

        let (_, v6_prefix, v6_canon) =
            parse_and_validate_cidr("2001:db8:abcd:1234::1/48").unwrap();
        assert_eq!(v6_prefix, 48);
        assert_eq!(v6_canon, "2001:db8:abcd::/48");
        assert!(cidr_contains_ip(
            &v6_canon,
            IpAddr::V6("2001:db8:abcd:ffff::9".parse().unwrap())
        ));
        assert!(!cidr_contains_ip(
            &v6_canon,
            IpAddr::V6("2001:db8:abce::1".parse().unwrap())
        ));
    }
}
