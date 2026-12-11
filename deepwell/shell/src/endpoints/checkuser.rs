use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::checkuser::{
    CheckUserGrantInput, CheckUserGrantView, CheckUserLogEntry, CheckUserLogQuery,
    CheckUserRevokeGrantInput, CheckUserUnmaskIpInput, CheckUserUnmaskIpOutput,
    CheckUserUnmaskUserInput, CheckUserUnmaskUserOutput,
};
use crate::services::{CheckUserService, MutationAuthorization};

#[derive(Deserialize, Debug)]
struct ListCheckUserGrantsInput {
    #[serde(default)]
    site_id: Option<i64>,
    #[serde(default)]
    include_revoked: bool,
}

fn require_platform_admin(ctx: &ServiceContext<'_>, action: &str) -> Result<i64> {
    let actor = MutationAuthorization::require_authenticated(ctx, action)?;
    if actor != ADMIN_USER_ID {
        bail!(Error::new(
            format!("{action} requires platform administrator privileges"),
            ErrorType::PermissionDenied,
        ));
    }
    Ok(actor)
}

pub async fn checkuser_grant_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CheckUserGrantView> {
    let mut input: CheckUserGrantInput = parse!(params, BadRequest);
    let actor = require_platform_admin(ctx, "grant CheckUser unmask permission")?;
    input.actor_user_id = actor;
    CheckUserService::grant_unmask(ctx, input).await
}

pub async fn checkuser_grant_revoke(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CheckUserGrantView> {
    let mut input: CheckUserRevokeGrantInput = parse!(params, BadRequest);
    let actor = require_platform_admin(ctx, "revoke CheckUser unmask permission")?;
    input.actor_user_id = actor;
    CheckUserService::revoke_unmask(ctx, input).await
}

pub async fn checkuser_grants_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<CheckUserGrantView>> {
    let input: ListCheckUserGrantsInput = parse!(params, BadRequest);
    let _actor = require_platform_admin(ctx, "list CheckUser grants")?;
    CheckUserService::list_grants(ctx, input.site_id, input.include_revoked).await
}

pub async fn checkuser_unmask_user(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CheckUserUnmaskUserOutput> {
    let mut input: CheckUserUnmaskUserInput = parse!(params, BadRequest);
    let actor =
        MutationAuthorization::require_authenticated(ctx, "run CheckUser unmask")?;
    input.actor_user_id = actor;
    CheckUserService::unmask_user(ctx, input).await
}

pub async fn checkuser_unmask_ip(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CheckUserUnmaskIpOutput> {
    let mut input: CheckUserUnmaskIpInput = parse!(params, BadRequest);
    let actor =
        MutationAuthorization::require_authenticated(ctx, "run CheckUser IP unmask")?;
    input.actor_user_id = actor;
    CheckUserService::unmask_ip(ctx, input).await
}

pub async fn checkuser_public_log_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<CheckUserLogEntry>> {
    let query: CheckUserLogQuery = parse!(params, BadRequest);
    CheckUserService::list_public_log(ctx, query).await
}
