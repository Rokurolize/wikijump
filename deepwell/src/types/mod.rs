/*
 * types/mod.rs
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

mod bot_access;
mod bytes;
mod file_license;

pub use self::bot_access::{
    BotAccessMode, BotAccessPolicy, MAX_BOT_ACCESS_PATTERN_LEN, MAX_BOT_ACCESS_PATTERNS,
};
pub use self::bytes::Bytes;
pub use self::file_license::{
    FileLicense, MAXIMUM_FILE_LICENSE_NOTE_LENGTH, normalize_file_license_note,
};
pub use deepwell_models::types::*;
