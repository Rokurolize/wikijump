use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::models::collaborative_entry::{
    Entity as CollaborativeEntry, Model as CollaborativeEntryModel,
};
use crate::models::collaborative_page_config::Model as CollaborativePageConfigModel;
use crate::models::page::Entity as Page;
use crate::services::MutationAuthorization;
use crate::services::collaborative_page::{
    AddCollaborativeEntryInput, CollaborativePageService,
    ConfigureCollaborativePageInput, EditCollaborativeEntryInput,
    GetCollaborativeConfigInput, ListCollaborativeEntriesInput,
    ModerateCollaborativeEntryInput, RemoveCollaborativeEntryInput,
};
use crate::services::permission::PermissionService;
use crate::services::relation::GetSiteMember;
use crate::types::Reference;
use sea_orm::EntityTrait;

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

async fn is_collaborative_site_staff(
    ctx: &ServiceContext<'_>,
    actor_user_id: i64,
    site_id: i64,
) -> Result<bool> {
    Ok(actor_user_id == ADMIN_USER_ID
        || PermissionService::check_user_can_access_admin(
            ctx,
            Some(actor_user_id),
            site_id,
        )
        .await?)
}

fn sanitize_add_entry_privileges(
    mut input: AddCollaborativeEntryInput,
    server_is_member: bool,
    server_is_staff: bool,
) -> AddCollaborativeEntryInput {
    input.is_member = server_is_member;
    input.is_staff = server_is_staff;
    input
}

fn sanitize_edit_entry_privileges(
    mut input: EditCollaborativeEntryInput,
    server_is_staff: bool,
) -> EditCollaborativeEntryInput {
    input.is_staff = server_is_staff;
    input
}

fn sanitize_remove_entry_privileges(
    mut input: RemoveCollaborativeEntryInput,
    server_is_staff: bool,
) -> RemoveCollaborativeEntryInput {
    input.is_staff = server_is_staff;
    input
}

pub async fn collaborative_page_configure(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollaborativePageConfigModel> {
    let input: ConfigureCollaborativePageInput = parse!(params, Page);
    ensure_request_site_matches(
        ctx.request().site_id,
        input.site_id,
        "collaborative page configure",
    )?;
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "configure collaborative page settings",
    )?;
    if !is_collaborative_site_staff(ctx, actor_user_id, input.site_id).await? {
        return Err(Error::new(
            "site admin privileges required to configure collaborative page",
            ErrorType::PermissionDenied,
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
    ensure_request_site_matches(
        ctx.request().site_id,
        input.site_id,
        "collaborative entry add",
    )?;
    let actor_user_id = MutationAuthorization::require_matching_actor(
        ctx,
        input.author_id,
        "add a collaborative entry",
    )?;
    let _page =
        PageService::get(ctx, input.site_id, Reference::Id(input.page_id)).await?;
    let is_staff = is_collaborative_site_staff(ctx, actor_user_id, input.site_id).await?;
    let is_member = is_staff
        || RelationService::site_member_exists(
            ctx,
            GetSiteMember {
                site_id: input.site_id,
                user_id: actor_user_id,
            },
        )
        .await?;
    let input = sanitize_add_entry_privileges(input, is_member, is_staff);
    CollaborativePageService::add_entry(ctx, input).await
}

pub async fn collaborative_entry_edit(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollaborativeEntryModel> {
    let input: EditCollaborativeEntryInput = parse!(params, Page);
    let actor_user_id = MutationAuthorization::require_matching_actor(
        ctx,
        input.actor_user_id,
        "edit a collaborative entry",
    )?;
    let entry = CollaborativeEntry::find_by_id(input.entry_id)
        .one(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to load collaborative entry", ErrorType::Page))?
        .ok_or_else(|| {
            Error::new(
                format!("collaborative entry {} not found", input.entry_id),
                ErrorType::PageNotFound,
            )
        })?;
    ensure_request_site_matches(
        ctx.request().site_id,
        entry.site_id,
        "collaborative entry edit",
    )?;
    let is_staff = is_collaborative_site_staff(ctx, actor_user_id, entry.site_id).await?;
    let input = sanitize_edit_entry_privileges(input, is_staff);
    CollaborativePageService::edit_entry(ctx, input).await
}

pub async fn collaborative_entry_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: RemoveCollaborativeEntryInput = parse!(params, Page);
    let actor_user_id = MutationAuthorization::require_matching_actor(
        ctx,
        input.actor_user_id,
        "remove a collaborative entry",
    )?;
    let entry = CollaborativeEntry::find_by_id(input.entry_id)
        .one(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to load collaborative entry", ErrorType::Page))?
        .ok_or_else(|| {
            Error::new(
                format!("collaborative entry {} not found", input.entry_id),
                ErrorType::PageNotFound,
            )
        })?;
    ensure_request_site_matches(
        ctx.request().site_id,
        entry.site_id,
        "collaborative entry remove",
    )?;
    let is_staff = is_collaborative_site_staff(ctx, actor_user_id, entry.site_id).await?;
    let input = sanitize_remove_entry_privileges(input, is_staff);
    CollaborativePageService::remove_entry(ctx, input).await
}

pub async fn collaborative_entry_moderate(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollaborativeEntryModel> {
    let input: ModerateCollaborativeEntryInput = parse!(params, Page);
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "moderate collaborative page entry",
    )?;
    if input.moderator_user_id != actor_user_id {
        return Err(Error::new(
            "request actor does not match the moderator attributed to collaborative entry moderation",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    CollaborativePageService::moderate_entry(ctx, input).await
}

pub async fn collaborative_entry_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<CollaborativeEntryModel>> {
    let input: ListCollaborativeEntriesInput = parse!(params, Page);
    if input.include_unapproved {
        let actor_user_id = MutationAuthorization::require_authenticated(
            ctx,
            "list unapproved collaborative entries",
        )?;
        let page = Page::find_by_id(input.page_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load page", ErrorType::Page))?
            .ok_or_else(|| {
                Error::new(
                    format!("page ID {} not found", input.page_id),
                    ErrorType::PageNotFound,
                )
            })?;
        ensure_request_site_matches(
            ctx.request().site_id,
            page.site_id,
            "collaborative entry list",
        )?;
        if !is_collaborative_site_staff(ctx, actor_user_id, page.site_id).await? {
            return Err(Error::new(
                "site admin privileges required to view unapproved collaborative entries",
                ErrorType::PermissionDenied,
            )
            .into());
        }
    }
    CollaborativePageService::list_entries(ctx, input).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_helpers_override_client_supplied_privilege_flags() {
        let add = sanitize_add_entry_privileges(
            AddCollaborativeEntryInput {
                site_id: 1,
                page_id: 10,
                author_id: 42,
                wikitext: "test".into(),
                is_member: true,
                is_staff: true,
            },
            false,
            false,
        );
        assert!(!add.is_member);
        assert!(!add.is_staff);

        let edit = sanitize_edit_entry_privileges(
            EditCollaborativeEntryInput {
                entry_id: 99,
                actor_user_id: 42,
                wikitext: "edited".into(),
                is_staff: true,
            },
            false,
        );
        assert!(!edit.is_staff);

        let remove = sanitize_remove_entry_privileges(
            RemoveCollaborativeEntryInput {
                entry_id: 99,
                actor_user_id: 42,
                is_staff: true,
            },
            false,
        );
        assert!(!remove.is_staff);
    }

    #[test]
    fn request_site_guard_rejects_cross_site_collaborative_mutations() {
        assert!(ensure_request_site_matches(None, 5, "collaborative entry add").is_ok());
        assert!(
            ensure_request_site_matches(Some(5), 5, "collaborative entry add").is_ok()
        );
        let err = ensure_request_site_matches(Some(6), 5, "collaborative entry add")
            .expect_err("mismatched site_id must fail");
        assert_eq!(err.error_type, ErrorType::BadRequest);
    }
}
