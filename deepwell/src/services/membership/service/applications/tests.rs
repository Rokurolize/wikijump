/*
 * services/membership/service/applications/tests.rs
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
    IP, USER, active_application, active_relation, admitting, application_data,
    assert_failures, fingerprint, member, rename, renderer_action, site_ban,
    site_relation, writes,
};
use super::*;
use crate::models::site::Model as SiteModel;
use crate::models::user::Model as UserModel;
use crate::services::context::test_state::{sample_site, sample_user};
use crate::services::user::test_support::Script;
use serde_json::json;
use time::{Date, Duration, Month};

const REVIEWER: i64 = 9;

fn application_site() -> SiteModel {
    SiteModel {
        membership_by_application: true,
        ..sample_site()
    }
}

fn unreadable_application() -> RelationModel {
    let metadata = json!({"status": "lost"});
    active_relation(8, RelationType::SiteApplication, USER, &metadata)
}

fn lifted_ban() -> RelationModel {
    let metadata = site_ban(USER, None).metadata;
    site_relation(5, RelationType::SiteBan, USER, metadata)
}

fn application_input(comment: &str) -> SubmitMembershipApplication {
    SubmitMembershipApplication {
        page_id: 10,
        last_revision_id: 20,
        action_index: 0,
        action_fingerprint: fingerprint("application"),
        comment: comment.to_owned(),
        ip_address: Some(IP),
        required_page_read: false,
    }
}

async fn submit(ctx: &ServiceContext<'_>) -> Result<MembershipApplicationOutcome> {
    MembershipService::submit_application(ctx, application_input(" Let me in ")).await
}

/// The statements of an applicant who is no member, not banned, new to the site, and has the given earlier bans.
fn applying(site: SiteModel, earlier_bans: Vec<RelationModel>) -> Script {
    renderer_action(site)
        .no_rows()
        .no_rows()
        .no_rows()
        .rows(earlier_bans)
}

/// Adds the statements that store a first application and its audit event.
fn recording(script: Script) -> Script {
    let application = active_application(MembershipApplicationStatus::Pending);
    script.no_rows().rows([application]).value("event_id", 1i64)
}

#[tokio::test]
async fn a_first_application_waits_for_review() {
    let script = recording(applying(application_site(), Vec::new()));
    let (outcome, sql) = script.run(submit).await;
    assert_eq!(outcome.unwrap(), MembershipApplicationOutcome::Submitted);
    let writes = writes(&sql);
    assert_eq!(writes.len(), 2);
    assert!(writes[0].starts_with(r#"INSERT INTO "relation""#));
    assert!(writes[0].contains("'application', 'site', 1, 'user', 42, "));
    for field in [
        r#""status":"pending""#,
        r#""comment":"Let me in""#,
        r#""reviewed_by":null"#,
        r#""previously_banned":false"#,
        r#""prior_ban_count":0"#,
    ] {
        assert!(writes[0].contains(field), "{field}");
    }
    assert!(writes[0].contains("}', 42) RETURNING"));
    assert!(writes[1].contains("'site_application.submit'"));
    assert!(writes[1].contains("'submitted'"));
}

#[tokio::test]
async fn an_application_after_a_ban_is_flagged_for_the_reviewer() {
    let script = recording(applying(application_site(), vec![lifted_ban()]))
        .value("event_id", 2i64);
    let (outcome, sql) = script.run(submit).await;
    assert_eq!(outcome.unwrap(), MembershipApplicationOutcome::Submitted);
    let writes = writes(&sql);
    assert_eq!(writes.len(), 3);
    assert!(writes[0].contains(r#""previously_banned":true"#));
    assert!(writes[0].contains(r#""prior_ban_count":1"#));
    assert!(writes[2].contains("'site_application.previously_banned'"));
}

#[tokio::test]
async fn submitting_an_application_reports_database_failures() {
    let script = recording(applying(application_site(), vec![lifted_ban()]))
        .value("event_id", 2i64);
    assert_failures(
        &script,
        [
            (0..13, ErrorType::PermissionDenied),
            (13..14, ErrorType::Relation),
            (14..15, ErrorType::SiteBanRelation),
            (15..16, ErrorType::Relation),
            (16..17, ErrorType::SiteBanRelation),
            (17..19, ErrorType::PermissionDenied),
            (19..21, ErrorType::AuditLog),
        ],
        submit,
    )
    .await;
}

#[tokio::test]
async fn an_unmet_condition_answers_the_applicant_and_stores_nothing() {
    let reading_site = SiteModel {
        membership_required_read_page: Some(str!("guide:rules")),
        ..application_site()
    };
    let cooldown_site = SiteModel {
        membership_application_cooldown_days: Some(7),
        ..application_site()
    };
    let just_declined = MembershipApplicationData {
        reviewed_at: Some(now() - Duration::days(6)),
        ..application_data(MembershipApplicationStatus::Declined)
    };
    let just_declined =
        active_relation(8, RelationType::SiteApplication, USER, &just_declined);
    let applied = |site: SiteModel, application: RelationModel| {
        renderer_action(site)
            .no_rows()
            .no_rows()
            .rows([application])
    };
    let pending = active_application(MembershipApplicationStatus::Pending);
    let accepted = active_application(MembershipApplicationStatus::Accepted);
    for (comment, script, expected) in [
        (
            "I am a member",
            renderer_action(application_site()).rows([member(3, USER)]),
            MembershipApplicationOutcome::AlreadyMember,
        ),
        (
            "I skipped the rules",
            renderer_action(reading_site).no_rows(),
            MembershipApplicationOutcome::RequiredPageNotRead,
        ),
        (
            " \n ",
            renderer_action(application_site()).no_rows().no_rows(),
            MembershipApplicationOutcome::NoText,
        ),
        (
            "I am waiting",
            applied(application_site(), pending),
            MembershipApplicationOutcome::AlreadyApplied,
        ),
        (
            "I was accepted",
            applied(application_site(), accepted),
            MembershipApplicationOutcome::AlreadyApplied,
        ),
        (
            "I was declined six days ago",
            applied(cooldown_site, just_declined),
            MembershipApplicationOutcome::CooldownActive,
        ),
    ] {
        let input = application_input(comment);
        let (outcome, sql) = script
            .run(async |ctx| MembershipService::submit_application(ctx, input).await)
            .await;
        assert_eq!(outcome.unwrap(), expected, "{comment}");
        assert!(writes(&sql).is_empty(), "{comment}");
    }
}

#[tokio::test]
async fn an_application_is_refused_without_a_trace() {
    let long_comment = "x".repeat(2_001);
    for (comment, script, expected) in [
        (
            "this site takes no applications",
            renderer_action(sample_site()),
            ErrorType::PermissionDenied,
        ),
        (
            "I am banned",
            renderer_action(application_site())
                .no_rows()
                .rows([site_ban(USER, None)]),
            ErrorType::PermissionDenied,
        ),
        (
            long_comment.as_str(),
            renderer_action(application_site()).no_rows().no_rows(),
            ErrorType::BadRequest,
        ),
    ] {
        let input = application_input(comment);
        let (outcome, sql) = script
            .run(async |ctx| MembershipService::submit_application(ctx, input).await)
            .await;
        assert_eq!(outcome.unwrap_err().error_type, expected, "{comment}");
        assert!(writes(&sql).is_empty(), "{comment}");
    }
}

#[tokio::test]
async fn a_finished_application_can_be_replaced_once_the_requirements_are_met() {
    let strict_site = SiteModel {
        membership_required_read_page: Some(str!("guide:rules")),
        membership_application_cooldown_days: Some(7),
        ..application_site()
    };
    for (case, earlier) in [
        (
            "declined long ago",
            active_application(MembershipApplicationStatus::Declined),
        ),
        (
            "withdrawn",
            active_application(MembershipApplicationStatus::Withdrawn),
        ),
        ("unreadable", unreadable_application()),
    ] {
        let script = renderer_action(strict_site.clone())
            .no_rows()
            .no_rows()
            .rows([earlier.clone()])
            .no_rows()
            .rows([earlier.clone()])
            .rows([earlier])
            .rows([active_application(MembershipApplicationStatus::Pending)])
            .value("event_id", 1i64);
        let input = SubmitMembershipApplication {
            ip_address: None,
            required_page_read: true,
            ..application_input("Let me in")
        };
        let (outcome, sql) = script
            .run(async |ctx| MembershipService::submit_application(ctx, input).await)
            .await;
        let outcome = outcome.unwrap();
        assert_eq!(outcome, MembershipApplicationOutcome::Submitted, "{case}");
        let replace = r#"UPDATE "relation" SET "overwritten_by" = 42"#;
        assert!(sql[18].starts_with(replace), "{case}");
        assert!(
            sql[18].contains(r#""relation"."relation_id" = 8"#),
            "{case}"
        );
        assert!(sql[19].contains(r#""status":"pending""#), "{case}");
    }
}

fn january_first(years_from_now: i32) -> Date {
    let year = now().year() + years_from_now;
    Date::from_calendar_date(year, Month::January, 1).unwrap()
}

fn adults_only(birthday: Option<Date>) -> Script {
    let site = SiteModel {
        membership_minimum_age: Some(18),
        ..application_site()
    };
    applying(site, vec![lifted_ban()]).rows([UserModel {
        birthday,
        ..sample_user(USER)
    }])
}

fn underage_application() -> Script {
    let banned = adults_only(Some(january_first(-10)))
        .no_rows()
        .no_rows()
        .no_rows()
        .rows([site_ban(USER, None)])
        .value("event_id", 1i64)
        .no_rows();
    recording(banned).value("event_id", 3i64)
}

#[tokio::test]
async fn an_underage_applicant_is_declined_and_banned_until_old_enough() {
    let (outcome, sql) = underage_application().run(submit).await;
    let outcome = outcome.unwrap();
    assert_eq!(outcome, MembershipApplicationOutcome::UnderageTempBanned);

    let writes = writes(&sql);
    assert_eq!(writes.len(), 5);
    assert!(writes[0].contains("'ban', 'site', 1, 'user', 42, "));
    assert!(writes[0].contains(r#""age_requirement_ban":true"#));
    assert!(writes[0].contains(&format!("}}', {SYSTEM_USER_ID}) RETURNING")));
    assert!(writes[1].contains("'site_ban.create'"));
    assert!(writes[1].contains(&format!("'{}'", january_first(8))));
    assert!(writes[2].contains("'application', 'site', 1, 'user', 42, "));
    for field in [
        r#""status":"declined""#,
        r#""reviewed_by":-2"#,
        "minimum age requirement (18).",
        r#""prior_ban_count":1"#,
    ] {
        assert!(writes[2].contains(field), "{field}");
    }
    assert!(!writes[2].contains("Automatic age-requirement ban until"));
    assert!(writes[3].contains("'site_application.submit'"));
    assert!(writes[3].contains("'underage_temp_banned'"));
    assert!(writes[4].contains("'site_application.previously_banned'"));
}

#[tokio::test]
async fn an_underage_application_reports_database_failures() {
    assert_failures(
        &underage_application(),
        [
            (17..18, ErrorType::User),
            (18..26, ErrorType::PermissionDenied),
            (26..28, ErrorType::AuditLog),
        ],
        submit,
    )
    .await;
}

#[tokio::test]
async fn adults_and_applicants_of_unknown_age_pass_the_age_requirement() {
    for birthday in [Some(january_first(-18)), None] {
        let script = recording(adults_only(birthday)).value("event_id", 2i64);
        let (outcome, sql) = script.run(submit).await;
        let outcome = outcome.unwrap();
        assert_eq!(outcome, MembershipApplicationOutcome::Submitted);
        assert!(!writes(&sql).iter().any(|sql| sql.contains("'ban'")));
    }
}

fn passcode_site() -> SiteModel {
    SiteModel {
        membership_application_passcode: Some(str!("blue owl")),
        membership_application_decline_message: Some(str!("Read the guide.")),
        ..application_site()
    }
}

#[tokio::test]
async fn an_application_without_the_passcode_is_declined_by_the_system() {
    let script = recording(applying(passcode_site(), Vec::new()));
    let (outcome, sql) = script.run(submit).await;
    assert_eq!(outcome.unwrap(), MembershipApplicationOutcome::Declined);
    let writes = writes(&sql);
    assert_eq!(writes.len(), 2);
    for field in [
        r#""status":"declined""#,
        r#""reply":"Read the guide.""#,
        r#""reviewed_by":-2"#,
    ] {
        assert!(writes[0].contains(field), "{field}");
    }
    assert!(!writes[0].contains("blue owl"));
    assert!(writes[1].contains("'declined'"));

    let expected = [
        (17..19, ErrorType::PermissionDenied),
        (19..20, ErrorType::AuditLog),
    ];
    assert_failures(&script, expected, submit).await;
}

#[tokio::test]
async fn an_application_with_the_passcode_waits_for_review() {
    let input = application_input("I saw the Blue  Owl");
    let (outcome, sql) = recording(applying(passcode_site(), Vec::new()))
        .run(async |ctx| MembershipService::submit_application(ctx, input).await)
        .await;
    assert_eq!(outcome.unwrap(), MembershipApplicationOutcome::Submitted);
    assert!(writes(&sql)[0].contains(r#""status":"pending""#));
}

async fn withdraw(ctx: &ServiceContext<'_>) -> Result<bool> {
    MembershipService::withdraw_application(ctx, 1, USER, IP).await
}

fn withdrawing() -> Script {
    let pending = || active_application(MembershipApplicationStatus::Pending);
    Script::default()
        .rows([pending()])
        .rows([pending()])
        .rows([pending()])
        .rows([pending()])
        .value("event_id", 1i64)
}

#[tokio::test]
async fn withdrawing_replaces_the_pending_application_and_keeps_its_text() {
    let (withdrawn, sql) = withdrawing().run(withdraw).await;
    assert!(withdrawn.unwrap());
    let writes = writes(&sql);
    assert_eq!(writes.len(), 3);
    assert!(writes[0].starts_with(r#"UPDATE "relation" SET "overwritten_by" = 42"#));
    assert!(writes[1].contains("'application', 'site', 1, 'user', 42, "));
    for field in [
        r#""status":"withdrawn""#,
        r#""comment":"first attempt""#,
        r#""reviewed_by":42"#,
        r#""prior_ban_count":2"#,
    ] {
        assert!(writes[1].contains(field), "{field}");
    }
    assert!(writes[2].contains("'site_application.withdraw'"));
}

#[tokio::test]
async fn only_a_pending_application_can_be_withdrawn() {
    let applied = |application: RelationModel| Script::default().rows([application]);
    for script in [
        Script::default().no_rows(),
        applied(unreadable_application()),
        applied(active_application(MembershipApplicationStatus::Accepted)),
        applied(active_application(MembershipApplicationStatus::Declined)),
        applied(active_application(MembershipApplicationStatus::Withdrawn)),
    ] {
        let (withdrawn, _) = script.run(withdraw).await;
        assert!(!withdrawn.unwrap());
    }
}

#[tokio::test]
async fn withdrawing_reports_database_failures() {
    let expected = [(0..4, ErrorType::Relation), (4..5, ErrorType::AuditLog)];
    assert_failures(&withdrawing(), expected, withdraw).await;
}

async fn get(ctx: &ServiceContext<'_>) -> Result<Option<MembershipApplicationView>> {
    MembershipService::get_user_application(ctx, 1, USER).await
}

#[tokio::test]
async fn an_applicant_sees_their_application_without_the_history() {
    let declined = active_application(MembershipApplicationStatus::Declined);
    let known = Script::default()
        .rows([declined.clone()])
        .rows([sample_user(USER)]);
    let unknown = Script::default().rows([declined]).no_rows().no_rows();
    for (script, user_name) in [(known.clone(), "Example User"), (unknown, "")] {
        let (view, _) = script.run(get).await;
        let expected = MembershipApplicationView {
            user_id: USER,
            user_name: user_name.to_owned(),
            status: MembershipApplicationStatus::Declined,
            comment: str!("first attempt"),
            reply: None,
            submitted_at: Some(OffsetDateTime::UNIX_EPOCH),
            reviewed_at: Some(OffsetDateTime::UNIX_EPOCH),
            reviewed_by: Some(9),
            previously_banned: true,
            prior_ban_count: 2,
            history: MembershipApplicationUserHistory::default(),
        };
        assert_eq!(view.unwrap(), Some(expected));
    }
    let expected = [(0..1, ErrorType::Relation), (1..2, ErrorType::User)];
    assert_failures(&known, expected, get).await;

    let (view, _) = Script::default().no_rows().run(get).await;
    assert_eq!(view.unwrap(), None);
}

async fn review(
    ctx: &ServiceContext<'_>,
    decision: MembershipApplicationReviewDecision,
    reply: &str,
) -> Result<MembershipApplicationStatus> {
    let input = ReviewMembershipApplication {
        site_id: 1,
        user_id: USER,
        decision,
        reply: reply.to_owned(),
        ip_address: IP,
    };
    MembershipService::review_application(ctx, input, REVIEWER).await
}

async fn accept(ctx: &ServiceContext<'_>) -> Result<MembershipApplicationStatus> {
    review(ctx, MembershipApplicationReviewDecision::Accept, "Welcome").await
}

async fn decline(ctx: &ServiceContext<'_>) -> Result<MembershipApplicationStatus> {
    review(ctx, MembershipApplicationReviewDecision::Decline, "Sorry").await
}

fn applied() -> Script {
    let pending = active_application(MembershipApplicationStatus::Pending);
    Script::default().rows([pending])
}

/// Adds the statements that replace the pending application and record the review.
fn deciding(script: Script) -> Script {
    let application = || active_application(MembershipApplicationStatus::Pending);
    script
        .rows([application()])
        .rows([application()])
        .rows([application()])
        .value("event_id", 1i64)
}

#[tokio::test]
async fn accepting_an_application_admits_the_applicant() {
    let script = deciding(admitting(applied().no_rows()));
    let (status, sql) = script.run(accept).await;
    assert_eq!(status.unwrap(), MembershipApplicationStatus::Accepted);
    let writes = writes(&sql);
    assert_eq!(writes.len(), 5);
    assert!(writes[0].contains("'member', 'site', 1, 'user', 42, "));
    assert!(writes[0].contains(r#"{"cause":"accepted","user_id":9}"#));
    assert!(writes[1].contains("'site_member.join'"));
    assert!(writes[2].starts_with(r#"UPDATE "relation" SET "overwritten_by" = 9"#));
    for field in [
        r#""status":"accepted""#,
        r#""comment":"first attempt""#,
        r#""reply":"Welcome""#,
        r#""reviewed_by":9"#,
    ] {
        assert!(writes[3].contains(field), "{field}");
    }
    assert!(writes[4].contains("'site_application.review'"));
    assert!(writes[4].contains("'accept'"));

    assert_failures(
        &script,
        [
            (0..1, ErrorType::SiteMembership),
            (1..2, ErrorType::Relation),
            (2..3, ErrorType::SiteMemberRelation),
            (4..5, ErrorType::DatabaseQuery),
            (5..8, ErrorType::SiteMemberRelation),
            (8..11, ErrorType::Relation),
            (11..12, ErrorType::AuditLog),
        ],
        accept,
    )
    .await;
}

#[tokio::test]
async fn accepting_an_applicant_who_joined_meanwhile_adds_no_second_membership() {
    let script = deciding(applied().rows([member(3, USER)]));
    let (status, sql) = script.run(accept).await;
    assert_eq!(status.unwrap(), MembershipApplicationStatus::Accepted);
    assert!(!writes(&sql).iter().any(|sql| sql.contains("'member'")));
}

#[tokio::test]
async fn declining_an_application_admits_nobody() {
    let (status, sql) = deciding(applied()).run(decline).await;
    assert_eq!(status.unwrap(), MembershipApplicationStatus::Declined);
    let writes = writes(&sql);
    assert_eq!(writes.len(), 3);
    assert!(writes[1].contains("'application', 'site', 1, 'user', 42, "));
    assert!(writes[1].contains(r#""status":"declined""#));
    assert!(writes[1].contains(r#""reply":"Sorry""#));
    assert!(writes[2].contains("'decline'"));
}

#[tokio::test]
async fn an_application_that_is_not_open_for_review_is_left_alone() {
    let reviewed = |status| Script::default().rows([active_application(status)]);
    for (script, expected) in [
        (Script::default().no_rows(), ErrorType::SiteMembership),
        (
            Script::default().rows([unreadable_application()]),
            ErrorType::SiteMembership,
        ),
        (
            reviewed(MembershipApplicationStatus::Accepted),
            ErrorType::BadRequest,
        ),
        (
            reviewed(MembershipApplicationStatus::Declined),
            ErrorType::BadRequest,
        ),
        (
            reviewed(MembershipApplicationStatus::Withdrawn),
            ErrorType::BadRequest,
        ),
        (
            applied().no_rows().rows([site_ban(USER, None)]),
            ErrorType::SiteMemberRelation,
        ),
    ] {
        let (status, sql) = script.run(accept).await;
        assert_eq!(status.unwrap_err().error_type, expected);
        assert!(writes(&sql).is_empty());
    }
}

#[tokio::test]
async fn an_overlong_reply_is_rejected_before_the_application_is_read() {
    let reply = "x".repeat(2_001);
    let decision = MembershipApplicationReviewDecision::Decline;
    let (status, _) = Script::default()
        .run(async |ctx| review(ctx, decision, &reply).await)
        .await;
    assert_eq!(status.unwrap_err().error_type, ErrorType::BadRequest);
}

fn application_of(user_id: i64, status: MembershipApplicationStatus) -> RelationModel {
    RelationModel {
        relation_id: user_id + 100,
        from_id: user_id,
        ..active_application(status)
    }
}

async fn list_all(ctx: &ServiceContext<'_>) -> Result<Vec<MembershipApplicationView>> {
    MembershipService::list_applications(ctx, 1, None).await
}

#[tokio::test]
async fn the_review_list_shows_open_and_declined_applications_unless_filtered() {
    for (filter, expected) in [
        (None, vec![41, 43]),
        (Some(MembershipApplicationStatus::Pending), vec![41]),
        (Some(MembershipApplicationStatus::Accepted), vec![42]),
        (Some(MembershipApplicationStatus::Declined), vec![43]),
        (Some(MembershipApplicationStatus::Withdrawn), vec![44]),
    ] {
        let script = Script::default()
            .rows([
                application_of(41, MembershipApplicationStatus::Pending),
                application_of(42, MembershipApplicationStatus::Accepted),
                application_of(43, MembershipApplicationStatus::Declined),
                application_of(44, MembershipApplicationStatus::Withdrawn),
            ])
            .rows(expected.iter().copied().map(sample_user))
            .no_rows()
            .no_rows();
        let (applications, sql) = script
            .run(async |ctx| MembershipService::list_applications(ctx, 1, filter).await)
            .await;
        let user_ids: Vec<i64> = applications
            .unwrap()
            .iter()
            .map(|application| application.user_id)
            .collect();
        assert_eq!(user_ids, expected);
        assert!(sql[0].contains(r#""relation"."dest_id" = 1"#));
        assert!(sql[0].contains(r#""relation"."deleted_at" IS NULL"#));
        assert!(sql[0].contains(r#""relation"."overwritten_at" IS NULL"#));
    }
}

#[tokio::test]
async fn applications_of_vanished_users_are_left_out_of_the_review_list() {
    let script = Script::default()
        .rows([
            application_of(41, MembershipApplicationStatus::Pending),
            application_of(42, MembershipApplicationStatus::Pending),
        ])
        .rows([sample_user(42)])
        .no_rows()
        .no_rows()
        .no_rows();
    let (applications, _) = script.run(list_all).await;
    let applications = applications.unwrap();
    assert_eq!(applications.len(), 1);
    assert_eq!(applications[0].user_id, 42);
    assert_eq!(applications[0].user_name, "Example User");
}

#[tokio::test]
async fn the_review_list_reports_unreadable_applications_and_database_failures() {
    let unreadable = Script::default().rows([unreadable_application()]);
    let (applications, _) = unreadable.run(list_all).await;
    let error = applications.unwrap_err();
    assert_eq!(error.error_type, ErrorType::SiteMembership);
    assert!(error.message.contains("metadata is invalid"));

    let script = applied().rows([sample_user(USER)]).no_rows().no_rows();
    let expected = [
        (0..1, ErrorType::Relation),
        (1..2, ErrorType::User),
        (2..4, ErrorType::SiteMembership),
    ];
    assert_failures(&script, expected, list_all).await;
}

#[test]
fn history_skips_unreadable_applications() {
    let relations = [
        unreadable_application(),
        active_application(MembershipApplicationStatus::Withdrawn),
    ];
    let attempts = MembershipService::extract_previous_applications(&relations, None);
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].status, MembershipApplicationStatus::Withdrawn);
    assert_eq!(attempts[0].comment, "first attempt");
}

#[test]
fn history_reports_only_memberships_that_someone_else_ended() {
    let ended = |deleted_by| RelationModel {
        deleted_by,
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        metadata: json!({}),
        ..member(4, USER)
    };
    let relations = [member(3, USER), ended(Some(USER)), ended(Some(REVIEWER))];
    let revocations = MembershipService::extract_previous_revocations(&relations, USER);
    let expected = ApplicationRevocationView {
        relation_id: 4,
        revoked_at: OffsetDateTime::UNIX_EPOCH,
        revoked_by_user_id: Some(REVIEWER),
        reason: None,
    };
    assert_eq!(revocations, [expected]);
}

#[test]
fn history_marks_a_ban_active_until_the_day_it_expires() {
    let today = OffsetDateTime::UNIX_EPOCH + Duration::days(100);
    let unreadable = active_relation(6, RelationType::SiteBan, USER, &json!("lost"));
    let replaced = RelationModel {
        overwritten_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..site_ban(USER, None)
    };
    let relations = [
        unreadable,
        site_ban(USER, None),
        site_ban(USER, Some(today.date())),
        site_ban(USER, today.date().next_day()),
        lifted_ban(),
        replaced,
    ];
    let bans = MembershipService::extract_previous_site_bans(&relations, today);
    let active: Vec<bool> = bans.iter().map(|ban| ban.is_active).collect();
    assert_eq!(active, [true, false, true, false, false]);
}

#[test]
fn history_skips_renames_without_a_readable_previous_name() {
    let renamed = |previous: Option<&str>| AuditLogModel {
        extra_string_1: previous.map(str::to_owned),
        ..rename(Some(USER), "")
    };
    let rows = [
        renamed(None),
        renamed(Some("not json")),
        renamed(Some(r#"{"name":7}"#)),
        renamed(Some(r#"{"name":"  "}"#)),
        rename(Some(USER), " Old Name "),
    ];
    let names = MembershipService::extract_previous_usernames(&rows);
    let expected = ApplicationPreviousUsernameView {
        previous_name: str!("Old Name"),
        changed_at: OffsetDateTime::UNIX_EPOCH,
    };
    assert_eq!(names, [expected]);
}
