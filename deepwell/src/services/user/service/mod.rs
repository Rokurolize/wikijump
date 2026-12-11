/*
 * services/user/service/mod.rs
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

mod auth;
mod creation;
mod lookup;
mod moderation;
mod profile;
mod rename;
mod validation;

#[cfg(test)]
mod name_change_tests;

pub(crate) use self::validation::nfkc_email_eq;

pub const DISABLED_PASSWORD_HASH: &str = "!";

const VERIFIED_EMAIL_UNIQUE_INDEX: &str = "user_verified_email_active_unique_idx";
const SLUG_UNIQUE_INDEX: &str = "user_slug_active_unique_idx";

#[derive(Debug)]
pub struct UserService;
