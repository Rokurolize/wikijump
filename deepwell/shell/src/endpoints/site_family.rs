use super::prelude::*;
use crate::models::site_family::Model as SiteFamilyModel;
use crate::models::site_family_member::Model as SiteFamilyMemberModel;
use crate::services::MutationAuthorization;
use crate::services::site_family::{
    AddSiteFamilyMemberInput, CreateSiteFamilyInput, FindSiteByRoleInput,
    GetSiteFamilyBySiteInput, GetSiteFamilyInput, RemoveSiteFamilyMemberInput,
    SiteFamilyService, SiteFamilyView, UpdateSiteFamilyInput,
    UpdateSiteFamilyMemberRoleInput,
};

pub async fn site_family_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteFamilyModel> {
    let input: CreateSiteFamilyInput = parse!(params, SiteFamily);
    MutationAuthorization::require_platform_staff(ctx, "create a site family")?;
    SiteFamilyService::create(ctx, input).await
}

pub async fn site_family_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteFamilyView> {
    let input: GetSiteFamilyInput = parse!(params, SiteFamily);
    SiteFamilyService::get(ctx, input.site_family_id).await
}

pub async fn site_family_get_for_site(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<SiteFamilyView>> {
    let input: GetSiteFamilyBySiteInput = parse!(params, SiteFamily);
    SiteFamilyService::get_for_site(ctx, input.site_id).await
}

pub async fn site_family_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteFamilyModel> {
    let input: UpdateSiteFamilyInput = parse!(params, SiteFamily);
    MutationAuthorization::require_platform_staff(ctx, "update a site family")?;
    SiteFamilyService::update(ctx, input).await
}

pub async fn site_family_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: GetSiteFamilyInput = parse!(params, SiteFamily);
    MutationAuthorization::require_platform_staff(ctx, "delete a site family")?;
    SiteFamilyService::delete(ctx, input.site_family_id).await
}

pub async fn site_family_add_member(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteFamilyMemberModel> {
    let input: AddSiteFamilyMemberInput = parse!(params, SiteFamily);
    MutationAuthorization::require_platform_staff(ctx, "add a site to a site family")?;
    SiteFamilyService::add_member(ctx, input).await
}

pub async fn site_family_update_member_role(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteFamilyMemberModel> {
    let input: UpdateSiteFamilyMemberRoleInput = parse!(params, SiteFamily);
    MutationAuthorization::require_platform_staff(
        ctx,
        "update a site family member role",
    )?;
    SiteFamilyService::update_member_role(ctx, input).await
}

pub async fn site_family_remove_member(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: RemoveSiteFamilyMemberInput = parse!(params, SiteFamily);
    MutationAuthorization::require_platform_staff(
        ctx,
        "remove a site from a site family",
    )?;
    SiteFamilyService::remove_member(ctx, input.site_family_id, input.site_id).await
}

pub async fn site_family_find_site_by_role(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<SiteFamilyMemberModel>> {
    let input: FindSiteByRoleInput = parse!(params, SiteFamily);
    SiteFamilyService::find_site_by_role(ctx, input.site_family_id, input.role).await
}
