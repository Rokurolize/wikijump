/*
 * services/site_creation_invite/structs/tests.rs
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

#[test]
fn omitted_request_fields_default_to_no_actor_and_loopback() {
    let issue: IssueSiteCreationInviteInput = serde_json::from_value(json!({})).unwrap();
    assert_eq!(
        issue,
        IssueSiteCreationInviteInput {
            intended_for_user_id: None,
            note: None,
            ttl_seconds: None,
            actor_user_id: 0,
            ip_address: "127.0.0.1".parse().unwrap(),
        },
    );

    let revoke: RevokeSiteCreationInviteInput =
        serde_json::from_value(json!({ "invite_id": 5 })).unwrap();
    assert_eq!(
        revoke,
        RevokeSiteCreationInviteInput {
            invite_id: 5,
            actor_user_id: 0,
            ip_address: "127.0.0.1".parse().unwrap(),
        },
    );
}
