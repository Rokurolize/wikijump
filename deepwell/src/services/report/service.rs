use super::structs::{
    CreateReport, GetMessageReportFlag, GetReport, GetUserReportFlag, ListReports,
    MessageReportFlagRetractView, MessageReportFlagView, ReportAuditEventView,
    ReportCreateView, ReportDetailView, ReportListView, ReportMessageContextView,
    ReportSubjectView, ReportUserIdentityView, ReportView, ResolveReport,
    RetractMessageReportFlag, RetractUserReportFlag, UserReportFlagRetractView,
    UserReportFlagView,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::audit_log::{self, Entity as AuditLog};
use crate::models::moderation_review_item::{
    self, ActiveModel as ItemActiveModel, Entity as ModerationReviewItem,
};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::authentication_attempt::AuthenticationAttemptService;
use crate::services::message::MessageService;
use crate::services::moderation_review::{
    ListModerationReviewItems, ModerationReviewService, ResolveModerationReviewItem,
};
use crate::services::text::TextService;
use crate::services::user::{User, UserService};
use crate::types::Reference;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseBackend,
    EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set, Statement, Value,
};
use serde_json::Value as JsonValue;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const REPORT_REASON_MAX_CHARS: usize = 64;
const REPORT_BODY_MAX_CHARS: usize = 2000;
const REPORTER_RATE_LIMIT: i64 = 20;
const SUBJECT_RATE_LIMIT: i64 = 50;
const REPORT_RATE_WINDOW_SECONDS: i64 = 3600;
const PRIOR_REPORT_LIMIT: u64 = 20;

#[derive(Debug)]
pub struct ReportService;

pub type MessageReportService = ReportService;

impl ReportService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateReport,
    ) -> Result<ReportCreateView> {
        let reporter_user_id = ctx.request().user_id.ok_or_else(|| {
            Error::new("not authenticated", ErrorType::NotAuthenticated)
        })?;
        let object_type = input.object_type.trim().to_ascii_lowercase();
        if !matches!(object_type.as_str(), "user" | "message") {
            return Err(Error::new(
                "unsupported report object type",
                ErrorType::BadRequest,
            )
            .into());
        }
        let object_id = input.object_id.trim().to_owned();
        if object_id.is_empty() || object_id.len() > 128 {
            return Err(Error::new(
                "invalid report object reference",
                ErrorType::BadRequest,
            )
            .into());
        }
        let reason = input.reason.trim().to_ascii_lowercase();
        if reason.is_empty()
            || reason.chars().count() > REPORT_REASON_MAX_CHARS
            || !reason.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'
            })
        {
            return Err(Error::new("invalid report reason", ErrorType::BadRequest).into());
        }
        let body = input.body.and_then(|body| {
            let body = body.trim().to_owned();
            (!body.is_empty()).then_some(body)
        });
        if body
            .as_deref()
            .is_some_and(|body| body.chars().count() > REPORT_BODY_MAX_CHARS)
        {
            return Err(
                Error::new("report body is too long", ErrorType::BadRequest).into()
            );
        }

        Self::validate_subject(ctx, &object_type, &object_id, reporter_user_id).await?;

        let reporter_bucket = format!("report:reporter:{reporter_user_id}");
        let subject_bucket = format!("report:subject:{object_type}:{object_id}");
        if !AuthenticationAttemptService::reserve(
            ctx,
            &reporter_bucket,
            REPORTER_RATE_LIMIT,
            REPORT_RATE_WINDOW_SECONDS,
        )
        .await?
            || !AuthenticationAttemptService::reserve(
                ctx,
                &subject_bucket,
                SUBJECT_RATE_LIMIT,
                REPORT_RATE_WINDOW_SECONDS,
            )
            .await?
        {
            return Err(Error::new("too many reports", ErrorType::RateLimited).into());
        }

        let dedupe_key = Self::dedupe_key(&object_type, &object_id, reporter_user_id);
        ctx.transaction()
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT pg_advisory_xact_lock(hashtextextended('report:' || $1::TEXT, 0))",
                [Value::from(dedupe_key.clone())],
            ))
            .await
            .or_raise(|| Error::new("failed to lock report", ErrorType::ModerationReview))?;

        if let Some(existing) = ModerationReviewItem::find()
            .filter(
                Condition::all()
                    .add(moderation_review_item::Column::DedupeKey.eq(dedupe_key.clone()))
                    .add(moderation_review_item::Column::Status.eq("open")),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load report", ErrorType::ModerationReview)
            })?
        {
            return Ok(ReportCreateView {
                report_id: existing.review_item_id,
                created: false,
            });
        }

        let item = ItemActiveModel {
            site_id: Set(None),
            item_type: Set(str!("report")),
            object_type: Set(object_type.clone()),
            object_id: Set(object_id.clone()),
            filter_id: Set(None),
            field: Set(None),
            status: Set(str!("open")),
            dedupe_key: Set(dedupe_key),
            occurrence_count: Set(1),
            reporter_user_id: Set(Some(reporter_user_id)),
            report_reason: Set(Some(reason.clone())),
            report_body: Set(body.clone()),
            resolution_note_visibility: Set(str!("reviewer_only")),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to create report", ErrorType::ModerationReview)
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::ReportCreate {
                user_id: reporter_user_id,
                review_item_id: item.review_item_id,
                object_type: &object_type,
                object_id: &object_id,
                reason: &reason,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit report creation",
                ErrorType::ModerationReview,
            )
        })?;

        Ok(ReportCreateView {
            report_id: item.review_item_id,
            created: true,
        })
    }

    pub async fn user_flag(
        ctx: &ServiceContext<'_>,
        input: GetUserReportFlag,
    ) -> Result<UserReportFlagView> {
        let reporter_user_id = ctx.request().user_id.ok_or_else(|| {
            Error::new("not authenticated", ErrorType::NotAuthenticated)
        })?;
        if input.target_user_id <= 0 {
            return Err(Error::new(
                "user report target does not exist",
                ErrorType::UserNotFound,
            )
            .into());
        }
        let object_id = input.target_user_id.to_string();
        Self::validate_subject(ctx, "user", &object_id, reporter_user_id).await?;
        let flagged = Self::open_user_report(ctx, input.target_user_id, reporter_user_id)
            .await?
            .is_some();
        Ok(UserReportFlagView { flagged })
    }

    pub async fn retract_user_flag(
        ctx: &ServiceContext<'_>,
        input: RetractUserReportFlag,
    ) -> Result<UserReportFlagRetractView> {
        let reporter_user_id = ctx.request().user_id.ok_or_else(|| {
            Error::new("not authenticated", ErrorType::NotAuthenticated)
        })?;
        if input.target_user_id <= 0 {
            return Err(Error::new(
                "user report target does not exist",
                ErrorType::UserNotFound,
            )
            .into());
        }
        let object_id = input.target_user_id.to_string();
        Self::validate_subject(ctx, "user", &object_id, reporter_user_id).await?;

        let dedupe_key = Self::dedupe_key("user", &object_id, reporter_user_id);
        ctx.transaction()
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT pg_advisory_xact_lock(hashtextextended('report:' || $1::TEXT, 0))",
                [Value::from(dedupe_key.clone())],
            ))
            .await
            .or_raise(|| Error::new("failed to lock report", ErrorType::ModerationReview))?;

        let Some(item) =
            Self::open_user_report(ctx, input.target_user_id, reporter_user_id).await?
        else {
            return Ok(UserReportFlagRetractView { retracted: false });
        };

        let resolved_at = now();
        ItemActiveModel {
            review_item_id: Set(item.review_item_id),
            status: Set(str!("resolved")),
            resolution_outcome: Set(Some(str!("reporter_retracted"))),
            resolved_by: Set(Some(reporter_user_id)),
            resolution_note: Set(None),
            resolved_at: Set(Some(resolved_at)),
            updated_at: Set(resolved_at),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to retract report", ErrorType::ModerationReview)
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::ModerationReviewResolve {
                user_id: reporter_user_id,
                site_id: item.site_id,
                review_item_id: item.review_item_id,
                outcome: "reporter_retracted",
                note: None,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit report retraction",
                ErrorType::ModerationReview,
            )
        })?;

        Ok(UserReportFlagRetractView { retracted: true })
    }

    pub async fn message_flag(
        ctx: &ServiceContext<'_>,
        input: GetMessageReportFlag,
    ) -> Result<MessageReportFlagView> {
        let reporter_user_id = ctx.request().user_id.ok_or_else(|| {
            Error::new("not authenticated", ErrorType::NotAuthenticated)
        })?;
        let record_id = input.record_id.trim();
        if record_id.is_empty() || record_id.len() > 128 {
            return Err(Error::new(
                "message report target does not exist",
                ErrorType::MessageNotFound,
            )
            .into());
        }
        Self::validate_subject(ctx, "message", record_id, reporter_user_id).await?;
        let flagged = Self::open_message_report(ctx, record_id, reporter_user_id)
            .await?
            .is_some();
        Ok(MessageReportFlagView { flagged })
    }

    pub async fn retract_message_flag(
        ctx: &ServiceContext<'_>,
        input: RetractMessageReportFlag,
    ) -> Result<MessageReportFlagRetractView> {
        let reporter_user_id = ctx.request().user_id.ok_or_else(|| {
            Error::new("not authenticated", ErrorType::NotAuthenticated)
        })?;
        let record_id = input.record_id.trim().to_owned();
        if record_id.is_empty() || record_id.len() > 128 {
            return Err(Error::new(
                "message report target does not exist",
                ErrorType::MessageNotFound,
            )
            .into());
        }
        Self::validate_subject(ctx, "message", &record_id, reporter_user_id).await?;

        let dedupe_key = Self::dedupe_key("message", &record_id, reporter_user_id);
        ctx.transaction()
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT pg_advisory_xact_lock(hashtextextended('report:' || $1::TEXT, 0))",
                [Value::from(dedupe_key.clone())],
            ))
            .await
            .or_raise(|| Error::new("failed to lock report", ErrorType::ModerationReview))?;

        let Some(item) =
            Self::open_message_report(ctx, &record_id, reporter_user_id).await?
        else {
            return Ok(MessageReportFlagRetractView { retracted: false });
        };

        let resolved_at = now();
        ItemActiveModel {
            review_item_id: Set(item.review_item_id),
            status: Set(str!("resolved")),
            resolution_outcome: Set(Some(str!("reporter_retracted"))),
            resolved_by: Set(Some(reporter_user_id)),
            resolution_note: Set(None),
            resolved_at: Set(Some(resolved_at)),
            updated_at: Set(resolved_at),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to retract report", ErrorType::ModerationReview)
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::ModerationReviewResolve {
                user_id: reporter_user_id,
                site_id: item.site_id,
                review_item_id: item.review_item_id,
                outcome: "reporter_retracted",
                note: None,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit report retraction",
                ErrorType::ModerationReview,
            )
        })?;

        Ok(MessageReportFlagRetractView { retracted: true })
    }

    async fn open_message_report(
        ctx: &ServiceContext<'_>,
        record_id: &str,
        reporter_user_id: i64,
    ) -> Result<Option<moderation_review_item::Model>> {
        let dedupe_key = Self::dedupe_key("message", record_id, reporter_user_id);
        ModerationReviewItem::find()
            .filter(
                Condition::all()
                    .add(moderation_review_item::Column::ItemType.eq("report"))
                    .add(moderation_review_item::Column::ObjectType.eq("message"))
                    .add(
                        moderation_review_item::Column::ObjectId.eq(record_id.to_owned()),
                    )
                    .add(moderation_review_item::Column::DedupeKey.eq(dedupe_key))
                    .add(moderation_review_item::Column::Status.eq("open")),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load report", ErrorType::ModerationReview))
    }

    async fn open_user_report(
        ctx: &ServiceContext<'_>,
        target_user_id: i64,
        reporter_user_id: i64,
    ) -> Result<Option<moderation_review_item::Model>> {
        let object_id = target_user_id.to_string();
        let dedupe_key = Self::dedupe_key("user", &object_id, reporter_user_id);
        ModerationReviewItem::find()
            .filter(
                Condition::all()
                    .add(moderation_review_item::Column::ItemType.eq("report"))
                    .add(moderation_review_item::Column::ObjectType.eq("user"))
                    .add(moderation_review_item::Column::ObjectId.eq(object_id))
                    .add(moderation_review_item::Column::DedupeKey.eq(dedupe_key))
                    .add(moderation_review_item::Column::Status.eq("open")),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load report", ErrorType::ModerationReview))
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        input: ListReports,
    ) -> Result<ReportListView> {
        ModerationReviewService::list(
            ctx,
            ListModerationReviewItems {
                site_id: input.site_id,
                status: input.status,
                item_type: Some(str!("report")),
                object_type: input.object_type,
                cursor: input.cursor,
                limit: input.limit,
            },
        )
        .await
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        input: GetReport,
    ) -> Result<ReportDetailView> {
        let item = ModerationReviewService::get_item(ctx, input.report_id).await?;
        if item.item_type != "report" {
            return Err(Error::new(
                "report does not exist",
                ErrorType::ModerationReviewNotFound,
            )
            .into());
        }
        let include_ip =
            ModerationReviewService::authorize_item(ctx, item.site_id).await?;
        let reporter_user_id = item.reporter_user_id.ok_or_else(|| {
            Error::new(
                "report is missing its reporter",
                ErrorType::ModerationReview,
            )
        })?;

        let mut identity_ids = BTreeSet::from([reporter_user_id]);
        let mut subject_user_id = None;
        let mut message_sender_id = None;
        let mut message_body_html = None;
        let mut message_record = None;
        match item.object_type.as_str() {
            "user" => {
                if let Ok(user_id) = item.object_id.parse::<i64>() {
                    identity_ids.insert(user_id);
                    subject_user_id = Some(user_id);
                }
            }
            "message" => {
                message_record =
                    MessageService::get_record_optional(ctx, &item.object_id)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to load report subject message",
                                ErrorType::Message,
                            )
                        })?;
                if let Some(record) = &message_record {
                    identity_ids.insert(record.sender_id);
                    message_sender_id = Some(record.sender_id);
                    message_body_html = Some(
                        TextService::get(ctx, &record.compiled_hash)
                            .await
                            .or_raise(|| {
                                Error::new(
                                    "failed to load report subject message text",
                                    ErrorType::Text,
                                )
                            })?,
                    );
                }
            }
            _ => {}
        }
        let mut identities =
            UserService::get_public_identities_or_tombstones(ctx, &identity_ids).await?;
        let reporter =
            Self::identity_view(reporter_user_id, identities.remove(&reporter_user_id));
        let subject_user = subject_user_id
            .map(|user_id| Self::identity_view(user_id, identities.remove(&user_id)));
        let message = match (message_record, message_sender_id, message_body_html) {
            (Some(record), Some(sender_id), Some(body_html)) => {
                Some(ReportMessageContextView {
                    record_id: record.external_id,
                    subject: record.subject,
                    sender: Self::identity_view(sender_id, identities.remove(&sender_id)),
                    created_at: record.created_at,
                    retracted_at: record.retracted_at,
                    body_html,
                })
            }
            _ => None,
        };

        let audit_rows = AuditLog::find()
            .filter(
                Condition::all()
                    .add(audit_log::Column::ExtraId1.eq(item.review_item_id))
                    .add(
                        audit_log::Column::EventType
                            .is_in(["report.create", "moderation_review.resolve"]),
                    ),
            )
            .order_by_asc(audit_log::Column::EventId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load report audit events", ErrorType::AuditLog)
            })?;
        let audit_events = audit_rows
            .into_iter()
            .map(|row| Self::project_audit_event(row, include_ip))
            .collect();

        let prior_resolved_reports = ModerationReviewItem::find()
            .filter(
                Condition::all()
                    .add(moderation_review_item::Column::ItemType.eq("report"))
                    .add(
                        moderation_review_item::Column::ObjectType
                            .eq(item.object_type.clone()),
                    )
                    .add(
                        moderation_review_item::Column::ObjectId
                            .eq(item.object_id.clone()),
                    )
                    .add(moderation_review_item::Column::Status.eq("resolved"))
                    .add(
                        moderation_review_item::Column::ReviewItemId
                            .ne(item.review_item_id),
                    ),
            )
            .order_by_desc(moderation_review_item::Column::ReviewItemId)
            .limit(PRIOR_REPORT_LIMIT)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load prior reports", ErrorType::ModerationReview)
            })?
            .into_iter()
            .map(ModerationReviewService::project_item)
            .collect();

        Ok(ReportDetailView {
            item: ModerationReviewService::project_item(item.clone()),
            reporter,
            subject: ReportSubjectView {
                object_type: item.object_type,
                object_id: item.object_id,
                user: subject_user,
                message,
            },
            audit_events,
            prior_resolved_reports,
        })
    }

    pub async fn resolve(
        ctx: &ServiceContext<'_>,
        input: ResolveReport,
    ) -> Result<ReportView> {
        let item = ModerationReviewService::get_item(ctx, input.report_id).await?;
        if item.item_type != "report" {
            return Err(Error::new(
                "report does not exist",
                ErrorType::ModerationReviewNotFound,
            )
            .into());
        }
        ModerationReviewService::resolve(
            ctx,
            ResolveModerationReviewItem {
                review_item_id: input.report_id,
                outcome: input.outcome,
                resolution_note: input.resolution_note,
                ip_address: input.ip_address,
            },
        )
        .await
    }

    async fn validate_subject(
        ctx: &ServiceContext<'_>,
        object_type: &str,
        object_id: &str,
        reporter_user_id: i64,
    ) -> Result<()> {
        match object_type {
            "user" => {
                let target_user_id = object_id.parse::<i64>().map_err(|_| {
                    Error::new(
                        "user report target does not exist",
                        ErrorType::UserNotFound,
                    )
                })?;
                Self::check_self_report(reporter_user_id, target_user_id)?;
                let target =
                    UserService::get_optional(ctx, Reference::Id(target_user_id)).await?;
                let active = match target {
                    Some(User::Wikijump(user)) => user.deleted_at.is_none(),
                    Some(User::Wikidot(user)) => !user.is_deleted,
                    None => false,
                };
                if !active {
                    return Err(Error::new(
                        "user report target does not exist",
                        ErrorType::UserNotFound,
                    )
                    .into());
                }
            }
            "message" => {
                let record = MessageService::get_record_optional(ctx, object_id)
                    .await
                    .or_raise(|| {
                        Error::new("failed to load report message", ErrorType::Message)
                    })?;
                if record.is_none() {
                    return Err(Error::new(
                        "message report target does not exist",
                        ErrorType::MessageNotFound,
                    )
                    .into());
                }
                let participant = MessageService::get_message_optional(
                    ctx,
                    object_id,
                    reporter_user_id,
                )
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to check report message access",
                        ErrorType::Message,
                    )
                })?;
                if participant.is_none() {
                    return Err(Error::new(
                        "message report target does not exist",
                        ErrorType::MessageNotFound,
                    )
                    .into());
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn identity_view(
        user_id: i64,
        identity: Option<Option<ftml::data::UserInfo<'static>>>,
    ) -> ReportUserIdentityView {
        match identity {
            Some(Some(identity)) => ReportUserIdentityView {
                user_id,
                user_name: Some(identity.user_name.into_owned()),
                user_slug: Some(identity.user_slug.into_owned()),
                state: str!("active"),
            },
            Some(None) => ReportUserIdentityView {
                user_id,
                user_name: None,
                user_slug: None,
                state: str!("deleted"),
            },
            None => ReportUserIdentityView {
                user_id,
                user_name: None,
                user_slug: None,
                state: str!("missing"),
            },
        }
    }

    fn project_audit_event(
        row: crate::models::audit_log::Model,
        include_ip: bool,
    ) -> ReportAuditEventView {
        let mut object_type = None;
        let mut object_id = None;
        let mut reason = None;
        let mut outcome = None;
        let mut resolution_note = None;
        if row.event_type == "report.create" {
            let metadata = row
                .extra_string_1
                .as_deref()
                .and_then(|value| serde_json::from_str::<JsonValue>(value).ok());
            if let Some(metadata) = metadata {
                object_type = metadata
                    .get("object_type")
                    .and_then(JsonValue::as_str)
                    .map(str::to_owned);
                object_id = metadata
                    .get("object_id")
                    .and_then(JsonValue::as_str)
                    .map(str::to_owned);
                reason = metadata
                    .get("reason")
                    .and_then(JsonValue::as_str)
                    .map(str::to_owned);
            }
        } else if row.event_type == "moderation_review.resolve" {
            outcome = row.extra_string_1.clone();
            resolution_note = row.extra_string_2.clone();
        }
        ReportAuditEventView {
            event_id: row.event_id,
            event_type: row.event_type,
            created_at: row.created_at,
            actor_user_id: row.user_id,
            ip_address: include_ip.then(|| row.ip_address.ip()),
            object_type,
            object_id,
            reason,
            outcome,
            resolution_note,
        }
    }

    fn check_self_report(reporter_user_id: i64, target_user_id: i64) -> Result<()> {
        if reporter_user_id == target_user_id {
            return Err(
                Error::new("you cannot report yourself", ErrorType::BadRequest).into(),
            );
        }
        Ok(())
    }

    fn dedupe_key(object_type: &str, object_id: &str, reporter_user_id: i64) -> String {
        hex::encode(Sha256::digest(
            format!("report\0{object_type}\0{object_id}\0{reporter_user_id}").as_bytes(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{MessageReportService, ReportService};

    #[test]
    fn report_dedupe_key_separates_message_and_user_namespaces() {
        let user_key = ReportService::dedupe_key("user", "123", 42);
        let msg_key = MessageReportService::dedupe_key("message", "123", 42);
        let other_reporter = MessageReportService::dedupe_key("message", "123", 43);
        assert_ne!(user_key, msg_key);
        assert_ne!(msg_key, other_reporter);
        assert_eq!(msg_key, ReportService::dedupe_key("message", "123", 42));
    }

    #[test]
    fn self_report_guard_rejects_same_user_id() {
        assert!(ReportService::check_self_report(42, 42).is_err());
        assert!(ReportService::check_self_report(42, 43).is_ok());
    }
}
