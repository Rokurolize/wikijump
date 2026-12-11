use super::prelude::*;
use crate::models::site_alias::Model as SiteAliasModel;
use crate::services::MutationAuthorization;
use crate::services::site_alias::{
    CreateSiteAliasInput, DeleteSiteAliasInput, ListSiteAliasesInput,
    ResolveSiteAliasInput, SiteAliasResolution, SiteAliasService,
};

fn bind_create_site_alias_actor(
    mut input: CreateSiteAliasInput,
    actor_user_id: i64,
) -> Result<CreateSiteAliasInput> {
    if input
        .created_by_id
        .is_some_and(|submitted| submitted != actor_user_id)
    {
        return Err(Error::new(
            "request actor does not match the creator attributed to site alias creation",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    input.created_by_id = Some(actor_user_id);
    Ok(input)
}

pub async fn site_alias_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteAliasModel> {
    let input: CreateSiteAliasInput = parse!(params, Site);
    let actor_user_id =
        MutationAuthorization::require_platform_staff(ctx, "create a site alias")?;
    let input = bind_create_site_alias_actor(input, actor_user_id)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_create_site_alias_actor_rejects_spoofed_creator_and_defaults_none() {
        let defaulted = bind_create_site_alias_actor(
            CreateSiteAliasInput {
                alias_slug: "old-wiki".into(),
                target_site_id: 1,
                created_by_id: None,
                note: None,
            },
            1,
        )
        .expect("missing created_by_id should default to authenticated actor");
        assert_eq!(defaulted.created_by_id, Some(1));

        let matching = bind_create_site_alias_actor(
            CreateSiteAliasInput {
                alias_slug: "old-wiki".into(),
                target_site_id: 1,
                created_by_id: Some(1),
                note: None,
            },
            1,
        )
        .expect("matching created_by_id should succeed");
        assert_eq!(matching.created_by_id, Some(1));

        let err = bind_create_site_alias_actor(
            CreateSiteAliasInput {
                alias_slug: "old-wiki".into(),
                target_site_id: 1,
                created_by_id: Some(99),
                note: None,
            },
            1,
        )
        .expect_err("spoofed created_by_id must be rejected");
        assert_eq!(err.error_type, ErrorType::PermissionDenied);
    }
}
