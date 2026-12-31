/*
 * services/membership/service/bans/tests.rs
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
    IP, USER, active_relation, assert_failures, site_ban, site_relation, writes,
};
use super::*;
use crate::error::prelude::ErrorType;
use crate::models::user::Model as UserModel;
use crate::services::context::test_state::sample_user;
use crate::services::user::test_support::Script;
use crate::types::RelationType;
use time::{Date, Month};

const ACTOR: i64 = 7;

fn new_year(years_from_now: i32) -> Date {
    let year = now().year() + years_from_now;
    Date::from_calendar_date(year, Month::January, 1).unwrap()
}

fn user_born(user_id: i64, birthday: Option<Date>) -> UserModel {
    UserModel {
        birthday,
        ..sample_user(user_id)
    }
}

async fn list(ctx: &ServiceContext<'_>) -> Result<Vec<AgeRequirementBanView>> {
    MembershipService::list_age_requirement_bans(ctx, 1).await
}

#[tokio::test]
async fn age_ban_list_leaves_out_other_and_expired_bans() {
    let until = new_year(8);
    let disciplinary = SiteBanData {
        banned_until: None,
        public_reason: str!("spam"),
        private_reason: String::new(),
        age_requirement_ban: false,
    };
    let script = Script::default()
        .rows([
            site_ban(USER, Some(until)),
            site_ban(43, None),
            site_ban(44, Some(new_year(-1))),
            active_relation(6, RelationType::SiteBan, 45, &disciplinary),
            active_relation(7, RelationType::SiteBan, 46, &"unreadable"),
        ])
        .rows([sample_user(USER)])
        .no_rows();
    let (bans, sql) = script.run(list).await;
    let expected = [
        AgeRequirementBanView {
            user_id: USER,
            user_name: str!("Example User"),
            banned_until: Some(until),
            public_reason: str!("too young"),
        },
        AgeRequirementBanView {
            user_id: 43,
            user_name: String::new(),
            banned_until: None,
            public_reason: str!("too young"),
        },
    ];
    assert_eq!(bans.unwrap(), expected);
    assert!(sql[0].contains(r#""relation"."dest_id" = 1"#));
    assert!(sql[0].contains(r#""relation"."deleted_at" IS NULL"#));
    assert!(sql[0].contains(r#""relation"."overwritten_at" IS NULL"#));
    assert!(sql[1].contains("IN (42, 43)"));
}

#[tokio::test]
async fn age_ban_list_of_a_site_without_bans_looks_up_no_user() {
    let (bans, _) = Script::default().no_rows().run(list).await;
    assert!(bans.unwrap().is_empty());
}

#[tokio::test]
async fn age_ban_list_reports_database_failures() {
    let script = Script::default()
        .rows([site_ban(USER, None)])
        .rows([sample_user(USER)]);
    let expected = [(0..1, ErrorType::SiteBanRelation), (1..2, ErrorType::User)];
    assert_failures(&script, expected, list).await;
}

/// Adds the four statements that lift the ban of `user_id`.
fn lifting(script: Script, user_id: i64) -> Script {
    let metadata = site_ban(user_id, None).metadata;
    script
        .rows([site_ban(user_id, None)])
        .rows([site_relation(5, RelationType::SiteBan, user_id, metadata)])
        .value("event_id", 1i64)
        .no_rows()
}

#[tokio::test]
async fn dropping_the_minimum_age_lifts_every_age_ban() {
    let bans = [site_ban(USER, None), site_ban(43, Some(new_year(8)))];
    let script = lifting(lifting(Script::default().rows(bans), USER), 43);
    let (result, sql) = script
        .run(async |ctx| {
            MembershipService::reevaluate_age_requirement_bans(ctx, 1, None, ACTOR, IP)
                .await
        })
        .await;
    let expected = AgeRequirementBanReevaluationResult {
        site_id: 1,
        minimum_age: None,
        lifted_user_ids: vec![USER, 43],
        updated_bans: Vec::new(),
        unchanged_user_ids: Vec::new(),
        missing_birthday_user_ids: Vec::new(),
    };
    assert_eq!(result.unwrap(), expected);
    for (user_id, select, update, audit) in [(USER, 1, 2, 3), (43, 5, 6, 7)] {
        let from_id = format!(r#""relation"."from_id" = {user_id}"#);
        assert!(sql[select].contains(&from_id));
        assert!(sql[update].starts_with(r#"UPDATE "relation" SET "deleted_by" = 7"#));
        assert!(sql[update].contains(r#""relation"."relation_id" = 5"#));
        assert!(sql[audit].contains("'site_ban.remove'"));
        assert!(sql[audit].contains("Site minimum age requirement removed"));
    }
}

async fn require_eighteen(
    ctx: &ServiceContext<'_>,
) -> Result<AgeRequirementBanReevaluationResult> {
    MembershipService::reevaluate_age_requirement_bans(ctx, 1, Some(18), ACTOR, IP).await
}

/// Four banned users: of unknown age, old enough, banned until the right day, and banned until another day.
fn reevaluation() -> Script {
    let adulthood = Some(new_year(8));
    let previous = site_ban(44, Some(new_year(3)));
    let script = Script::default()
        .rows([
            site_ban(41, None),
            site_ban(USER, None),
            site_ban(43, adulthood),
            previous.clone(),
        ])
        .rows([user_born(41, None)])
        .rows([user_born(USER, Some(new_year(-18)))]);
    lifting(script, USER)
        .rows([user_born(43, Some(new_year(-10)))])
        .rows([user_born(44, Some(new_year(-10)))])
        .no_rows()
        .no_rows()
        .rows([previous.clone()])
        .rows([previous])
        .rows([site_ban(44, adulthood)])
        .value("event_id", 1i64)
        .no_rows()
}

#[tokio::test]
async fn a_new_minimum_age_lifts_keeps_or_moves_each_ban_by_birthday() {
    let (result, sql) = reevaluation().run(require_eighteen).await;
    let expected = AgeRequirementBanReevaluationResult {
        site_id: 1,
        minimum_age: Some(18),
        lifted_user_ids: vec![USER],
        updated_bans: vec![AgeRequirementBanUpdate {
            user_id: 44,
            previous_banned_until: Some(new_year(3)),
            new_banned_until: new_year(8),
        }],
        unchanged_user_ids: vec![43],
        missing_birthday_user_ids: vec![41],
    };
    assert_eq!(result.unwrap(), expected);

    let writes = writes(&sql);
    assert_eq!(writes.len(), 5);
    assert!(writes[0].starts_with(r#"UPDATE "relation" SET "deleted_by" = 7"#));
    assert!(writes[1].contains("'site_ban.remove'"));
    assert!(writes[1].contains("Applicant now meets updated site minimum age"));
    assert!(writes[2].starts_with(r#"UPDATE "relation" SET "overwritten_by" = 7"#));
    assert!(writes[3].contains("'ban', 'site', 1, 'user', 44, "));
    assert!(writes[3].contains(r#""age_requirement_ban":true"#));
    assert!(writes[3].contains("(minimum_age=18)"));
    assert!(writes[4].contains("'site_ban.create'"));
    assert!(writes[4].contains(&format!("'{}'", new_year(8))));
}

#[tokio::test]
async fn reevaluation_reports_database_failures() {
    assert_failures(
        &reevaluation(),
        [
            (0..1, ErrorType::SiteBanRelation),
            (1..3, ErrorType::User),
            (3..7, ErrorType::SiteBanRelation),
            (7..9, ErrorType::User),
            (9..16, ErrorType::SiteBanRelation),
        ],
        require_eighteen,
    )
    .await;
}
