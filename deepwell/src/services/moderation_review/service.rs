use super::structs::{
    ContentFlagWarning, GetModerationReviewItem, ListModerationReviewItems,
    ModerationReviewIncidenceView, ModerationReviewItemDetailView,
    ModerationReviewItemListView, ModerationReviewItemView, ResolveModerationReviewItem,
};
use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::moderation_review_incidence::{
    self, ActiveModel as IncidenceActiveModel, Entity as ModerationReviewIncidence,
    Model as IncidenceModel,
};
use crate::models::moderation_review_item::{
    self, ActiveModel as ItemActiveModel, Entity as ModerationReviewItem,
    Model as ItemModel,
};
use crate::models::vandalism_score::{
    Entity as VandalismScore, Model as VandalismScoreModel,
};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::filter::FilterFlag;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::vandalism::VandalismScoreView;
use crate::types::{Action, Permission, Resource};
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseBackend,
    EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set, Statement, Value,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;

const DEFAULT_REVIEW_LIMIT: u64 = 50;
const MAX_REVIEW_LIMIT: u64 = 100;

#[derive(Debug)]
pub struct ModerationReviewService;

impl ModerationReviewService {
    pub async fn commit_filter_flags(
        ctx: &ServiceContext<'_>,
        flags: Vec<FilterFlag>,
        site_id: Option<i64>,
        object_type: &str,
        object_id: &str,
        ip_address: IpAddr,
    ) -> Result<Vec<ContentFlagWarning>> {
        if flags.is_empty() {
            return Ok(Vec::new());
        }

        let flags = flags
            .into_iter()
            .map(|flag| {
                let dedupe_key = Self::dedupe_key(
                    object_type,
                    object_id,
                    flag.info.filter_id,
                    &flag.field,
                );
                (dedupe_key, flag)
            })
            .collect::<Vec<_>>();
        let dedupe_keys = flags
            .iter()
            .map(|(dedupe_key, _)| dedupe_key.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        ctx.transaction()
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT pg_advisory_xact_lock(hashtextextended('moderation-review:' || dedupe_key, 0)) FROM unnest($1::TEXT[]) AS dedupe_key",
                [Value::from(dedupe_keys.clone())],
            ))
            .await
            .or_raise(|| {
                Error::new(
                    "failed to lock moderation review items",
                    ErrorType::ModerationReview,
                )
            })?;

        let mut open_items = ModerationReviewItem::find()
            .filter(
                Condition::all()
                    .add(moderation_review_item::Column::DedupeKey.is_in(dedupe_keys))
                    .add(moderation_review_item::Column::Status.eq("open")),
            )
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load moderation review items",
                    ErrorType::ModerationReview,
                )
            })?
            .into_iter()
            .map(|item| (item.dedupe_key.clone(), item))
            .collect::<HashMap<_, _>>();

        let mut warnings = Vec::with_capacity(flags.len());
        for (dedupe_key, flag) in flags {
            let item = match open_items.remove(&dedupe_key) {
                Some(item) => item,
                None => ItemActiveModel {
                    site_id: Set(site_id),
                    item_type: Set(str!("content_flag")),
                    object_type: Set(str!(object_type)),
                    object_id: Set(str!(object_id)),
                    filter_id: Set(Some(flag.info.filter_id)),
                    field: Set(Some(flag.field.clone())),
                    status: Set(str!("open")),
                    dedupe_key: Set(dedupe_key.clone()),
                    occurrence_count: Set(0),
                    ..Default::default()
                }
                .insert(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to create moderation review item",
                        ErrorType::ModerationReview,
                    )
                })?,
            };
            let incidence = IncidenceActiveModel {
                review_item_id: Set(item.review_item_id),
                actor_user_id: Set(ctx.request().user_id),
                ip_address: Set(ip_address.into()),
                filter_id: Set(flag.info.filter_id),
                severity: Set(str!("flag")),
                object_type: Set(str!(object_type)),
                object_id: Set(str!(object_id)),
                field: Set(flag.field.clone()),
                public_reason: Set(flag.info.public_reason.clone()),
                submitted_value: Set(flag.value.clone()),
                ..Default::default()
            }
            .insert(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to create moderation review incidence",
                    ErrorType::ModerationReview,
                )
            })?;

            let next_count = item.occurrence_count + 1;
            let updated = ItemActiveModel {
                review_item_id: Set(item.review_item_id),
                occurrence_count: Set(next_count),
                updated_at: Set(now()),
                ..Default::default()
            }
            .update(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to update moderation review item",
                    ErrorType::ModerationReview,
                )
            })?;
            open_items.insert(dedupe_key, updated);

            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::FilterFlag {
                    user_id: ctx.request().user_id,
                    site_id,
                    review_item_id: item.review_item_id,
                    incidence_id: incidence.incidence_id,
                    info: &flag.info,
                    object_type,
                    object_id,
                    field: &flag.field,
                    value: &flag.value,
                },
            )
            .await
            .or_raise(|| {
                Error::new("failed to audit filter flag", ErrorType::ModerationReview)
            })?;

            warnings.push(ContentFlagWarning {
                field: flag.field,
                reason_category: str!("content_flag"),
                public_reason: flag.info.public_reason.clone(),
            });
        }
        Ok(warnings)
    }

    pub async fn commit_vandalism_score(
        ctx: &ServiceContext<'_>,
        score: &VandalismScoreModel,
        ip_address: IpAddr,
    ) -> Result<i64> {
        let dedupe_key = Self::vandalism_dedupe_key(score.page_id, score.revision_id);
        ctx.transaction()
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT pg_advisory_xact_lock(hashtextextended('moderation-review:' || $1::TEXT, 0))",
                [Value::from(dedupe_key.clone())],
            ))
            .await
            .or_raise(|| {
                Error::new(
                    "failed to lock vandalism review item",
                    ErrorType::ModerationReview,
                )
            })?;

        let existing = ModerationReviewItem::find()
            .filter(moderation_review_item::Column::DedupeKey.eq(dedupe_key.clone()))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load vandalism review item",
                    ErrorType::ModerationReview,
                )
            })?;
        if let Some(item) = existing {
            return Ok(item.review_item_id);
        }

        let item = ItemActiveModel {
            site_id: Set(Some(score.site_id)),
            item_type: Set(str!("vandalism_score")),
            object_type: Set(str!("page")),
            object_id: Set(score.page_id.to_string()),
            filter_id: Set(None),
            field: Set(Some(str!("vandalism"))),
            status: Set(str!("open")),
            dedupe_key: Set(dedupe_key),
            occurrence_count: Set(1),
            vandalism_score_id: Set(Some(score.score_id)),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to create vandalism review item",
                ErrorType::ModerationReview,
            )
        })?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::VandalismFlag {
                user_id: ctx.request().user_id,
                site_id: score.site_id,
                review_item_id: item.review_item_id,
                score_id: score.score_id,
                page_id: score.page_id,
                revision_id: score.revision_id,
                score: score.score,
                model_version: &score.model_version,
                heuristic_version: &score.heuristic_version,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit vandalism flag",
                ErrorType::ModerationReview,
            )
        })?;

        Ok(item.review_item_id)
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        query: ListModerationReviewItems,
    ) -> Result<ModerationReviewItemListView> {
        Self::authorize_scope(ctx, query.site_id).await?;
        let limit = query
            .limit
            .unwrap_or(DEFAULT_REVIEW_LIMIT)
            .min(MAX_REVIEW_LIMIT);
        if let Some(status) = query.status.as_deref()
            && !matches!(status, "open" | "resolved")
        {
            return Err(Error::new(
                "invalid moderation review status",
                ErrorType::BadRequest,
            )
            .into());
        }

        let mut rows =
            ModerationReviewItem::find()
                .filter(
                    Condition::all()
                        .add_option(query.site_id.map(|site_id| {
                            moderation_review_item::Column::SiteId.eq(site_id)
                        }))
                        .add_option(query.status.map(|status| {
                            moderation_review_item::Column::Status.eq(status)
                        }))
                        .add_option(query.item_type.map(|item_type| {
                            moderation_review_item::Column::ItemType.eq(item_type)
                        }))
                        .add_option(query.object_type.map(|object_type| {
                            moderation_review_item::Column::ObjectType.eq(object_type)
                        }))
                        .add_option(query.cursor.map(|cursor| {
                            moderation_review_item::Column::ReviewItemId.lt(cursor)
                        })),
                )
                .order_by_desc(moderation_review_item::Column::ReviewItemId)
                .limit(limit.saturating_add(1))
                .all(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to list moderation review items",
                        ErrorType::ModerationReview,
                    )
                })?;

        let next_cursor = if rows.len() as u64 > limit {
            rows.pop().map(|row| row.review_item_id)
        } else {
            None
        };
        Ok(ModerationReviewItemListView {
            items: rows.into_iter().map(Self::project_item).collect(),
            next_cursor,
        })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        input: GetModerationReviewItem,
    ) -> Result<ModerationReviewItemDetailView> {
        let item = Self::get_item(ctx, input.review_item_id).await?;
        let include_ip = Self::authorize_item(ctx, item.site_id).await?;
        let incidences = ModerationReviewIncidence::find()
            .filter(
                moderation_review_incidence::Column::ReviewItemId.eq(item.review_item_id),
            )
            .order_by_desc(moderation_review_incidence::Column::IncidenceId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load moderation review incidences",
                    ErrorType::ModerationReview,
                )
            })?;
        let vandalism_score = if item.item_type == "vandalism_score" {
            match item.vandalism_score_id {
                Some(score_id) => VandalismScore::find_by_id(score_id)
                    .one(ctx.transaction())
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to load vandalism score detail",
                            ErrorType::ModerationReview,
                        )
                    })?
                    .map(|row| VandalismScoreView {
                        score_id: row.score_id,
                        created_at: row.created_at,
                        site_id: row.site_id,
                        page_id: row.page_id,
                        revision_id: row.revision_id,
                        actor_user_id: row.actor_user_id,
                        event_type: row.event_type,
                        score: row.score,
                        threshold: row.threshold,
                        flagged: row.flagged,
                        model_version: row.model_version,
                        heuristic_version: row.heuristic_version,
                        config_snapshot: row.config_snapshot,
                        factors: row.factors,
                        inputs: row.inputs,
                    }),
                None => None,
            }
        } else {
            None
        };

        Ok(ModerationReviewItemDetailView {
            item: Self::project_item(item),
            incidences: incidences
                .into_iter()
                .map(|row| Self::project_incidence(row, include_ip))
                .collect(),
            vandalism_score,
        })
    }

    pub async fn resolve(
        ctx: &ServiceContext<'_>,
        input: ResolveModerationReviewItem,
    ) -> Result<ModerationReviewItemView> {
        if !matches!(
            input.outcome.as_str(),
            "action_taken" | "no_action" | "invalid_spam"
        ) {
            return Err(Error::new(
                "invalid moderation review outcome",
                ErrorType::BadRequest,
            )
            .into());
        }
        let item = Self::get_item(ctx, input.review_item_id).await?;
        Self::authorize_item(ctx, item.site_id).await?;
        if item.status != "open" {
            return Err(Error::new(
                "moderation review item is already resolved",
                ErrorType::BadRequest,
            )
            .into());
        }
        let actor_user_id = ctx.request().user_id.ok_or_else(|| {
            Error::new("not authenticated", ErrorType::NotAuthenticated)
        })?;
        let resolved_at = now();
        let resolution_note = input.resolution_note.and_then(|note| {
            let note = note.trim().to_owned();
            (!note.is_empty()).then_some(note)
        });
        let updated = ItemActiveModel {
            review_item_id: Set(item.review_item_id),
            status: Set(str!("resolved")),
            resolution_outcome: Set(Some(input.outcome.clone())),
            resolved_by: Set(Some(actor_user_id)),
            resolution_note: Set(resolution_note.clone()),
            resolved_at: Set(Some(resolved_at)),
            updated_at: Set(resolved_at),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to resolve moderation review item",
                ErrorType::ModerationReview,
            )
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::ModerationReviewResolve {
                user_id: actor_user_id,
                site_id: item.site_id,
                review_item_id: item.review_item_id,
                outcome: &input.outcome,
                note: resolution_note.as_deref(),
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit moderation review resolution",
                ErrorType::ModerationReview,
            )
        })?;
        Ok(Self::project_item(updated))
    }

    pub(crate) async fn get_item(
        ctx: &ServiceContext<'_>,
        review_item_id: i64,
    ) -> Result<ItemModel> {
        ModerationReviewItem::find_by_id(review_item_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load moderation review item",
                    ErrorType::ModerationReview,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!("moderation review item {review_item_id} does not exist"),
                    ErrorType::ModerationReviewNotFound,
                )
                .into()
            })
    }

    pub(crate) async fn authorize_scope(
        ctx: &ServiceContext<'_>,
        site_id: Option<i64>,
    ) -> Result<bool> {
        let actor_user_id = ctx.request().user_id.ok_or_else(|| {
            Error::new("not authenticated", ErrorType::NotAuthenticated)
        })?;
        if actor_user_id == ADMIN_USER_ID {
            return Ok(true);
        }
        let Some(site_id) = site_id else {
            return Err(Error::new(
                "platform moderation review requires platform staff authority",
                ErrorType::PermissionDenied,
            )
            .into());
        };
        Self::check_site_admin(ctx, actor_user_id, site_id).await?;
        Ok(false)
    }

    pub(crate) async fn authorize_item(
        ctx: &ServiceContext<'_>,
        site_id: Option<i64>,
    ) -> Result<bool> {
        Self::authorize_scope(ctx, site_id).await
    }

    async fn check_site_admin(
        ctx: &ServiceContext<'_>,
        actor_user_id: i64,
        site_id: i64,
    ) -> Result<()> {
        let permitted = PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id: Some(actor_user_id),
                site_id,
                page_reference: None,
            },
            Permission {
                resource_type: Resource::Site,
                resource_category: None,
                action: Action::Edit,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to check moderation review permission",
                ErrorType::Permission,
            )
        })?;
        if !permitted {
            return Err(Error::new(
                "user does not have moderation review authority for this site",
                ErrorType::PermissionDenied,
            )
            .into());
        }
        Ok(())
    }

    fn dedupe_key(
        object_type: &str,
        object_id: &str,
        filter_id: i64,
        field: &str,
    ) -> String {
        let input =
            format!("content_flag\0{object_type}\0{object_id}\0{filter_id}\0{field}");
        hex::encode(Sha256::digest(input.as_bytes()))
    }

    fn vandalism_dedupe_key(page_id: i64, revision_id: i64) -> String {
        let input = format!("vandalism_score\0{page_id}\0{revision_id}");
        hex::encode(Sha256::digest(input.as_bytes()))
    }

    pub(crate) fn project_item(model: ItemModel) -> ModerationReviewItemView {
        ModerationReviewItemView {
            review_item_id: model.review_item_id,
            created_at: model.created_at,
            updated_at: model.updated_at,
            resolved_at: model.resolved_at,
            site_id: model.site_id,
            item_type: model.item_type,
            object_type: model.object_type,
            object_id: model.object_id,
            filter_id: model.filter_id,
            field: model.field,
            status: model.status,
            resolution_outcome: model.resolution_outcome,
            resolved_by: model.resolved_by,
            resolution_note: model.resolution_note,
            occurrence_count: model.occurrence_count,
            reporter_user_id: model.reporter_user_id,
            report_reason: model.report_reason,
            report_body: model.report_body,
            resolution_note_visibility: model.resolution_note_visibility,
            vandalism_score_id: model.vandalism_score_id,
        }
    }

    fn project_incidence(
        model: IncidenceModel,
        include_ip: bool,
    ) -> ModerationReviewIncidenceView {
        ModerationReviewIncidenceView {
            incidence_id: model.incidence_id,
            review_item_id: model.review_item_id,
            created_at: model.created_at,
            actor_user_id: model.actor_user_id,
            ip_address: include_ip.then(|| model.ip_address.ip()),
            filter_id: model.filter_id,
            severity: model.severity,
            object_type: model.object_type,
            object_id: model.object_id,
            field: model.field,
            public_reason: model.public_reason,
            submitted_value: model.submitted_value,
            context: model.context,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::audit_log;
    use crate::services::context::test_state::state_with_database;
    use crate::services::filter::FilterSummary;
    use crate::types::{FilterMatchKind, FilterSeverity};
    use sea_orm::{DbErr, MockDatabase, MockExecResult, TransactionTrait};
    use std::net::Ipv4Addr;
    use time::OffsetDateTime;

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn flag(filter_id: i64, field: &str) -> FilterFlag {
        FilterFlag {
            info: FilterSummary {
                filter_id,
                site_id: Some(1),
                match_kind: FilterMatchKind::Regex,
                severity: FilterSeverity::Flag,
                public_reason: Some(format!("reason {filter_id}")),
                regex: "x".to_owned(),
                description: String::new(),
            },
            field: field.to_owned(),
            value: "value".to_owned(),
        }
    }

    fn item(review_item_id: i64, flag: &FilterFlag, occurrence_count: i64) -> ItemModel {
        ItemModel {
            review_item_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            resolved_at: None,
            site_id: Some(1),
            item_type: "content_flag".to_owned(),
            object_type: "page".to_owned(),
            object_id: "10".to_owned(),
            filter_id: Some(flag.info.filter_id),
            field: Some(flag.field.clone()),
            status: "open".to_owned(),
            resolution_outcome: None,
            resolved_by: None,
            resolution_note: None,
            dedupe_key: ModerationReviewService::dedupe_key(
                "page",
                "10",
                flag.info.filter_id,
                &flag.field,
            ),
            occurrence_count,
            reporter_user_id: None,
            report_reason: None,
            report_body: None,
            resolution_note_visibility: "reviewer_only".to_owned(),
            vandalism_score_id: None,
        }
    }

    fn incidence(review_item_id: i64) -> IncidenceModel {
        IncidenceModel {
            incidence_id: 100 + review_item_id,
            review_item_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            actor_user_id: None,
            ip_address: IP.into(),
            filter_id: 1,
            severity: "flag".to_owned(),
            object_type: "page".to_owned(),
            object_id: "10".to_owned(),
            field: "title".to_owned(),
            public_reason: None,
            submitted_value: "value".to_owned(),
            context: serde_json::json!({}),
        }
    }

    fn audit_row() -> audit_log::Model {
        audit_log::Model {
            event_id: 1,
            event_type: "filter.flag".to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            ip_address: IP.into(),
            user_id: None,
            site_id: Some(1),
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        }
    }

    fn locked(db: MockDatabase) -> MockDatabase {
        db.append_exec_results([MockExecResult {
            last_insert_id: 0,
            rows_affected: 3,
        }])
    }

    async fn commit(
        db: MockDatabase,
        flags: Vec<FilterFlag>,
    ) -> (Result<Vec<ContentFlagWarning>>, Vec<String>) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let warnings = ModerationReviewService::commit_filter_flags(
            &ctx,
            flags,
            Some(1),
            "page",
            "10",
            IP,
        )
        .await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| !matches!(sql.as_str(), "BEGIN" | "COMMIT"))
            .collect();
        (warnings, statements)
    }

    #[tokio::test]
    async fn no_flags_send_no_statement() {
        let (warnings, statements) =
            commit(MockDatabase::new(DatabaseBackend::Postgres), Vec::new()).await;
        assert!(warnings.unwrap().is_empty());
        assert!(statements.is_empty());
    }

    #[tokio::test]
    async fn flags_share_one_lock_and_one_lookup_and_count_repeats() {
        let known = flag(1, "title");
        let new = flag(2, "body");
        let db = locked(MockDatabase::new(DatabaseBackend::Postgres))
            .append_query_results([[item(5, &known, 7)]])
            .append_query_results([[incidence(5)]])
            .append_query_results([[item(5, &known, 8)]])
            .append_query_results([[audit_row()]])
            .append_query_results([[item(6, &new, 0)]])
            .append_query_results([[incidence(6)]])
            .append_query_results([[item(6, &new, 1)]])
            .append_query_results([[audit_row()]])
            .append_query_results([[incidence(6)]])
            .append_query_results([[item(6, &new, 2)]])
            .append_query_results([[audit_row()]]);
        let (warnings, statements) = commit(db, vec![known, new.clone(), new]).await;

        let warnings = warnings.unwrap();
        assert_eq!(
            warnings
                .iter()
                .map(|warning| warning.field.as_str())
                .collect::<Vec<_>>(),
            ["title", "body", "body"]
        );
        let count =
            |needle: &str| statements.iter().filter(|sql| sql.contains(needle)).count();
        assert_eq!(count("pg_advisory_xact_lock"), 1);
        assert_eq!(count(r#"FROM "moderation_review_item" WHERE"#), 1);
        let updates = statements
            .iter()
            .filter(|sql| sql.starts_with(r#"UPDATE "moderation_review_item""#))
            .collect::<Vec<_>>();
        assert_eq!(updates.len(), 3);
        for (update, occurrences) in updates.iter().zip([8, 1, 2]) {
            assert!(
                update.contains(&format!(r#""occurrence_count" = {occurrences}"#)),
                "{update}"
            );
        }
    }

    #[tokio::test]
    async fn lock_and_lookup_failures_are_reported() {
        let offline = || [DbErr::Custom("offline".to_owned())];
        let lock_fails =
            MockDatabase::new(DatabaseBackend::Postgres).append_exec_errors(offline());
        let lookup_fails = locked(MockDatabase::new(DatabaseBackend::Postgres))
            .append_query_errors(offline());
        let insert_fails = locked(MockDatabase::new(DatabaseBackend::Postgres))
            .append_query_results([Vec::<ItemModel>::new()])
            .append_query_errors(offline());
        let update_fails = locked(MockDatabase::new(DatabaseBackend::Postgres))
            .append_query_results([[item(5, &flag(1, "title"), 0)]])
            .append_query_results([[incidence(5)]])
            .append_query_errors(offline());
        for db in [lock_fails, lookup_fails, insert_fails, update_fails] {
            let (failed, _) = commit(db, vec![flag(1, "title")]).await;
            assert_eq!(failed.unwrap_err().error_type, ErrorType::ModerationReview);
        }
    }
}
