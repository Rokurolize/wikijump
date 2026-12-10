use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::mass_tag::{
    MassTagApplyInput, MassTagApplyOutput, MassTagPreviewInput, MassTagPreviewOutput,
    MassTagService,
};
use crate::types::{Action, Permission, Resource};

async fn require_mass_tag_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    action: &str,
) -> Result<i64> {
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

pub async fn mass_tag_preview(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MassTagPreviewOutput> {
    let input: MassTagPreviewInput = parse!(params, Page);
    let site_id = ctx
        .request()
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::Page))?;
    require_mass_tag_permission(ctx, site_id, "preview mass tag changes").await?;
    MassTagService::preview(ctx, site_id, input).await
}

pub async fn mass_tag_apply(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MassTagApplyOutput> {
    let input: MassTagApplyInput = parse!(params, Page);
    let site_id = ctx
        .request()
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::Page))?;
    let user_id =
        require_mass_tag_permission(ctx, site_id, "apply mass tag changes").await?;
    MassTagService::apply(ctx, site_id, user_id, input).await
}
