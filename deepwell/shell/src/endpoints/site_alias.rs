use super::prelude::*;
use crate::models::site_alias::Model as SiteAliasModel;
use crate::services::MutationAuthorization;
use crate::services::site_alias::{
    CreateSiteAliasInput, DeleteSiteAliasInput, ListSiteAliasesInput,
    ResolveSiteAliasInput, SiteAliasResolution, SiteAliasService,
};

pub async fn site_alias_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteAliasModel> {
    let input: CreateSiteAliasInput = parse!(params, Site);
    MutationAuthorization::require_platform_staff(ctx, "create a site alias")?;
    SiteAliasService::create(ctx, input).await
}

pub async fn site_alias_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: DeleteSiteAliasInput = parse!(params, Site);
    MutationAuthorization::require_platform_staff(ctx, "delete a site alias")?;
    SiteAliasService::delete(ctx, input.site_alias_id).await
}

pub async fn site_alias_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<SiteAliasModel>> {
    let input: ListSiteAliasesInput = parse!(params, Site);
    SiteAliasService::list(ctx, input.target_site_id).await
}

pub async fn site_alias_resolve(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<SiteAliasResolution>> {
    let input: ResolveSiteAliasInput = parse!(params, Site);
    SiteAliasService::resolve(ctx, &input.alias_slug).await
}
