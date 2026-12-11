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
use crate::types::{Action, Permission, Reference, Resource};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

fn ensure_request_site_matches(
    request_site_id: Option<i64>,
    target_site_id: i64,
    action: &str,
) -> Result<()> {
    if request_site_id.is_some_and(|site_id| site_id != target_site_id) {
        bail!(Error::new(
            format!("{action} target site does not match request site"),
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

fn ensure_slot_range_belongs_to_site(
    range_site_id: i64,
    requested_site_id: i64,
    slot_range_id: i64,
) -> Result<()> {
    if range_site_id != requested_site_id {
        bail!(Error::new(
            format!(
                "slot range ID {slot_range_id} does not belong to site ID {requested_site_id}"
            ),
            ErrorType::SlotRangeNotFound,
        ));
    }
    Ok(())
}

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
    ensure_request_site_matches(ctx.request().site_id, site_id, action)?;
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
    MutationAuthorization::require_authenticated(ctx, "update slot ranges")?;
    let existing = SlotRangeService::get(ctx, input.slot_range_id).await?;
    require_site_admin_authority(ctx, existing.site_id, "update slot ranges").await?;
    SlotRangeService::update(ctx, input.slot_range_id, input.body).await
}

pub async fn slot_range_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SlotRangeDeleteOutput> {
    let input: SlotRangeDeleteInput = parse!(params, SlotRange);
    MutationAuthorization::require_authenticated(ctx, "delete slot ranges")?;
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
    ensure_request_site_matches(
        ctx.request().site_id,
        input.site_id,
        "create a page in a random slot",
    )?;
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
    let range = SlotRangeService::get(ctx, input.slot_range_id).await?;
    ensure_slot_range_belongs_to_site(range.site_id, input.site_id, input.slot_range_id)?;
    if PermissionService::slug_targets_reserved_admin_page(&range.category_slug) {
        MutationAuthorization::require_permission(
            ctx,
            input.site_id,
            None,
            Permission {
                resource_type: Resource::Site,
                resource_category: None,
                action: Action::Edit,
            },
            "create a page in a reserved admin slot range",
        )
        .await?;
    }
    let category = crate::services::CategoryService::get_optional(
        ctx,
        input.site_id,
        Reference::Slug(Cow::Borrowed(&range.category_slug)),
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to load slot range category for create permission check",
            ErrorType::Permission,
        )
    })?;
    MutationAuthorization::require_permission(
        ctx,
        input.site_id,
        None,
        Permission {
            resource_type: Resource::Page,
            resource_category: category.map(|c| Reference::Id(c.category_id)),
            action: Action::Create,
        },
        "create a page in a random slot",
    )
    .await?;
    if input.bypass_filter {
        MutationAuthorization::require_filter_bypass_authority(
            ctx,
            input.site_id,
            "bypass page filters",
        )
        .await?;
    }
    SlotRangeService::create_page_in_random_slot(ctx, input).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_site_guard_and_range_ownership_reject_cross_site_slot_mutations() {
        assert!(
            ensure_request_site_matches(None, 8, "create a page in a random slot")
                .is_ok()
        );
        assert!(
            ensure_request_site_matches(Some(8), 8, "create a page in a random slot")
                .is_ok()
        );
        let site_err =
            ensure_request_site_matches(Some(9), 8, "create a page in a random slot")
                .expect_err("mismatched request site_id must fail");
        assert_eq!(site_err.error_type, ErrorType::BadRequest);

        assert!(ensure_slot_range_belongs_to_site(8, 8, 42).is_ok());
        let range_err = ensure_slot_range_belongs_to_site(7, 8, 42)
            .expect_err("slot range from another site must fail");
        assert_eq!(range_err.error_type, ErrorType::SlotRangeNotFound);
    }
}
