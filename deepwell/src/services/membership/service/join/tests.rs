/*
 * services/membership/service/join/tests.rs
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
    IP, USER, active_application, active_relation, admitting, assert_failures,
    fingerprint, member, page_grant, renderer_action, renderer_request, site_ban,
    site_role, viewer, writes,
};
use super::*;
use crate::error::prelude::ErrorType;
use crate::models::{page, page_revision, site_username_rule};
use crate::services::context::RequestContext;
use crate::services::context::test_state::{
    sample_page, sample_revision, sample_site, sample_text, sample_user,
};
use crate::services::user::test_support::Script;
use crate::types::AccessPolicy;
use crate::utils::now;
use time::OffsetDateTime;

async fn authorize(ctx: &ServiceContext<'_>) -> Result<(SiteModel, i64)> {
    MembershipService::authorize_renderer_action(
        ctx,
        10,
        20,
        MembershipActionKind::Join,
        0,
        &fingerprint("join"),
    )
    .await
}

fn visitor() -> Script {
    Script::default()
        .request(renderer_request())
        .rows([sample_page()])
        .rows([sample_page()])
}

#[tokio::test]
async fn authorization_locks_the_site_and_the_page_before_it_trusts_the_control() {
    let (output, sql) = renderer_action(sample_site()).run(authorize).await;
    let (site, actor_user_id) = output.unwrap();
    assert_eq!((site.site_id, actor_user_id), (1, USER));
    assert!(sql[9].contains(r#""site"."site_id" = 1"#));
    assert!(sql[9].ends_with("FOR UPDATE"));
    assert!(sql[10].contains(r#""page"."page_id" = 10"#));
    assert!(sql[10].ends_with("FOR UPDATE"));
    assert!(writes(&sql).is_empty());
}

#[tokio::test]
async fn authorization_reports_every_database_failure_as_a_denial() {
    renderer_action(sample_site())
        .assert_failures_surface(ErrorType::PermissionDenied, authorize)
        .await;
}

#[tokio::test]
async fn authorization_refuses_visitors_who_may_not_view_the_page() {
    let request = |request| Script::default().request(request);
    let private_site = SiteModel {
        access_policy: AccessPolicy::Private,
        ..sample_site()
    };
    let cases = [
        (
            "request without a site",
            request(RequestContext {
                site_id: None,
                ..renderer_request()
            }),
        ),
        (
            "request without a page",
            request(RequestContext {
                page_reference: None,
                ..renderer_request()
            }),
        ),
        (
            "anonymous visitor",
            request(RequestContext {
                user_id: None,
                ..renderer_request()
            })
            .rows([sample_page()]),
        ),
        ("unknown page", request(renderer_request()).no_rows()),
        (
            "visitor without any grant",
            visitor()
                .no_rows()
                .no_rows()
                .rows([site_role(2, "registered")])
                .no_rows()
                .no_rows(),
        ),
        (
            "visitor who may only edit",
            visitor()
                .no_rows()
                .no_rows()
                .rows([site_role(2, "registered")])
                .no_rows()
                .rows([page_grant(Action::Edit)])
                .rows([sample_site()])
                .no_rows(),
        ),
        (
            "banned visitor",
            visitor()
                .rows([site_ban(USER, None)])
                .rows([site_role(2, "banned")])
                .no_rows()
                .no_rows(),
        ),
        (
            "outsider on a private site",
            visitor()
                .no_rows()
                .no_rows()
                .rows([site_role(2, "registered")])
                .no_rows()
                .rows([page_grant(Action::View)])
                .rows([private_site])
                .no_rows(),
        ),
    ];
    for (case, script) in cases {
        let (output, sql) = script.run(authorize).await;
        let error = output.unwrap_err();
        assert_eq!(error.error_type, ErrorType::PermissionDenied, "{case}");
        assert!(writes(&sql).is_empty(), "{case}");
    }
}

#[tokio::test]
async fn authorization_refuses_a_page_that_changed_since_it_was_rendered() {
    let locked_site = || viewer().rows([sample_site()]);
    let deleted_page = page::Model {
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..sample_page()
    };
    let moved_page = page::Model {
        site_id: 2,
        ..sample_page()
    };
    let edited_page = page::Model {
        latest_revision_id: Some(21),
        ..sample_page()
    };
    let newer_revision = page_revision::Model {
        revision_id: 21,
        ..sample_revision()
    };
    let locked_page = || locked_site().rows([sample_page()]);
    let cases = [
        ("missing site", viewer().no_rows()),
        ("missing page", locked_site().no_rows()),
        ("deleted page", locked_site().rows([deleted_page])),
        ("page of another site", locked_site().rows([moved_page])),
        ("edited page", locked_site().rows([edited_page])),
        ("missing revision", locked_page().no_rows()),
        ("newer revision", locked_page().rows([newer_revision])),
        (
            "missing source",
            locked_page().rows([sample_revision()]).no_rows(),
        ),
        (
            "source without the control",
            locked_page()
                .rows([sample_revision()])
                .rows([sample_text("plain text")]),
        ),
    ];
    for (case, script) in cases {
        let (output, _) = script.run(authorize).await;
        let error = output.unwrap_err();
        assert_eq!(error.error_type, ErrorType::PermissionDenied, "{case}");
    }
}

#[tokio::test]
async fn authorization_refuses_claims_that_do_not_match_the_rendered_control() {
    let whole = || renderer_action(sample_site());
    let until_page_lock = viewer().rows([sample_site()]).rows([sample_page()]);
    let join = fingerprint("join");
    for (case, script, page_id, revision_id, index, claimed) in [
        ("another page", viewer(), 11, 20, 0, join.clone()),
        ("another revision", until_page_lock, 10, 19, 0, join.clone()),
        ("another position", whole(), 10, 20, 1, join),
        (
            "another control",
            whole(),
            10,
            20,
            0,
            fingerprint("password"),
        ),
        ("no fingerprint", whole(), 10, 20, 0, String::new()),
    ] {
        let (output, _) = script
            .run(async |ctx| {
                MembershipService::authorize_renderer_action(
                    ctx,
                    page_id,
                    revision_id,
                    MembershipActionKind::Join,
                    index,
                    &claimed,
                )
                .await
            })
            .await;
        let error = output.unwrap_err();
        assert_eq!(error.error_type, ErrorType::PermissionDenied, "{case}");
    }
}

#[tokio::test]
async fn actor_state_ranks_a_ban_over_membership_and_membership_over_an_application() {
    let yesterday = now().date().previous_day();
    let applied = |status| {
        Script::default()
            .no_rows()
            .no_rows()
            .rows([active_application(status)])
    };
    let metadata = serde_json::json!({"status": "lost"});
    let unreadable = active_relation(8, RelationType::SiteApplication, USER, &metadata);
    let cases = [
        (
            "banned",
            Script::default().rows([site_ban(USER, None)]),
            JoinActorState::Banned,
        ),
        (
            "member whose ban ended",
            Script::default()
                .rows([site_ban(USER, yesterday)])
                .rows([member(3, USER)]),
            JoinActorState::Member,
        ),
        (
            "pending",
            applied(MembershipApplicationStatus::Pending),
            JoinActorState::Pending,
        ),
        (
            "accepted",
            applied(MembershipApplicationStatus::Accepted),
            JoinActorState::Pending,
        ),
        (
            "declined",
            applied(MembershipApplicationStatus::Declined),
            JoinActorState::Eligible,
        ),
        (
            "withdrawn",
            applied(MembershipApplicationStatus::Withdrawn),
            JoinActorState::Eligible,
        ),
        (
            "unreadable application",
            Script::default().no_rows().no_rows().rows([unreadable]),
            JoinActorState::Pending,
        ),
        (
            "newcomer",
            Script::default().no_rows().no_rows().no_rows(),
            JoinActorState::Eligible,
        ),
    ];
    for (case, script, expected) in cases {
        let (state, sql) = script
            .run(async |ctx| MembershipService::actor_state(ctx, 1, Some(USER)).await)
            .await;
        assert_eq!(state.unwrap(), expected, "{case}");
        for sql in sql {
            assert!(sql.contains(r#""relation"."dest_id" = 1"#), "{case}");
            assert!(sql.contains(r#""relation"."from_id" = 42"#), "{case}");
        }
    }
}

#[tokio::test]
async fn anonymous_visitors_and_the_platform_admin_need_no_lookup() {
    for (user_id, expected) in [
        (None, JoinActorState::Anonymous),
        (Some(ADMIN_USER_ID), JoinActorState::Admin),
    ] {
        let (state, _) = Script::default()
            .run(async |ctx| MembershipService::actor_state(ctx, 1, user_id).await)
            .await;
        assert_eq!(state.unwrap(), expected);
    }
}

#[tokio::test]
async fn actor_state_reports_database_failures() {
    assert_failures(
        &Script::default().no_rows().no_rows().no_rows(),
        [
            (0..1, ErrorType::SiteBanRelation),
            (1..3, ErrorType::Relation),
        ],
        async |ctx| MembershipService::actor_state(ctx, 1, Some(USER)).await,
    )
    .await;
}

async fn join(ctx: &ServiceContext<'_>) -> Result<MembershipJoinOutcome> {
    let input = JoinMembership {
        page_id: 10,
        last_revision_id: 20,
        action_index: 0,
        action_fingerprint: fingerprint("join"),
        ip_address: IP,
    };
    MembershipService::join(ctx, input).await
}

fn join_attempt(attempts: i64) -> Script {
    renderer_action(sample_site()).value("attempts", attempts)
}

fn joining() -> Script {
    admitting(join_attempt(10).no_rows().no_rows().no_rows())
}

#[tokio::test]
async fn joining_an_open_site_records_a_self_joined_member() {
    let (outcome, sql) = joining().run(join).await;
    assert_eq!(outcome.unwrap(), MembershipJoinOutcome::Joined);
    assert!(sql[13].contains("'membership-self-join', 1, 42"));
    let writes = writes(&sql);
    assert_eq!(writes.len(), 2);
    assert!(writes[0].starts_with(r#"INSERT INTO "relation""#));
    assert!(writes[0].contains("'member', 'site', 1, 'user', 42, "));
    assert!(writes[0].contains(r#""cause":"self_joined""#));
    assert!(writes[1].contains("'site_member.join'"));
}

#[tokio::test]
async fn joining_reports_database_failures() {
    assert_failures(
        &joining(),
        [
            (0..14, ErrorType::PermissionDenied),
            (14..15, ErrorType::SiteBanRelation),
            (15..17, ErrorType::Relation),
            (17..18, ErrorType::PermissionDenied),
            (19..23, ErrorType::PermissionDenied),
        ],
        join,
    )
    .await;
}

#[tokio::test]
async fn joining_is_refused_without_adding_a_member() {
    let closed_site = SiteModel {
        membership_by_application: true,
        ..sample_site()
    };
    let username_rule = site_username_rule::Model {
        rule_id: 1,
        site_id: 1,
        match_kind: str!("prefix"),
        pattern: str!("example"),
        case_sensitive: false,
        reason: str!("reserved"),
        created_by: 9,
        created_at: OffsetDateTime::UNIX_EPOCH,
        deleted_at: None,
    };
    let pending = active_application(MembershipApplicationStatus::Pending);
    for (case, script) in [
        ("site by application", renderer_action(closed_site)),
        ("eleventh attempt", join_attempt(11)),
        ("banned", join_attempt(1).rows([site_ban(USER, None)])),
        (
            "pending application",
            join_attempt(1).no_rows().no_rows().rows([pending]),
        ),
        (
            "forbidden username",
            join_attempt(1)
                .no_rows()
                .no_rows()
                .no_rows()
                .no_rows()
                .rows([sample_user(USER)])
                .rows([username_rule]),
        ),
    ] {
        let (outcome, sql) = script.run(join).await;
        let error = outcome.unwrap_err();
        assert_eq!(error.error_type, ErrorType::PermissionDenied, "{case}");
        assert!(writes(&sql).is_empty(), "{case}");
    }
}

#[tokio::test]
async fn joining_twice_adds_no_second_membership() {
    let script = join_attempt(2).no_rows().rows([member(3, USER)]);
    let (outcome, sql) = script.run(join).await;
    assert_eq!(outcome.unwrap(), MembershipJoinOutcome::AlreadyMember);
    assert!(writes(&sql).is_empty());
}

const PASSWORD: &str = "open sesame";

async fn submit(
    ctx: &ServiceContext<'_>,
    password: &str,
) -> Result<MembershipPasswordOutcome> {
    let input = SubmitMembershipPassword {
        page_id: 10,
        last_revision_id: 20,
        action_index: 0,
        action_fingerprint: fingerprint("password"),
        password: password.to_owned(),
        ip_address: IP,
    };
    MembershipService::submit_password(ctx, input).await
}

async fn submit_password(ctx: &ServiceContext<'_>) -> Result<MembershipPasswordOutcome> {
    submit(ctx, PASSWORD).await
}

fn password_attempt(attempts: i64, hash: Option<String>) -> Script {
    let site = SiteModel {
        membership_by_password: true,
        membership_password_hash: hash,
        ..sample_site()
    };
    renderer_action(site).value("attempts", attempts)
}

fn password_hash() -> Option<String> {
    Some(PasswordService::new_hash(PASSWORD).unwrap())
}

fn joining_by_password() -> Script {
    let application = || active_application(MembershipApplicationStatus::Pending);
    admitting(password_attempt(10, password_hash()).no_rows().no_rows())
        .rows([application()])
        .rows([application()])
        .rows([application()])
}

#[tokio::test]
async fn the_right_password_admits_the_user_and_closes_their_application() {
    let (outcome, sql) = joining_by_password().run(submit_password).await;
    assert_eq!(outcome.unwrap(), MembershipPasswordOutcome::Joined);
    assert!(sql[13].contains("'membership-password', 1, 42"));
    let writes = writes(&sql);
    assert_eq!(writes.len(), 3);
    assert!(writes[0].contains("'member', 'site', 1, 'user', 42, "));
    assert!(writes[0].contains(r#""cause":"password""#));
    assert!(writes[1].contains("'site_member.join'"));
    assert!(writes[2].starts_with(r#"UPDATE "relation" SET "deleted_by" = 42"#));
    assert!(writes[2].contains(r#""relation"."relation_id" = 8"#));
}

#[tokio::test]
async fn the_right_password_needs_no_application() {
    let attempt = password_attempt(1, password_hash()).no_rows().no_rows();
    let script = admitting(attempt).no_rows();
    let (outcome, sql) = script.run(submit_password).await;
    assert_eq!(outcome.unwrap(), MembershipPasswordOutcome::Joined);
    assert_eq!(writes(&sql).len(), 2);
}

#[tokio::test]
async fn joining_by_password_reports_database_failures() {
    assert_failures(
        &joining_by_password(),
        [
            (0..14, ErrorType::PermissionDenied),
            (14..15, ErrorType::Relation),
            (15..16, ErrorType::SiteBanRelation),
            (16..17, ErrorType::PermissionDenied),
            (18..22, ErrorType::PermissionDenied),
            (22..23, ErrorType::Relation),
            (23..25, ErrorType::PermissionDenied),
        ],
        submit_password,
    )
    .await;
}

#[tokio::test]
async fn a_password_that_does_not_match_the_stored_hash_admits_nobody() {
    for (password, hash) in [
        ("", password_hash()),
        ("Open Sesame", password_hash()),
        ("open sesame ", password_hash()),
        (PASSWORD, Some(str!("not a hash"))),
    ] {
        let (outcome, sql) = password_attempt(1, hash)
            .no_rows()
            .no_rows()
            .run(async |ctx| submit(ctx, password).await)
            .await;
        let outcome = outcome.unwrap();
        assert_eq!(outcome, MembershipPasswordOutcome::WrongPassword);
        assert!(writes(&sql).is_empty(), "{password}");
    }
}

#[tokio::test]
async fn the_right_password_does_not_override_other_refusals() {
    for (case, script) in [
        ("site without password", renderer_action(sample_site())),
        ("eleventh attempt", password_attempt(11, password_hash())),
        (
            "banned",
            password_attempt(1, password_hash())
                .no_rows()
                .rows([site_ban(USER, None)]),
        ),
        (
            "no password set",
            password_attempt(1, None).no_rows().no_rows(),
        ),
    ] {
        let (outcome, sql) = script.run(submit_password).await;
        let error = outcome.unwrap_err();
        assert_eq!(error.error_type, ErrorType::PermissionDenied, "{case}");
        assert!(writes(&sql).is_empty(), "{case}");
    }
}

#[tokio::test]
async fn a_member_who_submits_the_password_stays_a_member() {
    let script = password_attempt(1, password_hash()).rows([member(3, USER)]);
    let (outcome, sql) = script.run(submit_password).await;
    let outcome = outcome.unwrap();
    assert_eq!(outcome, MembershipPasswordOutcome::AlreadyMember);
    assert!(writes(&sql).is_empty());
}
