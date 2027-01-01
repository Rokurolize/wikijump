/*
 * services/checkuser/structs/tests.rs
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
fn a_request_without_an_actor_names_nobody_and_the_loopback_address() {
    let grant = json!({
        "user_id": 42,
        "acknowledgment_text": "I agree to the policy.",
        "reason": "trusted investigator",
    });
    let grant: CheckUserGrantInput = serde_json::from_value(grant).unwrap();
    let revoked = json!({ "grant_id": 3 });
    let revoked: CheckUserRevokeGrantInput = serde_json::from_value(revoked).unwrap();
    let user = json!({ "target_user_id": 42, "public_reason": "sockpuppets" });
    let user: CheckUserUnmaskUserInput = serde_json::from_value(user).unwrap();
    let ip = json!({ "target_ip": "203.0.113.9", "public_reason": "sockpuppets" });
    let ip: CheckUserUnmaskIpInput = serde_json::from_value(ip).unwrap();
    for actor in [
        (grant.actor_user_id, grant.ip_address),
        (revoked.actor_user_id, revoked.ip_address),
        (user.actor_user_id, user.ip_address),
        (ip.actor_user_id, ip.ip_address),
    ] {
        assert_eq!(actor, (0, IpAddr::V4(Ipv4Addr::LOCALHOST)));
    }
    assert_eq!((user.lookback_days, ip.lookback_days), (None, None));
}
