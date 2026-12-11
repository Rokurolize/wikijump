/*
 * services/user/service/name_change_tests.rs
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

use super::validation::*;
use super::*;
use crate::error::ErrorType;
use std::time::Duration as StdDuration;
use time::macros::datetime;

#[test]
fn allows_rename_immediately_when_tokens_remain() {
    let now_ts = datetime!(2026-12-10 12:00:00 UTC);
    let allowance = evaluate_name_change_allowance(
        1,
        Some(now_ts),
        now_ts,
        Some(StdDuration::from_secs(60 * 86_400)),
        now_ts,
    );
    assert_eq!(allowance, NameChangeAllowance::AllowedByToken);
}

#[test]
fn normalize_pronouns_trims_clears_blank_and_enforces_length() {
    assert_eq!(normalize_pronouns(None).unwrap(), None);
    assert_eq!(normalize_pronouns(Some("   ".to_owned())).unwrap(), None);
    assert_eq!(
        normalize_pronouns(Some("  they/them  ".to_owned())).unwrap(),
        Some("they/them".to_owned()),
    );
    assert_eq!(
        normalize_pronouns(Some("a".repeat(MAX_PRONOUNS_LENGTH))).unwrap(),
        Some("a".repeat(MAX_PRONOUNS_LENGTH)),
    );
    assert_eq!(
        normalize_pronouns(Some("a".repeat(MAX_PRONOUNS_LENGTH + 1)))
            .unwrap_err()
            .error_type,
        ErrorType::BadRequest,
    );
}

#[test]
fn allows_unlimited_renames_after_cooldown_when_tokens_are_zero() {
    let last_rename = datetime!(2026-10-01 00:00:00 UTC);
    let cooldown = StdDuration::from_secs(60 * 86_400);
    let after_cooldown = datetime!(2026-12-10 00:00:00 UTC);

    let allowance = evaluate_name_change_allowance(
        0,
        Some(last_rename),
        last_rename,
        Some(cooldown),
        after_cooldown,
    );
    assert_eq!(allowance, NameChangeAllowance::AllowedByCooldown);
}

#[test]
fn rejects_rename_while_cooldown_is_active_when_tokens_are_zero() {
    let last_rename = datetime!(2026-12-01 00:00:00 UTC);
    let cooldown = StdDuration::from_secs(60 * 86_400);
    let during_cooldown = datetime!(2026-12-10 00:00:00 UTC);

    let allowance = evaluate_name_change_allowance(
        0,
        Some(last_rename),
        last_rename,
        Some(cooldown),
        during_cooldown,
    );
    assert_eq!(
        allowance,
        NameChangeAllowance::OnCooldown {
            next_available_at: last_rename + cooldown,
        }
    );
}

#[test]
fn exhausts_when_no_tokens_and_no_cooldown_configured() {
    let ts = datetime!(2026-12-10 00:00:00 UTC);
    let allowance = evaluate_name_change_allowance(0, Some(ts), ts, None, ts);
    assert_eq!(allowance, NameChangeAllowance::Exhausted);
}

#[test]
fn platform_admin_password_reset_requires_platform_admin_actor() {
    assert!(
        UserService::require_platform_admin_actor(crate::constants::ADMIN_USER_ID)
            .is_ok()
    );
    let err = UserService::require_platform_admin_actor(42)
        .expect_err("non-platform admin must be rejected");
    assert_eq!(err.error_type, ErrorType::PermissionDenied);
}

#[test]
fn platform_ban_reason_normalizes_and_enforces_length() {
    assert_eq!(normalize_platform_ban_reason(None).unwrap(), None);
    assert_eq!(normalize_platform_ban_reason(Some("   ")).unwrap(), None);
    assert_eq!(
        normalize_platform_ban_reason(Some("  Spam abuse  ")).unwrap(),
        Some(String::from("Spam abuse"))
    );
    let too_long = "a".repeat(MAX_PLATFORM_BAN_REASON_LEN + 1);
    assert!(normalize_platform_ban_reason(Some(&too_long)).is_err());
}

#[test]
fn platform_ban_protects_system_accounts_and_labels_status_distinct_from_deleted() {
    use crate::constants::{
        ADMIN_USER_ID, ANONYMOUS_USER_ID, SAMPLE_USER_ID, SYSTEM_USER_ID,
    };
    use crate::services::user::user_account_status_label;

    assert!(is_protected_from_platform_ban(ADMIN_USER_ID));
    assert!(is_protected_from_platform_ban(SYSTEM_USER_ID));
    assert!(is_protected_from_platform_ban(ANONYMOUS_USER_ID));
    assert!(is_protected_from_platform_ban(SAMPLE_USER_ID));
    assert!(!is_protected_from_platform_ban(42));

    let ts = datetime!(2026-12-10 12:00:00 UTC);
    assert_eq!(user_account_status_label(None, None), "active");
    assert_eq!(user_account_status_label(Some(ts), None), "deleted");
    assert_eq!(user_account_status_label(None, Some(ts)), "banned");
    assert_eq!(user_account_status_label(Some(ts), Some(ts)), "banned");
}
