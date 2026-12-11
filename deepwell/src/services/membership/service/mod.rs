/*
 * services/membership/service/mod.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

mod applications;
mod bans;
mod invites;
mod join;
mod members;
mod validation;

#[cfg(test)]
mod tests;

use crate::error::prelude::{Error, ErrorType, Result};
use crate::services::role::normalize_role_name_for_reservation;

pub const MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS: usize = 2_000;
pub const MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS: usize = 2_000;
pub const MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS: usize = 200;
pub const MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS: usize =
    MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS;
pub const MIN_MEMBERSHIP_MINIMUM_AGE: i16 = 1;
pub const MAX_MEMBERSHIP_MINIMUM_AGE: i16 = 120;
pub const MAX_MEMBERSHIP_APPLICATION_COOLDOWN_DAYS: i32 = 3_650;
pub const MAX_MEMBERSHIP_APPLICATION_INSTRUCTIONS_CHARS: usize = 4_000;
pub const DEFAULT_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE: &str = "Your application was automatically declined because it did not include the required site passcode.";

pub fn normalize_promotion_role_name(role_name: &str) -> Result<String> {
    let normalized = normalize_role_name_for_reservation(role_name);
    if normalized.is_empty() {
        bail!(Error::new(
            "role name for member promotion cannot be empty",
            ErrorType::BadRequest,
        ));
    }
    Ok(normalized)
}

#[derive(Debug)]
pub struct MembershipService;

impl MembershipService {
    fn denied() -> Error {
        Error::new(
            "membership action is unavailable",
            ErrorType::PermissionDenied,
        )
    }
}
