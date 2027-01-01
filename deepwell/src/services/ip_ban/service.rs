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
    use crate::services::user::test_support::Script;
    use time::macros::datetime;
    use time::{Duration, OffsetDateTime};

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

    const ACTOR_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));
    const REASON: &str = "  spam wave  ";

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn ban(mode: IpBanMode, match_key: &str) -> site_ip_ban::Model {
        site_ip_ban::Model {
            ip_ban_id: 3,
            site_id: Some(1),
            ban_mode: mode.as_str().to_owned(),
            match_key: match_key.to_owned(),
            display_label: str!("label"),
            reason: str!("spam wave"),
            created_by: 7,
            expires_at: None,
            revoked_at: None,
            revoked_by: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn revoked(ban: site_ip_ban::Model) -> site_ip_ban::Model {
        site_ip_ban::Model {
            revoked_at: Some(OffsetDateTime::UNIX_EPOCH),
            revoked_by: Some(8),
            ..ban
        }
    }

    fn cidr_ban(cidr: &str) -> site_ip_ban::Model {
        ban(IpBanMode::CidrRange, cidr)
    }

    fn hashed_ban(address: &str, subnet_bucket: bool) -> site_ip_ban::Model {
        let (mode, match_key, _) = compute_hashed_match_key(ip(address), subnet_bucket);
        ban(mode, &match_key)
    }

    fn hashed_input(address: &str, subnet_bucket: bool) -> CreateHashedIpBanInput {
        CreateHashedIpBanInput {
            site_id: Some(1),
            target_ip: ip(address),
            subnet_bucket,
            reason: str!(REASON),
            expires_at: None,
            actor_user_id: 7,
            ip_address: ACTOR_IP,
        }
    }

    fn cidr_input(cidr: &str) -> CreateCidrIpBanInput {
        CreateCidrIpBanInput {
            site_id: None,
            cidr: cidr.to_owned(),
            reason: str!(REASON),
            expires_at: Some(datetime!(2030-01-02 3:04:05 UTC)),
            actor_user_id: 7,
            ip_address: ACTOR_IP,
        }
    }

    #[tokio::test]
    async fn a_hashed_ban_stores_and_audits_no_raw_address() {
        for (address, subnet_bucket, mode, suffix) in [
            ("203.0.113.9", false, "hashed_exact", "(exact)"),
            ("::ffff:203.0.113.9", false, "hashed_exact", "(exact)"),
            ("203.0.113.9", true, "hashed_subnet_v4_24", "(/24)"),
            ("2001:db8:5::9", false, "hashed_exact", "(exact)"),
            ("2001:db8:5::9", true, "hashed_subnet_v6_48", "(/48)"),
        ] {
            let (_, match_key, display_label) =
                compute_hashed_match_key(ip(address), subnet_bucket);
            let label = format!("hashed:{} {suffix}", &match_key[..12]);
            assert_eq!(display_label, label);

            let stored = hashed_ban(address, subnet_bucket);
            let input = hashed_input(address, subnet_bucket);
            let (view, sql) = Script::default()
                .rows([stored.clone()])
                .value("event_id", 1i64)
                .run(async |ctx| IpBanService::create_hashed_ban(ctx, input).await)
                .await;
            assert_eq!(view.unwrap(), model_to_view(stored).unwrap());
            assert!(sql[0].starts_with(r#"INSERT INTO "site_ip_ban""#));
            assert!(sql[0].contains(&format!(
                "(1, '{mode}', '{match_key}', '{label}', 'spam wave', 7, NULL, NULL, NULL, '",
            )));
            assert!(sql[1].contains(&format!(
                "('moderation.ip_ban_created', '192.0.2.10/32', 7, 1, NULL, 3, NULL, '{mode}', 'spam wave', NULL)",
            )));
            let sql = sql.concat();
            assert!(!sql.contains("203.0.113") && !sql.contains("2001:db8"));
        }
    }

    #[test]
    fn hashed_ipv6_buckets_group_one_48_and_exact_bans_one_address() {
        let key = |address, bucket| compute_hashed_match_key(ip(address), bucket).1;
        let bucket = key("2001:db8:5:1::9", true);
        assert_eq!(key("2001:db8:5:ffff::1", true), bucket);
        assert_ne!(key("2001:db8:6:1::9", true), bucket);
        assert_ne!(key("2001:db8:5:1::9", false), key("2001:db8:5:1::a", false));
    }

    #[tokio::test]
    async fn a_cidr_ban_stores_the_network_of_the_typed_address() {
        for (typed, network) in [
            ("203.0.113.42/24", "203.0.113.0/24"),
            ("10.1.2.3/16", "10.1.0.0/16"),
            ("203.0.113.42", "203.0.113.42/32"),
            ("::ffff:203.0.113.42/24", "203.0.113.0/24"),
            (" 2001:db8:abcd:1::5/48 ", "2001:db8:abcd::/48"),
            ("2001:db8:abcd::5/32", "2001:db8::/32"),
            ("2001:db8::5", "2001:db8::5/128"),
        ] {
            let stored = site_ip_ban::Model {
                site_id: None,
                ..cidr_ban(network)
            };
            let (view, sql) = Script::default()
                .rows([stored.clone()])
                .value("event_id", 1i64)
                .run(async |ctx| {
                    IpBanService::create_cidr_ban(ctx, cidr_input(typed)).await
                })
                .await;
            assert_eq!(view.unwrap(), model_to_view(stored).unwrap());
            assert!(sql[0].contains(&format!(
                "(NULL, 'cidr_range', '{network}', '{network}', 'spam wave', 7, '2030-01-02 03:04:05.000000 +00:00', NULL, NULL, '",
            )));
            assert!(sql[1].contains(
                "('moderation.ip_ban_created', '192.0.2.10/32', 7, NULL, NULL, 3, NULL, 'cidr_range', 'spam wave', NULL)",
            ));
        }
    }

    #[tokio::test]
    async fn malformed_or_too_wide_ranges_are_refused_before_any_statement() {
        for cidr in [
            "",
            "not-an-address/24",
            "300.0.0.1",
            "203.0.113.0/",
            "203.0.113.0/x",
            "203.0.113.0/-1",
            "203.0.113.0/24/24",
            "203.0.113.0/0",
            "203.0.113.0/15",
            "203.0.113.0/33",
            "::ffff:203.0.113.0/120",
            "2001:db8::/x",
            "2001:db8::/0",
            "2001:db8::/31",
            "2001:db8::/129",
        ] {
            let (view, _) = Script::default()
                .run(async |ctx| {
                    IpBanService::create_cidr_ban(ctx, cidr_input(cidr)).await
                })
                .await;
            assert_eq!(
                view.unwrap_err().error_type,
                ErrorType::BadRequest,
                "{cidr}"
            );
            assert!(!cidr_contains_ip(cidr, ip("203.0.113.0")));
        }
    }

    #[tokio::test]
    async fn a_ban_needs_a_reason_of_3_to_1000_characters() {
        for accepted in ["abc", &"\u{3042}".repeat(1000)] {
            assert_eq!(validate_reason(accepted).unwrap(), accepted);
        }
        for refused in ["", "  ab  ", &"a".repeat(1001)] {
            let hashed = CreateHashedIpBanInput {
                reason: str!(refused),
                ..hashed_input("203.0.113.9", false)
            };
            let cidr = CreateCidrIpBanInput {
                reason: str!(refused),
                ..cidr_input("203.0.113.0/24")
            };
            let (views, _) = Script::default()
                .run(async |ctx| {
                    [
                        IpBanService::create_hashed_ban(ctx, hashed).await,
                        IpBanService::create_cidr_ban(ctx, cidr).await,
                    ]
                })
                .await;
            for view in views {
                assert_eq!(view.unwrap_err().error_type, ErrorType::BadRequest);
            }
        }
    }

    #[tokio::test]
    async fn ban_creation_reports_database_failures() {
        let script = Script::default()
            .rows([hashed_ban("203.0.113.9", false)])
            .value("event_id", 1i64);
        script
            .assert_failures_surface(ErrorType::DatabaseQuery, async |ctx| {
                let input = hashed_input("203.0.113.9", false);
                IpBanService::create_hashed_ban(ctx, input).await
            })
            .await;
        script
            .assert_failures_surface(ErrorType::DatabaseQuery, async |ctx| {
                let input = cidr_input("203.0.113.0/24");
                IpBanService::create_cidr_ban(ctx, input).await
            })
            .await;
    }

    async fn revoke(ctx: &ServiceContext<'_>) -> Result<IpBanView> {
        let input = RevokeIpBanInput {
            ip_ban_id: 3,
            actor_user_id: 8,
            ip_address: ACTOR_IP,
        };
        IpBanService::revoke_ban(ctx, input).await
    }

    #[tokio::test]
    async fn revoking_marks_only_that_ban_and_records_the_actor() {
        let active = cidr_ban("203.0.113.0/24");
        let script = Script::default()
            .rows([active.clone()])
            .rows([revoked(active)])
            .value("event_id", 1i64);
        let (view, sql) = script.run(revoke).await;
        assert_eq!(view.unwrap().revoked_by, Some(8));
        assert!(sql[0].contains(r#""site_ip_ban"."ip_ban_id" = 3"#));
        let (changes, predicate) = sql[1].split_once(" WHERE ").unwrap();
        assert!(changes.starts_with(r#"UPDATE "site_ip_ban" SET "revoked_at" = '"#));
        assert!(changes.ends_with(r#"', "revoked_by" = 8"#));
        assert!(predicate.starts_with(r#""site_ip_ban"."ip_ban_id" = 3"#));
        assert!(sql[2].contains(
            "('moderation.ip_ban_revoked', '192.0.2.10/32', 8, 1, NULL, 3, NULL, NULL, NULL, NULL)",
        ));
        script
            .assert_failures_surface(ErrorType::DatabaseQuery, revoke)
            .await;
    }

    #[tokio::test]
    async fn a_revoked_or_unknown_ban_is_not_revoked_again() {
        let earlier = revoked(cidr_ban("203.0.113.0/24"));
        let (view, _) = Script::default().rows([earlier.clone()]).run(revoke).await;
        assert_eq!(view.unwrap(), model_to_view(earlier).unwrap());

        let (view, _) = Script::default().no_rows().run(revoke).await;
        assert_eq!(view.unwrap_err().error_type, ErrorType::BadRequest);
    }

    #[tokio::test]
    async fn a_listing_covers_one_scope_and_hides_revoked_bans_by_default() {
        for (site_id, include_revoked, predicate) in [
            (
                Some(1),
                false,
                r#"WHERE "site_ip_ban"."site_id" = 1 AND "site_ip_ban"."revoked_at" IS NULL ORDER BY"#,
            ),
            (
                Some(1),
                true,
                r#"WHERE "site_ip_ban"."site_id" = 1 ORDER BY"#,
            ),
            (
                None,
                false,
                r#"WHERE "site_ip_ban"."site_id" IS NULL AND "site_ip_ban"."revoked_at" IS NULL ORDER BY"#,
            ),
            (
                None,
                true,
                r#"WHERE "site_ip_ban"."site_id" IS NULL ORDER BY"#,
            ),
        ] {
            let list = async |ctx: &ServiceContext<'_>| {
                let input = ListIpBansInput {
                    site_id,
                    include_revoked,
                };
                IpBanService::list_bans(ctx, input).await
            };
            let bans = [hashed_ban("203.0.113.9", false), cidr_ban("203.0.113.0/24")];
            let script = Script::default().rows(bans.clone());
            let (views, sql) = script.run(list).await;
            let expected = bans.map(|ban| model_to_view(ban).unwrap());
            assert_eq!(views.unwrap(), expected);
            assert!(sql[0].contains(predicate));
            assert!(sql[0].ends_with(r#""site_ip_ban"."ip_ban_id" DESC"#));
            script
                .assert_failures_surface(ErrorType::DatabaseQuery, list)
                .await;
        }
    }

    fn unknown_mode() -> site_ip_ban::Model {
        site_ip_ban::Model {
            ban_mode: str!("telepathy"),
            ..hashed_ban("203.0.113.9", false)
        }
    }

    #[test]
    fn a_ban_of_an_unknown_mode_is_not_shown_as_another_mode() {
        let error = model_to_view(unknown_mode()).unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.message.contains("'telepathy'"));
    }

    async fn matched_ban(bans: &[site_ip_ban::Model], address: &str) -> Option<i64> {
        let input = CheckIpBanInput {
            site_id: Some(1),
            ip_address: ip(address),
        };
        let (output, _) = Script::default()
            .rows(bans.to_vec())
            .run(async |ctx| IpBanService::check_ip(ctx, input).await)
            .await;
        let output = output.unwrap();
        assert_eq!(output.banned, output.matched_ban.is_some());
        output.matched_ban.map(|ban| ban.ip_ban_id)
    }

    #[tokio::test]
    async fn each_kind_of_ban_covers_its_own_addresses_and_no_others() {
        for (ban, covered, spared) in [
            (
                hashed_ban("203.0.113.9", false),
                ["203.0.113.9", "::ffff:203.0.113.9"],
                ["203.0.113.10", "2001:db8::9"],
            ),
            (
                hashed_ban("203.0.113.9", true),
                ["203.0.113.0", "203.0.113.255"],
                ["203.0.112.255", "203.0.114.0"],
            ),
            (
                hashed_ban("2001:db8::9", false),
                ["2001:db8::9", "2001:db8:0:0:0:0:0:9"],
                ["2001:db8::a", "203.0.113.9"],
            ),
            (
                hashed_ban("2001:db8:5::9", true),
                ["2001:db8:5::", "2001:db8:5:ffff:ffff:ffff:ffff:ffff"],
                ["2001:db8:4:ffff::1", "2001:db8:6::"],
            ),
            (
                cidr_ban("203.0.113.128/25"),
                ["203.0.113.128", "::ffff:203.0.113.255"],
                ["203.0.113.127", "2001:db8::1"],
            ),
            (
                cidr_ban("2001:db8:8000::/33"),
                ["2001:db8:8000::", "2001:db8:ffff::1"],
                ["2001:db8:7fff::1", "203.0.113.128"],
            ),
        ] {
            let bans = [ban];
            for address in covered {
                assert_eq!(matched_ban(&bans, address).await, Some(3), "{address}");
            }
            for address in spared {
                assert_eq!(matched_ban(&bans, address).await, None, "{address}");
            }
        }
    }

    #[tokio::test]
    async fn unreadable_bans_match_nobody() {
        let bans = [unknown_mode(), cidr_ban("not-a-range")];
        assert_eq!(matched_ban(&bans, "203.0.113.9").await, None);
        assert_eq!(matched_ban(&[], "203.0.113.9").await, None);
    }

    #[tokio::test]
    async fn a_ban_ends_the_moment_it_expires_and_hides_no_later_ban() {
        let until = |expires_at| site_ip_ban::Model {
            expires_at: Some(expires_at),
            ..cidr_ban("203.0.113.0/24")
        };
        let current = now();
        let active = until(current + Duration::HOUR);
        let expired = until(current);
        assert_eq!(matched_ban(&[active], "203.0.113.9").await, Some(3));

        let lasting = site_ip_ban::Model {
            ip_ban_id: 4,
            ..cidr_ban("203.0.113.0/24")
        };
        for (bans, expected) in [
            (vec![expired.clone()], None),
            (vec![expired, lasting], Some(4)),
        ] {
            assert_eq!(matched_ban(&bans, "203.0.113.9").await, expected);
        }
    }

    #[tokio::test]
    async fn a_check_reads_active_platform_bans_and_those_of_its_site_alone() {
        for (site_id, scope) in [
            (
                Some(1),
                r#"WHERE ("site_ip_ban"."site_id" IS NULL OR "site_ip_ban"."site_id" = 1) AND "site_ip_ban"."revoked_at" IS NULL"#,
            ),
            (
                None,
                r#"WHERE "site_ip_ban"."site_id" IS NULL AND "site_ip_ban"."revoked_at" IS NULL"#,
            ),
        ] {
            let check = async |ctx: &ServiceContext<'_>| {
                let input = CheckIpBanInput {
                    site_id,
                    ip_address: ip("203.0.113.9"),
                };
                IpBanService::check_ip(ctx, input).await
            };
            let script = Script::default().no_rows();
            let (output, sql) = script.run(check).await;
            assert!(!output.unwrap().banned);
            assert!(sql[0].ends_with(scope));
            script
                .assert_failures_surface(ErrorType::DatabaseQuery, check)
                .await;
        }
    }
}
