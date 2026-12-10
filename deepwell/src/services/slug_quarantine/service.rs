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

    #[test]
    fn build_quarantine_reason_describes_collision_and_mixed_scripts() {
        let assessment = assess_slug_confusability("j\u{430}ne", ["jane"]);
        let reason = build_quarantine_reason(&assessment).expect("must produce reason");
        assert!(reason.contains("jane"));
        assert!(reason.contains("mixed homoglyph scripts"));
    }

    #[test]
    fn build_quarantine_reason_is_none_for_clean_slug() {
        let assessment = assess_slug_confusability("scp-173", ["scp-001"]);
        assert!(build_quarantine_reason(&assessment).is_none());
    }
}
