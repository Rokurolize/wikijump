/*
 * services/filter/mod.rs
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

mod badwords;
mod matcher;
mod service;
mod structs;

pub use self::badwords::{
    BadwordEntry, BadwordsConfig, BadwordsService, BadwordsSyncSummary,
    parse_badwords_toml,
};
pub(crate) use self::matcher::normalize_substring_text;
pub use self::matcher::{FilterFlag, FilterMatcher, FilterSummary};
pub use self::service::{
    FILTER_REGEX_COMPILED_SIZE_LIMIT, FILTER_REGEX_MAX_BYTES, FilterService,
};
pub use self::structs::{CreateFilter, FilterClass, FilterType, UpdateFilter};
