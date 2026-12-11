use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::ip_ban::{
    CheckIpBanInput, CheckIpBanOutput, CreateCidrIpBanInput, CreateHashedIpBanInput,
    IpBanView, ListIpBansInput, RevokeIpBanInput,
};
use crate::services::{IpBanService, MutationAuthorization, PermissionService};
use sea_orm::EntityTrait;

async fn require_scope_admin(
    ctx: &ServiceContext<'_>,
    site_id: Option<i64>,
    action: &str,
) -> Result<i64> {
    let actor = MutationAuthorization::require_authenticated(ctx, action)?;
    if actor == ADMIN_USER_ID {
        return Ok(actor);
    }
    match site_id {
        Some(sid) => {
            let allowed =
                PermissionService::check_user_can_access_admin(ctx, Some(actor), sid)
                    .await?;
            if !allowed {
                bail!(Error::new(
                    format!("{action} requires site administrator privileges"),
                    ErrorType::PermissionDenied,
                ));
            }
            Ok(actor)
        }
        None => bail!(Error::new(
            format!("{action} requires platform administrator privileges"),
            ErrorType::PermissionDenied,
        )),
    }
}

pub async fn ip_ban_create_hashed(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<IpBanView> {
    let mut input: CreateHashedIpBanInput = parse!(params, BadRequest);
    let actor = require_scope_admin(ctx, input.site_id, "create hashed IP ban").await?;
    input.actor_user_id = actor;
    IpBanService::create_hashed_ban(ctx, input).await
}

pub async fn ip_ban_create_cidr(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<IpBanView> {
    let mut input: CreateCidrIpBanInput = parse!(params, BadRequest);
    let actor = MutationAuthorization::require_authenticated(ctx, "create CIDR IP ban")?;
    if actor != ADMIN_USER_ID {
        bail!(Error::new(
            "CIDR range IP bans require platform administrator privileges",
            ErrorType::PermissionDenied,
        ));
    }
    input.actor_user_id = actor;
    IpBanService::create_cidr_ban(ctx, input).await
}

pub async fn ip_ban_revoke(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<IpBanView> {
    let mut input: RevokeIpBanInput = parse!(params, BadRequest);
    let existing = crate::models::site_ip_ban::Entity::find_by_id(input.ip_ban_id)
        .one(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to load IP ban", ErrorType::DatabaseQuery))?
        .ok_or_else(|| Error::new("IP ban not found", ErrorType::BadRequest))?;
    let actor = require_scope_admin(ctx, existing.site_id, "revoke IP ban").await?;
    input.actor_user_id = actor;
    IpBanService::revoke_ban(ctx, input).await
}

pub async fn ip_ban_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<IpBanView>> {
    let input: ListIpBansInput = parse!(params, BadRequest);
    let _actor = require_scope_admin(ctx, input.site_id, "list IP bans").await?;
    IpBanService::list_bans(ctx, input).await
}

pub async fn ip_ban_check(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CheckIpBanOutput> {
    let input: CheckIpBanInput = parse!(params, BadRequest);
    IpBanService::check_ip(ctx, input).await
}
