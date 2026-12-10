/*
 * utils/ip.rs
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

use std::net::{IpAddr, Ipv6Addr, SocketAddr};

pub fn normalize_ip_address(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
    }
}

pub fn parse_client_ip(raw: &str) -> Option<IpAddr> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Some(normalize_ip_address(ip));
    }

    if let Ok(addr) = trimmed.parse::<SocketAddr>() {
        return Some(normalize_ip_address(addr.ip()));
    }

    let unbracketed = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split_once(']').map(|(host, _)| host)?
    } else {
        trimmed
    };

    let without_zone = unbracketed
        .split_once('%')
        .map_or(unbracketed, |(host, _)| host);

    without_zone
        .parse::<IpAddr>()
        .ok()
        .map(normalize_ip_address)
}

pub fn format_host_port(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    let already_bracketed = trimmed.starts_with('[') && trimmed.ends_with(']');
    if trimmed.contains(':') && !already_bracketed {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

pub fn is_dual_stack_bind_addr(addr: SocketAddr) -> bool {
    matches!(addr.ip(), IpAddr::V6(v6) if v6 == Ipv6Addr::UNSPECIFIED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn parses_native_ipv6_bracketed_ports_and_zone_ids() {
        assert_eq!(
            parse_client_ip("::1"),
            Some(IpAddr::V6(Ipv6Addr::LOCALHOST)),
        );
        assert_eq!(
            parse_client_ip("2001:db8::42"),
            Some("2001:db8::42".parse::<IpAddr>().unwrap()),
        );
        assert_eq!(
            parse_client_ip("[2001:db8::42]:44321"),
            Some("2001:db8::42".parse::<IpAddr>().unwrap()),
        );
        assert_eq!(
            parse_client_ip("[fd7a:4f2c:9100:2::5]"),
            Some("fd7a:4f2c:9100:2::5".parse::<IpAddr>().unwrap()),
        );
        assert_eq!(
            parse_client_ip("fe80::1%eth0"),
            Some("fe80::1".parse::<IpAddr>().unwrap()),
        );
        assert_eq!(
            parse_client_ip("[fe80::1%eth0]:8080"),
            Some("fe80::1".parse::<IpAddr>().unwrap()),
        );
    }

    #[test]
    fn normalizes_ipv4_mapped_ipv6_and_handles_ipv4() {
        assert_eq!(
            parse_client_ip("::ffff:127.0.0.1"),
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        );
        assert_eq!(
            parse_client_ip("::ffff:7f00:1"),
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        );
        assert_eq!(
            parse_client_ip("203.0.113.7:54321"),
            Some(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7))),
        );
        assert_eq!(parse_client_ip("not-an-ip"), None);
        assert_eq!(parse_client_ip(""), None);
    }

    #[test]
    fn formats_ipv6_host_port_with_brackets() {
        assert_eq!(format_host_port("::1", 2747), "[::1]:2747");
        assert_eq!(format_host_port("[::1]", 2747), "[::1]:2747");
        assert_eq!(format_host_port("2001:db8::1", 443), "[2001:db8::1]:443");
        assert_eq!(format_host_port("127.0.0.1", 2747), "127.0.0.1:2747");
        assert_eq!(format_host_port("deepwell", 2747), "deepwell:2747");
    }

    #[test]
    fn identifies_dual_stack_bind_addresses() {
        assert!(is_dual_stack_bind_addr("[::]:2747".parse().unwrap()));
        assert!(!is_dual_stack_bind_addr("[::1]:2747".parse().unwrap()));
        assert!(!is_dual_stack_bind_addr("0.0.0.0:2747".parse().unwrap()));
    }
}
