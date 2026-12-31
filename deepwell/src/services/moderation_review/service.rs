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
            rows.pop();
            rows.last().map(|row| row.review_item_id)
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
    use crate::models::{audit_log, role_permission};
    use crate::services::context::RequestContext;
    use crate::services::context::test_state::{
        sample_role, sample_site, state_with_database,
    };
    use crate::services::filter::FilterSummary;
    use crate::services::user::test_support::Script;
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

    const MEMBER: i64 = 42;

    fn acting_as(user_id: Option<i64>) -> Script {
        Script::default().request(RequestContext {
            user_id,
            ..Default::default()
        })
    }

    fn platform_admin() -> Script {
        acting_as(Some(ADMIN_USER_ID))
    }

    /// Answers, in order: no site ban, the user's one role, no virtual roles, no membership, that role's grant, the site.
    fn holding(script: Script, action: Action) -> Script {
        script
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
                action,
            }])
            .rows([sample_site()])
    }

    fn review_item(review_item_id: i64) -> ItemModel {
        item(review_item_id, &flag(1, "title"), 1)
    }

    fn vandalism_item(vandalism_score_id: Option<i64>) -> ItemModel {
        ItemModel {
            item_type: str!("vandalism_score"),
            vandalism_score_id,
            ..review_item(5)
        }
    }

    fn vandalism_score() -> VandalismScoreModel {
        VandalismScoreModel {
            score_id: 30,
            created_at: OffsetDateTime::UNIX_EPOCH,
            site_id: 1,
            page_id: 10,
            revision_id: 20,
            actor_user_id: Some(MEMBER),
            event_type: str!("edit"),
            score: 0.75,
            threshold: 0.5,
            flagged: true,
            model_version: str!("m1"),
            heuristic_version: str!("h1"),
            config_snapshot: serde_json::json!({ "threshold": 0.5 }),
            factors: serde_json::json!(["blanking"]),
            inputs: serde_json::json!({ "removed": 900 }),
        }
    }

    #[tokio::test]
    async fn every_step_of_recording_a_flag_reports_database_failures() {
        Script::default()
            .affected(1)
            .no_rows()
            .rows([review_item(5)])
            .rows([incidence(5)])
            .rows([review_item(5)])
            .value("event_id", 1i64)
            .assert_failures_surface(ErrorType::ModerationReview, async |ctx| {
                ModerationReviewService::commit_filter_flags(
                    ctx,
                    vec![flag(1, "title")],
                    Some(1),
                    "page",
                    "10",
                    IP,
                )
                .await
            })
            .await;
    }

    async fn commit_score(ctx: &ServiceContext<'_>) -> Result<i64> {
        ModerationReviewService::commit_vandalism_score(ctx, &vandalism_score(), IP).await
    }

    #[tokio::test]
    async fn a_vandalism_score_opens_one_audited_item_for_its_revision() {
        let script = acting_as(Some(MEMBER))
            .affected(1)
            .no_rows()
            .rows([vandalism_item(Some(30))])
            .value("event_id", 1i64);
        let (review_item_id, sql) = script.run(commit_score).await;
        assert_eq!(review_item_id.unwrap(), 5);

        let key = ModerationReviewService::vandalism_dedupe_key(10, 20);
        assert_ne!(key, ModerationReviewService::vandalism_dedupe_key(10, 21));
        assert!(sql[0].contains("pg_advisory_xact_lock") && sql[0].contains(&key));
        assert!(sql[1].contains(&format!(r#""dedupe_key" = '{key}'"#)));
        assert!(sql[2].contains(&format!(
            "(1, 'vandalism_score', 'page', '10', NULL, 'vandalism', 'open', '{key}', 1, 30)",
        )));
        assert!(sql[3].contains(
            r#"('vandalism.flag', '127.0.0.1/32', 42, 1, 10, 5, 30, '{"revision_id":20,"score":0.75,"model_version":"m1","heuristic_version":"h1"}', NULL, NULL)"#,
        ));
        script
            .assert_failures_surface(ErrorType::ModerationReview, commit_score)
            .await;
    }

    #[tokio::test]
    async fn a_revision_that_was_already_reviewed_is_not_queued_again() {
        let resolved = ItemModel {
            status: str!("resolved"),
            ..vandalism_item(Some(30))
        };
        let (review_item_id, _) = Script::default()
            .affected(1)
            .rows([resolved])
            .run(commit_score)
            .await;
        assert_eq!(review_item_id.unwrap(), 5);
    }

    fn everything() -> ListModerationReviewItems {
        ListModerationReviewItems {
            site_id: None,
            status: None,
            item_type: None,
            object_type: None,
            cursor: None,
            limit: None,
        }
    }

    #[tokio::test]
    async fn reviewing_needs_platform_staff_or_a_site_editor() {
        let member = || acting_as(Some(MEMBER));
        for (script, site_id, expected) in [
            (acting_as(None), Some(1), Err(ErrorType::NotAuthenticated)),
            (acting_as(None), None, Err(ErrorType::NotAuthenticated)),
            (platform_admin(), None, Ok(true)),
            (platform_admin(), Some(1), Ok(true)),
            (member(), None, Err(ErrorType::PermissionDenied)),
            (
                holding(member(), Action::View),
                Some(1),
                Err(ErrorType::PermissionDenied),
            ),
            (holding(member(), Action::Edit), Some(1), Ok(false)),
        ] {
            let (sees_ip, _) = script
                .run(async |ctx| {
                    ModerationReviewService::authorize_item(ctx, site_id).await
                })
                .await;
            let outcome = sees_ip.map_err(|error| error.error_type.clone());
            assert_eq!(outcome, expected);
        }
        holding(member(), Action::Edit)
            .assert_failures_surface(ErrorType::Permission, async |ctx| {
                ModerationReviewService::authorize_item(ctx, Some(1)).await
            })
            .await;
    }

    #[tokio::test]
    async fn a_refused_reader_sees_no_item_of_a_list() {
        for (user_id, expected) in [
            (None, ErrorType::NotAuthenticated),
            (Some(MEMBER), ErrorType::PermissionDenied),
        ] {
            let (list, _) = acting_as(user_id)
                .run(async |ctx| ModerationReviewService::list(ctx, everything()).await)
                .await;
            assert_eq!(list.unwrap_err().error_type, expected);
        }
    }

    #[tokio::test]
    async fn a_list_accepts_only_the_two_stored_statuses() {
        for (status, accepted) in [("open", true), ("resolved", true), ("closed", false)]
        {
            let query = ListModerationReviewItems {
                status: Some(str!(status)),
                ..everything()
            };
            let answers = if accepted {
                platform_admin().no_rows()
            } else {
                platform_admin()
            };
            let (list, _) = answers
                .run(async |ctx| ModerationReviewService::list(ctx, query).await)
                .await;
            let refusal = list.err().map(|error| error.error_type.clone());
            assert_eq!(refusal, (!accepted).then_some(ErrorType::BadRequest));
        }
    }

    #[tokio::test]
    async fn a_site_editor_lists_only_what_every_given_filter_allows() {
        let query = || ListModerationReviewItems {
            site_id: Some(1),
            status: Some(str!("open")),
            item_type: Some(str!("content_flag")),
            object_type: Some(str!("page")),
            cursor: Some(9),
            limit: Some(2),
        };
        let script = holding(acting_as(Some(MEMBER)), Action::Edit)
            .rows([review_item(8), review_item(5)]);
        let (list, sql) = script
            .run(async |ctx| ModerationReviewService::list(ctx, query()).await)
            .await;
        let list = list.unwrap();
        assert_eq!(list.items.len(), 2);
        assert_eq!(list.next_cursor, None);
        for predicate in [
            r#""site_id" = 1"#,
            r#""status" = 'open'"#,
            r#""item_type" = 'content_flag'"#,
            r#""object_type" = 'page'"#,
            r#""review_item_id" < 9"#,
        ] {
            assert!(sql[6].contains(predicate), "{predicate}");
        }
        assert!(sql[6].ends_with(r#""review_item_id" DESC LIMIT 3"#));

        let (failed, _) = script
            .failing_at(6)
            .run(async |ctx| ModerationReviewService::list(ctx, query()).await)
            .await;
        assert_eq!(failed.unwrap_err().error_type, ErrorType::ModerationReview);
    }

    #[tokio::test]
    async fn the_cursor_resumes_right_after_the_last_listed_item() {
        for (limit, stored, listed, next_cursor) in [
            (0, vec![9], vec![], None),
            (2, vec![9, 8], vec![9, 8], None),
            (2, vec![9, 8, 7], vec![9, 8], Some(8)),
        ] {
            let query = ListModerationReviewItems {
                limit: Some(limit),
                ..everything()
            };
            let (list, _) = platform_admin()
                .rows(stored.into_iter().map(review_item))
                .run(async |ctx| ModerationReviewService::list(ctx, query).await)
                .await;
            let list = list.unwrap();
            let ids: Vec<i64> =
                list.items.iter().map(|item| item.review_item_id).collect();
            assert_eq!(ids, listed);
            assert_eq!(list.next_cursor, next_cursor);
        }
    }

    #[tokio::test]
    async fn a_list_shows_50_items_unless_told_otherwise_and_100_at_most() {
        for (limit, fetched) in [(None, 51), (Some(100), 101), (Some(101), 101)] {
            let query = ListModerationReviewItems {
                limit,
                ..everything()
            };
            let (list, sql) = platform_admin()
                .no_rows()
                .run(async |ctx| ModerationReviewService::list(ctx, query).await)
                .await;
            assert!(list.unwrap().items.is_empty());
            assert!(sql[0].ends_with(&format!("DESC LIMIT {fetched}")));
        }
    }

    async fn get(ctx: &ServiceContext<'_>) -> Result<ModerationReviewItemDetailView> {
        let input = GetModerationReviewItem { review_item_id: 5 };
        ModerationReviewService::get(ctx, input).await
    }

    #[tokio::test]
    async fn only_platform_staff_see_the_address_behind_an_incidence() {
        let site_editor = acting_as(Some(MEMBER)).rows([review_item(5)]);
        for (script, address) in [
            (platform_admin().rows([review_item(5)]), Some(IP)),
            (holding(site_editor, Action::Edit), None),
        ] {
            let (detail, sql) = script.rows([incidence(5)]).run(get).await;
            let detail = detail.unwrap();
            assert_eq!(detail.item.review_item_id, 5);
            assert_eq!(detail.incidences.len(), 1);
            assert_eq!(detail.incidences[0].incidence_id, 105);
            assert_eq!(detail.incidences[0].submitted_value, "value");
            assert_eq!(detail.incidences[0].ip_address, address);
            assert_eq!(detail.vandalism_score, None);
            let incidences = sql.last().unwrap();
            assert!(incidences.contains(
                r#"WHERE "moderation_review_incidence"."review_item_id" = 5 ORDER BY"#,
            ));
        }
    }

    #[tokio::test]
    async fn an_unknown_or_forbidden_item_shows_no_incidence() {
        let found = |user_id| acting_as(user_id).rows([review_item(5)]);
        for (script, expected) in [
            (
                platform_admin().no_rows(),
                ErrorType::ModerationReviewNotFound,
            ),
            (found(None), ErrorType::NotAuthenticated),
            (
                holding(found(Some(MEMBER)), Action::View),
                ErrorType::PermissionDenied,
            ),
        ] {
            let (detail, _) = script.run(get).await;
            assert_eq!(detail.unwrap_err().error_type, expected);
        }
    }

    #[tokio::test]
    async fn a_vandalism_item_shows_its_score_when_there_is_one() {
        let found =
            |score_id| platform_admin().rows([vandalism_item(score_id)]).no_rows();
        let expected = VandalismScoreView {
            score_id: 30,
            created_at: OffsetDateTime::UNIX_EPOCH,
            site_id: 1,
            page_id: 10,
            revision_id: 20,
            actor_user_id: Some(MEMBER),
            event_type: str!("edit"),
            score: 0.75,
            threshold: 0.5,
            flagged: true,
            model_version: str!("m1"),
            heuristic_version: str!("h1"),
            config_snapshot: serde_json::json!({ "threshold": 0.5 }),
            factors: serde_json::json!(["blanking"]),
            inputs: serde_json::json!({ "removed": 900 }),
        };
        let scored = found(Some(30)).rows([vandalism_score()]);
        for (script, expected) in [
            (scored.clone(), Some(expected)),
            (found(Some(30)).no_rows(), None),
            (found(None), None),
        ] {
            let (detail, _) = script.run(get).await;
            assert_eq!(detail.unwrap().vandalism_score, expected);
        }
        let (_, sql) = scored.run(get).await;
        assert!(sql[2].contains(r#""vandalism_score"."score_id" = 30"#));
        scored
            .assert_failures_surface(ErrorType::ModerationReview, get)
            .await;
    }

    fn resolution(outcome: &str, note: Option<&str>) -> ResolveModerationReviewItem {
        ResolveModerationReviewItem {
            review_item_id: 5,
            outcome: str!(outcome),
            resolution_note: note.map(str::to_owned),
            ip_address: IP,
        }
    }

    fn resolved_item() -> ItemModel {
        ItemModel {
            status: str!("resolved"),
            resolution_outcome: Some(str!("action_taken")),
            resolved_by: Some(ADMIN_USER_ID),
            resolved_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..review_item(5)
        }
    }

    #[tokio::test]
    async fn resolving_records_the_outcome_the_actor_and_a_trimmed_note() {
        let script = platform_admin()
            .rows([review_item(5)])
            .rows([resolved_item()])
            .value("event_id", 1i64);
        for (outcome, note, stored) in [
            ("action_taken", Some(" banned "), "'banned'"),
            ("no_action", Some("  "), "NULL"),
            ("invalid_spam", None, "NULL"),
        ] {
            let input = resolution(outcome, note);
            let (view, sql) = script
                .run(async |ctx| ModerationReviewService::resolve(ctx, input).await)
                .await;
            assert_eq!(view.unwrap().status, "resolved");
            assert!(sql[1].starts_with(r#"UPDATE "moderation_review_item" SET "#));
            assert!(sql[1].contains(&format!(
                r#""status" = 'resolved', "resolution_outcome" = '{outcome}', "resolved_by" = -1, "resolution_note" = {stored} WHERE "moderation_review_item"."review_item_id" = 5"#,
            )));
            assert!(sql[2].contains(&format!(
                "('moderation_review.resolve', '127.0.0.1/32', -1, 1, NULL, 5, NULL, '{outcome}', {stored}, NULL)",
            )));
        }
        script
            .assert_failures_surface(ErrorType::ModerationReview, async |ctx| {
                let input = resolution("no_action", None);
                ModerationReviewService::resolve(ctx, input).await
            })
            .await;
    }

    #[tokio::test]
    async fn a_refused_resolution_writes_nothing() {
        let found = |user_id| acting_as(user_id).rows([review_item(5)]);
        for (script, outcome, expected) in [
            (
                platform_admin(),
                "reporter_retracted",
                ErrorType::BadRequest,
            ),
            (
                platform_admin().no_rows(),
                "no_action",
                ErrorType::ModerationReviewNotFound,
            ),
            (
                platform_admin().rows([resolved_item()]),
                "no_action",
                ErrorType::BadRequest,
            ),
            (found(None), "no_action", ErrorType::NotAuthenticated),
            (
                holding(found(Some(MEMBER)), Action::View),
                "no_action",
                ErrorType::PermissionDenied,
            ),
        ] {
            let input = resolution(outcome, None);
            let (view, sql) = script
                .run(async |ctx| ModerationReviewService::resolve(ctx, input).await)
                .await;
            assert_eq!(view.unwrap_err().error_type, expected);
            assert!(!sql.iter().any(|sql| sql.starts_with("UPDATE")));
        }
    }
}
