/*
 * services/audit/read/tests.rs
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
use crate::models::role::Model as RoleModel;
use crate::models::role_permission::Model as RolePermissionModel;
use crate::services::context::RequestContext;
use crate::services::context::test_state::sample_site;
use crate::services::user::test_support::Script;
use crate::types::{Action, Resource};
use sea_orm::prelude::IpNetwork;
use std::fmt::Debug;
use std::net::Ipv4Addr;
use time::{OffsetDateTime, UtcOffset};

const IP: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 10));
const SITE: AuditQueryScope = AuditQueryScope::Site { site_id: 1 };
const OTHER_SITE: AuditQueryScope = AuditQueryScope::Site { site_id: 2 };

fn acting_as(user_id: Option<i64>) -> Script {
    Script::default().request(RequestContext {
        user_id,
        ..Default::default()
    })
}

fn staff() -> Script {
    acting_as(Some(ADMIN_USER_ID))
}

fn user() -> Script {
    acting_as(Some(42))
}

/// Answers, in order: no site ban, the user's one role, no virtual roles, no membership, that role's grant, the site.
fn holding(script: Script, action: Action) -> Script {
    let role = RoleModel {
        role_id: 9,
        site_id: 1,
        name: str!("editor"),
        description: String::new(),
        from_wikidot: false,
        is_virtual: false,
        require_mfa: false,
        parent_role_id: None,
        revision: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
    };
    let grant = RolePermissionModel {
        permission_id: 1,
        role_id: 9,
        site_id: 1,
        resource_type: Resource::Site,
        resource_category_id: None,
        action,
    };
    script
        .no_rows()
        .rows([role])
        .no_rows()
        .no_rows()
        .rows([grant])
        .rows([sample_site()])
}

fn site_admin() -> Script {
    holding(user(), Action::Edit)
}

fn site_viewer() -> Script {
    holding(user(), Action::View)
}

fn event(event_type: &str) -> audit_log::Model {
    audit_log::Model {
        event_id: 5,
        event_type: str!(event_type),
        created_at: OffsetDateTime::UNIX_EPOCH,
        ip_address: IpNetwork::from(IP),
        user_id: Some(11),
        site_id: Some(1),
        page_id: Some(13),
        extra_id_1: Some(14),
        extra_id_2: Some(15),
        extra_string_1: Some(str!("one")),
        extra_string_2: Some(str!("two")),
        extra_number: Some(16),
    }
}

fn site_query() -> AuditLogQuery {
    AuditLogQuery {
        scope: SITE,
        event_type_prefix: Some(str!("page.")),
        ..Default::default()
    }
}

/// RFC 3339 has no seconds in the offset, so this query cannot be stored.
fn unstorable_query() -> AuditLogQuery {
    let offset = UtcOffset::from_hms(0, 0, 1).unwrap();
    AuditLogQuery {
        scope: AuditQueryScope::Platform,
        created_after: Some(OffsetDateTime::UNIX_EPOCH.to_offset(offset)),
        ..Default::default()
    }
}

fn limited(limit: u64) -> AuditLogQuery {
    AuditLogQuery {
        limit: Some(limit),
        ..site_query()
    }
}

fn monitor(query: JsonValue) -> audit_monitor::Model {
    audit_monitor::Model {
        monitor_id: 3,
        site_id: Some(1),
        name: str!("Page changes"),
        query,
        created_by: 42,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        deleted_at: None,
    }
}

fn site_monitor() -> audit_monitor::Model {
    monitor(serde_json::to_value(site_query()).unwrap())
}

fn found_monitor() -> Script {
    user().rows([site_monitor()])
}

fn outcome<T>(result: Result<T>) -> std::result::Result<T, ErrorType> {
    result.map_err(|error| error.error_type.clone())
}

async fn assert_refused<T: Debug>(
    script: &Script,
    expected: ErrorType,
    call: impl AsyncFnOnce(&ServiceContext<'_>) -> Result<T>,
) {
    let (output, sql) = script.run(call).await;
    assert_eq!(output.unwrap_err().error_type, expected);
    let touches_the_log = |sql: &String| {
        sql.starts_with("INSERT")
            || sql.starts_with("UPDATE")
            || sql.contains(r#"FROM "audit_log""#)
    };
    assert!(!sql.iter().any(touches_the_log), "{sql:#?}");
}

async fn assert_failures<T: Debug>(
    script: &Script,
    expected: impl IntoIterator<Item = ErrorType>,
    call: impl AsyncFn(&ServiceContext<'_>) -> Result<T>,
) {
    for (index, error_type) in expected.into_iter().enumerate() {
        let (output, _) = script.failing_at(index).run(&call).await;
        assert_eq!(output.unwrap_err().error_type, error_type, "{index}");
    }
}

fn permission_failures(count: usize) -> impl Iterator<Item = ErrorType> {
    std::iter::repeat_n(ErrorType::Permission, count)
}

#[test]
fn only_a_site_scope_names_a_site() {
    assert_eq!(AuditQueryScope::All.site_id(), None);
    assert_eq!(AuditQueryScope::Platform.site_id(), None);
    assert_eq!(OTHER_SITE.site_id(), Some(2));
}

#[test]
fn omitted_query_fields_default_to_inclusive_unfiltered_bounds() {
    let query: AuditLogQuery =
        serde_json::from_value(json!({"scope": "site", "site_id": 1})).unwrap();
    let expected = AuditLogQuery {
        scope: SITE,
        ..Default::default()
    };
    assert_eq!(query, expected);
    assert!(query.created_after_inclusive && query.created_before_inclusive);
}

#[test]
fn query_limits_and_event_type_filters_are_validated() {
    let typed = |event_type: &str| AuditLogQuery {
        event_type: Some(str!(event_type)),
        ..Default::default()
    };
    let prefixed = |prefix: &str| AuditLogQuery {
        event_type_prefix: Some(str!(prefix)),
        ..Default::default()
    };
    for (query, expected) in [
        (AuditLogQuery::default(), Ok(())),
        (limited(1), Ok(())),
        (limited(100), Ok(())),
        (typed("page.edit"), Ok(())),
        (prefixed("p"), Ok(())),
        (limited(0), Err(ErrorType::BadRequest)),
        (limited(101), Err(ErrorType::BadRequest)),
        (typed(""), Err(ErrorType::BadRequest)),
        (prefixed(""), Err(ErrorType::BadRequest)),
    ] {
        assert_eq!(outcome(query.validate()), expected, "{query:?}");
    }
}

#[tokio::test]
async fn only_staff_read_beyond_a_site_and_site_admins_need_its_edit_grant() {
    use AuditQueryScope::{All, Platform};
    const ANONYMOUS: ErrorType = ErrorType::NotAuthenticated;
    const DENIED: ErrorType = ErrorType::PermissionDenied;
    for (script, scope, expected) in [
        (acting_as(None), All, Err(ANONYMOUS)),
        (acting_as(None), SITE, Err(ANONYMOUS)),
        (user(), All, Err(DENIED)),
        (user(), Platform, Err(DENIED)),
        (site_viewer(), SITE, Err(DENIED)),
        (site_admin(), SITE, Ok(AuditReadAccess::SiteAdmin(1))),
        (staff(), All, Ok(AuditReadAccess::PlatformStaff)),
        (staff(), Platform, Ok(AuditReadAccess::PlatformStaff)),
        (staff(), OTHER_SITE, Ok(AuditReadAccess::PlatformStaff)),
    ] {
        let (access, _) = script
            .run(async |ctx| authorize_audit_scope(ctx, &scope, "read").await)
            .await;
        assert_eq!(outcome(access), expected, "{scope:?}");
    }
}

#[tokio::test]
async fn site_access_is_checked_for_the_acting_user_on_the_requested_site() {
    let (access, sql) = site_admin()
        .run(async |ctx| authorize_audit_scope(ctx, &OTHER_SITE, "read").await)
        .await;
    assert_eq!(access.unwrap(), AuditReadAccess::SiteAdmin(2));
    assert!(sql[1].contains(r#""user_role"."user_id" = 42"#));
    assert!(sql[1].contains(r#""role"."site_id" = 2"#));
    assert!(sql[5].contains(r#""site"."site_id" = 2"#));
}

#[test]
fn projected_events_expose_only_named_metadata() {
    let none: &[&str] = &[];
    let cases: &[(&[&str], JsonValue, &[&str])] = &[
        (
            &[
                "user.create",
                "user.activate-wikidot",
                "user.delete",
                "site.create",
                "site.delete",
                "site_member.join",
                "site_application.withdraw",
            ],
            json!({}),
            none,
        ),
        (
            &["page.create"],
            json!({"revision_id": 14, "category_id": 15}),
            none,
        ),
        (
            &[
                "page.edit",
                "page_revision.update_visibility",
                "page_revision.update_comments",
            ],
            json!({"revision_id": 14}),
            none,
        ),
        (
            &["page.move"],
            json!({"old_slug": "one", "new_slug": "two", "revision_id": 14}),
            none,
        ),
        (
            &["page.delete"],
            json!({"page_slug": "one", "revision_id": 14}),
            none,
        ),
        (
            &["page.undelete"],
            json!({"page_slug": "one", "revision_id": 14, "category_id": 15}),
            none,
        ),
        (
            &["page.rollback"],
            json!({"target_revision_number": 16, "revision_id": 14}),
            none,
        ),
        (&["page_layout.update"], json!({"layout": "one"}), none),
        (
            &["page_lock.create", "page_lock.remove"],
            json!({"lock_type": "one", "page_lock_id": 14}),
            none,
        ),
        (
            &["page_hold.create", "page_hold.lift"],
            json!({"page_hold_id": 14}),
            none,
        ),
        (
            &["file.create", "file.edit", "file.undelete"],
            json!({"file_id": 14, "revision_id": 15}),
            none,
        ),
        (
            &["file.rollback"],
            json!({"target_revision_number": 16, "file_id": 14, "revision_id": 15}),
            none,
        ),
        (
            &["role.create", "role.delete"],
            json!({"role_id": 14}),
            none,
        ),
        (
            &["role.update"],
            json!({"name": "one", "description": "two", "role_id": 14}),
            none,
        ),
        (
            &["role.reparent"],
            json!({"role_id": 14, "new_parent_role_id": 15}),
            none,
        ),
        (
            &["user_role.grant"],
            json!({"expires_at": "one", "role_id": 15}),
            none,
        ),
        (&["user_role.revoke"], json!({"role_id": 15}), none),
        (&["user.update_mfa"], json!({"operation": "one"}), none),
        (
            &["ban_search.lookup", "site_application.submit"],
            json!({"outcome": "one"}),
            none,
        ),
        (
            &["site_application.previously_banned"],
            json!({"outcome": "one", "prior_ban_count": 16}),
            none,
        ),
        (
            &["site_application.review"],
            json!({"decision": "one"}),
            none,
        ),
        (&["site_member.remove"], json!({"reason": "one"}), none),
        (
            &["site_ban.remove"],
            json!({"reason": "one", "relation_id": 15}),
            none,
        ),
        (
            &["forum_post.set_pinned_author"],
            json!({"forum_thread_id": 14, "forum_post_id": 15}),
            none,
        ),
        (
            &["moderation_review.resolve"],
            json!({"review_item_id": 14, "outcome": "one", "note": "two"}),
            none,
        ),
        (
            &["authorization_token.create"],
            json!({"object_type": "one", "description_redacted": true}),
            &["description"],
        ),
        (
            &["authorization_token.verify", "authorization_token.revoke"],
            json!({"object_type": "one", "token_id": 14}),
            none,
        ),
        (
            &["import.user"],
            json!({"user_slug": "one", "user_name": "two"}),
            none,
        ),
        (
            &["import.site"],
            json!({"site_slug": "one", "site_name": "two"}),
            none,
        ),
        (&["import.site_roster"], json!({"member_count": 16}), none),
        (&["import.page"], json!({"page_slug": "one"}), none),
        (
            &["import.file", "import.file-delete"],
            json!({"file_name": "one", "file_id": 14}),
            none,
        ),
        (
            &["registration-passcode.issue"],
            json!({"passcode_id": 14}),
            &["passcode-label"],
        ),
        (
            &["registration-passcode.revoke"],
            json!({"passcode_id": 14}),
            none,
        ),
        (
            &[
                "audit_monitor.create",
                "audit_monitor.update",
                "audit_monitor.delete",
            ],
            json!({"monitor_id": 14, "name": "one"}),
            none,
        ),
        (
            &["user.gdpr_erasure", "slug_rule.create", "future.unknown"],
            JsonValue::Null,
            &["metadata"],
        ),
    ];
    for (event_types, metadata, redacted) in cases {
        for event_type in *event_types {
            let view = project_audit_event(&event(event_type), true);
            assert_eq!(view.metadata, *metadata, "{event_type}");
            assert_eq!(view.redacted_fields, *redacted, "{event_type}");
            assert_eq!(view.metadata_redacted, !redacted.is_empty(), "{event_type}");
        }
    }
}

#[test]
fn stored_metadata_is_projected_without_its_private_parts() {
    let private_input = &["regex", "description", "submitted-value"];
    let filter = json!({
        "filter_id": 30,
        "regex": "SECRET",
        "description": "SECRET",
        "value": "SECRET",
        "field": "title",
        "object_type": "page",
        "object_id": "13",
        "public_reason": "spam",
    });
    let cases: [(&str, String, &str, JsonValue, &[&str]); 16] = [
        (
            "user.update",
            json!({
                "email": "SECRET",
                "name": "Old",
                "locales": ["en", {"token": "SECRET"}],
            })
            .to_string(),
            r#"{"password":"SECRET","no_redirect":true}"#,
            json!({
                "previous_fields": {
                    "email": "<redacted>",
                    "name": "Old",
                    "locales": ["en", {"token": "<redacted>"}],
                },
                "changed_fields": {"password": "<redacted>", "no_redirect": true},
            }),
            &["sensitive-value"],
        ),
        (
            "site.update",
            str!(r#"{"name":"Old"}"#),
            r#"{"name":"New"}"#,
            json!({
                "previous_fields": {"name": "Old"},
                "changed_fields": {"name": "New"},
            }),
            &[],
        ),
        (
            "page_theme.update",
            str!("SECRET"),
            "SECRET",
            json!({"previous_fields": null, "changed_fields": null}),
            &[],
        ),
        (
            "page_category.update",
            str!("{}"),
            r#"{"secret":"SECRET","passcode":"SECRET","regex":"SECRET"}"#,
            json!({
                "previous_fields": {},
                "changed_fields": {
                    "secret": "<redacted>",
                    "passcode": "<redacted>",
                    "regex": "<redacted>",
                },
                "category_id": 14,
            }),
            &["sensitive-value"],
        ),
        (
            "site_ban.create",
            json!({
                "public_reason": "spam",
                "private_reason_present": true,
                "private_reason": "SECRET",
            })
            .to_string(),
            "2027-01-01",
            json!({
                "public_reason": "spam",
                "private_reason_present": true,
                "private_reason_redacted": true,
                "banned_until": "2027-01-01",
            }),
            &["private-reason"],
        ),
        (
            "site_ban.create",
            str!("SECRET reason from before reasons were split"),
            "2027-01-01",
            json!({
                "public_reason": null,
                "private_reason_present": true,
                "private_reason_redacted": true,
                "banned_until": "2027-01-01",
            }),
            &["private-reason"],
        ),
        (
            "page.edit_denied",
            json!({
                "action": "edit",
                "cause": "page-lock",
                "first_occurred_at": "first",
                "last_occurred_at": "last",
                "other": "SECRET",
            })
            .to_string(),
            "SECRET",
            json!({
                "action": "edit",
                "cause": "page-lock",
                "first_occurred_at": "first",
                "last_occurred_at": "last",
                "occurrence_count": 16,
            }),
            &[],
        ),
        (
            "filter.violation",
            filter.to_string(),
            "SECRET",
            json!({
                "filter_id": 30,
                "field": "title",
                "regex_redacted": true,
                "description_redacted": true,
                "submitted_value_redacted": true,
            }),
            private_input,
        ),
        (
            "filter.flag",
            filter.to_string(),
            "SECRET",
            json!({
                "filter_id": 30,
                "review_item_id": 14,
                "incidence_id": 15,
                "object_type": "page",
                "object_id": "13",
                "field": "title",
                "public_reason": "spam",
                "regex_redacted": true,
                "description_redacted": true,
                "submitted_value_redacted": true,
            }),
            private_input,
        ),
        (
            "vandalism.flag",
            json!({
                "revision_id": 20,
                "score": 0.5,
                "model_version": "m1",
                "heuristic_version": "h2",
            })
            .to_string(),
            "SECRET",
            json!({
                "review_item_id": 14,
                "score_id": 15,
                "page_id": 13,
                "revision_id": 20,
                "score": 0.5,
                "model_version": "m1",
                "heuristic_version": "h2",
            }),
            &[],
        ),
        (
            "report.create",
            json!({"object_type": "user", "object_id": "43", "reason": "abusive"})
                .to_string(),
            "SECRET",
            json!({
                "review_item_id": 14,
                "object_type": "user",
                "object_id": "43",
                "reason": "abusive",
            }),
            &[],
        ),
        (
            "role.update_permissions",
            str!(r#"[{"action":"view"}]"#),
            r#"[{"action":"edit"}]"#,
            json!({
                "old_permissions": [{"action": "view"}],
                "new_permissions": [{"action": "edit"}],
                "role_id": 14,
            }),
            &[],
        ),
        (
            "platform-setting.update",
            str!("smtp-password:SECRET"),
            "SECRET",
            json!({
                "key": "smtp-password",
                "previous_value_redacted": true,
                "new_value_redacted": true,
            }),
            &["setting-value"],
        ),
        (
            "platform-setting.update",
            str!("SECRET"),
            "SECRET",
            json!({
                "key": null,
                "previous_value_redacted": true,
                "new_value_redacted": true,
            }),
            &["setting-value"],
        ),
        (
            "authorization_token.create",
            str!("bot-user"),
            r#"{"description":"SECRET"}"#,
            json!({"object_type": "bot-user", "description_redacted": true}),
            &["description"],
        ),
        (
            "future.unknown",
            str!("SECRET"),
            "SECRET",
            JsonValue::Null,
            &["metadata"],
        ),
    ];
    for (event_type, first, second, metadata, redacted) in cases {
        let model = audit_log::Model {
            extra_string_1: Some(first),
            extra_string_2: Some(str!(second)),
            ..event(event_type)
        };
        let view = project_audit_event(&model, true);
        assert_eq!(view.metadata, metadata, "{event_type}");
        assert_eq!(view.redacted_fields, redacted, "{event_type}");
        assert!(!serde_json::to_string(&view).unwrap().contains("SECRET"));
    }
}

#[test]
fn missing_stored_metadata_is_projected_as_null_fields() {
    let cases: [(&str, &[&str]); 7] = [
        ("site_ban.create", &["public_reason", "banned_until"]),
        ("page.edit_denied", &["action", "cause", "last_occurred_at"]),
        ("filter.violation", &["filter_id", "field"]),
        ("filter.flag", &["filter_id", "object_id", "public_reason"]),
        ("vandalism.flag", &["revision_id", "score", "model_version"]),
        ("report.create", &["object_type", "object_id", "reason"]),
        ("platform-setting.update", &["key"]),
    ];
    for (event_type, fields) in cases {
        let model = audit_log::Model {
            extra_string_1: None,
            extra_string_2: None,
            ..event(event_type)
        };
        let view = project_audit_event(&model, true);
        for field in fields {
            assert_eq!(view.metadata.get(field), Some(&JsonValue::Null), "{field}");
        }
    }

    for (stored, present) in [
        (None, json!(false)),
        (Some(str!("{}")), JsonValue::Null),
        (Some(str!("legacy")), json!(true)),
    ] {
        let model = audit_log::Model {
            extra_string_1: stored,
            ..event("site_ban.create")
        };
        let view = project_audit_event(&model, true);
        assert_eq!(view.metadata["private_reason_present"], present);
        assert_eq!(view.metadata["public_reason"], JsonValue::Null);
    }
}

type EventParties = (Option<i64>, Option<i64>);

#[test]
fn actor_and_subject_follow_the_columns_each_event_uses() {
    let cases: [(&[&str], EventParties); 5] = [
        (
            &[
                "user.create",
                "user.activate-wikidot",
                "user.update",
                "user.update_mfa",
                "import.user",
                "filter.violation",
            ],
            (None, Some(11)),
        ),
        (
            &[
                "user.delete",
                "ban_search.lookup",
                "user_role.grant",
                "user_role.revoke",
            ],
            (Some(11), Some(14)),
        ),
        (
            &[
                "site_ban.create",
                "site_ban.remove",
                "site_member.join",
                "site_member.remove",
                "site_application.review",
            ],
            (Some(14), Some(11)),
        ),
        (
            &[
                "site_application.submit",
                "site_application.previously_banned",
                "site_application.withdraw",
            ],
            (Some(11), Some(11)),
        ),
        (&["page.edit", "role.create"], (Some(11), None)),
    ];
    for (event_types, principals) in cases {
        for event_type in event_types {
            let view = project_audit_event(&event(event_type), false);
            assert_eq!(
                (view.actor_user_id, view.subject_user_id),
                principals,
                "{event_type}"
            );
        }
    }
}

#[tokio::test]
async fn staff_see_the_address_and_site_admins_are_told_it_was_withheld() {
    let expected = |ip_address: Option<&str>, redacted_fields| AuditEventView {
        event_id: 5,
        event_type: str!("page.edit"),
        created_at: OffsetDateTime::UNIX_EPOCH,
        site_id: Some(1),
        page_id: Some(13),
        actor_user_id: Some(11),
        subject_user_id: None,
        ip_address: ip_address.map(str::to_owned),
        metadata: json!({"revision_id": 14}),
        metadata_redacted: ip_address.is_none(),
        redacted_fields,
    };
    for (list, get, view) in [
        (
            staff().rows([event("page.edit")]),
            staff().rows([event("page.edit")]),
            expected(Some("127.0.0.10"), vec![]),
        ),
        (
            site_admin().rows([event("page.edit")]),
            holding(user().rows([event("page.edit")]), Action::Edit),
            expected(None, vec!["ip_address"]),
        ),
    ] {
        let (listed, _) = list
            .run(async |ctx| list_audit_events(ctx, site_query()).await)
            .await;
        assert_eq!(listed.unwrap().events, std::slice::from_ref(&view));
        let (single, sql) = get.run(async |ctx| get_audit_event(ctx, 5).await).await;
        assert_eq!(single.unwrap(), view);
        assert!(sql[0].contains(r#""audit_log"."event_id" = 5"#));
    }
}

#[tokio::test]
async fn single_events_are_refused_outside_the_readers_scope() {
    let platform_event = audit_log::Model {
        site_id: None,
        ..event("user.update")
    };
    let other_site_event = audit_log::Model {
        site_id: Some(2),
        ..event("page.edit")
    };
    for (script, expected) in [
        (staff().no_rows(), ErrorType::BadRequest),
        (
            acting_as(None).rows([event("page.edit")]),
            ErrorType::NotAuthenticated,
        ),
        (user().rows([platform_event]), ErrorType::PermissionDenied),
        (
            holding(user().rows([other_site_event]), Action::View),
            ErrorType::PermissionDenied,
        ),
    ] {
        let (view, _) = script.run(async |ctx| get_audit_event(ctx, 5).await).await;
        assert_eq!(view.unwrap_err().error_type, expected);
    }

    let script = holding(user().rows([event("page.edit")]), Action::Edit);
    let expected = [ErrorType::DatabaseQuery]
        .into_iter()
        .chain(permission_failures(6));
    assert_failures(&script, expected, async |ctx| get_audit_event(ctx, 5).await).await;
}

#[tokio::test]
async fn listing_is_refused_before_the_log_is_read() {
    let unscoped = AuditLogQuery::default();
    for (script, query, expected) in [
        (staff(), limited(0), ErrorType::BadRequest),
        (acting_as(None), site_query(), ErrorType::NotAuthenticated),
        (user(), unscoped, ErrorType::PermissionDenied),
        (site_viewer(), site_query(), ErrorType::PermissionDenied),
    ] {
        assert_refused(&script, expected, async |ctx| {
            list_audit_events(ctx, query).await
        })
        .await;
    }

    let script = site_admin().rows([event("page.edit")]);
    let expected = permission_failures(6).chain([ErrorType::DatabaseQuery]);
    assert_failures(&script, expected, async |ctx| {
        list_audit_events(ctx, site_query()).await
    })
    .await;
}

#[tokio::test]
async fn each_filter_narrows_the_query_to_its_columns() {
    let all = AuditLogQuery::default;
    let epoch = Some(OffsetDateTime::UNIX_EPOCH);
    let cases: [(AuditLogQuery, &[&str]); 15] = [
        (all(), &[r#"ORDER BY "audit_log"."event_id" DESC LIMIT 50"#]),
        (
            AuditLogQuery {
                scope: AuditQueryScope::Platform,
                ..all()
            },
            &[r#""audit_log"."site_id" IS NULL"#],
        ),
        (
            AuditLogQuery {
                scope: OTHER_SITE,
                limit: Some(100),
                ..all()
            },
            &[r#""audit_log"."site_id" = 2"#, "LIMIT 100"],
        ),
        (
            AuditLogQuery {
                event_type: Some(str!("page.edit")),
                ..all()
            },
            &[r#""audit_log"."event_type" = 'page.edit'"#],
        ),
        (
            AuditLogQuery {
                event_type_prefix: Some(str!("page.")),
                ..all()
            },
            &[r#""audit_log"."event_type" LIKE 'page.%'"#],
        ),
        (
            AuditLogQuery {
                actor_user_id: Some(42),
                ..all()
            },
            &[
                r#"'ban_search.lookup') AND "audit_log"."user_id" = 42"#,
                r#"'site_member.remove') AND "audit_log"."extra_id_1" = 42"#,
            ],
        ),
        (
            AuditLogQuery {
                user_id: Some(42),
                ..all()
            },
            &[r#""audit_log"."user_id" = 42 OR "audit_log"."extra_id_1" = 42"#],
        ),
        (
            AuditLogQuery {
                page_id: Some(13),
                ..all()
            },
            &[r#""audit_log"."page_id" = 13"#],
        ),
        (
            AuditLogQuery {
                file_id: Some(8),
                ..all()
            },
            &[
                r#""audit_log"."event_type" IN ('file.create', 'file.edit', "#,
                r#"'import.file-delete') AND "audit_log"."extra_id_1" = 8"#,
            ],
        ),
        (
            AuditLogQuery {
                role_id: Some(9),
                ..all()
            },
            &[
                r#"'role.update_permissions') AND "audit_log"."extra_id_1" = 9"#,
                r#"'user_role.revoke') AND "audit_log"."extra_id_2" = 9"#,
            ],
        ),
        (
            AuditLogQuery {
                member_user_id: Some(42),
                ..all()
            },
            &[r#"'site_member.remove') AND "audit_log"."user_id" = 42"#],
        ),
        (
            AuditLogQuery {
                created_after: epoch,
                created_before: epoch,
                ..all()
            },
            &[
                r#""audit_log"."created_at" >= '1970-01-01"#,
                r#""audit_log"."created_at" <= '1970-01-01"#,
            ],
        ),
        (
            AuditLogQuery {
                created_after: epoch,
                created_after_inclusive: false,
                ..all()
            },
            &[r#""audit_log"."created_at" > '1970-01-01"#],
        ),
        (
            AuditLogQuery {
                created_before: epoch,
                created_before_inclusive: false,
                ..all()
            },
            &[r#""audit_log"."created_at" < '1970-01-01"#],
        ),
        (
            AuditLogQuery {
                cursor: Some(77),
                ..all()
            },
            &[r#""audit_log"."event_id" < 77"#],
        ),
    ];
    for (query, predicates) in cases {
        let (_, sql) = staff()
            .no_rows()
            .run(async |ctx| list_audit_events(ctx, query).await)
            .await;
        for predicate in predicates {
            assert!(sql[0].contains(predicate), "{predicate}");
        }
    }
}

#[tokio::test]
async fn a_full_page_carries_the_cursor_of_its_last_event() {
    let older = audit_log::Model {
        event_id: 4,
        ..event("page.edit")
    };
    for (rows, cursor) in [
        (vec![event("page.edit"), older], Some(4)),
        (vec![event("page.edit")], None),
        (vec![], None),
    ] {
        let count = rows.len();
        let (list, _) = staff()
            .rows(rows)
            .run(async |ctx| list_audit_events(ctx, limited(2)).await)
            .await;
        let list = list.unwrap();
        assert_eq!(list.events.len(), count);
        assert_eq!(list.next_cursor, cursor);
    }
}

fn audit_row(event_type: &str, name: &str) -> String {
    let actor_and_site = "'127.0.0.10/32', 42, 1, NULL";
    format!("('{event_type}', {actor_and_site}, 3, NULL, '{name}', NULL, NULL)")
}

async fn create(ctx: &ServiceContext<'_>) -> Result<AuditMonitorView> {
    create_audit_monitor(ctx, str!("Page changes"), site_query(), IP).await
}

#[tokio::test]
async fn creating_a_monitor_stores_its_query_and_is_audited() {
    let script = site_admin().rows([site_monitor()]).value("event_id", 1i64);
    let (view, sql) = script.run(create).await;
    let expected = AuditMonitorView {
        monitor_id: 3,
        site_id: Some(1),
        name: str!("Page changes"),
        query: site_query(),
        created_by: 42,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: OffsetDateTime::UNIX_EPOCH,
    };
    assert_eq!(view.unwrap(), expected);
    let query = serde_json::to_value(site_query()).unwrap();
    assert!(sql[6].starts_with(r#"INSERT INTO "audit_monitor""#));
    assert!(sql[6].contains(&format!("(1, 'Page changes', '{query}', 42)")));
    assert!(sql[7].contains(&audit_row("audit_monitor.create", "Page changes")));

    let expected =
        permission_failures(6).chain([ErrorType::DatabaseQuery, ErrorType::AuditLog]);
    assert_failures(&script, expected, create).await;
}

#[tokio::test]
async fn refused_monitors_are_not_stored() {
    let platform_query = AuditLogQuery {
        scope: AuditQueryScope::Platform,
        ..Default::default()
    };
    for (script, name, query, expected) in [
        (staff(), " \t", site_query(), ErrorType::BadRequest),
        (staff(), "Name", limited(101), ErrorType::BadRequest),
        (staff(), "Name", unstorable_query(), ErrorType::BadRequest),
        (
            acting_as(None),
            "Name",
            site_query(),
            ErrorType::NotAuthenticated,
        ),
        (user(), "Name", platform_query, ErrorType::PermissionDenied),
        (
            site_viewer(),
            "Name",
            site_query(),
            ErrorType::PermissionDenied,
        ),
    ] {
        assert_refused(&script, expected, async |ctx| {
            create_audit_monitor(ctx, str!(name), query, IP).await
        })
        .await;
    }
}

#[tokio::test]
async fn running_a_monitor_applies_its_stored_query_with_the_callers_page() {
    let stored = AuditLogQuery {
        cursor: Some(90),
        ..limited(25)
    };
    let stored = monitor(serde_json::to_value(stored).unwrap());
    for (cursor, limit, predicates) in [
        (None, None, [r#""event_id" < 90"#, "LIMIT 25"]),
        (Some(9), Some(7), [r#""event_id" < 9 "#, "LIMIT 7"]),
    ] {
        let script = holding(user().rows([stored.clone()]), Action::Edit)
            .rows([sample_site()])
            .rows([event("page.edit")]);
        let (list, sql) = script
            .run(async |ctx| run_audit_monitor(ctx, 3, cursor, limit).await)
            .await;
        assert_eq!(list.unwrap().events[0].ip_address, None);
        assert!(sql[0].contains(r#""audit_monitor"."monitor_id" = 3"#));
        assert!(sql[0].contains(r#""audit_monitor"."deleted_at" IS NULL"#));
        assert!(sql[8].contains(r#""audit_log"."event_type" LIKE 'page.%'"#));
        for predicate in predicates {
            assert!(sql[8].contains(predicate), "{predicate}");
        }

        let expected = [ErrorType::DatabaseQuery]
            .into_iter()
            .chain(permission_failures(7))
            .chain([ErrorType::DatabaseQuery]);
        assert_failures(&script, expected, async |ctx| {
            run_audit_monitor(ctx, 3, cursor, limit).await
        })
        .await;
    }
}

#[tokio::test]
async fn running_a_monitor_needs_access_to_the_monitor_and_to_its_query() {
    let elsewhere = AuditLogQuery {
        scope: OTHER_SITE,
        ..Default::default()
    };
    let elsewhere = monitor(serde_json::to_value(elsewhere).unwrap());
    let platform = audit_monitor::Model {
        site_id: None,
        ..site_monitor()
    };
    let invalid = monitor(json!({"scope": "galaxy"}));
    let own_site = holding(user().rows([elsewhere]), Action::Edit);
    for (script, expected) in [
        (staff().no_rows(), ErrorType::BadRequest),
        (staff().rows([invalid]), ErrorType::BadRequest),
        (user().rows([platform]), ErrorType::PermissionDenied),
        (
            holding(found_monitor(), Action::View),
            ErrorType::PermissionDenied,
        ),
        (holding(own_site, Action::View), ErrorType::PermissionDenied),
    ] {
        assert_refused(&script, expected, async |ctx| {
            run_audit_monitor(ctx, 3, None, None).await
        })
        .await;
    }
}

#[tokio::test]
async fn monitors_are_listed_within_the_requested_scope() {
    for (scope, predicate) in [
        (AuditQueryScope::All, ""),
        (
            AuditQueryScope::Platform,
            r#" AND "audit_monitor"."site_id" IS NULL"#,
        ),
        (SITE, r#" AND "audit_monitor"."site_id" = 1"#),
    ] {
        let (monitors, sql) = staff()
            .rows([site_monitor()])
            .run(async |ctx| list_audit_monitors(ctx, scope).await)
            .await;
        let monitors = monitors.unwrap();
        assert_eq!(monitors.len(), 1);
        assert_eq!(monitors[0].query, site_query());
        let filter = format!(r#""deleted_at" IS NULL{predicate} ORDER BY"#);
        assert!(sql[0].contains(&filter), "{filter}");
    }

    for (script, scope, expected) in [
        (acting_as(None), SITE, ErrorType::NotAuthenticated),
        (user(), AuditQueryScope::All, ErrorType::PermissionDenied),
        (site_viewer(), SITE, ErrorType::PermissionDenied),
    ] {
        assert_refused(&script, expected, async |ctx| {
            list_audit_monitors(ctx, scope).await
        })
        .await;
    }
}

#[tokio::test]
async fn listing_monitors_fails_on_unreadable_rows_and_databases() {
    async fn list(ctx: &ServiceContext<'_>) -> Result<Vec<AuditMonitorView>> {
        list_audit_monitors(ctx, SITE).await
    }
    let script = site_admin().rows([monitor(json!({"scope": "galaxy"}))]);
    let (monitors, _) = script.run(list).await;
    let error = monitors.unwrap_err();
    assert_eq!(error.error_type, ErrorType::DatabaseQuery);
    assert!(error.message.contains("audit monitor 3"));

    let expected = permission_failures(6).chain([ErrorType::DatabaseQuery]);
    assert_failures(&script, expected, list).await;
}

async fn rename(ctx: &ServiceContext<'_>) -> Result<AuditMonitorView> {
    let name = Maybe::Set(str!("Renamed"));
    update_audit_monitor(ctx, 3, name, Maybe::Unset, IP).await
}

#[tokio::test]
async fn renaming_a_monitor_leaves_its_query_alone() {
    let renamed = audit_monitor::Model {
        name: str!("Renamed"),
        ..site_monitor()
    };
    let script = holding(found_monitor(), Action::Edit)
        .rows([renamed])
        .value("event_id", 1i64);
    let (view, sql) = script.run(rename).await;
    assert_eq!(view.unwrap().name, "Renamed");
    assert!(sql[7].starts_with(
        r#"UPDATE "audit_monitor" SET "name" = 'Renamed', "updated_at" = '"#
    ));
    assert!(sql[7].contains(r#"WHERE "audit_monitor"."monitor_id" = 3"#));
    assert!(sql[8].contains(&audit_row("audit_monitor.update", "Renamed")));

    let expected = [ErrorType::DatabaseQuery]
        .into_iter()
        .chain(permission_failures(6))
        .chain([ErrorType::DatabaseQuery, ErrorType::AuditLog]);
    assert_failures(&script, expected, rename).await;
}

#[tokio::test]
async fn changing_a_monitors_query_moves_it_to_the_new_scope() {
    let query = AuditLogQuery {
        scope: AuditQueryScope::Platform,
        ..Default::default()
    };
    let stored = serde_json::to_value(&query).unwrap();
    let moved = audit_monitor::Model {
        site_id: None,
        ..monitor(stored.clone())
    };
    let (view, sql) = staff()
        .rows([site_monitor()])
        .rows([moved])
        .value("event_id", 1i64)
        .run(async |ctx| {
            let query = Maybe::Set(query.clone());
            update_audit_monitor(ctx, 3, Maybe::Unset, query, IP).await
        })
        .await;
    let view = view.unwrap();
    assert_eq!(view.site_id, None);
    assert_eq!(view.query, query);
    let changes = format!(r#"SET "site_id" = NULL, "query" = '{stored}', "#);
    assert!(sql[1].contains(&changes));
}

#[tokio::test]
async fn refused_updates_leave_the_monitor_unchanged() {
    let platform = AuditLogQuery {
        scope: AuditQueryScope::Platform,
        ..Default::default()
    };
    let staff_monitor = || staff().rows([site_monitor()]);
    for (script, name, query, expected) in [
        (
            staff().no_rows(),
            Maybe::Unset,
            Maybe::Unset,
            ErrorType::BadRequest,
        ),
        (
            acting_as(None).rows([site_monitor()]),
            Maybe::Unset,
            Maybe::Unset,
            ErrorType::NotAuthenticated,
        ),
        (
            holding(found_monitor(), Action::View),
            Maybe::Unset,
            Maybe::Unset,
            ErrorType::PermissionDenied,
        ),
        (
            staff_monitor(),
            Maybe::Set(str!("  ")),
            Maybe::Unset,
            ErrorType::BadRequest,
        ),
        (
            staff_monitor(),
            Maybe::Unset,
            Maybe::Set(limited(0)),
            ErrorType::BadRequest,
        ),
        (
            staff_monitor(),
            Maybe::Unset,
            Maybe::Set(unstorable_query()),
            ErrorType::BadRequest,
        ),
        (
            holding(found_monitor(), Action::Edit),
            Maybe::Unset,
            Maybe::Set(platform),
            ErrorType::PermissionDenied,
        ),
    ] {
        assert_refused(&script, expected, async |ctx| {
            update_audit_monitor(ctx, 3, name, query, IP).await
        })
        .await;
    }
}

async fn delete(ctx: &ServiceContext<'_>) -> Result<AuditMonitorView> {
    delete_audit_monitor(ctx, 3, IP).await
}

#[tokio::test]
async fn deleting_a_monitor_only_marks_it_deleted() {
    let script = holding(found_monitor(), Action::Edit)
        .rows([site_monitor()])
        .value("event_id", 1i64);
    let (view, sql) = script.run(delete).await;
    assert_eq!(view.unwrap().monitor_id, 3);
    assert!(sql[7].starts_with(r#"UPDATE "audit_monitor" SET "#));
    assert!(sql[7].contains(r#""deleted_at" = '"#));
    assert!(sql[7].contains(r#"WHERE "audit_monitor"."monitor_id" = 3"#));
    assert!(sql[8].contains(&audit_row("audit_monitor.delete", "Page changes")));

    let expected = [ErrorType::DatabaseQuery]
        .into_iter()
        .chain(permission_failures(6))
        .chain([ErrorType::DatabaseQuery, ErrorType::AuditLog]);
    assert_failures(&script, expected, delete).await;

    for (script, expected) in [
        (staff().no_rows(), ErrorType::BadRequest),
        (
            acting_as(None).rows([site_monitor()]),
            ErrorType::NotAuthenticated,
        ),
        (
            holding(found_monitor(), Action::View),
            ErrorType::PermissionDenied,
        ),
    ] {
        assert_refused(&script, expected, delete).await;
    }
}
