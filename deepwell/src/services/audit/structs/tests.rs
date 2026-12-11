/*
 * services/audit/structs/tests.rs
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

use super::test_helpers::{assert_event_type, extract};
use super::*;
use crate::license::License;
use crate::types::{AccessPolicy, Action, Maybe, Resource};
use time::OffsetDateTime;

#[test]
fn extracts_user_and_site_events() {
    let raw = extract(AuditEvent::UserCreate { user_id: 10 });
    assert_event_type(&raw, "user.create");
    assert_eq!(raw.user_id, Some(10));

    let previous_fields = UserFields {
        name: Maybe::Set("Old User"),
        slug: Maybe::Set(Cow::Borrowed("old-user")),
        ..Default::default()
    };
    let changed_fields = UserFields {
        email: Maybe::Set("new@example.com"),
        password: Maybe::Set(true),
        ..Default::default()
    };
    let raw = extract(AuditEvent::UserUpdate {
        user_id: 11,
        previous_fields,
        changed_fields,
    });
    assert_event_type(&raw, "user.update");
    assert_eq!(raw.user_id, Some(11));
    let previous: serde_json::Value =
        serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
    let changed: serde_json::Value =
        serde_json::from_str(raw.extra_string_2.as_deref().unwrap()).unwrap();
    assert_eq!(previous["name"], "Old User");
    assert_eq!(previous["slug"], "old-user");
    assert_eq!(changed["email"], "new@example.com");
    assert_eq!(changed["password"], true);

    let raw = extract(AuditEvent::UserDelete {
        user_id: 12,
        deleting_user_id: 13,
    });
    assert_event_type(&raw, "user.delete");
    assert_eq!(raw.user_id, Some(13));
    assert_eq!(raw.extra_id_1, Some(12));

    for (operation, expected) in [
        (UpdateMfaOperation::Setup, "setup"),
        (
            UpdateMfaOperation::ResetRecoveryCodes,
            "reset_recovery_codes",
        ),
        (UpdateMfaOperation::Disable, "disable"),
    ] {
        let raw = extract(AuditEvent::UserUpdateMfa {
            user_id: 12,
            operation,
        });
        assert_event_type(&raw, "user.update_mfa");
        assert_eq!(raw.extra_string_1.as_deref(), Some(expected));
    }

    let raw = extract(AuditEvent::SiteCreate {
        site_id: 20,
        user_id: Some(21),
    });
    assert_event_type(&raw, "site.create");
    assert_eq!(raw.site_id, Some(20));
    assert_eq!(raw.user_id, Some(21));

    let raw = extract(AuditEvent::SiteCreate {
        site_id: 22,
        user_id: None,
    });
    assert_event_type(&raw, "site.create");
    assert_eq!(raw.site_id, Some(22));
    assert_eq!(raw.user_id, None);

    let raw = extract(AuditEvent::SiteDelete {
        site_id: 23,
        deleting_user_id: 24,
    });
    assert_event_type(&raw, "site.delete");
    assert_eq!(raw.site_id, Some(23));
    assert_eq!(raw.user_id, Some(24));

    let previous_fields = SiteFields {
        name: Maybe::Set("Old Site"),
        license: Maybe::Set(License::CcBySa40),
        access_policy: Maybe::Set(AccessPolicy::Open),
        ..Default::default()
    };
    let changed_fields = SiteFields {
        slug: Maybe::Set("new-site"),
        layout: Maybe::Set(Some(Layout::Wikidot)),
        access_policy: Maybe::Set(AccessPolicy::Closed),
        ..Default::default()
    };
    let raw = extract(AuditEvent::SiteUpdate {
        site_id: 21,
        user_id: 22,
        previous_fields,
        changed_fields,
    });
    assert_event_type(&raw, "site.update");
    assert_eq!(raw.site_id, Some(21));
    assert_eq!(raw.user_id, Some(22));
    let previous: serde_json::Value =
        serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
    let changed: serde_json::Value =
        serde_json::from_str(raw.extra_string_2.as_deref().unwrap()).unwrap();
    assert_eq!(previous["name"], "Old Site");
    assert_eq!(changed["slug"], "new-site");
    assert_eq!(changed["layout"], "wikidot");
    assert_eq!(changed["access_policy"], "closed");

    let raw = extract(AuditEvent::PageCategoryUpdate {
        site_id: 21,
        category_id: 23,
        user_id: 22,
        previous_fields: PageCategoryFields {
            top_bar_page: Maybe::Set(Some("nav:top")),
            ..Default::default()
        },
        changed_fields: PageCategoryFields {
            top_bar_page: Maybe::Set(Some("nav:alternate")),
            side_bar_page: Maybe::Set(None),
            template_page_id: Maybe::Set(Some(24)),
            license: Maybe::Set(Some("cc-by-3.0")),
            license_other: Maybe::Set(None),
            ..Default::default()
        },
    });
    assert_event_type(&raw, "page_category.update");
    assert_eq!(raw.site_id, Some(21));
    assert_eq!(raw.user_id, Some(22));
    assert_eq!(raw.extra_id_1, Some(23));
    let previous: serde_json::Value =
        serde_json::from_str(raw.extra_string_1.as_deref().unwrap()).unwrap();
    let changed: serde_json::Value =
        serde_json::from_str(raw.extra_string_2.as_deref().unwrap()).unwrap();
    assert_eq!(previous["top_bar_page"], "nav:top");
    assert_eq!(changed["top_bar_page"], "nav:alternate");
    assert!(changed["side_bar_page"].is_null());
    assert_eq!(changed["template_page_id"], 24);
    assert_eq!(changed["license"], "cc-by-3.0");
}

#[test]
fn extracts_role_permission_and_lock_events() {
    let raw = extract(AuditEvent::RoleCreate {
        site_id: 40,
        role_id: 41,
        creating_user_id: 42,
    });
    assert_event_type(&raw, "role.create");
    assert_eq!(raw.site_id, Some(40));
    assert_eq!(raw.extra_id_1, Some(41));
    assert_eq!(raw.user_id, Some(42));

    let raw = extract(AuditEvent::RoleUpdate {
        role_id: 43,
        name: Some("Moderators"),
        description: Some("Can edit pages"),
        updating_user_id: 44,
    });
    assert_event_type(&raw, "role.update");
    assert_eq!(raw.extra_id_1, Some(43));
    assert_eq!(raw.extra_string_1.as_deref(), Some("Moderators"));
    assert_eq!(raw.extra_string_2.as_deref(), Some("Can edit pages"));

    let raw = extract(AuditEvent::RoleDelete {
        role_id: 45,
        deleting_user_id: 46,
    });
    assert_event_type(&raw, "role.delete");
    assert_eq!(raw.extra_id_1, Some(45));
    assert_eq!(raw.user_id, Some(46));

    let raw = extract(AuditEvent::RoleReparent {
        role_id: 47,
        new_parent_id: Some(48),
        reparenting_user_id: 49,
    });
    assert_event_type(&raw, "role.reparent");
    assert_eq!(raw.extra_id_1, Some(47));
    assert_eq!(raw.extra_id_2, Some(48));

    let raw = extract(AuditEvent::GrantUserRole {
        user_id: 50,
        role_id: 51,
        assigning_user_id: 52,
        expires_at: Some(OffsetDateTime::UNIX_EPOCH),
    });
    assert_event_type(&raw, "user_role.grant");
    assert_eq!(raw.user_id, Some(52));
    assert_eq!(raw.extra_id_1, Some(50));
    assert_eq!(raw.extra_id_2, Some(51));
    assert_eq!(
        raw.extra_string_1.as_deref(),
        Some("1970-01-01 0:00:00.0 +00:00:00"),
    );

    let raw = extract(AuditEvent::RevokeUserRole {
        user_id: 53,
        role_id: 54,
        revoking_user_id: 55,
    });
    assert_event_type(&raw, "user_role.revoke");
    assert_eq!(raw.user_id, Some(55));
    assert_eq!(raw.extra_id_1, Some(53));
    assert_eq!(raw.extra_id_2, Some(54));

    let old_permissions = vec![Permission::new(Resource::Page, Action::View).unwrap()];
    let new_permissions = vec![Permission::new(Resource::Page, Action::Edit).unwrap()];
    let raw = extract(AuditEvent::UpdatePermissions {
        role_id: 56,
        updating_user_id: 57,
        old_permissions,
        new_permissions,
    });
    assert_event_type(&raw, "role.update_permissions");
    assert_eq!(raw.extra_id_1, Some(56));
    assert!(raw.extra_string_1.as_deref().unwrap().contains("view"));
    assert!(raw.extra_string_2.as_deref().unwrap().contains("edit"));

    let raw = extract(AuditEvent::PageLockCreate {
        user_id: 58,
        site_id: 59,
        page_id: 60,
        page_lock_id: 61,
        lock_type: PageLockType::PermissionOnly,
    });
    assert_event_type(&raw, "page_lock.create");
    assert_eq!(raw.site_id, Some(59));
    assert_eq!(raw.extra_id_1, Some(61));
    assert_eq!(raw.extra_string_1.as_deref(), Some("permission-only"));

    let raw = extract(AuditEvent::PageLockRemove {
        user_id: 62,
        site_id: 59,
        page_id: 63,
        page_lock_id: 64,
        lock_type: PageLockType::Wikidot,
    });
    assert_event_type(&raw, "page_lock.remove");
    assert_eq!(raw.site_id, Some(59));
    assert_eq!(raw.page_id, Some(63));
    assert_eq!(raw.extra_id_1, Some(64));
    assert_eq!(raw.extra_string_1.as_deref(), Some("wikidot"));

    let raw = extract(AuditEvent::PageLockWhitelistUpdate {
        user_id: 65,
        site_id: 59,
        page_id: 66,
        page_lock_id: 67,
        added: vec![68],
        removed: vec![69],
    });
    assert_event_type(&raw, "page_lock.whitelist_update");
    assert_eq!(raw.page_id, Some(66));
    assert_eq!(raw.extra_id_1, Some(67));
    assert_eq!(raw.extra_string_1.as_deref(), Some("[68]"));
    assert_eq!(raw.extra_string_2.as_deref(), Some("[69]"));
}

#[test]
fn safety_auth_sweep_audit_events_extract_expected_fields() {
    let raw = extract(AuditEvent::UserAnonymize {
        user_id: 42,
        actor_user_id: -1,
        account_deleted: true,
        reason: "gdpr request",
    });
    assert_event_type(&raw, "user.anonymize");
    assert_eq!(raw.user_id, Some(-1));
    assert_eq!(raw.extra_id_1, Some(42));
    assert_eq!(raw.extra_string_1.as_deref(), Some("gdpr request"));
    assert_eq!(raw.extra_string_2.as_deref(), Some("deleted"));

    let raw = extract(AuditEvent::PagesAnonymize {
        site_id: 7,
        actor_user_id: 3,
        target_user_id: Some(42),
        page_count: 5,
        reason: "author request",
    });
    assert_event_type(&raw, "page.anonymize_batch");
    assert_eq!(raw.site_id, Some(7));
    assert_eq!(raw.extra_id_1, Some(42));
    assert_eq!(raw.extra_number, Some(5));

    let raw = extract(AuditEvent::UserConvertMemorial {
        user_id: 42,
        actor_user_id: -1,
    });
    assert_event_type(&raw, "user.convert_memorial");
    assert_eq!(raw.extra_id_1, Some(42));

    let raw = extract(AuditEvent::SiteBanSyncSet {
        target_site_id: 2,
        source_site_id: 1,
        actor_user_id: 3,
    });
    assert_event_type(&raw, "site_ban_sync.set");
    assert_eq!(raw.site_id, Some(2));
    assert_eq!(raw.extra_id_1, Some(1));

    let raw = extract(AuditEvent::SiteBanSyncRemove {
        target_site_id: 2,
        source_site_id: 1,
        actor_user_id: 3,
        keep_mirrored_bans: false,
    });
    assert_event_type(&raw, "site_ban_sync.remove");
    assert_eq!(raw.extra_string_1.as_deref(), Some("remove"));

    let raw = extract(AuditEvent::SiteStaffSyncSet {
        target_site_id: 2,
        source_site_id: 1,
        actor_user_id: 3,
    });
    assert_event_type(&raw, "site_staff_sync.set");
    assert_eq!(raw.site_id, Some(2));
    assert_eq!(raw.extra_id_1, Some(1));

    let raw = extract(AuditEvent::SiteStaffSyncRemove {
        target_site_id: 2,
        source_site_id: 1,
        actor_user_id: 3,
        keep_synced_roles: true,
    });
    assert_event_type(&raw, "site_staff_sync.remove");
    assert_eq!(raw.extra_string_1.as_deref(), Some("keep"));

    let raw = extract(AuditEvent::RegistrationSpikeFlag {
        user_id: 99,
        review_item_id: 100,
        recent_count: 35,
        baseline_average: 4.5,
        threshold: 13.5,
    });
    assert_event_type(&raw, "registration.spike_flag");
    assert_eq!(raw.user_id, Some(99));
    assert_eq!(raw.extra_id_1, Some(100));
    assert_eq!(raw.extra_id_2, Some(35));
}

#[test]
fn extracts_forum_post_lock_and_message_warrant_events() {
    let raw = extract(AuditEvent::ForumPostLockCreate {
        user_id: 90,
        site_id: 91,
        forum_post_id: 92,
        forum_post_lock_id: 93,
        lock_type: "staff_only".to_owned(),
    });
    assert_event_type(&raw, "forum_post_lock.create");
    assert_eq!(raw.extra_id_1, Some(92));
    assert_eq!(raw.extra_id_2, Some(93));
    assert_eq!(raw.extra_string_1.as_deref(), Some("staff_only"));

    let raw = extract(AuditEvent::ForumPostLockRemove {
        user_id: 90,
        site_id: 91,
        forum_post_id: 92,
        forum_post_lock_id: 93,
        lock_type: "moderator_only".to_owned(),
    });
    assert_event_type(&raw, "forum_post_lock.remove");
    assert_eq!(raw.extra_string_1.as_deref(), Some("moderator_only"));

    let raw = extract(AuditEvent::MessageWarrantCreate {
        user_id: 1,
        message_warrant_id: 10,
        disciplinary_item_id: Some(44),
        disciplinary_reference: "CASE-44",
    });
    assert_event_type(&raw, "message_warrant.create");
    assert_eq!(raw.extra_id_1, Some(10));
    assert_eq!(raw.extra_id_2, Some(44));
    assert_eq!(raw.extra_string_1.as_deref(), Some("CASE-44"));

    let raw = extract(AuditEvent::MessageWarrantExecute {
        user_id: 1,
        message_warrant_id: 10,
        matched_message_count: 3,
    });
    assert_event_type(&raw, "message_warrant.execute");
    assert_eq!(raw.extra_id_1, Some(10));
    assert_eq!(raw.extra_number, Some(3));

    let raw = extract(AuditEvent::MessageWarrantRevoke {
        user_id: 1,
        message_warrant_id: 10,
    });
    assert_event_type(&raw, "message_warrant.revoke");
    assert_eq!(raw.extra_id_1, Some(10));
}
