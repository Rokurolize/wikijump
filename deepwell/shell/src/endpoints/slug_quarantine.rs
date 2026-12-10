use super::prelude::*;
use crate::models::slug_quarantine::Model as SlugQuarantineModel;
use crate::services::MutationAuthorization;
use crate::services::slug_quarantine::{
    CheckConfusableSlugInput, ListSlugQuarantineInput, ReviewSlugQuarantineInput,
    SlugQuarantineService,
};
use crate::types::{
    Action, Permission, Resource, SlugQuarantineEntityType, SlugQuarantineStatus,
};
use crate::utils::ConfusableSlugAssessment;

async fn require_review_authority(
    ctx: &ServiceContext<'_>,
    entity_type: SlugQuarantineEntityType,
    site_id: Option<i64>,
    action: &str,
) -> Result<i64> {
    match entity_type {
        SlugQuarantineEntityType::Site | SlugQuarantineEntityType::User => {
            MutationAuthorization::require_platform_staff(ctx, action)
        }
        SlugQuarantineEntityType::Page => {
            let site_id = site_id.ok_or_else(|| {
                Error::new(
                    "site_id is required to review page slug quarantine",
                    ErrorType::BadRequest,
                )
            })?;
            let user_id = MutationAuthorization::require_authenticated(ctx, action)?;
            MutationAuthorization::require_permission(
                ctx,
                site_id,
                None,
                Permission {
                    resource_type: Resource::Page,
                    resource_category: None,
                    action: Action::BypassLock,
                },
                action,
            )
            .await?;
            Ok(user_id)
        }
    }
}

pub async fn slug_confusable_check(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ConfusableSlugAssessment> {
    let mut input: CheckConfusableSlugInput = parse!(params, SlugQuarantine);
    if input.entity_type == SlugQuarantineEntityType::Page && input.site_id.is_none() {
        input.site_id = ctx.request().site_id;
    }
    SlugQuarantineService::check_slug(ctx, input).await
}

pub async fn slug_quarantine_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<SlugQuarantineModel>> {
    let input: ListSlugQuarantineInput = parse!(params, SlugQuarantine);
    match (input.entity_type, input.site_id) {
        (Some(SlugQuarantineEntityType::Page), Some(site_id)) => {
            require_review_authority(
                ctx,
                SlugQuarantineEntityType::Page,
                Some(site_id),
                "list quarantined page slugs",
            )
            .await?;
        }
        _ => {
            MutationAuthorization::require_platform_staff(ctx, "list quarantined slugs")?;
        }
    }
    SlugQuarantineService::list_pending(ctx, input).await
}

pub async fn slug_quarantine_approve(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SlugQuarantineModel> {
    let input: ReviewSlugQuarantineInput = parse!(params, SlugQuarantine);
    let record = SlugQuarantineService::get(ctx, input.quarantine_id).await?;
    let reviewer_id = require_review_authority(
        ctx,
        record.entity_type,
        record.site_id,
        "approve a quarantined slug",
    )
    .await?;
    SlugQuarantineService::review(ctx, reviewer_id, input, SlugQuarantineStatus::Approved)
        .await
}

pub async fn slug_quarantine_reject(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SlugQuarantineModel> {
    let input: ReviewSlugQuarantineInput = parse!(params, SlugQuarantine);
    let record = SlugQuarantineService::get(ctx, input.quarantine_id).await?;
    let reviewer_id = require_review_authority(
        ctx,
        record.entity_type,
        record.site_id,
        "reject a quarantined slug",
    )
    .await?;
    SlugQuarantineService::review(ctx, reviewer_id, input, SlugQuarantineStatus::Rejected)
        .await
}
