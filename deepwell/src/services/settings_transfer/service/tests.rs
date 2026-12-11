/*
 * services/settings_transfer/service/tests.rs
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

use super::SettingsTransferService;
use crate::services::settings_transfer::structs::{
    CATEGORY_BANS, CATEGORY_GENERAL, CATEGORY_ROLES, GeneralSettingsDocument,
    RoleSettingsDocument, SITE_SETTINGS_TRANSFER_FORMAT, SITE_SETTINGS_TRANSFER_VERSION,
    SUPPORTED_CATEGORIES, SiteSettingsDocument,
};

#[test]
fn resolve_categories_defaults_to_all_supported_categories() {
    let resolved = SettingsTransferService::resolve_categories(None).unwrap();
    let expected: Vec<String> = SUPPORTED_CATEGORIES
        .iter()
        .map(|category| (*category).to_string())
        .collect();
    assert_eq!(resolved, expected);
}

#[test]
fn resolve_categories_deduplicates_and_rejects_unknown_categories() {
    let resolved = SettingsTransferService::resolve_categories(Some(vec![
        String::from(CATEGORY_GENERAL),
        String::from(CATEGORY_ROLES),
        String::from(CATEGORY_GENERAL),
    ]))
    .unwrap();
    assert_eq!(resolved, vec![CATEGORY_GENERAL, CATEGORY_ROLES]);

    assert!(
        SettingsTransferService::resolve_categories(Some(vec![String::from("unknown")]))
            .is_err()
    );
    assert!(SettingsTransferService::resolve_categories(Some(Vec::new())).is_err());
}

#[test]
fn resolve_import_categories_filters_by_present_document_sections() {
    let doc = SiteSettingsDocument {
        general: Some(GeneralSettingsDocument::default()),
        bans: Some(Vec::new()),
        ..Default::default()
    };

    let resolved =
        SettingsTransferService::resolve_import_categories(None, &doc).unwrap();
    assert_eq!(resolved, vec![CATEGORY_GENERAL, CATEGORY_BANS]);

    let empty = SiteSettingsDocument::default();
    assert!(SettingsTransferService::resolve_import_categories(None, &empty).is_err());
}

#[test]
fn parse_and_serialize_document_round_trip_with_defaults() {
    let doc = SiteSettingsDocument {
        general: Some(GeneralSettingsDocument {
            name: String::from("Example Wiki"),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(doc.format, SITE_SETTINGS_TRANSFER_FORMAT);
    assert_eq!(doc.version, SITE_SETTINGS_TRANSFER_VERSION);

    let serialized = SettingsTransferService::serialize_document(&doc).unwrap();
    let parsed = SettingsTransferService::parse_document(&serialized).unwrap();
    assert_eq!(parsed, doc);
}

#[test]
fn topological_role_order_orders_parents_before_children_and_rejects_cycles() {
    let roles = vec![
        RoleSettingsDocument {
            name: String::from("Moderator"),
            parent_role: Some(String::from("Staff")),
            ..Default::default()
        },
        RoleSettingsDocument {
            name: String::from("Staff"),
            ..Default::default()
        },
    ];
    let order = SettingsTransferService::topological_role_order(&roles).unwrap();
    assert_eq!(
        order,
        vec![String::from("Staff"), String::from("Moderator")]
    );

    let cyclic = vec![
        RoleSettingsDocument {
            name: String::from("A"),
            parent_role: Some(String::from("B")),
            ..Default::default()
        },
        RoleSettingsDocument {
            name: String::from("B"),
            parent_role: Some(String::from("A")),
            ..Default::default()
        },
    ];
    assert!(SettingsTransferService::topological_role_order(&cyclic).is_err());
}
