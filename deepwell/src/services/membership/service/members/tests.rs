/*
 * services/membership/service/members/tests.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::super::tests::{
    IP, USER, active_relation, assert_failures, member, site_ban, site_role, writes,
};
use super::*;
use crate::models::relation::Model as RelationModel;
use crate::models::user::Model as UserModel;
use crate::services::context::test_state::{inserted_id_row, sample_site, sample_user};
use crate::services::relation::SiteMemberAccepted;
use crate::services::user::test_support::Script;
use serde_json::json;
use time::OffsetDateTime;

const ACTOR: i64 = 7;
const EDITOR: i64 = 11;

fn named_user(user_id: i64, name: &str, slug: &str) -> UserModel {
    UserModel {
        name: name.to_owned(),
        slug: slug.to_owned(),
        ..sample_user(user_id)
    }
}

fn assignment(user_id: i64, role_id: i64) -> user_role::Model {
    user_role::Model {
        user_id,
        role_id,
        site_id: 1,
        assigned_at: OffsetDateTime::UNIX_EPOCH,
        assigned_by: ACTOR,
        expires_at: None,
        deleted_at: None,
    }
}

fn role_view(role_id: i64, name: &str) -> SiteMemberRoleView {
    SiteMemberRoleView {
        role_id,
        name: name.to_owned(),
        assigned_at: OffsetDateTime::UNIX_EPOCH,
        expires_at: None,
    }
}

fn list_input(user_id: Option<i64>, search: Option<&str>) -> ListSiteMembers {
    ListSiteMembers {
        site_id: 1,
        user_id,
        search: search.map(str::to_owned),
        offset: Some(5),
        limit: Some(10),
    }
}

async fn list(ctx: &ServiceContext<'_>) -> Result<SiteMemberListView> {
    MembershipService::list_members(ctx, list_input(None, None)).await
}

async fn search(ctx: &ServiceContext<'_>) -> Result<SiteMemberListView> {
    let input = list_input(Some(USER), Some(" Old Name "));
    MembershipService::list_members(ctx, input).await
}

/// One staff member with roles, and one member whose account was deleted.
fn listing() -> Script {
    let deleted_user = || UserModel {
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..sample_user(43)
    };
    Script::default()
        .value("num_items", 7i64)
        .rows([member(3, USER), member(4, 43)])
        .rows([sample_user(USER), deleted_user()])
        .rows([deleted_user()])
        .no_rows()
        .rows([14, 13, 12, 99].map(|role_id| assignment(USER, role_id)))
        .rows([
            site_role(12, "Moderator"),
            site_role(13, "Archivist"),
            site_role(14, "Archivist"),
        ])
}

#[tokio::test]
async fn members_are_listed_with_their_live_roles_in_order() {
    let (view, sql) = listing().run(list).await;
    let expected = SiteMemberListView {
        members: vec![
            SiteMemberView {
                user_id: USER,
                user_name: Some(str!("Example User")),
                user_slug: Some(str!("example-user")),
                joined_at: OffsetDateTime::UNIX_EPOCH,
                accepted: SiteMemberAccepted::SelfJoined,
                roles: vec![
                    role_view(13, "Archivist"),
                    role_view(14, "Archivist"),
                    role_view(12, "Moderator"),
                ],
                is_staff: true,
            },
            SiteMemberView {
                user_id: 43,
                user_name: None,
                user_slug: None,
                joined_at: OffsetDateTime::UNIX_EPOCH,
                accepted: SiteMemberAccepted::SelfJoined,
                roles: Vec::new(),
                is_staff: false,
            },
        ],
        total: 7,
        offset: 5,
        limit: 10,
    };
    assert_eq!(view.unwrap(), expected);

    for sql in &sql[..2] {
        assert!(sql.contains(r#""relation_type" IN ('member', 'site-member')"#));
        assert!(sql.contains(r#""relation"."dest_id" = 1"#));
        assert!(sql.contains(r#""relation"."overwritten_at" IS NULL"#));
        assert!(sql.contains(r#""relation"."deleted_at" IS NULL"#));
        assert!(!sql.contains(r#""relation"."from_id" = "#));
    }
    assert!(sql[1].contains("LIMIT 10"));
    assert!(sql[1].contains("OFFSET 5"));
    assert!(sql[5].contains(r#""user_role"."site_id" = 1"#));
    assert!(sql[5].contains(r#""user_role"."deleted_at" IS NULL"#));
    assert!(sql[5].contains(r#""user_role"."expires_at" IS NULL OR"#));
    assert!(sql[5].contains(r#""user_role"."expires_at" > '"#));
    assert!(sql[6].contains(r#""role"."deleted_at" IS NULL"#));
}

#[tokio::test]
async fn listing_members_reports_database_failures() {
    listing()
        .assert_failures_surface(ErrorType::SiteMembership, list)
        .await;
}

#[tokio::test]
async fn a_member_page_holds_between_one_and_a_hundred_members() {
    for (limit, expected) in [
        (None, 25),
        (Some(0), 1),
        (Some(1), 1),
        (Some(100), 100),
        (Some(101), 100),
    ] {
        let input = ListSiteMembers {
            offset: None,
            limit,
            ..list_input(Some(USER), Some("  "))
        };
        let (view, sql) = Script::default()
            .value("num_items", 0i64)
            .no_rows()
            .run(async |ctx| MembershipService::list_members(ctx, input).await)
            .await;
        let expected_view = SiteMemberListView {
            members: Vec::new(),
            total: 0,
            offset: 0,
            limit: expected,
        };
        assert_eq!(view.unwrap(), expected_view);
        assert!(sql[1].contains(&format!("LIMIT {expected} OFFSET 0")));
        assert!(sql[0].contains(r#""relation"."from_id" = 42"#));
        assert!(sql[1].contains(r#""relation"."from_id" = 42"#));
    }
}

#[tokio::test]
async fn a_member_that_cannot_be_described_fails_the_whole_page() {
    let unreadable = active_relation(3, RelationType::SiteMember, USER, &json!({}));
    let page =
        |member: RelationModel| Script::default().value("num_items", 1i64).rows([member]);
    let vanished = page(member(3, USER))
        .no_rows()
        .no_rows()
        .no_rows()
        .no_rows()
        .no_rows();
    let unreadable = page(unreadable).rows([sample_user(USER)]).no_rows();
    for script in [vanished, unreadable] {
        let (view, _) = script.run(list).await;
        assert_eq!(view.unwrap_err().error_type, ErrorType::SiteMembership);
    }
}

#[test]
fn search_wildcards_are_matched_literally() {
    for (value, expected) in [
        ("plain name", "plain name"),
        ("50%", r"50\%"),
        ("_a_", r"\_a\_"),
        (r"a\b", r"a\\b"),
        ("", ""),
    ] {
        assert_eq!(escape_member_search_like_literal(value), expected);
    }
}

fn found(relation_ids: &[i64]) -> Script {
    let total = i64::try_from(relation_ids.len()).unwrap();
    Script::default()
        .value("normalized", "old name")
        .value("total", total)
        .rows(
            relation_ids
                .iter()
                .map(|id| inserted_id_row("relation_id", *id)),
        )
}

fn searching() -> Script {
    found(&[4, 3])
        .rows([member(3, USER), member(4, 43)])
        .rows([sample_user(USER), sample_user(43)])
        .rows([assignment(USER, EDITOR)])
        .rows([site_role(EDITOR, "editor")])
}

#[tokio::test]
async fn a_search_matches_name_and_slug_and_keeps_the_ranking() {
    let (view, sql) = searching().run(search).await;
    let view = view.unwrap();
    assert_eq!((view.total, view.offset, view.limit), (2, 5, 10));
    let user_ids: Vec<i64> = view.members.iter().map(|member| member.user_id).collect();
    assert_eq!(user_ids, [43, USER]);

    assert!(sql[0].contains("normalize('Old Name', nfkc)"));
    for sql in &sql[1..3] {
        assert!(sql.contains("wj.slug = 'old-name'"));
        assert!(sql.contains("wj.slug LIKE 'old-name%'"));
        assert!(sql.contains("lower(normalize(wj.name, nfkc)) LIKE '%old name%'"));
        assert!(sql.contains("r.dest_id = 1"));
        assert!(sql.contains("WHERE NULL::BIGINT IS NOT NULL"));
        assert!(sql.contains("(42::BIGINT IS NULL OR r.from_id = 42)"));
    }
    assert!(sql[2].ends_with("relation_id ASC OFFSET 5 LIMIT 10"));
}

#[tokio::test]
async fn a_search_for_a_number_also_matches_the_user_id() {
    let input = list_input(None, Some("43"));
    let (view, sql) = found(&[])
        .run(async |ctx| MembershipService::list_members(ctx, input).await)
        .await;
    let view = view.unwrap();
    assert_eq!((view.total, view.members), (0, Vec::new()));
    assert!(sql[1].contains("WHERE 43::BIGINT IS NOT NULL"));
    assert!(sql[1].contains("(NULL::BIGINT IS NULL OR r.from_id = NULL)"));
}

#[tokio::test]
async fn a_search_without_slug_characters_only_matches_names() {
    let input = list_input(None, Some("!?"));
    let (view, sql) = found(&[])
        .run(async |ctx| MembershipService::list_members(ctx, input).await)
        .await;
    assert_eq!(view.unwrap().total, 0);
    assert!(sql[1].contains("NULL::TEXT IS NOT NULL AND wj.slug = NULL"));
}

#[tokio::test]
async fn an_inconsistent_search_result_is_an_error() {
    searching()
        .assert_failures_surface(ErrorType::SiteMembership, search)
        .await;
    for script in [
        Script::default().no_rows(),
        Script::default().value("normalized", "old name").no_rows(),
        found(&[3]).no_rows(),
    ] {
        let (view, _) = script.run(search).await;
        assert_eq!(view.unwrap_err().error_type, ErrorType::SiteMembership);
    }
}

fn promotion(
    user_id: Option<i64>,
    member_query: Option<&str>,
    role_name: &str,
) -> PromoteSiteMember {
    PromoteSiteMember {
        site_id: 1,
        user_id,
        member_query: member_query.map(str::to_owned),
        role_name: role_name.to_owned(),
        ip_address: IP,
    }
}

async fn promote(ctx: &ServiceContext<'_>) -> Result<PromoteSiteMemberOutput> {
    let input = promotion(Some(USER), None, " Editor ");
    MembershipService::promote_member_role(ctx, input, ACTOR).await
}

async fn promote_to_staff(ctx: &ServiceContext<'_>) -> Result<PromoteSiteMemberOutput> {
    let input = promotion(Some(USER), None, "STAFF");
    MembershipService::promote_member_role(ctx, input, ACTOR).await
}

/// Lists the user as a member of the site without any role.
fn plain_member() -> Script {
    Script::default()
        .value("num_items", 1i64)
        .rows([member(3, USER)])
        .rows([sample_user(USER)])
        .no_rows()
}

/// Adds the statements that grant `granted` to the user.
fn granting(script: Script, granted: role::Model) -> Script {
    let role_id = granted.role_id;
    script
        .no_rows()
        .rows([member(3, USER)])
        .rows([granted])
        .rows([assignment(USER, role_id)])
        .value("event_id", 1i64)
}

#[tokio::test]
async fn promoting_a_member_grants_the_role_of_that_site() {
    let editor = site_role(EDITOR, "editor");
    let script = granting(plain_member().rows([editor.clone()]), editor);
    let (output, sql) = script.run(promote).await;
    let expected = PromoteSiteMemberOutput {
        user_id: USER,
        user_name: Some(str!("Example User")),
        role_id: EDITOR,
        role_name: str!("editor"),
        already_held: false,
    };
    assert_eq!(output.unwrap(), expected);
    assert!(sql[1].contains(r#""relation"."from_id" = 42"#));
    assert!(sql[4].contains(r#""role"."name" = 'editor'"#));
    assert!(sql[4].contains(r#""role"."site_id" = 1"#));
    let writes = writes(&sql);
    assert_eq!(writes.len(), 2);
    assert!(writes[0].starts_with(r#"INSERT INTO "user_role""#));
    assert!(writes[0].contains("VALUES (42, 11, 1, "));
    assert!(writes[0].contains(", 7, NULL, NULL)"));
    assert!(writes[1].contains("'user_role.grant'"));

    assert_failures(
        &script,
        [
            (0..4, ErrorType::SiteMembership),
            (4..5, ErrorType::Role),
            (5..7, ErrorType::GrantUserRole),
            (7..8, ErrorType::Role),
            (8..10, ErrorType::GrantUserRole),
        ],
        promote,
    )
    .await;
}

#[tokio::test]
async fn promoting_to_staff_creates_the_missing_staff_role() {
    let created = plain_member()
        .no_rows()
        .rows([site_role(12, "staff")])
        .value("event_id", 1i64);
    let script = granting(created, site_role(12, "staff"));
    let (output, sql) = script.run(promote_to_staff).await;
    let output = output.unwrap();
    assert_eq!((output.role_id, output.already_held), (12, false));
    let writes = writes(&sql);
    assert_eq!(writes.len(), 4);
    assert!(writes[0].starts_with(r#"INSERT INTO "role""#));
    assert!(writes[0].contains("'staff'"));
    assert!(writes[1].contains("'role.create'"));
    assert!(writes[2].contains("VALUES (42, 12, 1, "));

    assert_failures(&script, [(4..7, ErrorType::Role)], promote_to_staff).await;
}

#[tokio::test]
async fn promoting_a_holder_of_the_role_changes_nothing() {
    let script = Script::default()
        .value("num_items", 1i64)
        .rows([member(3, USER)])
        .rows([sample_user(USER)])
        .rows([assignment(USER, 12)])
        .rows([site_role(12, "staff")])
        .rows([site_role(12, "staff")]);
    let (output, sql) = script.run(promote_to_staff).await;
    assert!(output.unwrap().already_held);
    assert!(writes(&sql).is_empty());
}

#[tokio::test]
async fn a_promotion_that_is_not_allowed_grants_nothing() {
    let virtual_role = role::Model {
        is_virtual: true,
        ..site_role(EDITOR, "editor")
    };
    let editor = || plain_member().rows([site_role(EDITOR, "editor")]);
    let outsider = Script::default().value("num_items", 0i64).no_rows();
    for (case, script, expected) in [
        ("outsider", outsider, ErrorType::UserNotFound),
        (
            "unknown role",
            plain_member().no_rows(),
            ErrorType::RoleNotFound,
        ),
        (
            "virtual role",
            plain_member().rows([virtual_role]),
            ErrorType::BadRequest,
        ),
        (
            "banned member",
            editor().rows([site_ban(USER, None)]),
            ErrorType::GrantUserRole,
        ),
        (
            "member who left meanwhile",
            editor().no_rows().no_rows(),
            ErrorType::SiteMembership,
        ),
    ] {
        let (output, sql) = script.run(promote).await;
        assert_eq!(output.unwrap_err().error_type, expected, "{case}");
        assert!(writes(&sql).is_empty(), "{case}");
    }
}

#[tokio::test]
async fn a_promotion_needs_a_member_and_a_role_name() {
    for input in [
        promotion(None, None, "editor"),
        promotion(None, Some("  "), "editor"),
        promotion(Some(USER), None, " \t"),
    ] {
        let (output, _) = Script::default()
            .run(async |ctx| {
                MembershipService::promote_member_role(ctx, input, ACTOR).await
            })
            .await;
        assert_eq!(output.unwrap_err().error_type, ErrorType::BadRequest);
    }
}

/// Finds two members with similar names who are both editors already.
fn similar_members() -> Script {
    found(&[3, 4])
        .rows([member(3, USER), member(4, 43)])
        .rows([
            named_user(USER, "Big Cat", "big-cat-1"),
            named_user(43, "Big Cat Fan", "fan"),
        ])
        .rows([assignment(USER, EDITOR), assignment(43, EDITOR)])
        .rows([site_role(EDITOR, "editor")])
}

#[tokio::test]
async fn a_member_query_prefers_an_exact_name_slug_or_id() {
    for (query, expected) in [
        ("BIG cat", USER),
        ("big cat 1", USER),
        ("FAN", 43),
        ("43", 43),
        (" 42 ", USER),
    ] {
        let script = similar_members().rows([site_role(EDITOR, "editor")]);
        let input = promotion(None, Some(query), "editor");
        let (output, sql) = script
            .run(async |ctx| {
                MembershipService::promote_member_role(ctx, input, ACTOR).await
            })
            .await;
        let output = output.unwrap();
        assert_eq!((output.user_id, output.already_held), (expected, true));
        assert!(sql[2].ends_with("OFFSET 0 LIMIT 10"));
    }
}

async fn promote_big(ctx: &ServiceContext<'_>) -> Result<PromoteSiteMemberOutput> {
    let input = promotion(None, Some("big"), "editor");
    MembershipService::promote_member_role(ctx, input, ACTOR).await
}

#[tokio::test]
async fn a_partial_member_query_must_match_exactly_one_member() {
    let single = found(&[3])
        .rows([member(3, USER)])
        .rows([named_user(USER, "Big Cat", "big-cat-1")])
        .rows([assignment(USER, EDITOR)])
        .rows([site_role(EDITOR, "editor")])
        .rows([site_role(EDITOR, "editor")]);
    let (output, _) = single.run(promote_big).await;
    assert_eq!(output.unwrap().user_id, USER);

    for (script, expected, message) in [
        (found(&[]), ErrorType::UserNotFound, "no site member"),
        (
            similar_members(),
            ErrorType::BadRequest,
            "multiple site members",
        ),
    ] {
        let (output, sql) = script.run(promote_big).await;
        let error = output.unwrap_err();
        assert_eq!(error.error_type, expected);
        assert!(error.message.starts_with(message));
        assert!(writes(&sql).is_empty());
    }
}

async fn history(ctx: &ServiceContext<'_>) -> Result<MembershipHistoryView> {
    MembershipService::get_user_membership_history(ctx, USER, Some(1)).await
}

#[tokio::test]
async fn membership_history_tells_how_each_membership_ended() {
    let ended_at = Some(OffsetDateTime::UNIX_EPOCH);
    let banned = json!({
        "accepted": {"cause": "password"},
        "removed_kind": "banned",
        "removed_reason": "spam",
    });
    let relations = [
        member(1, USER),
        RelationModel {
            deleted_at: ended_at,
            deleted_by: Some(USER),
            ..member(2, USER)
        },
        RelationModel {
            overwritten_at: ended_at,
            overwritten_by: Some(ACTOR),
            ..member(3, USER)
        },
        RelationModel {
            deleted_at: ended_at,
            deleted_by: Some(ACTOR),
            ..active_relation(4, RelationType::SiteMember, USER, &banned)
        },
        RelationModel {
            dest_id: 99,
            ..member(5, USER)
        },
        active_relation(6, RelationType::SiteMember, USER, &json!({})),
    ];
    let script = Script::default().rows(relations).rows([sample_site()]);
    let (view, sql) = script.run(history).await;

    let active = MembershipHistoryEntry {
        relation_id: 1,
        site_id: 1,
        site_slug: str!("test-site"),
        site_name: str!("Test Site"),
        user_id: USER,
        accepted: SiteMemberAccepted::SelfJoined,
        admitted_by_user_id: USER,
        joined_at: OffsetDateTime::UNIX_EPOCH,
        ended_at: None,
        ended_by_user_id: None,
        ended_kind: None,
        ended_reason: None,
        is_active: true,
    };
    let ended = |relation_id, ended_by_user_id, ended_kind| MembershipHistoryEntry {
        relation_id,
        ended_at,
        ended_by_user_id: Some(ended_by_user_id),
        ended_kind: Some(ended_kind),
        is_active: false,
        ..active.clone()
    };
    let expected = MembershipHistoryView {
        user_id: USER,
        site_id: Some(1),
        entries: vec![
            active.clone(),
            ended(2, USER, SiteMemberRemovalKind::Left),
            ended(3, ACTOR, SiteMemberRemovalKind::Revoked),
            MembershipHistoryEntry {
                accepted: SiteMemberAccepted::Password,
                ended_reason: Some(str!("spam")),
                ..ended(4, ACTOR, SiteMemberRemovalKind::Banned)
            },
        ],
    };
    assert_eq!(view.unwrap(), expected);
    assert!(sql[0].contains(r#""relation"."from_id" = 42"#));
    assert!(sql[0].contains(r#""relation"."dest_id" = 1"#));
    assert!(sql[1].contains("IN (1, 99)"));

    let expected = [
        (0..1, ErrorType::SiteMemberRelation),
        (1..2, ErrorType::SiteMembership),
    ];
    assert_failures(&script, expected, history).await;
}

#[tokio::test]
async fn membership_history_of_a_newcomer_is_empty() {
    let (view, _) = Script::default().no_rows().run(history).await;
    let expected = MembershipHistoryView {
        user_id: USER,
        site_id: Some(1),
        entries: Vec::new(),
    };
    assert_eq!(view.unwrap(), expected);
}
