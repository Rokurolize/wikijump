/*
 * services/tag/mod.rs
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

mod service;
mod structs;
pub mod validation;

pub use self::service::TagService;
pub use self::structs::{
    AddTagRelation, CreateSiteTag, DeleteSiteTag, RemoveTagRelation, Rfc3339Timestamp,
    TagApplicationCheckInput, TagApplicationCheckResult, TagDefinition,
    TagGraphConsistencyError, TagRelation, TagRelationRule, TagRelationType,
    TagRuleSnapshot, TagViolation, TagWarning, UpdateSiteTag,
};
