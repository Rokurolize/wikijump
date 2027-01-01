/*
 * services/audit/service/tests.rs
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
use crate::models::page_edit_denied_attempt;
use crate::services::context::test_state::sample_page;
use crate::services::user::test_support::Script;
use std::net::Ipv4Addr;
use time::OffsetDateTime;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

fn metadata(age: Duration) -> PageEditDeniedMetadata {
    PageEditDeniedMetadata {
        action: str!("edit"),
        cause: PageEditDenialCause::PageLock,
        first_occurred_at: now() - age,
        last_occurred_at: now() - age,
    }
}

fn recorded(metadata: Option<String>, count: Option<i32>) -> audit_log::Model {
    audit_log::Model {
        event_id: 77,
        event_type: str!("page.edit_denied"),
        created_at: OffsetDateTime::UNIX_EPOCH,
        ip_address: IpNetwork::from(IP),
        user_id: Some(42),
        site_id: Some(1),
        page_id: Some(10),
        extra_id_1: None,
        extra_id_2: None,
        extra_string_1: metadata,
        extra_string_2: None,
        extra_number: count,
    }
}

fn json(metadata: &PageEditDeniedMetadata) -> Option<String> {
    Some(serde_json::to_string(metadata).unwrap())
}

fn attempt() -> page_edit_denied_attempt::Model {
    page_edit_denied_attempt::Model {
        attempt_id: 1,
        site_id: 1,
        page_id: Some(10),
        slug: str!("sample"),
        user_id: Some(42),
        reason: str!("page_locked"),
        source_ip_hash: None,
        attempted_at: OffsetDateTime::UNIX_EPOCH,
    }
}

/// Answers, in order: the advisory lock, the recent denials, the new event, the page, the attempt.
fn first_denial(recent: Vec<audit_log::Model>) -> Script {
    Script::default()
        .affected(1)
        .rows(recent)
        .value("event_id", 78i64)
        .rows([sample_page()])
        .rows([attempt()])
}

fn repeated_denial(existing: audit_log::Model) -> Script {
    Script::default()
        .affected(1)
        .rows([existing.clone()])
        .rows([existing])
        .rows([sample_page()])
        .rows([attempt()])
}

async fn deny(
    ctx: &ServiceContext<'_>,
    user_id: Option<i64>,
    cause: PageEditDenialCause,
) -> Result<i64> {
    AuditService::log_durable_page_edit_denial(ctx, IP, user_id, 1, 10, "edit", cause)
        .await
}

async fn deny_locked(ctx: &ServiceContext<'_>) -> Result<i64> {
    deny(ctx, Some(42), PageEditDenialCause::PageLock).await
}

#[tokio::test]
async fn first_denial_is_recorded_as_a_new_event_with_a_hashed_address() {
    let (event_id, sql) = first_denial(Vec::new()).run(deny_locked).await;
    assert_eq!(event_id.unwrap(), 78);
    assert!(sql[0].contains("'wikijump-page-edit-denied:1:10:edit:page-lock:user:42'"));
    for predicate in [
        r#""audit_log"."event_type" = 'page.edit_denied'"#,
        r#""audit_log"."site_id" = 1"#,
        r#""audit_log"."page_id" = 10"#,
        r#""audit_log"."created_at" >= '"#,
        r#""audit_log"."user_id" = 42"#,
        r#"ORDER BY "audit_log"."event_id" DESC LIMIT 100"#,
    ] {
        assert!(sql[1].contains(predicate), "{predicate}");
    }
    assert!(sql[2].starts_with(r#"INSERT INTO "audit_log""#));
    assert!(sql[2].contains("'page.edit_denied', '127.0.0.1/32', 42, 1, 10"));
    assert!(sql[2].contains(r#"'{"action":"edit","cause":"page-lock","#));
    assert!(sql[2].contains("NULL, 1)"));

    let hash = crate::hash::k12_hash(b"127.0.0.1");
    let hash = crate::hash::text_hash_to_hex(&hash).to_string();
    assert!(sql[4].starts_with(r#"INSERT INTO "page_edit_denied_attempt""#));
    let row = format!("1, 10, 'sample', 42, 'page_locked', '{hash}'");
    assert!(sql[4].contains(&row));
    assert!(!sql[4].contains("127.0.0.1"));
}

#[tokio::test]
async fn repeated_denial_within_the_window_updates_the_existing_event() {
    let first = metadata(Duration::minutes(14));
    let stored = serde_json::to_value(&first).unwrap();
    let first_time = format!(r#""first_occurred_at":{}"#, stored["first_occurred_at"]);
    let last_time = format!(r#""last_occurred_at":{}"#, stored["last_occurred_at"]);
    for (count, expected) in [(Some(3), 4), (None, 2)] {
        let script = repeated_denial(recorded(json(&first), count));
        let (event_id, sql) = script.run(deny_locked).await;
        assert_eq!(event_id.unwrap(), 77);
        assert!(sql[2].starts_with(r#"UPDATE "audit_log" SET "#));
        assert!(sql[2].contains(r#"WHERE "audit_log"."event_id" = 77"#));
        assert!(sql[2].contains(&format!(r#""extra_number" = {expected}"#)));
        assert!(sql[2].contains(&first_time));
        assert!(!sql[2].contains(&last_time));
    }
}

#[tokio::test]
async fn unrelated_or_expired_denials_do_not_absorb_a_new_one() {
    let recent = metadata(Duration::minutes(1));
    let other_action = PageEditDeniedMetadata {
        action: str!("rename"),
        ..recent.clone()
    };
    let other_cause = PageEditDeniedMetadata {
        cause: PageEditDenialCause::Permission,
        ..recent
    };
    let expired = metadata(Duration::minutes(15) + Duration::seconds(1));
    let candidates = [
        json(&other_action),
        json(&other_cause),
        json(&expired),
        Some(str!("not json")),
        None,
    ]
    .map(|metadata| recorded(metadata, Some(9)));
    let script = first_denial(candidates.to_vec());
    let (event_id, sql) = script.run(deny_locked).await;
    assert_eq!(event_id.unwrap(), 78);
    assert!(!sql.iter().any(|sql| sql.starts_with("UPDATE")));

    let mut mixed = candidates.to_vec();
    mixed.push(audit_log::Model {
        event_id: 76,
        ..recorded(json(&metadata(Duration::minutes(2))), Some(1))
    });
    let script = Script::default()
        .affected(1)
        .rows(mixed)
        .rows([recorded(None, None)])
        .rows([sample_page()])
        .rows([attempt()]);
    let (event_id, _) = script.run(deny_locked).await;
    assert_eq!(event_id.unwrap(), 76);
}

#[tokio::test]
async fn anonymous_denials_are_grouped_by_address() {
    let (event_id, sql) = first_denial(Vec::new())
        .run(async |ctx| deny(ctx, None, PageEditDenialCause::Permission).await)
        .await;
    assert_eq!(event_id.unwrap(), 78);
    assert!(sql[0].contains(":edit:permission:ip:127.0.0.1'"));
    assert!(sql[1].contains(r#""audit_log"."user_id" IS NULL"#));
    assert!(sql[1].contains(r#""audit_log"."ip_address" = '127.0.0.1/32'"#));
    assert!(sql[2].contains("'page.edit_denied', '127.0.0.1/32', NULL, 1, 10"));
}

#[tokio::test]
async fn attempts_name_the_cause_and_fall_back_to_the_page_id_as_slug() {
    for (cause, reason) in [
        (PageEditDenialCause::PageLock, "page_locked"),
        (PageEditDenialCause::Permission, "permission_denied"),
        (PageEditDenialCause::EditLease, "other"),
        (PageEditDenialCause::ReservedAdmin, "other"),
    ] {
        let script = Script::default()
            .affected(1)
            .no_rows()
            .value("event_id", 78i64)
            .no_rows()
            .rows([attempt()]);
        let (_, sql) = script
            .run(async |ctx| deny(ctx, Some(42), cause).await)
            .await;
        assert!(
            sql[4].contains(&format!("'page-10', 42, '{reason}'")),
            "{reason}"
        );
    }
}

#[tokio::test]
async fn denial_audit_failures_surface_but_a_lost_attempt_row_does_not() {
    let new = first_denial(Vec::new());
    let recent = json(&metadata(Duration::minutes(1)));
    let repeated = repeated_denial(recorded(recent, Some(1)));
    for script in [&new, &repeated] {
        for index in 0..3 {
            let (event_id, _) = script.failing_at(index).run(deny_locked).await;
            let error = event_id.unwrap_err();
            assert_eq!(error.error_type, ErrorType::AuditLog, "{index}");
        }
    }
    let (event_id, _) = new.failing_at(4).run(deny_locked).await;
    assert_eq!(event_id.unwrap(), 78);
}
