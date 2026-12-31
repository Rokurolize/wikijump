use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, EntityTrait,
    FromQueryResult, QueryFilter, QueryOrder, Set, Statement, Value,
};

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::slug_quarantine::{
    self, Entity as SlugQuarantine, Model as SlugQuarantineModel,
};
use crate::services::ServiceContext;
use crate::types::{SlugQuarantineEntityType, SlugQuarantineStatus};
use crate::utils::{
    ConfusableSlugAssessment, assess_slug_confusability, confusable_skeleton, now,
};

use super::structs::{
    CheckConfusableSlugInput, CreateSlugQuarantineInput, ListSlugQuarantineInput,
    ReviewSlugQuarantineInput,
};

#[derive(Debug, FromQueryResult)]
struct SlugRow {
    slug: String,
}

pub fn build_quarantine_reason(assessment: &ConfusableSlugAssessment) -> Option<String> {
    if !assessment.requires_quarantine {
        return None;
    }
    let mut reasons = Vec::new();
    if !assessment.confusable_with.is_empty() {
        reasons.push(format!(
            "confusable with existing slug(s): {}",
            assessment.confusable_with.join(", ")
        ));
    }
    if assessment.mixed_script_suspicious {
        reasons.push("contains suspicious mixed homoglyph scripts".to_string());
    }
    Some(reasons.join("; "))
}

#[derive(Debug, Clone)]
pub struct SlugQuarantineService;

impl SlugQuarantineService {
    pub async fn check_slug(
        ctx: &ServiceContext<'_>,
        input: CheckConfusableSlugInput,
    ) -> Result<ConfusableSlugAssessment> {
        let txn = ctx.transaction();
        let exclude_id = input.exclude_entity_id.unwrap_or(i64::MIN);
        let rows: Vec<SlugRow> = match input.entity_type {
            SlugQuarantineEntityType::User => {
                SlugRow::find_by_statement(Statement::from_sql_and_values(
                    txn.get_database_backend(),
                    r#"SELECT slug FROM "user" WHERE deleted_at IS NULL AND user_id <> $1"#,
                    [Value::from(exclude_id)],
                ))
                .all(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load user slugs for confusable check",
                        ErrorType::SlugQuarantine,
                    )
                })?
            }
            SlugQuarantineEntityType::Site => {
                SlugRow::find_by_statement(Statement::from_sql_and_values(
                    txn.get_database_backend(),
                    r#"SELECT slug FROM site WHERE deleted_at IS NULL AND site_id <> $1"#,
                    [Value::from(exclude_id)],
                ))
                .all(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load site slugs for confusable check",
                        ErrorType::SlugQuarantine,
                    )
                })?
            }
            SlugQuarantineEntityType::Page => {
                let site_id = input.site_id.ok_or_else(|| {
                    Error::new(
                        "site_id is required when checking page slug confusability",
                        ErrorType::BadRequest,
                    )
                })?;
                SlugRow::find_by_statement(Statement::from_sql_and_values(
                    txn.get_database_backend(),
                    r#"SELECT slug FROM page WHERE deleted_at IS NULL AND site_id = $1 AND page_id <> $2"#,
                    [Value::from(site_id), Value::from(exclude_id)],
                ))
                .all(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load page slugs for confusable check",
                        ErrorType::SlugQuarantine,
                    )
                })?
            }
        };

        Ok(assess_slug_confusability(
            &input.slug,
            rows.iter().map(|row| row.slug.as_str()),
        ))
    }

    pub async fn quarantine(
        ctx: &ServiceContext<'_>,
        input: CreateSlugQuarantineInput,
    ) -> Result<SlugQuarantineModel> {
        let txn = ctx.transaction();
        let slug = input.slug.trim().to_string();
        let reason = input.reason.trim().to_string();
        if slug.is_empty() || reason.is_empty() {
            bail!(Error::new(
                "quarantine slug and reason must not be empty",
                ErrorType::BadRequest,
            ));
        }
        if input.entity_type == SlugQuarantineEntityType::Page && input.site_id.is_none()
        {
            bail!(Error::new(
                "site_id is required when quarantining a page slug",
                ErrorType::BadRequest,
            ));
        }

        let existing = SlugQuarantine::find()
            .filter(
                Condition::all()
                    .add(slug_quarantine::Column::EntityType.eq(input.entity_type))
                    .add(slug_quarantine::Column::EntityId.eq(input.entity_id))
                    .add(
                        slug_quarantine::Column::Status.eq(SlugQuarantineStatus::Pending),
                    ),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check existing slug quarantine",
                    ErrorType::SlugQuarantine,
                )
            })?;
        if let Some(record) = existing {
            return Ok(record);
        }

        let skeleton = confusable_skeleton(&slug);
        let model = slug_quarantine::ActiveModel {
            entity_type: Set(input.entity_type),
            entity_id: Set(input.entity_id),
            site_id: Set(input.site_id),
            slug: Set(slug),
            skeleton: Set(skeleton),
            reason: Set(reason),
            conflicting_slug: Set(input.conflicting_slug),
            status: Set(SlugQuarantineStatus::Pending),
            created_at: Set(now()),
            ..Default::default()
        };

        model.insert(txn).await.or_raise(|| {
            Error::new(
                "failed to create slug quarantine record",
                ErrorType::SlugQuarantine,
            )
        })
    }

    pub async fn is_quarantined(
        ctx: &ServiceContext<'_>,
        entity_type: SlugQuarantineEntityType,
        entity_id: i64,
    ) -> Result<bool> {
        let txn = ctx.transaction();
        let pending = SlugQuarantine::find()
            .filter(
                Condition::all()
                    .add(slug_quarantine::Column::EntityType.eq(entity_type))
                    .add(slug_quarantine::Column::EntityId.eq(entity_id))
                    .add(
                        slug_quarantine::Column::Status.eq(SlugQuarantineStatus::Pending),
                    ),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check slug quarantine status",
                    ErrorType::SlugQuarantine,
                )
            })?;
        Ok(pending.is_some())
    }

    pub async fn list_pending(
        ctx: &ServiceContext<'_>,
        input: ListSlugQuarantineInput,
    ) -> Result<Vec<SlugQuarantineModel>> {
        let txn = ctx.transaction();
        let mut condition = Condition::all()
            .add(slug_quarantine::Column::Status.eq(SlugQuarantineStatus::Pending));
        if let Some(entity_type) = input.entity_type {
            condition =
                condition.add(slug_quarantine::Column::EntityType.eq(entity_type));
        }
        if let Some(site_id) = input.site_id {
            condition = condition.add(slug_quarantine::Column::SiteId.eq(site_id));
        }

        SlugQuarantine::find()
            .filter(condition)
            .order_by_asc(slug_quarantine::Column::CreatedAt)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list pending slug quarantine items",
                    ErrorType::SlugQuarantine,
                )
            })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        quarantine_id: i64,
    ) -> Result<SlugQuarantineModel> {
        let txn = ctx.transaction();
        SlugQuarantine::find_by_id(quarantine_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load slug quarantine ID {quarantine_id}"),
                    ErrorType::SlugQuarantine,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!("slug quarantine ID {quarantine_id} does not exist"),
                    ErrorType::SlugQuarantineNotFound,
                )
                .into()
            })
    }

    pub async fn review(
        ctx: &ServiceContext<'_>,
        reviewer_user_id: i64,
        input: ReviewSlugQuarantineInput,
        target_status: SlugQuarantineStatus,
    ) -> Result<SlugQuarantineModel> {
        let txn = ctx.transaction();
        let record = Self::get(ctx, input.quarantine_id).await?;
        if record.status != SlugQuarantineStatus::Pending {
            bail!(Error::new(
                format!(
                    "slug quarantine ID {} has already been reviewed ({})",
                    record.quarantine_id, record.status
                ),
                ErrorType::BadRequest,
            ));
        }

        let mut active: slug_quarantine::ActiveModel = record.into();
        active.status = Set(target_status);
        active.reviewed_by_user_id = Set(Some(reviewer_user_id));
        active.reviewed_at = Set(Some(now()));
        active.review_notes = Set(input
            .review_notes
            .map(|notes| notes.trim().to_string())
            .filter(|notes| !notes.is_empty()));

        active.update(txn).await.or_raise(|| {
            Error::new(
                "failed to update slug quarantine review decision",
                ErrorType::SlugQuarantine,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_database::{TestDatabase, row};

    fn pending_item() -> SlugQuarantineModel {
        SlugQuarantineModel {
            quarantine_id: 4,
            entity_type: SlugQuarantineEntityType::Page,
            entity_id: 10,
            site_id: Some(1),
            slug: "j\u{430}ne".to_owned(),
            skeleton: "jane".to_owned(),
            reason: "too close".to_owned(),
            conflicting_slug: Some("jane".to_owned()),
            status: SlugQuarantineStatus::Pending,
            reviewed_by_user_id: None,
            reviewed_at: None,
            review_notes: None,
            created_at: now(),
        }
    }

    fn page_to_quarantine() -> CreateSlugQuarantineInput {
        CreateSlugQuarantineInput {
            entity_type: SlugQuarantineEntityType::Page,
            entity_id: 10,
            site_id: Some(1),
            slug: " j\u{430}ne ".to_owned(),
            reason: " too close ".to_owned(),
            conflicting_slug: Some("jane".to_owned()),
        }
    }

    #[test]
    fn build_quarantine_reason_describes_collision_and_mixed_scripts() {
        let assessment = assess_slug_confusability("j\u{430}ne", ["jane"]);
        let reason = build_quarantine_reason(&assessment).expect("must produce reason");
        assert!(reason.contains("jane"));
        assert!(reason.contains("mixed homoglyph scripts"));
    }

    #[test]
    fn build_quarantine_reason_names_only_what_applies() {
        for (slug, reason) in [
            ("user1", "confusable with existing slug(s): userl"),
            ("j\u{430}ne", "contains suspicious mixed homoglyph scripts"),
        ] {
            let assessment = assess_slug_confusability(slug, ["userl"]);
            assert_eq!(
                build_quarantine_reason(&assessment).as_deref(),
                Some(reason)
            );
        }
    }

    #[test]
    fn build_quarantine_reason_is_none_for_clean_slug() {
        let assessment = assess_slug_confusability("scp-173", ["scp-001"]);
        assert!(build_quarantine_reason(&assessment).is_none());
    }

    #[tokio::test]
    async fn a_slug_is_compared_with_the_other_live_slugs_of_its_kind() {
        for (entity_type, query) in [
            (
                SlugQuarantineEntityType::User,
                "FROM \"user\" WHERE deleted_at IS NULL AND user_id <> 3",
            ),
            (
                SlugQuarantineEntityType::Site,
                "FROM site WHERE deleted_at IS NULL AND site_id <> 3",
            ),
            (
                SlugQuarantineEntityType::Page,
                "FROM page WHERE deleted_at IS NULL AND site_id = 1 AND page_id <> 3",
            ),
        ] {
            let input = CheckConfusableSlugInput {
                entity_type,
                slug: "j\u{430}ne".to_owned(),
                site_id: Some(1),
                exclude_entity_id: Some(3),
            };
            let runtime = TestDatabase::new()
                .rows(
                    query,
                    ["jane", "bob"].map(|slug| row([("slug", Value::from(slug))])),
                )
                .start()
                .await;
            let assessment =
                SlugQuarantineService::check_slug(&runtime.ctx(), input.clone())
                    .await
                    .unwrap();
            assert_eq!(assessment.confusable_with, ["jane"]);
            assert!(assessment.requires_quarantine);
            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    SlugQuarantineService::check_slug(ctx, input.clone()).await
                })
                .await;
            assert_eq!(failed, 1);
        }
    }

    #[tokio::test]
    async fn a_page_slug_cannot_be_checked_without_its_site() {
        let runtime = TestDatabase::new().start().await;
        let input = CheckConfusableSlugInput {
            entity_type: SlugQuarantineEntityType::Page,
            slug: "jane".to_owned(),
            site_id: None,
            exclude_entity_id: None,
        };
        let error = SlugQuarantineService::check_slug(&runtime.ctx(), input)
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert_eq!(runtime.statements(), ["BEGIN"]);
    }

    #[tokio::test]
    async fn quarantining_stores_the_trimmed_slug_with_its_skeleton() {
        let runtime = TestDatabase::new()
            .rows("INSERT INTO \"slug_quarantine\"", [pending_item()])
            .start()
            .await;
        let record =
            SlugQuarantineService::quarantine(&runtime.ctx(), page_to_quarantine())
                .await
                .unwrap();
        assert_eq!(record.quarantine_id, 4);
        assert_eq!(
            runtime.count([
                "INSERT INTO \"slug_quarantine\"",
                "'j\u{430}ne', 'jane', 'too close', 'jane', 'pending'",
            ]),
            1,
        );
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                SlugQuarantineService::quarantine(ctx, page_to_quarantine()).await
            })
            .await;
        assert_eq!(failed, 2);
    }

    #[tokio::test]
    async fn quarantining_twice_returns_the_pending_record() {
        let runtime = TestDatabase::new()
            .rows(
                ["FROM \"slug_quarantine\"", "\"status\" = 'pending'"],
                [pending_item()],
            )
            .start()
            .await;
        let ctx = runtime.ctx();
        let record = SlugQuarantineService::quarantine(&ctx, page_to_quarantine())
            .await
            .unwrap();
        assert_eq!(record.quarantine_id, 4);
        assert_eq!(runtime.count("INSERT"), 0);
    }

    #[tokio::test]
    async fn incomplete_quarantine_requests_are_refused_before_any_query() {
        let runtime = TestDatabase::new().start().await;
        for input in [
            CreateSlugQuarantineInput {
                slug: "  ".to_owned(),
                ..page_to_quarantine()
            },
            CreateSlugQuarantineInput {
                reason: "  ".to_owned(),
                ..page_to_quarantine()
            },
            CreateSlugQuarantineInput {
                site_id: None,
                ..page_to_quarantine()
            },
        ] {
            let error = SlugQuarantineService::quarantine(&runtime.ctx(), input)
                .await
                .unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest);
        }
        assert_eq!(runtime.statements(), ["BEGIN"]);
    }

    #[tokio::test]
    async fn only_an_entity_with_a_pending_record_is_quarantined() {
        let runtime = TestDatabase::new()
            .rows(
                [
                    "FROM \"slug_quarantine\"",
                    "\"entity_type\" = 'page'",
                    "\"entity_id\" = 10",
                    "\"status\" = 'pending'",
                ],
                [pending_item()],
            )
            .start()
            .await;
        for (entity_id, expected) in [(10, true), (11, false)] {
            let quarantined = SlugQuarantineService::is_quarantined(
                &runtime.ctx(),
                SlugQuarantineEntityType::Page,
                entity_id,
            )
            .await
            .unwrap();
            assert_eq!(quarantined, expected);
        }
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                SlugQuarantineService::is_quarantined(
                    ctx,
                    SlugQuarantineEntityType::Page,
                    10,
                )
                .await
            })
            .await;
        assert_eq!(failed, 1);
    }

    #[tokio::test]
    async fn the_pending_list_is_narrowed_by_kind_and_site_on_request() {
        for (entity_type, site_id) in [
            (None, None),
            (Some(SlugQuarantineEntityType::Page), None),
            (None, Some(1)),
            (Some(SlugQuarantineEntityType::Page), Some(1)),
        ] {
            let input = ListSlugQuarantineInput {
                entity_type,
                site_id,
            };
            let runtime = TestDatabase::new()
                .rows(
                    ["FROM \"slug_quarantine\"", "\"status\" = 'pending'"],
                    [pending_item()],
                )
                .start()
                .await;
            let listed =
                SlugQuarantineService::list_pending(&runtime.ctx(), input.clone())
                    .await
                    .unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(
                runtime.count("\"entity_type\" = 'page'"),
                usize::from(entity_type.is_some()),
            );
            assert_eq!(
                runtime.count("\"site_id\" = 1"),
                usize::from(site_id.is_some()),
            );
            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    SlugQuarantineService::list_pending(ctx, input.clone()).await
                })
                .await;
            assert_eq!(failed, 1);
        }
    }

    #[tokio::test]
    async fn a_review_records_the_decision_the_reviewer_and_trimmed_notes() {
        for (notes, stored) in [
            (Some(" looks fine "), "\"review_notes\" = 'looks fine'"),
            (Some("   "), "\"review_notes\" = NULL"),
            (None, "\"review_notes\" = NULL"),
        ] {
            let input = ReviewSlugQuarantineInput {
                quarantine_id: 4,
                review_notes: notes.map(str::to_owned),
            };
            let approved = SlugQuarantineModel {
                status: SlugQuarantineStatus::Approved,
                ..pending_item()
            };
            let runtime = TestDatabase::new()
                .rows("UPDATE \"slug_quarantine\"", [approved])
                .rows("\"quarantine_id\" = 4", [pending_item()])
                .start()
                .await;
            let review = async |ctx: &ServiceContext<'_>| {
                SlugQuarantineService::review(
                    ctx,
                    3,
                    input.clone(),
                    SlugQuarantineStatus::Approved,
                )
                .await
            };
            let reviewed = review(&runtime.ctx()).await.unwrap();
            assert_eq!(reviewed.status, SlugQuarantineStatus::Approved);
            assert_eq!(
                runtime.count([
                    "UPDATE \"slug_quarantine\"",
                    "\"status\" = 'approved'",
                    "\"reviewed_by_user_id\" = 3",
                    stored,
                ]),
                1,
            );
            assert_eq!(runtime.assert_every_failure_is_reported(review).await, 2);
        }
    }

    #[tokio::test]
    async fn missing_and_already_reviewed_records_cannot_be_reviewed() {
        let rejected = SlugQuarantineModel {
            status: SlugQuarantineStatus::Rejected,
            ..pending_item()
        };
        let runtime = TestDatabase::new()
            .rows("\"quarantine_id\" = 4", [rejected])
            .start()
            .await;
        for (quarantine_id, expected) in [
            (4, ErrorType::BadRequest),
            (5, ErrorType::SlugQuarantineNotFound),
        ] {
            let input = ReviewSlugQuarantineInput {
                quarantine_id,
                review_notes: None,
            };
            let error = SlugQuarantineService::review(
                &runtime.ctx(),
                3,
                input,
                SlugQuarantineStatus::Approved,
            )
            .await
            .unwrap_err();
            assert_eq!(error.error_type, expected);
        }
        assert_eq!(runtime.count("UPDATE"), 0);
    }
}
