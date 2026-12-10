use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::models::site_slot_range::Model as SiteSlotRangeModel;
use crate::services::MutationAuthorization;
use crate::services::page::CreatePageOutput;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::slot_range::{
    CreatePageInRandomSlot, CreateSlotRange, PickRandomSlotOutput, SlotRangeService,
    UpdateSlotRange,
};
use crate::types::{Action, Permission, Resource};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Debug)]
struct SlotRangeListInput {
    site_id: i64,
    #[serde(default)]
    only_enabled: bool,
}

#[derive(Deserialize, Debug)]
struct SlotRangeUpdateInput {
    slot_range_id: i64,
    #[serde(flatten)]
    body: UpdateSlotRange,
}

#[derive(Deserialize, Debug)]
struct SlotRangeDeleteInput {
    slot_range_id: i64,
}

#[derive(Deserialize, Debug)]
struct SlotRangePickRandomInput {
    site_id: i64,
    slot_range_id: i64,
}

#[derive(Serialize, Debug, Clone)]
pub struct SlotRangeListOutput {
    pub ranges: Vec<SiteSlotRangeModel>,
}

#[derive(Serialize, Debug, Clone)]
pub struct SlotRangeDeleteOutput {
    pub deleted: bool,
}

async fn require_site_admin_authority(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    action: &str,
) -> Result<i64> {
    let actor_user_id = MutationAuthorization::require_authenticated(ctx, action)?;
    if actor_user_id == ADMIN_USER_ID {
        return Ok(actor_user_id);
    }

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
            format!("failed to check permission to {action}"),
            ErrorType::Permission,
        )
    })?;

    if !permitted {
        return Err(Error::new(
            format!("user does not have permission to {action}"),
            ErrorType::PermissionDenied,
        )
        .into());
    }

    Ok(actor_user_id)
}

pub async fn slot_range_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SlotRangeListOutput> {
    let input: SlotRangeListInput = parse!(params, SlotRange);
    let ranges = SlotRangeService::list(ctx, input.site_id, input.only_enabled).await?;
    Ok(SlotRangeListOutput { ranges })
}

pub async fn slot_range_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteSlotRangeModel> {
    let input: CreateSlotRange = parse!(params, SlotRange);
    require_site_admin_authority(ctx, input.site_id, "create slot ranges").await?;
    SlotRangeService::create(ctx, input).await
}

pub async fn slot_range_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteSlotRangeModel> {
    let input: SlotRangeUpdateInput = parse!(params, SlotRange);
    let existing = SlotRangeService::get(ctx, input.slot_range_id).await?;
    require_site_admin_authority(ctx, existing.site_id, "update slot ranges").await?;
    SlotRangeService::update(ctx, input.slot_range_id, input.body).await
}

pub async fn slot_range_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SlotRangeDeleteOutput> {
    let input: SlotRangeDeleteInput = parse!(params, SlotRange);
    let existing = SlotRangeService::get(ctx, input.slot_range_id).await?;
    require_site_admin_authority(ctx, existing.site_id, "delete slot ranges").await?;
    let deleted = SlotRangeService::delete(ctx, input.slot_range_id).await?;
    Ok(SlotRangeDeleteOutput { deleted })
}

pub async fn slot_range_pick_random(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PickRandomSlotOutput> {
    let input: SlotRangePickRandomInput = parse!(params, SlotRange);
    SlotRangeService::pick_random_slot(ctx, input.site_id, input.slot_range_id).await
}

pub async fn slot_range_create_page(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CreatePageOutput> {
    let input: CreatePageInRandomSlot = parse!(params, SlotRange);
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "create a page in a random slot",
    )?;
    if actor_user_id != input.user_id && actor_user_id != ADMIN_USER_ID {
        return Err(Error::new(
            "page mutation user does not match authenticated request user",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    SlotRangeService::create_page_in_random_slot(ctx, input).await
}
