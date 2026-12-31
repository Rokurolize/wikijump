/*
 * services/page_lock/service/bypass_tests.rs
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

use super::lifecycle_tests::{FUTURE, lock, release, unlocked, whitelisted};
use super::*;
use crate::models::relation;
use crate::services::context::test_database::TestDatabase;
use crate::services::context::test_state::{sample_page, sample_site};
use crate::services::relation::{PageAttributionKind, PageAttributionMetadata};
use crate::types::{RelationObjectType, RelationType};
use serde_json::json;
use time::OffsetDateTime;
use time::macros::date;

const EDITOR: i64 = 6;

fn locked_by(lock: PageLockModel) -> TestDatabase {
    unlocked()
        .rows("FROM \"page_lock\"", [lock])
        .rows("FROM \"site\"", [sample_site()])
}

fn locked_for(lock_type: PageLockType) -> TestDatabase {
    locked_by(PageLockModel {
        lock_type,
        allowed_role_ids: vec![2, 3],
        ..lock()
    })
}

fn relation(
    relation_type: RelationType,
    dest_type: RelationObjectType,
    from_id: i64,
) -> relation::Model {
    relation::Model {
        relation_id: 40,
        relation_type,
        dest_type,
        dest_id: 10,
        from_type: RelationObjectType::User,
        from_id,
        metadata: serde_json::to_value(PageAttributionMetadata {
            attribution_type: PageAttributionKind::Author,
            attribution_date: date!(2026 - 01 - 02),
        })
        .unwrap(),
        created_by: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        overwritten_by: None,
        overwritten_at: None,
        deleted_by: None,
        deleted_at: None,
    }
}

fn member(scenario: TestDatabase) -> TestDatabase {
    scenario.rows(
        ["FROM \"relation\"", "'member'"],
        [relation(
            RelationType::SiteMember,
            RelationObjectType::Site,
            EDITOR,
        )],
    )
}

fn written_by(author: i64, scenario: TestDatabase) -> TestDatabase {
    scenario.rows(
        ["FROM \"relation\"", "'page-attribution'"],
        [relation(
            RelationType::PageAttribution,
            RelationObjectType::Page,
            author,
        )],
    )
}

fn with_allowed_role(scenario: TestDatabase) -> TestDatabase {
    scenario.rows(
        ["FROM \"user_role\"", "\"role_id\" IN (2, 3)"],
        [user_role::Model {
            user_id: EDITOR,
            role_id: 3,
            site_id: 1,
            assigned_at: OffsetDateTime::UNIX_EPOCH,
            assigned_by: 1,
            expires_at: None,
            deleted_at: None,
        }],
    )
}

#[tokio::test]
async fn each_lock_type_lets_in_only_the_editors_it_names() {
    use PageLockType::{
        AuthorOrPermissionOnly, AuthorOrRoleOrPermissionOnly, PermissionOnly,
        RoleOrPermissionOnly, Wikidot,
    };
    let page_bypass = [(Resource::Page, Action::BypassLock)];
    let lock_bypass = [(Resource::PageLock, Action::BypassLock)];
    let edit_only = [(Resource::Page, Action::Edit)];

    let cases = [
        ("no permission", locked_for(PermissionOnly), false),
        (
            "unrelated permission",
            locked_for(PermissionOnly).grants(edit_only),
            false,
        ),
        (
            "page permission",
            locked_for(PermissionOnly).grants(page_bypass),
            true,
        ),
        (
            "lock permission",
            locked_for(Wikidot).grants(lock_bypass),
            true,
        ),
        (
            "author of a permission lock",
            written_by(EDITOR, member(locked_for(PermissionOnly))),
            false,
        ),
        (
            "author who left the site",
            written_by(EDITOR, locked_for(AuthorOrPermissionOnly)),
            false,
        ),
        (
            "member who is not the author",
            written_by(9, member(locked_for(AuthorOrPermissionOnly))),
            false,
        ),
        (
            "author",
            written_by(EDITOR, member(locked_for(AuthorOrPermissionOnly))),
            true,
        ),
        (
            "allowed role on an author lock",
            with_allowed_role(member(locked_for(AuthorOrPermissionOnly))),
            false,
        ),
        ("other role", locked_for(RoleOrPermissionOnly), false),
        (
            "allowed role",
            with_allowed_role(locked_for(RoleOrPermissionOnly)),
            true,
        ),
        (
            "author of an author or role lock",
            written_by(EDITOR, member(locked_for(AuthorOrRoleOrPermissionOnly))),
            true,
        ),
        (
            "allowed role on an author or role lock",
            with_allowed_role(locked_for(AuthorOrRoleOrPermissionOnly)),
            true,
        ),
        (
            "neither author nor allowed role",
            member(locked_for(AuthorOrRoleOrPermissionOnly)),
            false,
        ),
        (
            "whitelisted",
            locked_for(PermissionOnly)
                .rows("FROM \"page_lock_whitelist\"", [whitelisted(EDITOR)]),
            true,
        ),
        (
            "someone else whitelisted",
            locked_for(PermissionOnly)
                .rows("FROM \"page_lock_whitelist\"", [whitelisted(9)]),
            false,
        ),
        (
            "released",
            locked_for(PermissionOnly)
                .rows("FROM \"page_lock_release\"", [release(31, FUTURE)]),
            true,
        ),
    ];
    for (case, scenario, allowed) in cases {
        let runtime = scenario.start().await;
        let page = sample_page();
        let can_edit = PageLockService::can_user_edit_page(&runtime.ctx(), &page, EDITOR)
            .await
            .unwrap();
        assert_eq!(can_edit, allowed, "{case}");

        let status = PageLockService::get_status(&runtime.ctx(), &page, EDITOR)
            .await
            .unwrap();
        assert!(status.bypass.lock_present, "{case}");
        assert_eq!(status.bypass.can_edit, allowed, "{case}");

        let write = PageLockService::require_write_allowed(&runtime.ctx(), 1, 10, EDITOR)
            .await
            .map_err(|error| error.error_type.clone());
        let expected = if allowed {
            Ok(())
        } else {
            Err(ErrorType::PermissionDenied)
        };
        assert_eq!(write, expected, "{case}");
    }
}

#[tokio::test]
async fn a_role_lock_without_roles_asks_for_no_user_roles() {
    let runtime = locked_by(PageLockModel {
        lock_type: PageLockType::RoleOrPermissionOnly,
        ..lock()
    })
    .start()
    .await;
    let bypass =
        PageLockService::can_user_bypass_lock(&runtime.ctx(), 1, 10, Some(5), EDITOR)
            .await
            .unwrap();
    assert!(bypass.lock_present);
    assert!(!bypass.can_edit);
    assert_eq!(runtime.count("FROM \"user_role\""), 0);
}

#[tokio::test]
async fn a_lock_check_never_hides_a_database_failure() {
    let locked = locked_for(PageLockType::AuthorOrRoleOrPermissionOnly);
    let runtime = written_by(9, member(locked))
        .grants([(Resource::PageLock, Action::BypassLock)])
        .start()
        .await;
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::require_write_allowed(ctx, 1, 10, EDITOR).await
        })
        .await;
    assert!(failed >= 15, "{failed}");
    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageLockService::get_status(ctx, &sample_page(), EDITOR).await
        })
        .await;
    assert!(failed >= 14, "{failed}");
}

#[tokio::test]
async fn the_system_user_edits_locked_pages_without_a_lookup() {
    let runtime = locked_for(PageLockType::PermissionOnly).start().await;
    let ctx = runtime.ctx();
    let page = sample_page();
    assert!(
        PageLockService::can_user_edit_page(&ctx, &page, SYSTEM_USER_ID)
            .await
            .unwrap()
    );
    PageLockService::require_write_allowed_for_page(&ctx, &page, SYSTEM_USER_ID)
        .await
        .unwrap();
    assert_eq!(runtime.count("SELECT"), 0);

    let status = PageLockService::get_status(&ctx, &page, SYSTEM_USER_ID)
        .await
        .unwrap();
    assert!(status.bypass.lock_present);
    assert!(status.bypass.can_edit);
}

#[tokio::test]
async fn the_lock_status_shows_the_lock_or_that_there_is_none() {
    let expiring = PageLockModel {
        expires_at: Some(FUTURE),
        ..lock()
    };
    for (scenario, expected) in [
        (
            locked_by(expiring),
            json!({
                "lock_present": true,
                "can_edit": false,
                "lock_type": "permission-only",
                "reason": "edit war",
                "expires_at": "2100-01-01T00:00:00Z",
            }),
        ),
        (
            unlocked(),
            json!({
                "lock_present": false,
                "can_edit": true,
                "lock_type": null,
                "reason": "",
                "expires_at": null,
            }),
        ),
    ] {
        let runtime = scenario.start().await;
        let status = PageLockService::get_status(&runtime.ctx(), &sample_page(), EDITOR)
            .await
            .unwrap();
        assert_eq!(serde_json::to_value(status).unwrap(), expected);
    }
}
