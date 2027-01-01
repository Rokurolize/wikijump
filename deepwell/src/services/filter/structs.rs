/*
 * services/filter/struct.rs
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

use crate::models::filter;
use crate::types::{FilterMatchKind, FilterSeverity};
use sea_orm::{ColumnTrait, Condition};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum FilterClass {
    Platform,

    Site(i64),

    PlatformAndSite(i64),
}

impl FilterClass {
    #[inline]
    pub fn name(self) -> &'static str {
        match self {
            FilterClass::Platform => "platform",
            FilterClass::Site(_) => "site",
            FilterClass::PlatformAndSite(_) => "platform and site",
        }
    }

    pub fn to_condition(self) -> Condition {
        let mut condition = Condition::any();

        if matches!(
            self,
            FilterClass::Platform | FilterClass::PlatformAndSite(_),
        ) {
            condition = condition.add(filter::Column::SiteId.is_null());
        }

        if let FilterClass::Site(site_id) | FilterClass::PlatformAndSite(site_id) = self {
            condition = condition.add(filter::Column::SiteId.eq(site_id));
        }

        condition
    }
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum FilterType {
    User,

    Email,

    Page,

    File,

    Forum,

    Message,
}

impl FilterType {
    #[inline]
    pub fn into_column(self) -> filter::Column {
        self.into()
    }
}

impl From<FilterType> for filter::Column {
    #[inline]
    fn from(filter_type: FilterType) -> filter::Column {
        match filter_type {
            FilterType::User => filter::Column::AffectsUser,
            FilterType::Email => filter::Column::AffectsEmail,
            FilterType::Page => filter::Column::AffectsPage,
            FilterType::File => filter::Column::AffectsFile,
            FilterType::Forum => filter::Column::AffectsForum,
            FilterType::Message => filter::Column::AffectsMessage,
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreateFilter {
    pub affects_user: bool,
    pub affects_email: bool,
    pub affects_page: bool,
    pub affects_file: bool,
    pub affects_forum: bool,
    #[serde(default)]
    pub affects_message: bool,
    #[serde(default)]
    pub match_kind: FilterMatchKind,
    #[serde(default)]
    pub severity: FilterSeverity,
    #[serde(default)]
    pub public_reason: Option<String>,
    pub case_sensitive: bool,
    pub regex: String,
    pub description: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UpdateFilter {
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub affects_user: crate::types::Maybe<bool>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub affects_email: crate::types::Maybe<bool>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub affects_page: crate::types::Maybe<bool>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub affects_file: crate::types::Maybe<bool>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub affects_forum: crate::types::Maybe<bool>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub affects_message: crate::types::Maybe<bool>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub match_kind: crate::types::Maybe<FilterMatchKind>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub severity: crate::types::Maybe<FilterSeverity>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub public_reason: crate::types::Maybe<Option<String>>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub case_sensitive: crate::types::Maybe<bool>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub regex: crate::types::Maybe<String>,
    #[serde(default, skip_serializing_if = "Maybe::is_unset")]
    pub description: crate::types::Maybe<String>,
}

#[cfg(test)]
mod tests;
