/*
 * services/ip_ban/structs/tests.rs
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

use super::*;
use serde_json::json;
use std::net::Ipv4Addr;

#[test]
fn every_ban_mode_has_one_name_in_the_database_and_the_api() {
    for (mode, name) in [
        (IpBanMode::HashedExact, "hashed_exact"),
        (IpBanMode::HashedSubnetV4_24, "hashed_subnet_v4_24"),
        (IpBanMode::HashedSubnetV6_48, "hashed_subnet_v6_48"),
        (IpBanMode::CidrRange, "cidr_range"),
    ] {
        assert_eq!(mode.as_str(), name);
        assert_eq!(IpBanMode::parse(name), Some(mode));
        assert_eq!(serde_json::to_value(mode).unwrap(), json!(name));
    }
    for unknown in ["", "CIDR_RANGE", "hashed_subnet"] {
        assert_eq!(IpBanMode::parse(unknown), None);
    }
}

#[test]
fn a_request_without_an_actor_names_nobody_and_the_loopback_address() {
    let hashed = json!({ "target_ip": "203.0.113.9", "reason": "spam wave" });
    let hashed: CreateHashedIpBanInput = serde_json::from_value(hashed).unwrap();
    let cidr = json!({ "cidr": "203.0.113.0/24", "reason": "spam wave" });
    let cidr: CreateCidrIpBanInput = serde_json::from_value(cidr).unwrap();
    let revoked = json!({ "ip_ban_id": 3 });
    let revoked: RevokeIpBanInput = serde_json::from_value(revoked).unwrap();
    assert!(!hashed.subnet_bucket);
    assert_eq!((hashed.expires_at, cidr.expires_at), (None, None));
    for actor in [
        (hashed.actor_user_id, hashed.ip_address),
        (cidr.actor_user_id, cidr.ip_address),
        (revoked.actor_user_id, revoked.ip_address),
    ] {
        assert_eq!(actor, (0, IpAddr::V4(Ipv4Addr::LOCALHOST)));
    }
}
