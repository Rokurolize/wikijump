use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::ComponentDeprecationService;
use crate::services::component_deprecation::{
    ClearComponentDeprecationInput, ClearComponentDeprecationOutput,
    ComponentDeprecationNotice, GetComponentDeprecationInput,
    ListPageComponentDeprecationsInput, SetComponentDeprecationInput,
};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::types::{Action, Permission, Resource};

async fn require_component_deprecation_staff(
    ctx: &ServiceContext<'_>,
    site_id: i64,
) -> Result<()> {
    let actor = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            "component deprecation changes require authentication",
            ErrorType::NotAuthenticated,
        )
    })?;
    if actor == ADMIN_USER_ID {
        return Ok(());
    }
    let can_moderate = PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id: Some(actor),
            site_id,
            page_reference: None,
        },
        Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::Edit,
        },
    )
    .await?;
    if !can_moderate {
        bail!(Error::new(
            "only site staff can manage component deprecation notices",
            ErrorType::PermissionDenied,
        ));
    }
    Ok(())
}

pub async fn component_deprecation_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ComponentDeprecationNotice> {
    let input: SetComponentDeprecationInput = parse!(params, Page);
    require_component_deprecation_staff(ctx, input.site_id).await?;
    ComponentDeprecationService::set(ctx, input).await
}

pub async fn component_deprecation_clear(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ClearComponentDeprecationOutput> {
    let input: ClearComponentDeprecationInput = parse!(params, Page);
    require_component_deprecation_staff(ctx, input.site_id).await?;
    ComponentDeprecationService::clear(ctx, input).await
}

pub async fn component_deprecation_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<ComponentDeprecationNotice>> {
    let input: GetComponentDeprecationInput = parse!(params, Page);
    ComponentDeprecationService::get(ctx, input).await
}

pub async fn component_deprecation_list_for_page(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<ComponentDeprecationNotice>> {
    let input: ListPageComponentDeprecationsInput = parse!(params, Page);
    ComponentDeprecationService::list_for_page(ctx, input).await
}
