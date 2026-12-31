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
        let object_id = input.object_id.trim();
        let object_id = match object_id.parse::<i64>() {
            Ok(user_id) if object_type == "user" => user_id.to_string(),
            _ => object_id.to_owned(),
        };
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
    use super::*;
    use crate::constants::ADMIN_USER_ID;
    use crate::models::{message, role_permission, user, wikidot_user};
    use crate::services::context::RequestContext;
    use crate::services::context::test_state::{
        sample_message_record, sample_role, sample_site, sample_text, sample_user,
    };
    use crate::services::user::test_support::Script;
    use crate::types::{Action, Resource};
    use std::fmt::Debug;
    use std::net::{IpAddr, Ipv4Addr};
    use time::OffsetDateTime;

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

    const ACTOR_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));
    const REPORTER: i64 = 42;
    const TARGET: i64 = 43;

    fn acting_as(user_id: Option<i64>) -> Script {
        Script::default().request(RequestContext {
            user_id,
            ..Default::default()
        })
    }

    fn reporter() -> Script {
        acting_as(Some(REPORTER))
    }

    fn platform_admin() -> Script {
        acting_as(Some(ADMIN_USER_ID))
    }

    fn report(object_type: &str, object_id: &str) -> moderation_review_item::Model {
        moderation_review_item::Model {
            review_item_id: 5,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            resolved_at: None,
            site_id: None,
            item_type: str!("report"),
            object_type: str!(object_type),
            object_id: str!(object_id),
            filter_id: None,
            field: None,
            status: str!("open"),
            resolution_outcome: None,
            resolved_by: None,
            resolution_note: None,
            dedupe_key: ReportService::dedupe_key(object_type, object_id, REPORTER),
            occurrence_count: 1,
            reporter_user_id: Some(REPORTER),
            report_reason: Some(str!("spam")),
            report_body: None,
            resolution_note_visibility: str!("reviewer_only"),
            vandalism_score_id: None,
        }
    }

    fn message_copy() -> message::Model {
        message::Model {
            internal_id: 1,
            record_id: str!("msg-1"),
            user_id: REPORTER,
            flag_read: true,
            flag_inbox: true,
            flag_outbox: false,
            flag_self: false,
            flag_trash: false,
            flag_star: false,
            tags: Vec::new(),
        }
    }

    fn deleted_user(user_id: i64) -> user::Model {
        user::Model {
            deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..sample_user(user_id)
        }
    }

    fn wikidot_user(is_deleted: bool) -> wikidot_user::Model {
        wikidot_user::Model {
            user_id: 43,
            created_at: OffsetDateTime::UNIX_EPOCH,
            fetched_at: OffsetDateTime::UNIX_EPOCH,
            is_deleted,
            name: Some(str!("Imported User")),
            slug: Some(str!("imported-user")),
            avatar_s3_hash: None,
            real_name: None,
            gender: None,
            birthday: None,
            location: None,
            biography: None,
            website: None,
            karma: 0,
            is_pro: false,
        }
    }

    /// The reporter sees the user.
    fn known_user() -> Script {
        reporter().rows([sample_user(TARGET)])
    }

    /// The message exists and the reporter has a copy of it.
    fn known_message() -> Script {
        reporter()
            .rows([sample_message_record("msg-1", TARGET)])
            .rows([message_copy()])
    }

    /// The attempt counters of the reporter and of the subject after this report.
    fn counted(script: Script, by_reporter: i64, on_subject: i64) -> Script {
        script
            .affected(0)
            .value("attempts", by_reporter)
            .affected(0)
            .value("attempts", on_subject)
    }

    /// The lock, the search for an open report, the new report and its audit event.
    fn stored(script: Script, report: moderation_review_item::Model) -> Script {
        script
            .affected(1)
            .no_rows()
            .rows([report])
            .value("event_id", 1i64)
    }

    fn new_report(object_type: &str, object_id: &str) -> CreateReport {
        CreateReport {
            object_type: str!(object_type),
            object_id: str!(object_id),
            reason: str!("spam"),
            body: None,
            ip_address: ACTOR_IP,
        }
    }

    /// Checks the error type that a database failure at each statement surfaces as, in order.
    async fn assert_failures<T: Debug>(
        script: &Script,
        expected: &[ErrorType],
        call: impl AsyncFn(&ServiceContext<'_>) -> Result<T>,
    ) {
        for (index, expected) in expected.iter().enumerate() {
            let (output, _) = script.failing_at(index).run(&call).await;
            assert_eq!(&output.unwrap_err().error_type, expected, "{index}");
        }
    }

    fn assert_nothing_written(sql: &[String]) {
        assert!(sql.iter().all(|sql| sql.starts_with("SELECT")), "{sql:#?}");
    }

    #[tokio::test]
    async fn a_user_report_is_stored_once_and_audited() {
        let script = stored(counted(known_user(), 1, 1), report("user", "43"));
        let input = CreateReport {
            object_type: str!(" User "),
            reason: str!(" SPAM "),
            body: Some(str!(" details ")),
            ..new_report("user", " 43 ")
        };
        let (view, sql) = script
            .run(async |ctx| ReportService::create(ctx, input).await)
            .await;
        let expected = ReportCreateView {
            report_id: 5,
            created: true,
        };
        assert_eq!(view.unwrap(), expected);

        let key = ReportService::dedupe_key("user", "43", REPORTER);
        assert!(sql[2].contains("'report:reporter:42'"));
        assert!(sql[4].contains("'report:subject:user:43'"));
        assert!(sql[5].contains("pg_advisory_xact_lock") && sql[5].contains(&key));
        assert!(sql[6].contains(&format!(r#""dedupe_key" = '{key}'"#)));
        assert!(sql[6].contains(r#""status" = 'open'"#));
        assert!(sql[7].contains(&format!(
            "(NULL, 'report', 'user', '43', NULL, NULL, 'open', '{key}', 1, 42, 'spam', 'details', 'reviewer_only')",
        )));
        assert!(sql[8].contains(
            r#"('report.create', '192.0.2.10/32', 42, NULL, NULL, 5, NULL, '{"object_type":"user","object_id":"43","reason":"spam"}', NULL, NULL)"#,
        ));
    }

    #[tokio::test]
    async fn another_spelling_of_a_user_id_is_the_same_subject() {
        let key = ReportService::dedupe_key("user", "43", REPORTER);
        for object_id in ["43", "+43", "0043"] {
            let input = new_report("user", object_id);
            let (view, sql) = counted(known_user(), 1, 1)
                .affected(1)
                .rows([report("user", "43")])
                .run(async |ctx| ReportService::create(ctx, input).await)
                .await;
            let expected = ReportCreateView {
                report_id: 5,
                created: false,
            };
            assert_eq!(view.unwrap(), expected, "{object_id}");
            assert!(sql[4].contains("'report:subject:user:43'"));
            assert!(sql[6].contains(&format!(r#""dedupe_key" = '{key}'"#)));
            assert!(!sql.iter().any(|sql| sql.contains("audit_log")));
        }
    }

    #[tokio::test]
    async fn reports_are_accepted_up_to_their_exact_limits() {
        let long_id = "m".repeat(128);
        for input in [
            new_report("message", &long_id),
            CreateReport {
                reason: "a-1_".repeat(16),
                ..new_report("message", "msg-1")
            },
            CreateReport {
                body: Some("\u{3042}".repeat(2000)),
                ..new_report("message", "msg-1")
            },
            CreateReport {
                body: Some(str!("  ")),
                ..new_report("message", "msg-1")
            },
        ] {
            let body = match &input.body {
                Some(body) if !body.trim().is_empty() => format!("'{body}'"),
                _ => str!("NULL"),
            };
            let values = format!("42, '{}', {body}, 'reviewer_only')", input.reason);
            let counters = counted(known_message(), 20, 50);
            let (view, sql) = stored(counters, report("message", "msg-1"))
                .run(async |ctx| ReportService::create(ctx, input).await)
                .await;
            assert!(view.unwrap().created);
            assert!(sql[8].contains(&values));
        }
    }

    #[tokio::test]
    async fn malformed_reports_are_refused_before_any_statement() {
        let with_reason = |reason: &str| CreateReport {
            reason: str!(reason),
            ..new_report("user", "43")
        };
        for input in [
            new_report("", "43"),
            new_report("page", "43"),
            new_report("user", "  "),
            new_report("message", &"m".repeat(129)),
            with_reason(" "),
            with_reason("bad reason"),
            with_reason("caf\u{e9}"),
            with_reason(&"a".repeat(65)),
            CreateReport {
                body: Some("a".repeat(2001)),
                ..new_report("user", "43")
            },
            new_report("user", "42"),
        ] {
            let (view, _) = reporter()
                .run(async |ctx| ReportService::create(ctx, input).await)
                .await;
            assert_eq!(view.unwrap_err().error_type, ErrorType::BadRequest);
        }
        for (script, input, expected) in [
            (
                acting_as(None),
                new_report("user", "43"),
                ErrorType::NotAuthenticated,
            ),
            (
                reporter(),
                new_report("user", "someone"),
                ErrorType::UserNotFound,
            ),
        ] {
            let (view, _) = script
                .run(async |ctx| ReportService::create(ctx, input).await)
                .await;
            assert_eq!(view.unwrap_err().error_type, expected);
        }
    }

    #[tokio::test]
    async fn missing_and_unseen_subjects_are_refused_alike() {
        let unseen = reporter()
            .rows([sample_message_record("msg-1", TARGET)])
            .no_rows();
        for (script, object_type, object_id, expected) in [
            (
                reporter().no_rows().no_rows(),
                "user",
                "43",
                "user report target does not exist",
            ),
            (
                reporter().rows([deleted_user(TARGET)]),
                "user",
                "43",
                "user report target does not exist",
            ),
            (
                reporter().no_rows().rows([wikidot_user(true)]),
                "user",
                "43",
                "user report target does not exist",
            ),
            (
                reporter().no_rows(),
                "message",
                "msg-1",
                "message report target does not exist",
            ),
            (
                unseen,
                "message",
                "msg-1",
                "message report target does not exist",
            ),
        ] {
            let input = new_report(object_type, object_id);
            let (view, sql) = script
                .run(async |ctx| ReportService::create(ctx, input).await)
                .await;
            assert_eq!(view.unwrap_err().message, expected);
            assert_nothing_written(&sql);
        }
    }

    #[tokio::test]
    async fn a_message_is_looked_up_among_the_messages_of_the_reporter() {
        let script = known_message().no_rows();
        let (_, sql) = script.run(message_flag).await;
        assert!(sql[0].contains(r#""message_record"."external_id" = 'msg-1'"#));
        assert!(sql[1].contains(r#""message"."record_id" = 'msg-1'"#));
        assert!(sql[1].contains(r#""message"."user_id" = 42"#));
    }

    #[tokio::test]
    async fn one_report_past_either_hourly_limit_is_refused() {
        let one_counter = known_user().affected(0).value("attempts", 21i64);
        for script in [one_counter, counted(known_user(), 20, 51)] {
            let (view, sql) = script
                .run(async |ctx| {
                    ReportService::create(ctx, new_report("user", "43")).await
                })
                .await;
            assert_eq!(view.unwrap_err().error_type, ErrorType::RateLimited);
            assert!(sql[2].contains("20::bigint + 1"));
            assert!(!sql.iter().any(|sql| sql.contains("moderation_review_item")));
        }
    }

    #[tokio::test]
    async fn report_creation_names_the_failing_part() {
        let counters = [const { ErrorType::DatabaseQuery }; 4];
        let storage = [const { ErrorType::ModerationReview }; 4];
        assert_failures(
            &stored(counted(known_user(), 1, 1), report("user", "43")),
            &[&[ErrorType::User], &counters[..], &storage[..]].concat(),
            async |ctx| ReportService::create(ctx, new_report("user", "43")).await,
        )
        .await;
        assert_failures(
            &stored(counted(known_message(), 1, 1), report("message", "msg-1")),
            &[
                &[ErrorType::Message, ErrorType::Message],
                &counters[..],
                &storage[..],
            ]
            .concat(),
            async |ctx| ReportService::create(ctx, new_report("message", "msg-1")).await,
        )
        .await;
    }

    async fn user_flag(ctx: &ServiceContext<'_>) -> Result<bool> {
        let input = GetUserReportFlag {
            target_user_id: TARGET,
        };
        Ok(ReportService::user_flag(ctx, input).await?.flagged)
    }

    async fn retract_user_flag(ctx: &ServiceContext<'_>) -> Result<bool> {
        let input = RetractUserReportFlag {
            target_user_id: TARGET,
            ip_address: ACTOR_IP,
        };
        let view = ReportService::retract_user_flag(ctx, input).await?;
        Ok(view.retracted)
    }

    async fn message_flag(ctx: &ServiceContext<'_>) -> Result<bool> {
        let input = GetMessageReportFlag {
            record_id: str!(" msg-1 "),
        };
        Ok(MessageReportService::message_flag(ctx, input)
            .await?
            .flagged)
    }

    async fn retract_message_flag(ctx: &ServiceContext<'_>) -> Result<bool> {
        let input = RetractMessageReportFlag {
            record_id: str!(" msg-1 "),
            ip_address: ACTOR_IP,
        };
        let view = MessageReportService::retract_message_flag(ctx, input).await?;
        Ok(view.retracted)
    }

    /// Checks that a search finds only the reporter's own open report on the subject.
    fn assert_own_open_report(sql: &str, object_type: &str, object_id: &str) {
        let key = ReportService::dedupe_key(object_type, object_id, REPORTER);
        for (column, value) in [
            ("item_type", "report"),
            ("object_type", object_type),
            ("object_id", object_id),
            ("dedupe_key", &key),
            ("status", "open"),
        ] {
            assert!(
                sql.contains(&format!(r#""{column}" = '{value}'"#)),
                "{column}"
            );
        }
    }

    #[tokio::test]
    async fn a_flag_is_set_while_the_reporter_has_an_open_report() {
        let imported = reporter().no_rows().rows([wikidot_user(false)]);
        for subject in [known_user(), imported] {
            let (flagged, sql) = subject
                .clone()
                .rows([report("user", "43")])
                .run(user_flag)
                .await;
            assert!(flagged.unwrap());
            assert_own_open_report(sql.last().unwrap(), "user", "43");
            let (flagged, _) = subject.no_rows().run(user_flag).await;
            assert!(!flagged.unwrap());
        }

        let reported = known_message().rows([report("message", "msg-1")]);
        let (flagged, sql) = reported.run(message_flag).await;
        assert!(flagged.unwrap());
        assert_own_open_report(&sql[2], "message", "msg-1");
        let (flagged, _) = known_message().no_rows().run(message_flag).await;
        assert!(!flagged.unwrap());

        let expected = [ErrorType::User, ErrorType::ModerationReview];
        assert_failures(
            &known_user().rows([report("user", "43")]),
            &expected,
            user_flag,
        )
        .await;
        let expected = [
            ErrorType::Message,
            ErrorType::Message,
            ErrorType::ModerationReview,
        ];
        assert_failures(&reported, &expected, message_flag).await;
    }

    #[tokio::test]
    async fn flags_need_a_signed_in_reporter_and_a_plausible_subject() {
        for (user_id, target_user_id, record_id, expected) in [
            (
                None,
                TARGET,
                "msg-1",
                [ErrorType::NotAuthenticated, ErrorType::NotAuthenticated],
            ),
            (
                Some(REPORTER),
                0,
                "  ",
                [ErrorType::UserNotFound, ErrorType::MessageNotFound],
            ),
            (
                Some(REPORTER),
                -1,
                &"m".repeat(129),
                [ErrorType::UserNotFound, ErrorType::MessageNotFound],
            ),
        ] {
            let (errors, _) = acting_as(user_id)
                .run(async |ctx| {
                    let user_flag = GetUserReportFlag { target_user_id };
                    let user_retraction = RetractUserReportFlag {
                        target_user_id,
                        ip_address: ACTOR_IP,
                    };
                    let message_flag = GetMessageReportFlag {
                        record_id: str!(record_id),
                    };
                    let message_retraction = RetractMessageReportFlag {
                        record_id: str!(record_id),
                        ip_address: ACTOR_IP,
                    };
                    [
                        ReportService::user_flag(ctx, user_flag).await.unwrap_err(),
                        ReportService::message_flag(ctx, message_flag)
                            .await
                            .unwrap_err(),
                        ReportService::retract_user_flag(ctx, user_retraction)
                            .await
                            .unwrap_err(),
                        ReportService::retract_message_flag(ctx, message_retraction)
                            .await
                            .unwrap_err(),
                    ]
                    .map(|error| error.error_type.clone())
                })
                .await;
            assert_eq!(errors[..2], expected);
            assert_eq!(errors[2..], expected);
        }
    }

    #[tokio::test]
    async fn retracting_resolves_the_own_open_report_and_is_audited() {
        let retracting = |subject: Script, open: moderation_review_item::Model| {
            subject
                .affected(1)
                .rows([open.clone()])
                .rows([open])
                .value("event_id", 1i64)
        };
        let of_user = retracting(known_user(), report("user", "43"));
        let of_message = retracting(known_message(), report("message", "msg-1"));
        let (user_retracted, user_sql) = of_user.run(retract_user_flag).await;
        let (message_retracted, message_sql) = of_message.run(retract_message_flag).await;
        assert!(user_retracted.unwrap() && message_retracted.unwrap());
        for (sql, object_type, object_id) in [
            (&user_sql[1..], "user", "43"),
            (&message_sql[2..], "message", "msg-1"),
        ] {
            let key = ReportService::dedupe_key(object_type, object_id, REPORTER);
            assert!(sql[0].contains("pg_advisory_xact_lock") && sql[0].contains(&key));
            assert_own_open_report(&sql[1], object_type, object_id);
            assert!(sql[2].starts_with(r#"UPDATE "moderation_review_item" SET "#));
            assert!(sql[2].contains(
                r#""status" = 'resolved', "resolution_outcome" = 'reporter_retracted', "resolved_by" = 42, "resolution_note" = NULL WHERE "moderation_review_item"."review_item_id" = 5"#,
            ));
            assert!(sql[3].contains(
                "('moderation_review.resolve', '192.0.2.10/32', 42, NULL, NULL, 5, NULL, 'reporter_retracted', NULL, NULL)",
            ));
        }

        let storage = [const { ErrorType::ModerationReview }; 4];
        assert_failures(
            &of_user,
            &[&[ErrorType::User], &storage[..]].concat(),
            retract_user_flag,
        )
        .await;
        assert_failures(
            &of_message,
            &[&[ErrorType::Message, ErrorType::Message], &storage[..]].concat(),
            retract_message_flag,
        )
        .await;
    }

    #[tokio::test]
    async fn retracting_without_an_open_report_changes_nothing() {
        let nothing_open = |subject: Script| subject.affected(1).no_rows();
        let (retracted, sql) = nothing_open(known_user()).run(retract_user_flag).await;
        assert!(!retracted.unwrap());
        assert_nothing_written(&sql);

        let (retracted, sql) = nothing_open(known_message())
            .run(retract_message_flag)
            .await;
        assert!(!retracted.unwrap());
        assert_nothing_written(&sql);
    }

    #[tokio::test]
    async fn a_report_list_holds_reports_alone() {
        let input = || ListReports {
            site_id: None,
            status: Some(str!("open")),
            object_type: Some(str!("user")),
            cursor: Some(9),
            limit: Some(1),
        };
        let (list, sql) = platform_admin()
            .rows([report("user", "43")])
            .run(async |ctx| ReportService::list(ctx, input()).await)
            .await;
        assert_eq!(list.unwrap().items[0].review_item_id, 5);
        for predicate in [
            r#""item_type" = 'report'"#,
            r#""status" = 'open'"#,
            r#""object_type" = 'user'"#,
            r#""review_item_id" < 9"#,
            "LIMIT 2",
        ] {
            assert!(sql[0].contains(predicate), "{predicate}");
        }

        let (list, _) = reporter()
            .run(async |ctx| ReportService::list(ctx, input()).await)
            .await;
        assert_eq!(list.unwrap_err().error_type, ErrorType::PermissionDenied);
    }

    async fn get(ctx: &ServiceContext<'_>) -> Result<ReportDetailView> {
        ReportService::get(ctx, GetReport { report_id: 5 }).await
    }

    fn event(event_type: &str, details: [Option<&str>; 2]) -> audit_log::Model {
        audit_log::Model {
            event_id: 1,
            event_type: str!(event_type),
            created_at: OffsetDateTime::UNIX_EPOCH,
            ip_address: ACTOR_IP.into(),
            user_id: Some(REPORTER),
            site_id: None,
            page_id: None,
            extra_id_1: Some(5),
            extra_id_2: None,
            extra_string_1: details[0].map(str::to_owned),
            extra_string_2: details[1].map(str::to_owned),
            extra_number: None,
        }
    }

    fn identity(user_id: i64, name: Option<&str>, state: &str) -> ReportUserIdentityView {
        ReportUserIdentityView {
            user_id,
            user_name: name.map(str::to_owned),
            user_slug: name.map(|name| name.to_lowercase().replace(' ', "-")),
            state: str!(state),
        }
    }

    #[tokio::test]
    async fn a_user_report_names_its_subject_even_after_deletion() {
        let found = |object_id| platform_admin().rows([report("user", object_id)]);
        let known = || sample_user(REPORTER);
        for (script, object_id, expected) in [
            (
                found("43").rows([known(), sample_user(TARGET)]),
                "43",
                Some(identity(TARGET, Some("Example User"), "active")),
            ),
            (
                found("43")
                    .rows([known(), deleted_user(TARGET)])
                    .rows([deleted_user(TARGET)])
                    .no_rows(),
                "43",
                Some(identity(TARGET, None, "deleted")),
            ),
            (
                found("43").rows([known()]).no_rows().no_rows().no_rows(),
                "43",
                Some(identity(TARGET, None, "missing")),
            ),
            (found("someone").rows([known()]), "someone", None),
        ] {
            let (detail, _) = script.no_rows().no_rows().run(get).await;
            let detail = detail.unwrap();
            let reporter = identity(REPORTER, Some("Example User"), "active");
            assert_eq!(detail.reporter, reporter);
            assert_eq!(
                detail.subject,
                ReportSubjectView {
                    object_type: str!("user"),
                    object_id: str!(object_id),
                    user: expected,
                    message: None,
                }
            );
        }
    }

    #[tokio::test]
    async fn a_message_report_shows_the_message_while_it_exists() {
        let found = || platform_admin().rows([report("message", "msg-1")]);
        let readable = found()
            .rows([sample_message_record("msg-1", TARGET)])
            .rows([sample_text("<p>Hello</p>")])
            .rows([sample_user(REPORTER), sample_user(TARGET)])
            .no_rows()
            .no_rows();
        let gone = found()
            .no_rows()
            .rows([sample_user(REPORTER)])
            .no_rows()
            .no_rows();
        let context = ReportMessageContextView {
            record_id: str!("msg-1"),
            subject: str!("subject msg-1"),
            sender: identity(TARGET, Some("Example User"), "active"),
            created_at: OffsetDateTime::UNIX_EPOCH,
            retracted_at: None,
            body_html: str!("<p>Hello</p>"),
        };
        for (script, expected) in [(&readable, Some(context)), (&gone, None)] {
            let (detail, _) = script.run(get).await;
            let subject = detail.unwrap().subject;
            assert_eq!(subject.message, expected);
            assert_eq!(subject.user, None);
        }
        let expected = [
            ErrorType::ModerationReview,
            ErrorType::Message,
            ErrorType::Text,
            ErrorType::User,
            ErrorType::AuditLog,
            ErrorType::ModerationReview,
        ];
        assert_failures(&readable, &expected, get).await;
    }

    #[tokio::test]
    async fn a_report_on_an_unknown_kind_of_object_shows_only_its_reference() {
        let (detail, _) = platform_admin()
            .rows([report("page", "10")])
            .rows([sample_user(REPORTER)])
            .no_rows()
            .no_rows()
            .run(get)
            .await;
        let subject = detail.unwrap().subject;
        assert_eq!((subject.user, subject.message), (None, None));
        assert_eq!(subject.object_id, "10");
    }

    #[tokio::test]
    async fn a_report_shows_its_history_and_addresses_to_platform_staff_alone() {
        let on_site = moderation_review_item::Model {
            site_id: Some(1),
            ..report("user", "43")
        };
        let earlier = moderation_review_item::Model {
            review_item_id: 4,
            status: str!("resolved"),
            ..on_site.clone()
        };
        let site_editor = reporter()
            .rows([on_site.clone()])
            .no_rows()
            .rows([sample_role()])
            .no_rows()
            .no_rows()
            .rows([role_permission::Model {
                permission_id: 1,
                role_id: 7,
                site_id: 1,
                resource_type: Resource::Site,
                resource_category_id: None,
                action: Action::Edit,
            }])
            .rows([sample_site()]);
        for (script, address) in [
            (platform_admin().rows([on_site]), Some(ACTOR_IP)),
            (site_editor, None),
        ] {
            let (detail, sql) = script
                .rows([sample_user(REPORTER), sample_user(TARGET)])
                .rows([event("report.create", [None, None])])
                .rows([earlier.clone()])
                .run(get)
                .await;
            let detail = detail.unwrap();
            assert_eq!(detail.item.review_item_id, 5);
            assert_eq!(detail.audit_events.len(), 1);
            assert_eq!(detail.audit_events[0].ip_address, address);
            assert_eq!(detail.prior_resolved_reports.len(), 1);
            assert_eq!(detail.prior_resolved_reports[0].review_item_id, 4);

            let [events, prior] = sql.last_chunk().unwrap();
            assert!(events.contains(r#""extra_id_1" = 5"#));
            assert!(events.contains("IN ('report.create', 'moderation_review.resolve')"));
            assert_own_subject(prior);
        }
    }

    fn assert_own_subject(sql: &str) {
        for predicate in [
            r#""item_type" = 'report'"#,
            r#""object_type" = 'user'"#,
            r#""object_id" = '43'"#,
            r#""status" = 'resolved'"#,
            r#""review_item_id" <> 5"#,
        ] {
            assert!(sql.contains(predicate), "{predicate}");
        }
        assert!(sql.ends_with(r#""review_item_id" DESC LIMIT 20"#));
    }

    #[test]
    fn an_audit_event_shows_only_the_details_of_its_own_kind() {
        let metadata = r#"{"object_type":"user","object_id":"43","reason":"spam"}"#;
        for (row, creation, resolution) in [
            (
                event("report.create", [Some(metadata), Some("ignored")]),
                [Some("user"), Some("43"), Some("spam")],
                [None, None],
            ),
            (
                event("report.create", [Some(r#"{"reason":7}"#), None]),
                [None, None, None],
                [None, None],
            ),
            (
                event("report.create", [Some("not JSON"), None]),
                [None, None, None],
                [None, None],
            ),
            (
                event(
                    "moderation_review.resolve",
                    [Some("no_action"), Some("a note")],
                ),
                [None, None, None],
                [Some("no_action"), Some("a note")],
            ),
            (
                event("filter.flag", [Some(metadata), Some("ignored")]),
                [None, None, None],
                [None, None],
            ),
        ] {
            let view = ReportService::project_audit_event(row, false);
            let shown = [&view.object_type, &view.object_id, &view.reason];
            assert_eq!(shown.map(Option::as_deref), creation);
            let shown = [&view.outcome, &view.resolution_note];
            assert_eq!(shown.map(Option::as_deref), resolution);
            assert_eq!(view.actor_user_id, Some(REPORTER));
            assert_eq!(view.ip_address, None);
        }
    }

    async fn resolve(ctx: &ServiceContext<'_>) -> Result<ReportView> {
        let input = ResolveReport {
            report_id: 5,
            outcome: str!("no_action"),
            resolution_note: Some(str!("nothing wrong")),
            ip_address: ACTOR_IP,
        };
        ReportService::resolve(ctx, input).await
    }

    #[tokio::test]
    async fn only_an_authorized_reviewer_reads_or_resolves_a_report() {
        let flag = moderation_review_item::Model {
            item_type: str!("content_flag"),
            ..report("page", "10")
        };
        let orphan = moderation_review_item::Model {
            reporter_user_id: None,
            ..report("user", "43")
        };
        let found = || report("user", "43");
        for (script, expected) in [
            (
                platform_admin().no_rows(),
                ErrorType::ModerationReviewNotFound,
            ),
            (
                platform_admin().rows([flag.clone()]),
                ErrorType::ModerationReviewNotFound,
            ),
            (platform_admin().rows([orphan]), ErrorType::ModerationReview),
            (acting_as(None).rows([found()]), ErrorType::NotAuthenticated),
            (reporter().rows([found()]), ErrorType::PermissionDenied),
        ] {
            let (detail, _) = script.run(get).await;
            assert_eq!(detail.unwrap_err().error_type, expected);
        }
        for (script, expected) in [
            (
                platform_admin().rows([flag]),
                ErrorType::ModerationReviewNotFound,
            ),
            (
                reporter().rows([found()]).rows([found()]),
                ErrorType::PermissionDenied,
            ),
        ] {
            let (view, sql) = script.run(resolve).await;
            assert_eq!(view.unwrap_err().error_type, expected);
            assert_nothing_written(&sql);
        }
    }

    #[tokio::test]
    async fn a_reviewer_resolves_a_report_with_an_outcome_and_a_note() {
        let resolved = moderation_review_item::Model {
            status: str!("resolved"),
            resolution_outcome: Some(str!("no_action")),
            ..report("user", "43")
        };
        let script = platform_admin()
            .rows([report("user", "43")])
            .rows([report("user", "43")])
            .rows([resolved])
            .value("event_id", 1i64);
        let (view, sql) = script.run(resolve).await;
        let view = view.unwrap();
        assert_eq!(view.status, "resolved");
        assert_eq!(view.resolution_outcome.as_deref(), Some("no_action"));
        assert!(sql[3].contains(
            "('moderation_review.resolve', '192.0.2.10/32', -1, NULL, NULL, 5, NULL, 'no_action', 'nothing wrong', NULL)",
        ));
        script
            .assert_failures_surface(ErrorType::ModerationReview, resolve)
            .await;
    }
}
