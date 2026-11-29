/*
 * services/role/validation.rs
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

use super::SystemRole;
use strum::IntoEnumIterator;
use unicode_normalization::UnicodeNormalization;

const RESERVED_OPERATIONAL_ROLE_NAMES: &[&str] = &["root", "admin", "moderator", "staff"];

// `staff` is reserved before the #2842 marker exists so a custom role cannot occupy that namespace first.
pub fn normalize_role_name_for_reservation(name: &str) -> String {
    let normalized = name.nfkc().collect::<String>().to_lowercase();
    let mut output = String::with_capacity(normalized.len());
    let mut pending_separator = false;

    for character in normalized.chars() {
        if character.is_whitespace() {
            pending_separator = !output.is_empty();
        } else {
            if pending_separator {
                output.push('-');
                pending_separator = false;
            }
            output.push(character);
        }
    }

    output
}

pub fn is_reserved_role_name(name: &str) -> bool {
    let normalized = normalize_role_name_for_reservation(name);

    SystemRole::iter().any(|role| {
        let role_name: &'static str = role.into();
        normalized == role_name
    }) || RESERVED_OPERATIONAL_ROLE_NAMES
        .iter()
        .any(|reserved| normalized == *reserved)
}

#[cfg(test)]
mod tests {
    use super::{is_reserved_role_name, normalize_role_name_for_reservation};

    #[test]
    fn reserved_role_name_normalization_is_deterministic() {
        assert_eq!(normalize_role_name_for_reservation("admin"), "admin");
        assert_eq!(normalize_role_name_for_reservation("  ADMIN\t"), "admin");
        assert_eq!(
            normalize_role_name_for_reservation("Page  Author"),
            "page-author",
        );
        assert_eq!(
            normalize_role_name_for_reservation("page\nauthor\n"),
            "page-author",
        );
        assert_eq!(
            normalize_role_name_for_reservation("ＰＡＧＥ　ＡＵＴＨＯＲ"),
            "page-author",
        );
        assert_eq!(
            normalize_role_name_for_reservation("site administrator"),
            "site-administrator",
        );
    }

    #[test]
    fn reserved_role_names_cover_system_operational_and_forward_names() {
        for name in [
            "root",
            "member",
            "guest",
            "registered",
            "anonymous",
            "everyone",
            "page-author",
            "banned",
            "admin",
            "moderator",
            "staff",
        ] {
            assert!(is_reserved_role_name(name), "{name} should be reserved");
        }

        assert!(is_reserved_role_name(" Moderator "));
        assert!(is_reserved_role_name("ａｄｍｉｎ"));
        assert!(is_reserved_role_name("PAGE AUTHOR"));
        assert!(!is_reserved_role_name("site administrator"));
        assert!(!is_reserved_role_name("pageauthor"));
        assert!(!is_reserved_role_name("page_author"));
        assert!(!is_reserved_role_name("page.author"));
        assert!(!is_reserved_role_name("p\u{430}ge-author"));
        assert!(!is_reserved_role_name("rooter"));
    }
}
