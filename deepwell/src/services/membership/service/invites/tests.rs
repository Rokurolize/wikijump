/*
 * services/membership/service/invites/tests.rs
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
    IP, USER, admitting, assert_failures, fingerprint, member, renderer_action,
    renderer_request, site_ban, writes,
};
use super::*;
use crate::models::site::Model as SiteModel;
use crate::models::user::Model as UserModel;
use crate::models::{relation, wikidot_user};
use crate::services::context::test_state::{sample_site, sample_user};
use crate::services::relation::UserBlockData;
use crate::services::user::test_support::Script;
use crate::types::{RelationObjectType, RelationType};
use std::collections::BTreeMap;
use time::OffsetDateTime;

const SENDER: i64 = 9;
const TOKEN: &str = "0123456789abcdefABCD";

fn invitation(email: &str) -> BTreeMap<&'static str, Value> {
    BTreeMap::from([
        ("invitation_id", Value::from(5i64)),
        ("site_id", Value::from(2i64)),
        ("sender_user_id", Value::from(SENDER)),
        ("recipient_name", Value::from("New Friend")),
        ("email", Value::from(email)),
        ("created_at", Value::from(OffsetDateTime::UNIX_EPOCH)),
    ])
}

fn invited_site() -> SiteModel {
    SiteModel {
        site_id: 2,
        slug: str!("club"),
        name: str!("The Club"),
        ..sample_site()
    }
}

fn deleted_site() -> SiteModel {
    SiteModel {
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..invited_site()
    }
}

fn deleted_user(user_id: i64) -> UserModel {
    UserModel {
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..sample_user(user_id)
    }
}

fn block(blocking_user_id: i64, blocked_user_id: i64) -> relation::Model {
    let metadata = UserBlockData {
        reason: String::new(),
    };
    relation::Model {
        relation_type: RelationType::UserBlock,
        dest_type: RelationObjectType::User,
        dest_id: blocked_user_id,
        metadata: serde_json::to_value(metadata).unwrap(),
        ..member(4, blocking_user_id)
    }
}

async fn invite(
    ctx: &ServiceContext<'_>,
    email: &str,
    recipient_name: &str,
) -> Result<(i64, String)> {
    let input = CreateMembershipEmailInvitation {
        site_id: 1,
        sender_user_id: SENDER,
        email,
        recipient_name,
        message: "join us",
        to_contacts: true,
    };
    MembershipService::create_email_invitation(ctx, input).await
}

async fn invite_friend(ctx: &ServiceContext<'_>) -> Result<(i64, String)> {
    invite(ctx, " user@example.com ", " New Friend ").await
}

fn inviting_a_user() -> Script {
    Script::default()
        .rows([sample_user(USER)])
        .no_rows()
        .no_rows()
        .value("invitation_id", 5i64)
}

#[tokio::test]
async fn an_invitation_stores_only_the_digest_of_its_token() {
    let to_stranger = Script::default().no_rows().value("invitation_id", 5i64);
    for script in [inviting_a_user(), to_stranger] {
        let (output, sql) = script.run(invite_friend).await;
        let (invitation_id, token) = output.unwrap();
        assert_eq!(invitation_id, 5);
        assert_eq!(token.len(), 20);
        assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));

        assert!(sql[0].contains(r#""user"."email" = 'user@example.com'"#));
        let insert = sql.last().unwrap();
        let digest = hex::encode(Sha256::digest(token.as_bytes()));
        let recipient = "'user@example.com', 'New Friend', 'join us', TRUE";
        assert!(insert.contains("INSERT INTO membership_email_invitation"));
        assert!(insert.contains(&format!("(1, 9, '{digest}', {recipient})")));
        assert!(!insert.contains(&token));
    }
}

#[tokio::test]
async fn invitation_tokens_are_not_reused() {
    let (first, _) = inviting_a_user().run(invite_friend).await;
    let (second, _) = inviting_a_user().run(invite_friend).await;
    assert_ne!(first.unwrap().1, second.unwrap().1);
}

#[tokio::test]
async fn an_invitation_needs_an_address_and_a_name() {
    for (email, name) in [("", "Friend"), (" \t", "Friend"), ("a@example.com", " ")] {
        let (output, _) = Script::default()
            .run(async |ctx| invite(ctx, email, name).await)
            .await;
        assert_eq!(output.unwrap_err().error_type, ErrorType::BadRequest);
    }
}

#[tokio::test]
async fn a_block_in_either_direction_prevents_an_invitation() {
    let recipient = || Script::default().rows([sample_user(USER)]);
    for script in [
        recipient().rows([block(USER, SENDER)]),
        recipient().no_rows().rows([block(SENDER, USER)]),
    ] {
        let (output, sql) = script.run(invite_friend).await;
        assert_eq!(output.unwrap_err().error_type, ErrorType::UserBlockedUser);
        assert!(writes(&sql).is_empty());
    }
}

#[tokio::test]
async fn creating_an_invitation_reports_database_failures() {
    assert_failures(
        &inviting_a_user(),
        [
            (0..1, ErrorType::User),
            (1..3, ErrorType::UserBlockRelation),
            (3..4, ErrorType::SiteMembership),
        ],
        invite_friend,
    )
    .await;

    let script = Script::default().no_rows().no_rows();
    let (output, _) = script.run(invite_friend).await;
    assert_eq!(output.unwrap_err().error_type, ErrorType::SiteMembership);
}

async fn resolve(
    ctx: &ServiceContext<'_>,
) -> Result<Option<MembershipEmailInvitationView>> {
    MembershipService::resolve_email_invitation(ctx, TOKEN).await
}

fn resolving() -> Script {
    Script::default()
        .rows([invitation("user@example.com")])
        .rows([invited_site()])
        .rows([sample_user(SENDER)])
}

#[tokio::test]
async fn an_open_invitation_shows_its_site_and_sender() {
    let (view, sql) = resolving().run(resolve).await;
    let expected = MembershipEmailInvitationView {
        invitation_id: 5,
        site_id: 2,
        site_name: str!("The Club"),
        site_slug: str!("club"),
        sender_user_id: SENDER,
        sender_user_name: str!("Example User"),
        sender_profile_url: str!("/-/user/example-user"),
        recipient_name: str!("New Friend"),
    };
    assert_eq!(view.unwrap(), Some(expected));
    let digest = hex::encode(Sha256::digest(TOKEN));
    let filter = format!("WHERE token_digest = '{digest}' AND accepted = FALSE");
    assert!(sql[0].ends_with(&filter));
    assert!(sql[1].contains(r#""site"."site_id" = 2"#));
}

#[tokio::test]
async fn an_invitation_without_a_live_site_and_sender_is_hidden() {
    let open = || Script::default().rows([invitation("user@example.com")]);
    for (case, script) in [
        ("unknown or accepted", Script::default().no_rows()),
        ("missing site", open().no_rows()),
        ("deleted site", open().rows([deleted_site()])),
        (
            "deleted sender",
            open().rows([invited_site()]).rows([deleted_user(SENDER)]),
        ),
    ] {
        let (view, _) = script.run(resolve).await;
        assert_eq!(view.unwrap(), None, "{case}");
    }
}

#[tokio::test]
async fn a_malformed_token_never_reaches_the_database() {
    for token in [
        "",
        &TOKEN[1..],
        "0123456789abcdefABCD0",
        "0123456789abcdefABCg",
        "0123456789abcdef AB'",
        "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
    ] {
        let (view, _) = Script::default()
            .run(async |ctx| {
                MembershipService::resolve_email_invitation(ctx, token).await
            })
            .await;
        assert_eq!(view.unwrap(), None, "{token}");
    }
}

#[tokio::test]
async fn resolving_an_invitation_reports_database_failures() {
    let expected = [(0..2, ErrorType::SiteMembership), (2..3, ErrorType::User)];
    assert_failures(&resolving(), expected, resolve).await;
}

async fn accept(ctx: &ServiceContext<'_>) -> Result<MembershipEmailInvitationOutcome> {
    let input = AcceptMembershipEmailInvitation {
        page_id: 10,
        last_revision_id: 20,
        action_index: 0,
        action_fingerprint: fingerprint("invitation"),
        hash: TOKEN.to_owned(),
        ip_address: IP,
    };
    MembershipService::accept_email_invitation(ctx, input).await
}

fn accepting(email: &str) -> Script {
    let invited = renderer_action(sample_site())
        .rows([invitation(email)])
        .rows([sample_user(USER)])
        .no_rows();
    admitting(invited).rows([invited_site()]).affected(1)
}

#[tokio::test]
async fn accepting_joins_the_inviting_site_and_consumes_the_invitation() {
    for email in ["user@example.com", " USER@Example.com "] {
        let (outcome, sql) = accepting(email).run(accept).await;
        let expected = MembershipEmailInvitationOutcome::Accepted {
            site_name: str!("The Club"),
            site_slug: str!("club"),
        };
        assert_eq!(outcome.unwrap(), expected, "{email}");
        assert!(sql[13].ends_with("AND accepted = FALSE FOR UPDATE"));

        let writes = writes(&sql);
        assert_eq!(writes.len(), 3);
        assert!(writes[0].contains("'member', 'site', 2, 'user', 42, "));
        assert!(writes[0].contains(r#"{"cause":"invitation","user_id":9}"#));
        assert!(writes[1].contains("'site_member.join'"));
        assert!(writes[2].starts_with("UPDATE membership_email_invitation"));
        assert!(writes[2].contains("SET accepted = TRUE"));
        assert!(writes[2].contains("WHERE invitation_id = 5 AND accepted = FALSE"));
    }
}

#[tokio::test]
async fn only_the_invited_newcomer_can_use_an_invitation() {
    let wikidot_user = wikidot_user::Model {
        user_id: 42,
        created_at: OffsetDateTime::UNIX_EPOCH,
        fetched_at: OffsetDateTime::UNIX_EPOCH,
        is_deleted: false,
        name: Some(str!("Example User")),
        slug: Some(str!("example-user")),
        avatar_s3_hash: None,
        real_name: None,
        gender: None,
        birthday: None,
        location: None,
        biography: None,
        website: None,
        karma: 0,
        is_pro: false,
    };
    let unlocked = || renderer_action(sample_site());
    let invited = || unlocked().rows([invitation("user@example.com")]);
    for (case, script, expected) in [
        (
            "used token",
            unlocked().no_rows(),
            MembershipEmailInvitationOutcome::Unavailable,
        ),
        (
            "invitation of someone else",
            unlocked()
                .rows([invitation("other@example.com")])
                .rows([sample_user(USER)]),
            MembershipEmailInvitationOutcome::Unavailable,
        ),
        (
            "Wikidot account without an address",
            invited().no_rows().rows([wikidot_user]),
            MembershipEmailInvitationOutcome::Unavailable,
        ),
        (
            "member",
            invited().rows([sample_user(USER)]).rows([member(3, USER)]),
            MembershipEmailInvitationOutcome::AlreadyMember,
        ),
    ] {
        let (outcome, sql) = script.run(accept).await;
        assert_eq!(outcome.unwrap(), expected, "{case}");
        assert!(writes(&sql).is_empty(), "{case}");
    }
}

#[tokio::test]
async fn an_invitation_does_not_lift_a_ban_or_replace_the_page_control() {
    let banned = renderer_action(sample_site())
        .rows([invitation("user@example.com")])
        .rows([sample_user(USER)])
        .no_rows()
        .rows([site_ban(USER, None)]);
    let elsewhere = Script::default().request(renderer_request()).no_rows();
    for (script, expected) in [
        (banned, ErrorType::SiteMemberRelation),
        (elsewhere, ErrorType::PermissionDenied),
    ] {
        let (outcome, sql) = script.run(accept).await;
        assert_eq!(outcome.unwrap_err().error_type, expected);
        assert!(writes(&sql).is_empty());
    }
}

#[tokio::test]
async fn accepting_an_invitation_reports_database_failures() {
    let script = accepting("user@example.com");
    assert_failures(
        &script,
        [
            (0..13, ErrorType::PermissionDenied),
            (13..14, ErrorType::SiteMembership),
            (14..15, ErrorType::User),
            (15..16, ErrorType::Relation),
            (16..17, ErrorType::SiteMemberRelation),
            (18..19, ErrorType::DatabaseQuery),
            (19..22, ErrorType::SiteMemberRelation),
            (22..24, ErrorType::SiteMembership),
        ],
        accept,
    )
    .await;
}

#[tokio::test]
async fn an_invitation_to_a_vanished_site_is_an_error() {
    let invited = renderer_action(sample_site())
        .rows([invitation("user@example.com")])
        .rows([sample_user(USER)])
        .no_rows();
    let (outcome, _) = admitting(invited).no_rows().run(accept).await;
    let error = outcome.unwrap_err();
    assert_eq!(error.error_type, ErrorType::SiteMembership);
    assert!(error.message.contains("no longer exists"));
}

async fn sender(ctx: &ServiceContext<'_>) -> Result<Option<i64>> {
    MembershipService::email_invitation_sender(ctx, 1, 5).await
}

#[tokio::test]
async fn the_sender_is_looked_up_within_the_site() {
    let known = Script::default().value("sender_user_id", SENDER);
    known
        .assert_failures_surface(ErrorType::SiteMembership, sender)
        .await;
    let unknown = Script::default().no_rows();
    for (script, expected) in [(known, Some(SENDER)), (unknown, None)] {
        let (user_id, sql) = script.run(sender).await;
        assert_eq!(user_id.unwrap(), expected);
        assert!(sql[0].ends_with("WHERE invitation_id = 5 AND site_id = 1"));
    }
}

async fn cancel(ctx: &ServiceContext<'_>) -> Result<bool> {
    MembershipService::cancel_email_invitation(ctx, 1, 5).await
}

#[tokio::test]
async fn cancelling_deletes_only_the_invitation_of_that_site() {
    for (deleted, expected) in [(1, true), (0, false)] {
        let script = Script::default().affected(deleted);
        let (cancelled, sql) = script.run(cancel).await;
        assert_eq!(cancelled.unwrap(), expected);
        assert!(sql[0].starts_with("DELETE FROM membership_email_invitation"));
        assert!(sql[0].ends_with("WHERE invitation_id = 5 AND site_id = 1"));
    }
    Script::default()
        .affected(1)
        .assert_failures_surface(ErrorType::SiteMembership, cancel)
        .await;
}

async fn list(
    ctx: &ServiceContext<'_>,
) -> Result<Vec<MembershipEmailInvitationListView>> {
    MembershipService::list_email_invitations(ctx, 1).await
}

#[tokio::test]
async fn open_invitations_are_listed_with_the_sender_when_still_known() {
    for (user, sender_user_name) in [
        (sample_user(SENDER), "Example User"),
        (deleted_user(SENDER), ""),
    ] {
        let script = Script::default()
            .rows([invitation("friend@example.com")])
            .rows([user]);
        let (invitations, sql) = script.run(list).await;
        let expected = MembershipEmailInvitationListView {
            invitation_id: 5,
            site_id: 1,
            email: str!("friend@example.com"),
            recipient_name: str!("New Friend"),
            sender_user_name: sender_user_name.to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
        };
        assert_eq!(invitations.unwrap(), [expected]);
        assert!(sql[0].contains("WHERE site_id = 1 AND accepted = FALSE"));
        assert!(sql[0].contains("ORDER BY created_at DESC, invitation_id DESC"));
    }
}

#[tokio::test]
async fn listing_invitations_reports_database_failures() {
    let script = Script::default()
        .rows([invitation("friend@example.com")])
        .rows([sample_user(SENDER)]);
    let expected = [(0..1, ErrorType::SiteMembership), (1..2, ErrorType::User)];
    assert_failures(&script, expected, list).await;
}
