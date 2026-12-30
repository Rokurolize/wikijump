use super::structs::{
    EraseUserDataInput, EraseUserDataOutput, ExportUserDataInput, GdprErasureSummary,
    GdprLoginHistoryEntry, GdprNotificationEntry, GdprRequestRecord, GdprRetentionPolicy,
    GdprUserExport, GdprVoteEntry, ListGdprRequestsInput, PrivacyPreferencesOutput,
    RetentionPurgeOutput, RevisionErasureMode, UpdatePrivacyPreferencesInput,
};
use crate::constants::ANONYMOUS_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::email_token::{self, Entity as EmailToken};
use crate::models::file_revision::{self, Entity as FileRevision};
use crate::models::forum_post_revision::{self, Entity as ForumPostRevision};
use crate::models::gdpr_request::{self, Entity as GdprRequest};
use crate::models::login_history::{self, Entity as LoginHistory};
use crate::models::message_draft::{self, Entity as MessageDraft};
use crate::models::notification::{self, Entity as Notification};
use crate::models::page_draft::{self, Entity as PageDraft};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::page_vote::{self, Entity as PageVote};
use crate::models::relation::{self, Entity as Relation};
use crate::models::user::{self, Entity as User};
use crate::models::user_content_warning_tag::{self, Entity as UserContentWarningTag};
use crate::services::ServiceContext;
use crate::services::anonymization::validate_anonymizable_user;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::read_later::{ListReadLaterInput, ReadLaterService};
use crate::services::relation::relation_type_condition;
use crate::services::user::WikijumpUserOutput;
use crate::services::user_contributions::{
    ContributionSortOrder, ListUserContributionsInput, UserContributionsService,
};
use crate::services::{SessionService, UserService};
use crate::types::{Reference, RelationType};
use crate::utils::now;
use sea_orm::entity::prelude::IpNetwork;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, ExprTrait, QueryFilter,
    QueryOrder, Set,
};
use std::net::{IpAddr, Ipv4Addr};
use time::Duration;

pub const MAX_GDPR_REASON_LENGTH: usize = 500;
pub const MAX_PRIVACY_POLICY_VERSION_LENGTH: usize = 64;
pub const MIN_RETENTION_DAYS: u32 = 1;
pub const MAX_RETENTION_DAYS: u32 = 3650;

pub fn anonymized_deleted_email(user_id: i64) -> String {
    format!("deleted-{user_id}@anonymized.invalid")
}

pub fn validate_privacy_policy_version(version: &str) -> Result<String> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        bail!(Error::new(
            "privacy policy version must not be empty",
            ErrorType::BadRequest,
        ));
    }
    if trimmed.chars().count() > MAX_PRIVACY_POLICY_VERSION_LENGTH {
        bail!(Error::new(
            format!(
                "privacy policy version must be at most {MAX_PRIVACY_POLICY_VERSION_LENGTH} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn validate_retention_policy(policy: &GdprRetentionPolicy) -> Result<()> {
    if !(MIN_RETENTION_DAYS..=MAX_RETENTION_DAYS)
        .contains(&policy.login_history_retention_days)
    {
        bail!(Error::new(
            format!(
                "login_history_retention_days must be between {MIN_RETENTION_DAYS} and {MAX_RETENTION_DAYS}"
            ),
            ErrorType::BadRequest,
        ));
    }
    if !(MIN_RETENTION_DAYS..=MAX_RETENTION_DAYS)
        .contains(&policy.email_token_retention_days)
    {
        bail!(Error::new(
            format!(
                "email_token_retention_days must be between {MIN_RETENTION_DAYS} and {MAX_RETENTION_DAYS}"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

#[derive(Debug)]
pub struct GdprService;

impl GdprService {
    pub async fn export_user_data(
        ctx: &ServiceContext<'_>,
        input: ExportUserDataInput,
    ) -> Result<GdprUserExport> {
        let make_error = || {
            Error::new(
                format!("failed to export GDPR data for user ID {}", input.user_id),
                ErrorType::User,
            )
        };
        let target = UserService::get_real(ctx, Reference::Id(input.user_id))
            .await
            .or_raise(make_error)?;
        let profile = WikijumpUserOutput::new(target, Some(input.user_id));
        let txn = ctx.transaction();

        let login_history = LoginHistory::find()
            .filter(login_history::Column::UserId.eq(input.user_id))
            .order_by_desc(login_history::Column::CreatedAt)
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|row| GdprLoginHistoryEntry {
                outcome: format!("{:?}", row.outcome),
                ip_address: row.ip_address.to_string(),
                user_agent: row.user_agent,
                created_at: row.created_at,
            })
            .collect();

        let contributions = UserContributionsService::list(
            ctx,
            ListUserContributionsInput {
                user_id: input.user_id,
                site_id: None,
                kinds: Vec::new(),
                page_id: None,
                forum_thread_id: None,
                category: None,
                query: None,
                created_after: None,
                created_before: None,
                sort_order: ContributionSortOrder::NewestFirst,
                limit: Some(200),
                offset: Some(0),
            },
        )
        .await?
        .items;

        let votes: Vec<GdprVoteEntry> = PageVote::find()
            .filter(
                Condition::all()
                    .add(page_vote::Column::UserId.eq(input.user_id))
                    .add(page_vote::Column::DeletedAt.is_null()),
            )
            .order_by_desc(page_vote::Column::CreatedAt)
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|v| GdprVoteEntry {
                page_id: v.page_id,
                rating_system: v.rating_system,
                value: v.value,
                created_at: v.created_at,
            })
            .collect();

        let read_later = ReadLaterService::list(
            ctx,
            ListReadLaterInput {
                user_id: input.user_id,
                site_id: None,
                limit: Some(200),
                offset: Some(0),
            },
        )
        .await?
        .items;

        let notifications: Vec<GdprNotificationEntry> = Notification::find()
            .filter(
                Condition::all()
                    .add(notification::Column::UserId.eq(input.user_id))
                    .add(notification::Column::DeletedAt.is_null()),
            )
            .order_by_desc(notification::Column::CreatedAt)
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|n| GdprNotificationEntry {
                notification_id: n.notification_id,
                site_id: n.site_id,
                kind: n.kind,
                title: n.title,
                body: n.body,
                created_at: n.created_at,
                read_at: n.read_at,
            })
            .collect();

        let content_warning_tags = UserContentWarningTag::find()
            .filter(user_content_warning_tag::Column::UserId.eq(input.user_id))
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|t| t.tag)
            .collect();

        let ts = now();
        let record = gdpr_request::ActiveModel {
            user_id: Set(input.user_id),
            request_type: Set("export".to_owned()),
            status: Set("completed".to_owned()),
            anonymize_revisions: Set(false),
            reason: Set(None),
            requested_at: Set(ts),
            completed_at: Set(Some(ts)),
            summary: Set(serde_json::json!({
                "contributions": contributions.len(),
                "votes": votes.len(),
                "read_later": read_later.len(),
                "notifications": notifications.len(),
            })),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::GdprExport {
                user_id: input.user_id,
                actor_user_id: input.actor_user_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(GdprUserExport {
            request_id: record.request_id,
            exported_at: ts,
            profile,
            login_history,
            contributions,
            votes,
            read_later,
            notifications,
            content_warning_tags,
        })
    }

    pub async fn erase_user_data(
        ctx: &ServiceContext<'_>,
        input: EraseUserDataInput,
    ) -> Result<EraseUserDataOutput> {
        let reason = input.reason.trim();
        if reason.is_empty() || reason.chars().count() > MAX_GDPR_REASON_LENGTH {
            bail!(Error::new(
                format!(
                    "erasure reason must be between 1 and {MAX_GDPR_REASON_LENGTH} characters"
                ),
                ErrorType::BadRequest,
            ));
        }
        let make_error = || {
            Error::new(
                format!(
                    "failed to execute GDPR erasure for user ID {}",
                    input.user_id
                ),
                ErrorType::User,
            )
        };
        let target = UserService::get_real(ctx, Reference::Id(input.user_id))
            .await
            .or_raise(make_error)?;
        validate_anonymizable_user(target.user_id, target.user_type)?;

        let txn = ctx.transaction();
        let ts = now();
        let anonymize_revisions =
            input.revision_erasure_mode == RevisionErasureMode::AnonymizeAuthor;

        let (
            page_revisions_anonymized,
            file_revisions_anonymized,
            forum_post_revisions_anonymized,
            votes_anonymized,
            attributions_removed,
        ) = if anonymize_revisions {
            let page_revs = PageRevision::update_many()
                .col_expr(
                    page_revision::Column::UserId,
                    Expr::value(ANONYMOUS_USER_ID),
                )
                .filter(page_revision::Column::UserId.eq(input.user_id))
                .exec(txn)
                .await
                .or_raise(make_error)?
                .rows_affected;
            let file_revs = FileRevision::update_many()
                .col_expr(
                    file_revision::Column::UserId,
                    Expr::value(ANONYMOUS_USER_ID),
                )
                .filter(file_revision::Column::UserId.eq(input.user_id))
                .exec(txn)
                .await
                .or_raise(make_error)?
                .rows_affected;
            let forum_revs = ForumPostRevision::update_many()
                .col_expr(
                    forum_post_revision::Column::UserId,
                    Expr::value(ANONYMOUS_USER_ID),
                )
                .filter(forum_post_revision::Column::UserId.eq(input.user_id))
                .exec(txn)
                .await
                .or_raise(make_error)?
                .rows_affected;
            let votes = PageVote::update_many()
                .col_expr(page_vote::Column::UserId, Expr::value(ANONYMOUS_USER_ID))
                .filter(page_vote::Column::UserId.eq(input.user_id))
                .exec(txn)
                .await
                .or_raise(make_error)?
                .rows_affected;
            let attrs = Relation::update_many()
                .col_expr(relation::Column::DeletedAt, Expr::value(Some(ts)))
                .col_expr(
                    relation::Column::DeletedBy,
                    Expr::value(Some(input.actor_user_id)),
                )
                .filter(
                    Condition::all()
                        .add(relation_type_condition(RelationType::PageAttribution))
                        .add(relation::Column::FromId.eq(input.user_id))
                        .add(relation::Column::DeletedAt.is_null())
                        .add(relation::Column::OverwrittenAt.is_null()),
                )
                .exec(txn)
                .await
                .or_raise(make_error)?
                .rows_affected;
            (page_revs, file_revs, forum_revs, votes, attrs)
        } else {
            (0, 0, 0, 0, 0)
        };

        let read_later_deleted =
            ReadLaterService::clear_for_user(ctx, input.user_id).await?;

        let notifications_deleted = Notification::delete_many()
            .filter(notification::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        UserContentWarningTag::delete_many()
            .filter(user_content_warning_tag::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?;

        let page_drafts_deleted = PageDraft::delete_many()
            .filter(page_draft::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        let msg_drafts_deleted = MessageDraft::delete_many()
            .filter(message_draft::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        let email_tokens_deleted = EmailToken::delete_many()
            .filter(email_token::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        let zero_ip = IpNetwork::from(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        let login_history_ips_scrubbed = LoginHistory::update_many()
            .col_expr(login_history::Column::IpAddress, Expr::value(zero_ip))
            .col_expr(login_history::Column::UserAgent, Expr::value("redacted"))
            .col_expr(
                login_history::Column::AttemptedIdentifier,
                Expr::value(Option::<String>::None),
            )
            .filter(login_history::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        User::update_many()
            .col_expr(
                user::Column::Email,
                Expr::value(anonymized_deleted_email(input.user_id)),
            )
            .col_expr(
                user::Column::EmailVerifiedAt,
                Expr::value(Option::<time::OffsetDateTime>::None),
            )
            .col_expr(
                user::Column::MultiFactorSecret,
                Expr::value(Option::<String>::None),
            )
            .col_expr(
                user::Column::MultiFactorRecoveryCodes,
                Expr::value(Option::<Vec<String>>::None),
            )
            .col_expr(user::Column::RealName, Expr::value(Option::<String>::None))
            .col_expr(user::Column::Pronouns, Expr::value(Option::<String>::None))
            .col_expr(
                user::Column::Birthday,
                Expr::value(Option::<time::Date>::None),
            )
            .col_expr(user::Column::Location, Expr::value(Option::<String>::None))
            .col_expr(user::Column::Biography, Expr::value(Option::<String>::None))
            .col_expr(user::Column::Website, Expr::value(Option::<String>::None))
            .col_expr(user::Column::UserPage, Expr::value(Option::<String>::None))
            .col_expr(
                user::Column::ForumSignature,
                Expr::value(Option::<String>::None),
            )
            .col_expr(
                user::Column::AvatarS3Hash,
                Expr::value(Option::<Vec<u8>>::None),
            )
            .col_expr(user::Column::AnalyticsOptOut, Expr::value(true))
            .col_expr(user::Column::UpdatedAt, Expr::value(Some(ts)))
            .col_expr(
                user::Column::Revision,
                Expr::col(user::Column::Revision).add(1),
            )
            .filter(user::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?;

        UserService::invalidate_avatar_cache(ctx, input.user_id)
            .await
            .or_raise(make_error)?;

        let sessions_revoked = SessionService::invalidate_all(ctx, input.user_id)
            .await
            .or_raise(make_error)?;

        let mut account_deleted = false;
        if target.deleted_at.is_none() {
            UserService::delete(
                ctx,
                Reference::Id(input.user_id),
                input.actor_user_id,
                input.ip_address,
            )
            .await
            .or_raise(make_error)?;
            account_deleted = true;
        }

        let summary = GdprErasureSummary {
            sessions_revoked,
            page_revisions_anonymized,
            file_revisions_anonymized,
            forum_post_revisions_anonymized,
            votes_anonymized,
            attributions_removed,
            read_later_deleted,
            notifications_deleted,
            drafts_deleted: page_drafts_deleted.saturating_add(msg_drafts_deleted),
            email_tokens_deleted,
            login_history_ips_scrubbed,
            account_deleted,
        };

        let request_type = if input.self_delete {
            "self_delete"
        } else {
            "erasure"
        };
        let record = gdpr_request::ActiveModel {
            user_id: Set(input.user_id),
            request_type: Set(request_type.to_owned()),
            status: Set("completed".to_owned()),
            anonymize_revisions: Set(anonymize_revisions),
            reason: Set(Some(reason.to_owned())),
            requested_at: Set(ts),
            completed_at: Set(Some(ts)),
            summary: Set(serde_json::to_value(&summary).or_raise(make_error)?),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::GdprErasure {
                user_id: input.user_id,
                actor_user_id: input.actor_user_id,
                anonymize_revisions,
                reason,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(EraseUserDataOutput {
            request_id: record.request_id,
            user_id: input.user_id,
            revision_erasure_mode: input.revision_erasure_mode,
            summary,
        })
    }

    pub async fn update_privacy_preferences(
        ctx: &ServiceContext<'_>,
        input: UpdatePrivacyPreferencesInput,
    ) -> Result<PrivacyPreferencesOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to update privacy preferences for user ID {}",
                    input.user_id,
                ),
                ErrorType::User,
            )
        };
        let current = UserService::get_real(ctx, Reference::Id(input.user_id))
            .await
            .or_raise(make_error)?;
        let analytics_opt_out =
            input.analytics_opt_out.unwrap_or(current.analytics_opt_out);
        let (consent_at, policy_version) =
            if let Some(version) = input.accept_privacy_policy_version {
                let validated = validate_privacy_policy_version(&version)?;
                (Some(now()), Some(validated))
            } else {
                (
                    current.data_processing_consent_at,
                    current.privacy_policy_version,
                )
            };

        let ts = now();
        User::update_many()
            .col_expr(
                user::Column::AnalyticsOptOut,
                Expr::value(analytics_opt_out),
            )
            .col_expr(
                user::Column::DataProcessingConsentAt,
                Expr::value(consent_at),
            )
            .col_expr(
                user::Column::PrivacyPolicyVersion,
                Expr::value(policy_version.clone()),
            )
            .col_expr(user::Column::UpdatedAt, Expr::value(Some(ts)))
            .col_expr(
                user::Column::Revision,
                Expr::col(user::Column::Revision).add(1),
            )
            .filter(user::Column::UserId.eq(input.user_id))
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Ok(PrivacyPreferencesOutput {
            user_id: input.user_id,
            analytics_opt_out,
            data_processing_consent_at: consent_at,
            privacy_policy_version: policy_version,
        })
    }

    pub async fn list_requests(
        ctx: &ServiceContext<'_>,
        input: ListGdprRequestsInput,
    ) -> Result<Vec<GdprRequestRecord>> {
        let make_error = || {
            Error::new(
                format!("failed to list GDPR requests for user ID {}", input.user_id),
                ErrorType::User,
            )
        };
        let rows = GdprRequest::find()
            .filter(gdpr_request::Column::UserId.eq(input.user_id))
            .order_by_desc(gdpr_request::Column::RequestedAt)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Ok(rows
            .into_iter()
            .map(|r| GdprRequestRecord {
                request_id: r.request_id,
                user_id: r.user_id,
                request_type: r.request_type,
                status: r.status,
                anonymize_revisions: r.anonymize_revisions,
                reason: r.reason,
                requested_at: r.requested_at,
                completed_at: r.completed_at,
            })
            .collect())
    }

    pub async fn purge_expired_retention_data(
        ctx: &ServiceContext<'_>,
        policy: &GdprRetentionPolicy,
    ) -> Result<RetentionPurgeOutput> {
        validate_retention_policy(policy)?;
        let make_error = || {
            Error::new(
                "failed to purge expired GDPR retention data",
                ErrorType::User,
            )
        };
        let txn = ctx.transaction();
        let current_time = now();
        let login_cutoff =
            current_time - Duration::days(i64::from(policy.login_history_retention_days));
        let token_cutoff =
            current_time - Duration::days(i64::from(policy.email_token_retention_days));

        let login_history_purged = LoginHistory::delete_many()
            .filter(login_history::Column::CreatedAt.lt(login_cutoff))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        let email_tokens_purged = EmailToken::delete_many()
            .filter(email_token::Column::ExpiresAt.lt(token_cutoff))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        Ok(RetentionPurgeOutput {
            login_history_purged,
            email_tokens_purged,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_policy_validates_bounds() {
        assert!(validate_retention_policy(&GdprRetentionPolicy::default()).is_ok());
        let invalid_login = GdprRetentionPolicy {
            login_history_retention_days: 0,
            ..Default::default()
        };
        assert_eq!(
            validate_retention_policy(&invalid_login)
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest,
        );
        let invalid_tokens = GdprRetentionPolicy {
            email_token_retention_days: MAX_RETENTION_DAYS + 1,
            ..Default::default()
        };
        assert_eq!(
            validate_retention_policy(&invalid_tokens)
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest,
        );
    }

    #[tokio::test]
    async fn erase_user_data_invalidates_the_cached_avatar() {
        use crate::services::context::test_state::{
            inserted_id_row, sample_user, state_with_redis_reply,
        };
        use sea_orm::{DbBackend, MockDatabase, MockExecResult, TransactionTrait};
        use std::net::{IpAddr, Ipv4Addr};
        use time::OffsetDateTime;

        let target = crate::models::user::Model {
            deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..sample_user(42)
        };
        let record = gdpr_request::Model {
            request_id: 99,
            user_id: 42,
            request_type: "erasure".to_owned(),
            status: "completed".to_owned(),
            anonymize_revisions: false,
            reason: Some("erasure request".to_owned()),
            requested_at: OffsetDateTime::UNIX_EPOCH,
            completed_at: Some(OffsetDateTime::UNIX_EPOCH),
            summary: serde_json::json!({}),
        };
        let exec = |rows_affected| MockExecResult {
            last_insert_id: 1,
            rows_affected,
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[target]])
            .append_query_results([[record]])
            .append_query_results([vec![inserted_id_row("event_id", 1)]])
            .append_exec_results([
                exec(1),
                exec(2),
                exec(1),
                exec(3),
                exec(4),
                exec(5),
                exec(6),
                exec(1),
                exec(7),
            ])
            .into_connection();
        let state = state_with_redis_reply(database.clone(), b":1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let output = GdprService::erase_user_data(
            &ctx,
            EraseUserDataInput {
                user_id: 42,
                actor_user_id: 7,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                revision_erasure_mode: RevisionErasureMode::RetainPseudonymousHandle,
                self_delete: false,
                reason: "erasure request".to_owned(),
            },
        )
        .await
        .unwrap();
        assert_eq!(output.request_id, 99);
        assert_eq!(output.summary.sessions_revoked, 7);
        assert_eq!(output.summary.notifications_deleted, 2);
        assert_eq!(output.summary.drafts_deleted, 7);
        assert!(!output.summary.account_deleted);
    }

    #[test]
    fn privacy_policy_version_and_deleted_email_helpers() {
        assert_eq!(
            validate_privacy_policy_version(" 2026-12 ").unwrap(),
            "2026-12",
        );
        assert_eq!(
            validate_privacy_policy_version("   ")
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest,
        );
        assert_eq!(
            anonymized_deleted_email(42),
            "deleted-42@anonymized.invalid",
        );
    }
}
