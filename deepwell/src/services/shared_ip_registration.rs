/*
 * services/shared_ip_registration.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::audit_log::{self, Entity as AuditLog};
use crate::models::relation::{self, Entity as Relation};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::relation::relation_type_condition;
use crate::types::{RelationObjectType, RelationType};
use crate::utils::now;
use sea_orm::prelude::{IpNetwork, TimeDateTimeWithTimeZone};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseBackend, EntityTrait,
    FromQueryResult, QueryFilter, QueryOrder, QuerySelect, Statement, Value,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::net::IpAddr;

const DEFAULT_SITE_ALERT_LIMIT: u64 = 50;
const MAX_SITE_ALERT_LIMIT: u64 = 200;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SharedIpRegistrationAlert {
    pub review_item_id: i64,
    pub user_id: i64,
    pub other_user_ids: Vec<i64>,
    pub total_account_count: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteSharedIpAlertView {
    pub event_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    pub review_item_id: Option<i64>,
    pub user_id: i64,
    pub other_user_ids: Vec<i64>,
    pub total_account_count: u64,
    pub site_member_user_ids: Vec<i64>,
}

pub fn collect_shared_ip_peers(
    new_user_id: i64,
    prior_user_ids: impl IntoIterator<Item = i64>,
) -> Vec<i64> {
    let mut peers = BTreeSet::new();
    for user_id in prior_user_ids {
        if user_id != new_user_id {
            peers.insert(user_id);
        }
    }
    peers.into_iter().collect()
}

pub fn filter_site_relevant_shared_ip_alert(
    user_id: i64,
    other_user_ids: &[i64],
    site_member_ids: &BTreeSet<i64>,
) -> Option<Vec<i64>> {
    let mut matched = BTreeSet::new();
    if site_member_ids.contains(&user_id) {
        matched.insert(user_id);
    }
    for &other_id in other_user_ids {
        if site_member_ids.contains(&other_id) {
            matched.insert(other_id);
        }
    }
    if matched.is_empty() {
        None
    } else {
        Some(matched.into_iter().collect())
    }
}

fn shared_ip_dedupe_key(ip_address: IpAddr) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("shared-ip-registration:{ip_address}").as_bytes());
    hex::encode(hasher.finalize())
}

/// Records this registration on the open review item for the IP address.
///
/// One `INSERT ... ON CONFLICT` statement, aimed at the partial unique index
/// `moderation_review_item_open_dedupe_idx`, either creates the item or bumps
/// the existing one. A separate lookup followed by an insert lets two
/// registrations from the same address both miss the lookup, so the second
/// insert hits the index and fails that registration. With the upsert, the
/// second statement waits for the first transaction and then updates the row
/// it created, and the occurrence count is incremented in place, so no
/// concurrent registration is lost from it.
const UPSERT_OPEN_REVIEW_ITEM_SQL: &str = r#"
INSERT INTO moderation_review_item (
    site_id,
    item_type,
    object_type,
    object_id,
    filter_id,
    field,
    status,
    dedupe_key,
    occurrence_count
)
VALUES (NULL, 'shared_ip_registration', 'user', $1, NULL, 'registration_ip', 'open', $2, 1)
ON CONFLICT (dedupe_key) WHERE status = 'open'
DO UPDATE SET
    object_id = EXCLUDED.object_id,
    occurrence_count = moderation_review_item.occurrence_count + 1,
    updated_at = $3
RETURNING review_item_id
"#;

#[derive(FromQueryResult, Debug)]
struct ReviewItemIdRow {
    review_item_id: i64,
}

async fn upsert_open_review_item(
    txn: &impl ConnectionTrait,
    user_id: i64,
    dedupe_key: String,
) -> Result<i64> {
    let make_error = || {
        Error::new(
            "failed to upsert shared IP registration review item",
            ErrorType::ModerationReview,
        )
    };
    let statement = Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        UPSERT_OPEN_REVIEW_ITEM_SQL,
        [
            Value::from(user_id.to_string()),
            Value::from(dedupe_key),
            Value::from(now()),
        ],
    );
    let row = ReviewItemIdRow::find_by_statement(statement)
        .one(txn)
        .await
        .or_raise(make_error)?
        .ok_or_else(make_error)?;
    Ok(row.review_item_id)
}

#[derive(Debug)]
pub struct SharedIpRegistrationService;

impl SharedIpRegistrationService {
    pub async fn check_and_notify(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        ip_address: IpAddr,
    ) -> Result<Option<SharedIpRegistrationAlert>> {
        let txn = ctx.transaction();
        let ip_network = IpNetwork::from(ip_address);

        let prior_events = AuditLog::find()
            .filter(
                Condition::all()
                    .add(audit_log::Column::EventType.eq("user.create"))
                    .add(audit_log::Column::IpAddress.eq(ip_network)),
            )
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query prior account creations for shared IP check",
                    ErrorType::AuditLog,
                )
            })?;

        let other_user_ids = collect_shared_ip_peers(
            user_id,
            prior_events.into_iter().filter_map(|event| event.user_id),
        );
        if other_user_ids.is_empty() {
            return Ok(None);
        }

        let total_account_count = (other_user_ids.len() + 1) as u64;
        let dedupe_key = shared_ip_dedupe_key(ip_address);

        let review_item_id = upsert_open_review_item(txn, user_id, dedupe_key).await?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::UserCreateSharedIp {
                user_id,
                review_item_id,
                other_user_ids: other_user_ids.clone(),
                total_account_count: total_account_count as i64,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit shared IP account creation",
                ErrorType::AuditLog,
            )
        })?;

        Ok(Some(SharedIpRegistrationAlert {
            review_item_id,
            user_id,
            other_user_ids,
            total_account_count,
        }))
    }

    /// Exposes privacy-safe shared-IP registration alerts relevant to a specific site's
    /// administrators (without disclosing raw IP addresses to site-level staff).
    pub async fn list_for_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        limit: Option<u64>,
    ) -> Result<Vec<SiteSharedIpAlertView>> {
        let txn = ctx.transaction();
        let limit = limit
            .unwrap_or(DEFAULT_SITE_ALERT_LIMIT)
            .clamp(1, MAX_SITE_ALERT_LIMIT);

        let member_ids: BTreeSet<i64> = Relation::find()
            .filter(relation_type_condition(RelationType::SiteMember))
            .filter(relation::Column::DestType.eq(RelationObjectType::Site))
            .filter(relation::Column::DestId.eq(site_id))
            .filter(relation::Column::FromType.eq(RelationObjectType::User))
            .filter(relation::Column::DeletedAt.is_null())
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site members for shared IP alerts",
                    ErrorType::AuditLog,
                )
            })?
            .into_iter()
            .map(|rel| rel.from_id)
            .collect();

        if member_ids.is_empty() {
            return Ok(Vec::new());
        }

        let events = AuditLog::find()
            .filter(audit_log::Column::EventType.eq("user.create_shared_ip"))
            .order_by_desc(audit_log::Column::EventId)
            .limit(limit * 4)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query shared IP registration audit events",
                    ErrorType::AuditLog,
                )
            })?;

        let mut results = Vec::new();
        for event in events {
            let Some(user_id) = event.user_id else {
                continue;
            };
            let other_user_ids: Vec<i64> = event
                .extra_string_1
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or_default();
            if let Some(site_member_user_ids) = filter_site_relevant_shared_ip_alert(
                user_id,
                &other_user_ids,
                &member_ids,
            ) {
                let total_account_count = event
                    .extra_id_2
                    .and_then(|v| u64::try_from(v).ok())
                    .unwrap_or((other_user_ids.len() + 1) as u64);
                results.push(SiteSharedIpAlertView {
                    event_id: event.event_id,
                    created_at: event.created_at,
                    review_item_id: event.extra_id_1,
                    user_id,
                    other_user_ids,
                    total_account_count,
                    site_member_user_ids,
                });
                if results.len() as u64 >= limit {
                    break;
                }
            }
        }

        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_state::{inserted_id_row, state_with_database};
    use crate::services::user::test_support::Script;
    use sea_orm::{DatabaseConnection, DbBackend, DbErr, MockDatabase, TransactionTrait};
    use std::net::Ipv4Addr;
    use time::OffsetDateTime;

    const SHARED_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));

    fn prior_creation(event_id: i64, user_id: Option<i64>) -> audit_log::Model {
        audit_log::Model {
            event_id,
            event_type: str!("user.create"),
            created_at: OffsetDateTime::UNIX_EPOCH,
            ip_address: IpNetwork::from(SHARED_IP),
            user_id,
            site_id: None,
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        }
    }

    async fn run_check(
        database: DatabaseConnection,
        user_id: i64,
    ) -> Result<Option<SharedIpRegistrationAlert>> {
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        SharedIpRegistrationService::check_and_notify(&ctx, user_id, SHARED_IP).await
    }

    fn statements(database: DatabaseConnection) -> Vec<String> {
        database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .collect()
    }

    #[tokio::test]
    async fn check_and_notify_records_the_alert_with_one_upsert() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([vec![
                prior_creation(1, Some(3)),
                prior_creation(2, Some(42)),
                prior_creation(3, None),
                prior_creation(4, Some(3)),
            ]])
            .append_query_results([vec![inserted_id_row("review_item_id", 11)]])
            .append_query_results([vec![inserted_id_row("event_id", 5)]])
            .into_connection();

        let alert = run_check(database.clone(), 42).await.unwrap();
        assert_eq!(
            alert,
            Some(SharedIpRegistrationAlert {
                review_item_id: 11,
                user_id: 42,
                other_user_ids: vec![3],
                total_account_count: 2,
            }),
        );

        let statements = statements(database);
        let review_item_statements: Vec<_> = statements
            .iter()
            .filter(|sql| sql.contains("moderation_review_item"))
            .collect();
        assert_eq!(review_item_statements.len(), 1, "{statements:#?}");
        let upsert = review_item_statements[0];
        assert!(
            upsert.starts_with("\nINSERT INTO moderation_review_item"),
            "{upsert}"
        );
        assert!(
            upsert.contains("ON CONFLICT (dedupe_key) WHERE status = 'open'"),
            "{upsert}",
        );
        assert!(
            upsert.contains(
                "occurrence_count = moderation_review_item.occurrence_count + 1"
            ),
            "{upsert}",
        );
        assert!(upsert.contains("RETURNING review_item_id"), "{upsert}");
        assert!(
            upsert.contains(&shared_ip_dedupe_key(SHARED_IP)),
            "{upsert}"
        );
        assert!(upsert.contains("'42'"), "{upsert}");
    }

    #[tokio::test]
    async fn check_and_notify_skips_the_review_item_without_other_accounts() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([vec![prior_creation(1, Some(42))]])
            .into_connection();

        assert_eq!(run_check(database.clone(), 42).await.unwrap(), None);
        assert!(
            statements(database)
                .iter()
                .all(|sql| !sql.contains("moderation_review_item")),
        );
    }

    #[tokio::test]
    async fn check_and_notify_fails_when_the_upsert_returns_no_row() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([vec![prior_creation(1, Some(3))]])
            .append_query_results([Vec::<audit_log::Model>::new()])
            .into_connection();

        let error = run_check(database, 42).await.unwrap_err();
        assert!(
            format!("{error:?}")
                .contains("failed to upsert shared IP registration review item"),
            "{error:?}",
        );
    }

    #[tokio::test]
    async fn check_and_notify_fails_when_the_upsert_errors() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([vec![prior_creation(1, Some(3))]])
            .append_query_errors([DbErr::Custom(str!("upsert refused"))])
            .into_connection();

        let error = run_check(database, 42).await.unwrap_err();
        assert!(
            format!("{error:?}")
                .contains("failed to upsert shared IP registration review item"),
            "{error:?}",
        );
    }

    #[test]
    fn collect_shared_ip_peers_deduplicates_sorts_and_excludes_self() {
        let peers = collect_shared_ip_peers(42, [10, 42, 3, 10, 7, 42]);
        assert_eq!(peers, vec![3, 7, 10]);
    }

    #[test]
    fn collect_shared_ip_peers_empty_when_only_self() {
        let peers = collect_shared_ip_peers(42, [42]);
        assert!(peers.is_empty());
    }

    #[test]
    fn filter_site_relevant_shared_ip_alert_matches_site_members() {
        let site_members = BTreeSet::from([7, 99]);
        assert_eq!(
            filter_site_relevant_shared_ip_alert(42, &[3, 7, 10], &site_members),
            Some(vec![7]),
        );
        assert_eq!(
            filter_site_relevant_shared_ip_alert(99, &[3, 7], &site_members),
            Some(vec![7, 99]),
        );
        assert_eq!(
            filter_site_relevant_shared_ip_alert(42, &[3, 10], &site_members),
            None,
        );
    }

    #[test]
    fn shared_ip_dedupe_key_is_64_hex_chars_and_deterministic() {
        let ip = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5));
        let key1 = shared_ip_dedupe_key(ip);
        let key2 = shared_ip_dedupe_key(ip);
        assert_eq!(key1, key2);
        assert_eq!(key1.len(), 64);
        assert!(key1.chars().all(|c| c.is_ascii_hexdigit()));
    }
    #[tokio::test]
    async fn check_and_notify_reports_which_step_failed() {
        let script = Script::default()
            .rows([prior_creation(1, Some(3))])
            .value("review_item_id", 11i64)
            .value("event_id", 5i64);
        for (index, expected) in [
            (0, ErrorType::AuditLog),
            (1, ErrorType::ModerationReview),
            (2, ErrorType::AuditLog),
        ] {
            let (alert, _) = script
                .failing_at(index)
                .run(async |ctx| {
                    SharedIpRegistrationService::check_and_notify(ctx, 42, SHARED_IP)
                        .await
                })
                .await;
            assert_eq!(alert.unwrap_err().error_type, expected, "{index}");
        }
    }

    fn site_member(user_id: i64) -> relation::Model {
        relation::Model {
            relation_id: user_id,
            relation_type: RelationType::SiteMember,
            dest_type: RelationObjectType::Site,
            dest_id: 1,
            from_type: RelationObjectType::User,
            from_id: user_id,
            metadata: serde_json::json!({}),
            created_by: user_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        }
    }

    fn shared_ip_event(
        event_id: i64,
        user_id: Option<i64>,
        other_user_ids: Option<&str>,
        total_account_count: Option<i64>,
    ) -> audit_log::Model {
        audit_log::Model {
            event_type: str!("user.create_shared_ip"),
            extra_id_1: Some(11),
            extra_id_2: total_account_count,
            extra_string_1: other_user_ids.map(ToOwned::to_owned),
            ..prior_creation(event_id, user_id)
        }
    }

    fn alert(
        event_id: i64,
        user_id: i64,
        other_user_ids: Vec<i64>,
        total_account_count: u64,
        site_member_user_ids: Vec<i64>,
    ) -> SiteSharedIpAlertView {
        SiteSharedIpAlertView {
            event_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            review_item_id: Some(11),
            user_id,
            other_user_ids,
            total_account_count,
            site_member_user_ids,
        }
    }

    async fn site_alerts(ctx: &ServiceContext<'_>) -> Result<Vec<SiteSharedIpAlertView>> {
        SharedIpRegistrationService::list_for_site(ctx, 1, None).await
    }

    #[tokio::test]
    async fn site_alerts_name_only_registrations_that_involve_a_member() {
        let script = Script::default()
            .rows([site_member(7), site_member(42)])
            .rows([
                shared_ip_event(9, Some(50), Some("[3,7]"), Some(3)),
                shared_ip_event(8, Some(50), Some("[3]"), Some(2)),
                shared_ip_event(7, None, Some("[7]"), Some(2)),
                shared_ip_event(6, Some(42), Some("not json"), None),
                shared_ip_event(5, Some(42), Some("[3,4]"), Some(-1)),
                shared_ip_event(4, Some(42), None, Some(5)),
            ]);
        let (alerts, sql) = script.run(site_alerts).await;
        let alerts = alerts.unwrap();
        assert_eq!(
            alerts,
            [
                alert(9, 50, vec![3, 7], 3, vec![7]),
                alert(6, 42, vec![], 1, vec![42]),
                alert(5, 42, vec![3, 4], 3, vec![42]),
                alert(4, 42, vec![], 5, vec![42]),
            ],
        );
        let response = serde_json::to_string(&alerts).unwrap();
        assert!(!response.contains(&SHARED_IP.to_string()));

        assert!(
            sql[0].contains(r#""relation"."relation_type" IN ('member', 'site-member')"#)
        );
        assert!(sql[0].contains(r#""relation"."dest_id" = 1"#));
        assert!(sql[0].contains(r#""relation"."deleted_at" IS NULL"#));
        assert!(sql[1].contains(r#""audit_log"."event_type" = 'user.create_shared_ip'"#));
        assert!(sql[1].ends_with(r#"ORDER BY "audit_log"."event_id" DESC LIMIT 200"#));

        script
            .assert_failures_surface(ErrorType::AuditLog, site_alerts)
            .await;
    }

    #[tokio::test]
    async fn site_alert_limit_is_clamped_and_ends_the_list() {
        for (limit, scanned, returned) in [
            (0, "LIMIT 4", 1),
            (1, "LIMIT 4", 1),
            (2, "LIMIT 8", 2),
            (200, "LIMIT 800", 3),
            (201, "LIMIT 800", 3),
        ] {
            let events =
                [9, 8, 7].map(|id| shared_ip_event(id, Some(42), Some("[3]"), Some(2)));
            let (alerts, sql) = Script::default()
                .rows([site_member(42)])
                .rows(events)
                .run(async |ctx| {
                    SharedIpRegistrationService::list_for_site(ctx, 1, Some(limit)).await
                })
                .await;
            let alerts = alerts.unwrap();
            assert_eq!(alerts.len(), returned, "{limit}");
            assert_eq!(alerts[0].event_id, 9);
            assert!(sql[1].ends_with(scanned), "{limit}");
        }
    }

    #[tokio::test]
    async fn site_without_members_has_no_alerts() {
        let (alerts, sql) = Script::default().no_rows().run(site_alerts).await;
        assert!(alerts.unwrap().is_empty());
        assert!(sql[0].contains(r#"FROM "relation""#));
    }
}
