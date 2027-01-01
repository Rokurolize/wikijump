/*
 * services/filter/structs/tests.rs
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
use sea_orm::IdenStatic;

#[test]
fn every_filter_class_has_its_own_name() {
    for (class, name) in [
        (FilterClass::Platform, "platform"),
        (FilterClass::Site(1), "site"),
        (FilterClass::PlatformAndSite(1), "platform and site"),
    ] {
        assert_eq!(class.name(), name);
    }
}

#[test]
fn every_filter_type_selects_its_own_column() {
    for (filter_type, column) in [
        (FilterType::User, "affects_user"),
        (FilterType::Email, "affects_email"),
        (FilterType::Page, "affects_page"),
        (FilterType::File, "affects_file"),
        (FilterType::Forum, "affects_forum"),
        (FilterType::Message, "affects_message"),
    ] {
        assert_eq!(filter_type.into_column().as_str(), column);
    }
}
