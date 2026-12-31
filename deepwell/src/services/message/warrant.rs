use super::service::MessageService;
use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::message_recipient::{self, Entity as MessageRecipient};
use crate::models::message_record::{self, Entity as MessageRecord};
use crate::models::message_warrant::{
    self, Entity as MessageWarrant, Model as MessageWarrantModel,
};
use crate::models::message_warrant_log::{
    self, Entity as MessageWarrantLog, Model as MessageWarrantLogModel,
};
use crate::models::moderation_review_item::Entity as ModerationReviewItem;
use crate::services::ServiceContext;
use crate::services::TextService;
use crate::services::audit::{AuditEvent, AuditService};
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value as JsonValue, json};
use std::collections::BTreeSet;
use std::net::IpAddr;
use time::OffsetDateTime;

const MAX_WARRANT_REFERENCE_CHARS: usize = 256;
const MAX_WARRANT_REASON_CHARS: usize = 2000;
const MAX_WARRANT_TTL_SECONDS: i64 = 30 * 24 * 60 * 60;
const DEFAULT_WARRANT_LIMIT: u64 = 50;
const MAX_WARRANT_LIMIT: u64 = 200;

#[derive(Deserialize, Debug, Clone)]
pub struct CreateMessageWarrant {
    pub disciplinary_item_id: Option<i64>,
    pub disciplinary_reference: String,
    pub reason: String,
    pub target_user_id: Option<i64>,
    pub counterparty_user_id: Option<i64>,
    pub target_record_id: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub window_start: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub window_end: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ExecuteMessageWarrant {
    pub message_warrant_id: i64,
    pub limit: Option<u64>,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RevokeMessageWarrant {
    pub message_warrant_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone, Copy, Default)]
pub struct ListMessageWarrantLog {
    pub message_warrant_id: Option<i64>,
    pub offset: Option<u64>,
    pub limit: Option<u64>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageWarrantRecordView {
    pub record_id: String,
    pub sender_id: i64,
    pub recipient_ids: Vec<i64>,
    pub subject: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub retracted_at: Option<OffsetDateTime>,
    pub body_html: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct ExecuteMessageWarrantOutput {
    pub warrant: MessageWarrantModel,
    pub matched_message_count: i64,
    pub messages: Vec<MessageWarrantRecordView>,
}

#[derive(Serialize, Debug, Clone)]
pub struct MessageWarrantLogListView {
    pub entries: Vec<MessageWarrantLogModel>,
    pub total: u64,
    pub offset: u64,
    pub limit: u64,
}

pub fn validate_warrant_input(
    input: &CreateMessageWarrant,
    current_time: OffsetDateTime,
) -> Result<()> {
    let reference = input.disciplinary_reference.trim();
    if reference.is_empty() || reference.chars().count() > MAX_WARRANT_REFERENCE_CHARS {
        bail!(Error::new(
            "message warrant requires a valid disciplinary reference",
            ErrorType::BadRequest,
        ));
    }
    let reason = input.reason.trim();
    if reason.is_empty() || reason.chars().count() > MAX_WARRANT_REASON_CHARS {
        bail!(Error::new(
            "message warrant requires a valid reason",
            ErrorType::BadRequest,
        ));
    }
    let has_record = input
        .target_record_id
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    if input.target_user_id.is_none() && !has_record {
        bail!(Error::new(
            "message warrant must specify target_user_id or target_record_id",
            ErrorType::BadRequest,
        ));
    }
    if input.counterparty_user_id.is_some() && input.target_user_id.is_none() {
        bail!(Error::new(
            "counterparty_user_id requires target_user_id",
            ErrorType::BadRequest,
        ));
    }
    if let (Some(start), Some(end)) = (input.window_start, input.window_end)
        && start > end
    {
        bail!(Error::new(
            "message warrant window_start cannot be after window_end",
            ErrorType::BadRequest,
        ));
    }
    let ttl = (input.expires_at - current_time).whole_seconds();
    if ttl <= 0 || ttl > MAX_WARRANT_TTL_SECONDS {
        bail!(Error::new(
            "message warrant expires_at must be in the future and at most 30 days",
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

pub fn is_warrant_active(
    warrant: &MessageWarrantModel,
    current_time: OffsetDateTime,
) -> bool {
    warrant.revoked_at.is_none() && warrant.expires_at > current_time
}

pub fn build_conditions_summary(warrant: &MessageWarrantModel) -> JsonValue {
    json!({
        "disciplinary_item_id": warrant.disciplinary_item_id,
        "disciplinary_reference": warrant.disciplinary_reference,
        "target_user_id": warrant.target_user_id,
        "counterparty_user_id": warrant.counterparty_user_id,
        "target_record_id": warrant.target_record_id,
        "window_start": warrant.window_start.map(|ts| ts.unix_timestamp()),
        "window_end": warrant.window_end.map(|ts| ts.unix_timestamp()),
        "expires_at": warrant.expires_at.unix_timestamp(),
    })
}

#[derive(Debug)]
pub struct MessageWarrantService;

impl MessageWarrantService {
    fn require_platform_admin(ctx: &ServiceContext<'_>) -> Result<i64> {
        let actor_user_id = ctx.request().user_id.ok_or_else(|| {
            Error::new("not authenticated", ErrorType::NotAuthenticated)
        })?;
        if actor_user_id != ADMIN_USER_ID {
            bail!(Error::new(
                "message warrants require platform administrator authority",
                ErrorType::PermissionDenied,
            ));
        }
        Ok(actor_user_id)
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateMessageWarrant,
    ) -> Result<MessageWarrantModel> {
        let actor_user_id = Self::require_platform_admin(ctx)?;
        let current_time = now();
        validate_warrant_input(&input, current_time)?;

        let txn = ctx.transaction();
        let make_error =
            || Error::new("failed to create message warrant", ErrorType::Message);

        if let Some(item_id) = input.disciplinary_item_id {
            let exists = ModerationReviewItem::find_by_id(item_id)
                .one(txn)
                .await
                .or_raise(make_error)?
                .is_some();
            if !exists {
                bail!(Error::new(
                    format!("disciplinary item ID {item_id} does not exist"),
                    ErrorType::ModerationReviewNotFound,
                ));
            }
        }

        let reference = input.disciplinary_reference.trim().to_owned();
        let reason = input.reason.trim().to_owned();
        let target_record_id = input
            .target_record_id
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());

        let warrant = message_warrant::ActiveModel {
            expires_at: Set(input.expires_at),
            issued_by_user_id: Set(actor_user_id),
            disciplinary_item_id: Set(input.disciplinary_item_id),
            disciplinary_reference: Set(reference.clone()),
            reason: Set(reason),
            target_user_id: Set(input.target_user_id),
            counterparty_user_id: Set(input.counterparty_user_id),
            target_record_id: Set(target_record_id),
            window_start: Set(input.window_start),
            window_end: Set(input.window_end),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        message_warrant_log::ActiveModel {
            message_warrant_id: Set(warrant.message_warrant_id),
            actor_user_id: Set(actor_user_id),
            action: Set(str!("created")),
            conditions_summary: Set(build_conditions_summary(&warrant)),
            matched_message_count: Set(0),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::MessageWarrantCreate {
                user_id: actor_user_id,
                message_warrant_id: warrant.message_warrant_id,
                disciplinary_item_id: warrant.disciplinary_item_id,
                disciplinary_reference: &reference,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(warrant)
    }

    pub async fn execute(
        ctx: &ServiceContext<'_>,
        input: ExecuteMessageWarrant,
    ) -> Result<ExecuteMessageWarrantOutput> {
        let actor_user_id = Self::require_platform_admin(ctx)?;
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to execute message warrant ID {}",
                    input.message_warrant_id
                ),
                ErrorType::Message,
            )
        };

        let warrant = MessageWarrant::find_by_id(input.message_warrant_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new("message warrant not found", ErrorType::BadRequest)
            })?;

        let current_time = now();
        if !is_warrant_active(&warrant, current_time) {
            bail!(Error::new(
                "message warrant is expired or revoked",
                ErrorType::PermissionDenied,
            ));
        }

        let limit = input
            .limit
            .unwrap_or(DEFAULT_WARRANT_LIMIT)
            .clamp(1, MAX_WARRANT_LIMIT);

        let mut condition = Condition::all();
        if let Some(record_id) = &warrant.target_record_id {
            condition =
                condition.add(message_record::Column::ExternalId.eq(record_id.clone()));
        }
        if let Some(window_start) = warrant.window_start {
            condition =
                condition.add(message_record::Column::CreatedAt.gte(window_start));
        }
        if let Some(window_end) = warrant.window_end {
            condition = condition.add(message_record::Column::CreatedAt.lte(window_end));
        }

        if let Some(target_user_id) = warrant.target_user_id {
            let recipient_records: Vec<String> = MessageRecipient::find()
                .filter(message_recipient::Column::RecipientId.eq(target_user_id))
                .all(txn)
                .await
                .or_raise(make_error)?
                .into_iter()
                .map(|row| row.record_id)
                .collect();
            let mut user_cond =
                Condition::any().add(message_record::Column::SenderId.eq(target_user_id));
            if !recipient_records.is_empty() {
                user_cond = user_cond
                    .add(message_record::Column::ExternalId.is_in(recipient_records));
            }
            condition = condition.add(user_cond);
        }

        if let Some(counterparty_user_id) = warrant.counterparty_user_id {
            let cp_records: Vec<String> = MessageRecipient::find()
                .filter(message_recipient::Column::RecipientId.eq(counterparty_user_id))
                .all(txn)
                .await
                .or_raise(make_error)?
                .into_iter()
                .map(|row| row.record_id)
                .collect();
            let mut cp_cond = Condition::any()
                .add(message_record::Column::SenderId.eq(counterparty_user_id));
            if !cp_records.is_empty() {
                cp_cond =
                    cp_cond.add(message_record::Column::ExternalId.is_in(cp_records));
            }
            condition = condition.add(cp_cond);
        }

        let records = MessageRecord::find()
            .filter(condition)
            .order_by_desc(message_record::Column::CreatedAt)
            .limit(limit)
            .all(txn)
            .await
            .or_raise(make_error)?;

        let mut recipients = MessageService::recipients_by_record(
            ctx,
            records
                .iter()
                .map(|record| record.external_id.clone())
                .collect(),
        )
        .await
        .or_raise(make_error)?;
        let bodies = TextService::get_all(
            ctx,
            records.iter().map(|record| record.compiled_hash.as_slice()),
        )
        .await
        .or_raise(make_error)?;
        let messages = records
            .into_iter()
            .zip(bodies)
            .map(|(record, body_html)| {
                let recipient_ids = recipients
                    .remove(&record.external_id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(user_id, _)| user_id)
                    .collect::<BTreeSet<_>>();
                MessageWarrantRecordView {
                    record_id: record.external_id,
                    sender_id: record.sender_id,
                    recipient_ids: recipient_ids.into_iter().collect(),
                    subject: record.subject,
                    created_at: record.created_at,
                    retracted_at: record.retracted_at,
                    body_html,
                }
            })
            .collect::<Vec<_>>();

        let matched_count = i64::try_from(messages.len()).unwrap_or(i64::MAX);
        let mut active: message_warrant::ActiveModel = warrant.clone().into();
        active.matched_message_count = Set(matched_count);
        active.execution_count = Set(warrant.execution_count.saturating_add(1));
        active.last_executed_at = Set(Some(current_time));
        let updated_warrant = active.update(txn).await.or_raise(make_error)?;

        message_warrant_log::ActiveModel {
            message_warrant_id: Set(updated_warrant.message_warrant_id),
            actor_user_id: Set(actor_user_id),
            action: Set(str!("executed")),
            conditions_summary: Set(build_conditions_summary(&updated_warrant)),
            matched_message_count: Set(matched_count),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::MessageWarrantExecute {
                user_id: actor_user_id,
                message_warrant_id: updated_warrant.message_warrant_id,
                matched_message_count: matched_count,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(ExecuteMessageWarrantOutput {
            warrant: updated_warrant,
            matched_message_count: matched_count,
            messages,
        })
    }

    pub async fn revoke(
        ctx: &ServiceContext<'_>,
        input: RevokeMessageWarrant,
    ) -> Result<MessageWarrantModel> {
        let actor_user_id = Self::require_platform_admin(ctx)?;
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to revoke message warrant ID {}",
                    input.message_warrant_id
                ),
                ErrorType::Message,
            )
        };

        let warrant = MessageWarrant::find_by_id(input.message_warrant_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new("message warrant not found", ErrorType::BadRequest)
            })?;

        if warrant.revoked_at.is_some() {
            return Ok(warrant);
        }

        let mut active: message_warrant::ActiveModel = warrant.clone().into();
        active.revoked_at = Set(Some(now()));
        active.revoked_by_user_id = Set(Some(actor_user_id));
        let updated = active.update(txn).await.or_raise(make_error)?;

        message_warrant_log::ActiveModel {
            message_warrant_id: Set(updated.message_warrant_id),
            actor_user_id: Set(actor_user_id),
            action: Set(str!("revoked")),
            conditions_summary: Set(build_conditions_summary(&updated)),
            matched_message_count: Set(updated.matched_message_count),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::MessageWarrantRevoke {
                user_id: actor_user_id,
                message_warrant_id: updated.message_warrant_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(updated)
    }

    pub async fn list_public_log(
        ctx: &ServiceContext<'_>,
        input: ListMessageWarrantLog,
    ) -> Result<MessageWarrantLogListView> {
        let txn = ctx.transaction();
        let make_error =
            || Error::new("failed to list message warrant log", ErrorType::Message);
        let offset = input.offset.unwrap_or(0);
        let limit = input
            .limit
            .unwrap_or(DEFAULT_WARRANT_LIMIT)
            .clamp(1, MAX_WARRANT_LIMIT);

        let mut condition = Condition::all();
        if let Some(warrant_id) = input.message_warrant_id {
            condition = condition
                .add(message_warrant_log::Column::MessageWarrantId.eq(warrant_id));
        }

        let total = MessageWarrantLog::find()
            .filter(condition.clone())
            .count(txn)
            .await
            .or_raise(make_error)?;

        let entries = MessageWarrantLog::find()
            .filter(condition)
            .order_by_desc(message_warrant_log::Column::CreatedAt)
            .order_by_desc(message_warrant_log::Column::MessageWarrantLogId)
            .offset(offset)
            .limit(limit)
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(MessageWarrantLogListView {
            entries,
            total,
            offset,
            limit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CreateMessageWarrant, MAX_WARRANT_TTL_SECONDS, build_conditions_summary,
        is_warrant_active, validate_warrant_input,
    };
    use super::{ExecuteMessageWarrant, MessageWarrantService};
    use crate::constants::ADMIN_USER_ID;
    use crate::models::message_warrant::Model as MessageWarrantModel;
    use crate::models::{audit_log, message_warrant_log};
    use crate::services::context::test_state::{
        sample_message_recipient, sample_message_record, sample_text, state_with_database,
    };
    use crate::services::{RequestContext, ServiceContext};
    use crate::types::MessageRecipientType::{Cc, Regular};
    use sea_orm::{DbBackend, MockDatabase, TransactionTrait};
    use std::net::{IpAddr, Ipv4Addr};
    use time::{Duration, OffsetDateTime};

    fn base_input(now: OffsetDateTime) -> CreateMessageWarrant {
        CreateMessageWarrant {
            disciplinary_item_id: Some(77),
            disciplinary_reference: "DISC-2026-077".to_owned(),
            reason: "Investigating harassment report".to_owned(),
            target_user_id: Some(42),
            counterparty_user_id: Some(99),
            target_record_id: None,
            window_start: Some(now - Duration::days(7)),
            window_end: Some(now),
            expires_at: now + Duration::hours(24),
            ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
        }
    }

    #[test]
    fn warrant_validation_enforces_scope_reference_and_expiry() {
        let now = OffsetDateTime::UNIX_EPOCH + Duration::days(100);
        assert!(validate_warrant_input(&base_input(now), now).is_ok());

        // Missing scoping condition (no user and no record) is rejected.
        let mut unbounded = base_input(now);
        unbounded.target_user_id = None;
        unbounded.counterparty_user_id = None;
        unbounded.target_record_id = None;
        assert!(validate_warrant_input(&unbounded, now).is_err());

        // Record-only scope is valid.
        let mut record_only = unbounded.clone();
        record_only.target_record_id = Some("rec_123".to_owned());
        assert!(validate_warrant_input(&record_only, now).is_ok());

        // Counterparty without target_user_id is rejected.
        let mut missing_target = record_only.clone();
        missing_target.counterparty_user_id = Some(99);
        assert!(validate_warrant_input(&missing_target, now).is_err());

        // Empty disciplinary reference or reason is rejected.
        let mut empty_ref = base_input(now);
        empty_ref.disciplinary_reference = "   ".to_owned();
        assert!(validate_warrant_input(&empty_ref, now).is_err());

        let mut empty_reason = base_input(now);
        empty_reason.reason = String::new();
        assert!(validate_warrant_input(&empty_reason, now).is_err());

        // Inverted time window is rejected.
        let mut bad_window = base_input(now);
        bad_window.window_start = Some(now + Duration::hours(1));
        bad_window.window_end = Some(now);
        assert!(validate_warrant_input(&bad_window, now).is_err());

        // Expired or overly long TTL is rejected.
        let mut past_expiry = base_input(now);
        past_expiry.expires_at = now;
        assert!(validate_warrant_input(&past_expiry, now).is_err());

        let mut excessive_ttl = base_input(now);
        excessive_ttl.expires_at = now + Duration::seconds(MAX_WARRANT_TTL_SECONDS + 1);
        assert!(validate_warrant_input(&excessive_ttl, now).is_err());
    }

    #[test]
    fn warrant_active_state_and_public_summary_exclude_private_body() {
        let now = OffsetDateTime::UNIX_EPOCH + Duration::days(100);
        let mut model = MessageWarrantModel {
            message_warrant_id: 5,
            created_at: now,
            revoked_at: None,
            expires_at: now + Duration::hours(12),
            issued_by_user_id: 1,
            revoked_by_user_id: None,
            disciplinary_item_id: Some(77),
            disciplinary_reference: "DISC-2026-077".to_owned(),
            reason: "Case review".to_owned(),
            target_user_id: Some(42),
            counterparty_user_id: None,
            target_record_id: None,
            window_start: None,
            window_end: None,
            matched_message_count: 2,
            execution_count: 1,
            last_executed_at: Some(now),
        };

        assert!(is_warrant_active(&model, now));
        assert!(!is_warrant_active(&model, model.expires_at));
        model.revoked_at = Some(now);
        assert!(!is_warrant_active(&model, now));

        let summary = build_conditions_summary(&model);
        assert_eq!(summary["disciplinary_reference"], "DISC-2026-077");
        assert_eq!(summary["target_user_id"], 42);
        assert!(summary.get("body_html").is_none());
    }

    async fn with_mock_context<T>(
        db: MockDatabase,
        user_id: i64,
        call: impl AsyncFnOnce(&ServiceContext<'_>) -> T,
    ) -> (T, usize) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx =
            ServiceContext::new(&state, &transaction).with_request(RequestContext {
                user_id: Some(user_id),
                ..Default::default()
            });
        let output = call(&ctx).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .filter(|statement| statement.sql.starts_with("SELECT"))
            .count();
        (output, queries)
    }

    #[tokio::test]
    async fn warrant_execution_loads_recipients_and_bodies_once() {
        let now = OffsetDateTime::now_utc();
        let warrant = MessageWarrantModel {
            message_warrant_id: 5,
            created_at: now,
            revoked_at: None,
            expires_at: now + Duration::hours(12),
            issued_by_user_id: ADMIN_USER_ID,
            revoked_by_user_id: None,
            disciplinary_item_id: None,
            disciplinary_reference: "DISC-2026-077".to_owned(),
            reason: "Case review".to_owned(),
            target_user_id: None,
            counterparty_user_id: None,
            target_record_id: None,
            window_start: Some(now),
            window_end: None,
            matched_message_count: 0,
            execution_count: 0,
            last_executed_at: None,
        };
        let log = message_warrant_log::Model {
            message_warrant_log_id: 1,
            created_at: now,
            message_warrant_id: 5,
            actor_user_id: ADMIN_USER_ID,
            action: "executed".to_owned(),
            conditions_summary: serde_json::Value::Null,
            matched_message_count: 2,
        };
        let audit = audit_log::Model {
            event_id: 1,
            event_type: "message_warrant.execute".to_owned(),
            created_at: now,
            ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST).into(),
            user_id: Some(ADMIN_USER_ID),
            site_id: None,
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        };
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[warrant.clone()]])
            .append_query_results([[
                sample_message_record("b", 7),
                sample_message_record("a", 7),
            ]])
            .append_query_results([[
                sample_message_recipient("b", 9, Regular),
                sample_message_recipient("b", 8, Regular),
                sample_message_recipient("b", 9, Cc),
            ]])
            .append_query_results([["a", "b"].map(sample_text)])
            .append_query_results([[warrant]])
            .append_query_results([[log]])
            .append_query_results([[audit]]);
        let (output, queries) = with_mock_context(db, ADMIN_USER_ID, async |ctx| {
            MessageWarrantService::execute(
                ctx,
                ExecuteMessageWarrant {
                    message_warrant_id: 5,
                    limit: None,
                    ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                },
            )
            .await
        })
        .await;
        let output = output.unwrap();
        assert_eq!(queries, 4);
        assert_eq!(output.matched_message_count, 2);
        assert_eq!(output.messages[0].body_html, "b");
        assert_eq!(output.messages[0].recipient_ids, [8, 9]);
        assert!(output.messages[1].recipient_ids.is_empty());
    }
}
