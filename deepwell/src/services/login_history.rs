/*
 * services/login_history.rs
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

use std::net::IpAddr;

use sea_orm::prelude::IpNetwork;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::login_history::{
    self, Entity as LoginHistory, Model as LoginHistoryModel,
};
use crate::services::ServiceContext;
use crate::types::LoginAttemptOutcome;
use crate::utils::now;

pub const DEFAULT_LOGIN_HISTORY_LIMIT: u64 = 50;
pub const MAX_LOGIN_HISTORY_LIMIT: u64 = 200;
const MAX_ATTEMPTED_IDENTIFIER_CHARS: usize = 256;
const MAX_USER_AGENT_CHARS: usize = 512;

#[derive(Debug, Clone)]
pub struct RecordLoginAttempt<'a> {
    pub user_id: Option<i64>,
    pub attempted_identifier: Option<&'a str>,
    pub outcome: LoginAttemptOutcome,
    pub session_token: Option<&'a str>,
    pub ip_address: IpAddr,
    pub user_agent: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginHistoryEntry {
    pub login_history_id: i64,
    pub outcome: LoginAttemptOutcome,
    pub ip_address: String,
    pub user_agent: String,
    pub session_active: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

impl From<LoginHistoryModel> for LoginHistoryEntry {
    fn from(model: LoginHistoryModel) -> Self {
        Self {
            login_history_id: model.login_history_id,
            outcome: model.outcome,
            ip_address: model.ip_address.ip().to_string(),
            user_agent: model.user_agent,
            session_active: model.session_token.is_some(),
            created_at: model.created_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginHistoryPage {
    pub user_id: i64,
    pub total: u64,
    pub entries: Vec<LoginHistoryEntry>,
}

#[derive(Debug)]
pub struct LoginHistoryService;

impl LoginHistoryService {
    pub fn clamp_limit(limit: Option<u64>) -> u64 {
        match limit {
            Some(0) | None => DEFAULT_LOGIN_HISTORY_LIMIT,
            Some(value) => value.min(MAX_LOGIN_HISTORY_LIMIT),
        }
    }

    pub fn sanitize_bounded_text(value: &str, max_chars: usize) -> String {
        value.trim().chars().take(max_chars).collect()
    }

    pub async fn record(
        ctx: &ServiceContext<'_>,
        input: RecordLoginAttempt<'_>,
    ) -> Result<LoginHistoryModel> {
        let attempted_identifier = input
            .attempted_identifier
            .map(|value| {
                Self::sanitize_bounded_text(value, MAX_ATTEMPTED_IDENTIFIER_CHARS)
            })
            .filter(|value| !value.is_empty());
        let user_agent =
            Self::sanitize_bounded_text(input.user_agent, MAX_USER_AGENT_CHARS);

        let active = login_history::ActiveModel {
            user_id: Set(input.user_id),
            attempted_identifier: Set(attempted_identifier),
            outcome: Set(input.outcome),
            session_token: Set(input.session_token.map(str::to_owned)),
            ip_address: Set(IpNetwork::from(input.ip_address)),
            user_agent: Set(user_agent),
            created_at: Set(now()),
            ..Default::default()
        };

        active.insert(ctx.transaction()).await.or_raise(|| {
            Error::new(
                "failed to record login history entry",
                ErrorType::DatabaseQuery,
            )
        })
    }

    pub async fn list_for_user(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        limit: Option<u64>,
        offset: Option<u64>,
    ) -> Result<LoginHistoryPage> {
        let txn = ctx.transaction();
        let clamped_limit = Self::clamp_limit(limit);
        let offset = offset.unwrap_or(0);

        let total = LoginHistory::find()
            .filter(login_history::Column::UserId.eq(user_id))
            .count(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to count login history entries",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let rows = LoginHistory::find()
            .filter(login_history::Column::UserId.eq(user_id))
            .order_by_desc(login_history::Column::CreatedAt)
            .order_by_desc(login_history::Column::LoginHistoryId)
            .offset(offset)
            .limit(clamped_limit)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list login history entries",
                    ErrorType::DatabaseQuery,
                )
            })?;

        Ok(LoginHistoryPage {
            user_id,
            total,
            entries: rows.into_iter().map(LoginHistoryEntry::from).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::user::test_support::Script;
    use std::net::Ipv4Addr;
    use time::macros::datetime;

    #[test]
    fn clamp_limit_enforces_default_and_ceiling() {
        assert_eq!(
            LoginHistoryService::clamp_limit(None),
            DEFAULT_LOGIN_HISTORY_LIMIT
        );
        assert_eq!(
            LoginHistoryService::clamp_limit(Some(0)),
            DEFAULT_LOGIN_HISTORY_LIMIT
        );
        assert_eq!(LoginHistoryService::clamp_limit(Some(25)), 25);
        assert_eq!(
            LoginHistoryService::clamp_limit(Some(999)),
            MAX_LOGIN_HISTORY_LIMIT
        );
    }

    #[test]
    fn sanitize_bounded_text_trims_and_truncates() {
        assert_eq!(
            LoginHistoryService::sanitize_bounded_text("  alice  ", 10),
            "alice"
        );
        assert_eq!(
            LoginHistoryService::sanitize_bounded_text("abcdef", 3),
            "abc"
        );
    }

    #[test]
    fn entry_projection_tracks_session_activity_without_exposing_token() {
        let model = LoginHistoryModel {
            login_history_id: 42,
            user_id: Some(7),
            attempted_identifier: Some(str!("alice")),
            outcome: LoginAttemptOutcome::Succeeded,
            session_token: Some(str!("wj:secret-token-value")),
            ip_address: IpNetwork::from(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))),
            user_agent: str!("Mozilla/5.0"),
            created_at: datetime!(2026-12-10 12:00:00 UTC),
        };

        let entry = LoginHistoryEntry::from(model);
        assert!(entry.session_active);
        assert_eq!(entry.ip_address, "192.0.2.10");
        let json = serde_json::to_string(&entry).expect("serialize entry");
        assert!(!json.contains("wj:secret-token-value"));
        assert!(json.contains("\"session_active\":true"));
        assert!(json.contains("\"outcome\":\"succeeded\""));
    }

    #[test]
    fn entry_projection_marks_cleared_session_inactive() {
        let model = LoginHistoryModel {
            login_history_id: 43,
            user_id: Some(7),
            attempted_identifier: Some(str!("alice")),
            outcome: LoginAttemptOutcome::FailedPassword,
            session_token: None,
            ip_address: IpNetwork::from(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 4))),
            user_agent: str!("curl/8.0"),
            created_at: datetime!(2026-12-10 12:05:00 UTC),
        };

        let entry = LoginHistoryEntry::from(model);
        assert!(!entry.session_active);
        assert_eq!(entry.outcome, LoginAttemptOutcome::FailedPassword);
    }

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));

    fn stored_attempt(login_history_id: i64) -> LoginHistoryModel {
        LoginHistoryModel {
            login_history_id,
            user_id: Some(7),
            attempted_identifier: Some(str!("alice")),
            outcome: LoginAttemptOutcome::Succeeded,
            session_token: Some(str!("wj:secret-token-value")),
            ip_address: IpNetwork::from(IP),
            user_agent: str!("Mozilla/5.0"),
            created_at: datetime!(2026-12-10 12:00:00 UTC),
        }
    }

    #[tokio::test]
    async fn recording_bounds_client_supplied_text() {
        let long_identifier = format!(" {} ", "i".repeat(257));
        let long_user_agent = "u".repeat(513);
        let record = async |ctx: &ServiceContext<'_>| {
            LoginHistoryService::record(
                ctx,
                RecordLoginAttempt {
                    user_id: None,
                    attempted_identifier: Some(&long_identifier),
                    outcome: LoginAttemptOutcome::FailedPassword,
                    session_token: None,
                    ip_address: IP,
                    user_agent: &long_user_agent,
                },
            )
            .await
        };
        let script = Script::default().rows([stored_attempt(42)]);
        let (recorded, sql) = script.run(record).await;
        assert_eq!(recorded.unwrap(), stored_attempt(42));
        assert!(sql[0].starts_with(r#"INSERT INTO "login_history""#));
        assert!(sql[0].contains(&format!(
            "(NULL, '{}', 'failed_password', NULL, '192.0.2.10/32', '{}', ",
            "i".repeat(256),
            "u".repeat(512),
        )));
        script
            .assert_failures_surface(ErrorType::DatabaseQuery, record)
            .await;
    }

    #[tokio::test]
    async fn recording_stores_the_session_and_drops_a_blank_identifier() {
        let (recorded, sql) = Script::default()
            .rows([stored_attempt(42)])
            .run(async |ctx| {
                LoginHistoryService::record(
                    ctx,
                    RecordLoginAttempt {
                        user_id: Some(7),
                        attempted_identifier: Some("  "),
                        outcome: LoginAttemptOutcome::Succeeded,
                        session_token: Some("wj:token"),
                        ip_address: IP,
                        user_agent: " curl ",
                    },
                )
                .await
            })
            .await;
        recorded.unwrap();
        assert!(
            sql[0]
                .contains("(7, NULL, 'succeeded', 'wj:token', '192.0.2.10/32', 'curl', ")
        );
    }

    #[tokio::test]
    async fn history_is_paged_newest_first_within_the_user() {
        let script = Script::default()
            .value("num_items", 9i64)
            .rows([stored_attempt(43), stored_attempt(42)]);
        for (limit, offset, page) in [
            (None, None, "LIMIT 50 OFFSET 0"),
            (Some(200), Some(5), "LIMIT 200 OFFSET 5"),
            (Some(201), Some(5), "LIMIT 200 OFFSET 5"),
        ] {
            let list = async |ctx: &ServiceContext<'_>| {
                LoginHistoryService::list_for_user(ctx, 7, limit, offset).await
            };
            let (history, sql) = script.run(list).await;
            let history = history.unwrap();
            assert_eq!(history.user_id, 7);
            assert_eq!(history.total, 9);
            assert_eq!(
                history.entries,
                [stored_attempt(43), stored_attempt(42)].map(LoginHistoryEntry::from)
            );
            for sql in &sql {
                assert!(sql.contains(r#""login_history"."user_id" = 7"#));
            }
            assert!(sql[1].contains(
                r#"ORDER BY "login_history"."created_at" DESC, "login_history"."login_history_id" DESC"#
            ));
            assert!(sql[1].ends_with(page));
            script
                .assert_failures_surface(ErrorType::DatabaseQuery, list)
                .await;
        }
    }
}
