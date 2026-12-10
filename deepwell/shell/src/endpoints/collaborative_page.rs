use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::models::collaborative_entry::Model as CollaborativeEntryModel;
use crate::models::collaborative_page_config::Model as CollaborativePageConfigModel;
use crate::services::MutationAuthorization;
use crate::services::collaborative_page::{
    AddCollaborativeEntryInput, CollaborativePageService,
    ConfigureCollaborativePageInput, EditCollaborativeEntryInput,
    GetCollaborativeConfigInput, ListCollaborativeEntriesInput,
    ModerateCollaborativeEntryInput, RemoveCollaborativeEntryInput,
};
use crate::services::permission::PermissionService;

pub async fn collaborative_page_configure(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollaborativePageConfigModel> {
    let input: ConfigureCollaborativePageInput = parse!(params, Page);
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "configure collaborative page settings",
    )?;
    if actor_user_id != ADMIN_USER_ID
        && !PermissionService::check_user_can_access_admin(
            ctx,
            Some(actor_user_id),
            input.site_id,
        )
        .await?
    {
        return Err(Error::new(
            "site admin privileges required to configure collaborative page",
            ErrorType::Permission,
        )
        .into());
    }
    CollaborativePageService::configure(ctx, input).await
}

pub async fn collaborative_page_get_config(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<CollaborativePageConfigModel>> {
    let input: GetCollaborativeConfigInput = parse!(params, Page);
    CollaborativePageService::get_config(ctx, input.page_id).await
}

pub async fn collaborative_entry_add(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollaborativeEntryModel> {
    let input: AddCollaborativeEntryInput = parse!(params, Page);
    CollaborativePageService::add_entry(ctx, input).await
}

pub async fn collaborative_entry_edit(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollaborativeEntryModel> {
    let input: EditCollaborativeEntryInput = parse!(params, Page);
    CollaborativePageService::edit_entry(ctx, input).await
}

pub async fn collaborative_entry_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: RemoveCollaborativeEntryInput = parse!(params, Page);
    CollaborativePageService::remove_entry(ctx, input).await
}

pub async fn collaborative_entry_moderate(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollaborativeEntryModel> {
    let input: ModerateCollaborativeEntryInput = parse!(params, Page);
    MutationAuthorization::require_platform_staff(
        ctx,
        "moderate collaborative page entry",
    )?;
    CollaborativePageService::moderate_entry(ctx, input).await
}

pub async fn collaborative_entry_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<CollaborativeEntryModel>> {
    let input: ListCollaborativeEntriesInput = parse!(params, Page);
    CollaborativePageService::list_entries(ctx, input).await
}
