use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::mass_rename::{
    MassRenameApplyInput, MassRenameApplyOutput, MassRenamePreviewInput,
    MassRenamePreviewOutput, MassRenameService,
};
use crate::types::{Action, Permission, Resource};

async fn require_mass_rename_permission(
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
    MutationAuthorization::require_permission(
        ctx,
        site_id,
        None,
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::Rename,
        },
        action,
    )
    .await?;
    Ok(user_id)
}

pub async fn page_mass_rename_preview(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MassRenamePreviewOutput> {
    let input: MassRenamePreviewInput<'static> = parse!(params, Page);
    let site_id = ctx
        .request()
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::Page))?;
    require_mass_rename_permission(ctx, site_id, "preview a mass page rename").await?;
    MassRenameService::preview(ctx, site_id, input).await
}

pub async fn page_mass_rename_apply(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MassRenameApplyOutput> {
    let input: MassRenameApplyInput<'static> = parse!(params, Page);
    let site_id = ctx
        .request()
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::Page))?;
    let user_id =
        require_mass_rename_permission(ctx, site_id, "apply a mass page rename").await?;
    MassRenameService::apply(ctx, site_id, user_id, input).await
}
