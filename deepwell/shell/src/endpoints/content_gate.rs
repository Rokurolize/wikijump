use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::models::site_content_gate::Model as SiteContentGateModel;
use crate::services::MutationAuthorization;
use crate::services::content_gate::{
    ContentGatePreferenceMode, ContentGateService, UpsertSiteContentGate,
    UserSiteContentGatePreferenceOutput,
};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::role::{GetUserRolesInput, RoleService};
use crate::types::{Action, Permission, Reference, Resource};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Debug)]
struct ContentGateSiteListInput {
    site_id: i64,
}

#[derive(Deserialize, Debug)]
struct ContentGateSiteDeleteInput {
    site_id: i64,
    content_gate_id: i64,
}

#[derive(Deserialize, Debug)]
struct ContentGatePageListInput {
    page_id: i64,
}

#[derive(Deserialize, Debug)]
struct ContentGatePageSetInput {
    site_id: i64,
    page_id: i64,
    tags: Vec<String>,
}

#[derive(Deserialize, Debug)]
struct ContentGateUserPrefListInput {
    site_id: i64,
}

#[derive(Deserialize, Debug)]
struct ContentGateUserPrefSetInput {
    site_id: i64,
    tag: String,
    mode: ContentGatePreferenceMode,
}

#[derive(Deserialize, Debug)]
struct ContentGateUserPrefRemoveInput {
    site_id: i64,
    tag: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct ContentGateListOutput {
    pub gates: Vec<SiteContentGateModel>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ContentGateDeleteOutput {
    pub deleted: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct ContentGateUserPrefListOutput {
    pub preferences: Vec<UserSiteContentGatePreferenceOutput>,
}

async fn is_site_admin(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    actor_user_id: i64,
) -> Result<bool> {
    if actor_user_id == ADMIN_USER_ID {
        return Ok(true);
    }

    PermissionService::check_user_can(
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
            "failed to check site admin permission for content gate",
            ErrorType::Permission,
        )
    })
}

async fn require_site_admin_authority(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    action: &str,
) -> Result<i64> {
    let actor_user_id = MutationAuthorization::require_authenticated(ctx, action)?;
    if !is_site_admin(ctx, site_id, actor_user_id).await? {
        return Err(Error::new(
            format!("user does not have permission to {action}"),
            ErrorType::PermissionDenied,
        )
        .into());
    }
    Ok(actor_user_id)
}

pub async fn content_gate_site_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ContentGateListOutput> {
    let input: ContentGateSiteListInput = parse!(params, ContentGate);
    let gates = ContentGateService::list_site_gates(ctx, input.site_id).await?;
    Ok(ContentGateListOutput { gates })
}

pub async fn content_gate_site_upsert(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteContentGateModel> {
    let input: UpsertSiteContentGate = parse!(params, ContentGate);
    require_site_admin_authority(ctx, input.site_id, "manage site content gates").await?;
    ContentGateService::upsert_site_gate(ctx, input).await
}

pub async fn content_gate_site_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ContentGateDeleteOutput> {
    let input: ContentGateSiteDeleteInput = parse!(params, ContentGate);
    require_site_admin_authority(ctx, input.site_id, "delete site content gates").await?;
    let deleted =
        ContentGateService::delete_site_gate(ctx, input.site_id, input.content_gate_id)
            .await?;
    Ok(ContentGateDeleteOutput { deleted })
}

pub async fn content_gate_page_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ContentGateListOutput> {
    let input: ContentGatePageListInput = parse!(params, ContentGate);
    let gates = ContentGateService::list_page_gates(ctx, input.page_id).await?;
    Ok(ContentGateListOutput { gates })
}

pub async fn content_gate_page_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ContentGateListOutput> {
    let input: ContentGatePageSetInput = parse!(params, ContentGate);
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "edit page content gates")?;
    let actor_is_admin = is_site_admin(ctx, input.site_id, actor_user_id).await?;
    let roles = RoleService::get_all_roles_for_user_and_site(
        ctx,
        GetUserRolesInput {
            user_id: Some(actor_user_id),
            site_id: input.site_id,
            page_reference: Some(Reference::Id(input.page_id)),
        },
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to fetch user roles for content gate edit",
            ErrorType::ContentGate,
        )
    })?;
    let actor_role_ids: Vec<i64> = roles.into_iter().map(|r| r.role_id).collect();
    let gates = ContentGateService::set_page_gates(
        ctx,
        input.site_id,
        input.page_id,
        &input.tags,
        actor_user_id,
        &actor_role_ids,
        actor_is_admin,
    )
    .await?;
    Ok(ContentGateListOutput { gates })
}

pub async fn content_gate_user_pref_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ContentGateUserPrefListOutput> {
    let input: ContentGateUserPrefListInput = parse!(params, ContentGate);
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "list content gate preferences",
    )?;
    let preferences =
        ContentGateService::list_user_preferences(ctx, actor_user_id, input.site_id)
            .await?;
    Ok(ContentGateUserPrefListOutput { preferences })
}

pub async fn content_gate_user_pref_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserSiteContentGatePreferenceOutput> {
    let input: ContentGateUserPrefSetInput = parse!(params, ContentGate);
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "set content gate preference")?;
    ContentGateService::set_user_preference(
        ctx,
        actor_user_id,
        input.site_id,
        &input.tag,
        input.mode,
    )
    .await
}

pub async fn content_gate_user_pref_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ContentGateDeleteOutput> {
    let input: ContentGateUserPrefRemoveInput = parse!(params, ContentGate);
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "remove content gate preference",
    )?;
    let deleted = ContentGateService::remove_user_preference(
        ctx,
        actor_user_id,
        input.site_id,
        &input.tag,
    )
    .await?;
    Ok(ContentGateDeleteOutput { deleted })
}
