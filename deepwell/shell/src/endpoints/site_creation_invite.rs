use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::site_creation_invite::{
    IssueSiteCreationInviteInput, IssuedSiteCreationInvite,
    RevokeSiteCreationInviteInput, SiteCreationInviteSummary, SiteCreationPolicyOutput,
};
use crate::services::{MutationAuthorization, SiteCreationInviteService};

#[derive(Deserialize, Debug)]
struct SetSiteCreationPolicyInput {
    invite_only: bool,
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

pub async fn site_creation_policy_get(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<SiteCreationPolicyOutput> {
    let invite_only = SiteCreationInviteService::is_invite_only(ctx).await?;
    Ok(SiteCreationPolicyOutput { invite_only })
}

pub async fn site_creation_policy_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteCreationPolicyOutput> {
    let input: SetSiteCreationPolicyInput = parse!(params, BadRequest);
    let _actor = require_platform_admin(ctx, "update site creation invite-only policy")?;
    SiteCreationInviteService::set_invite_only(ctx, input.invite_only).await
}

pub async fn site_creation_invite_issue(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<IssuedSiteCreationInvite> {
    let mut input: IssueSiteCreationInviteInput = parse!(params, BadRequest);
    let actor = require_platform_admin(ctx, "issue site creation invite")?;
    input.actor_user_id = actor;
    SiteCreationInviteService::issue_token(ctx, input).await
}

pub async fn site_creation_invite_list(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<Vec<SiteCreationInviteSummary>> {
    let _actor = require_platform_admin(ctx, "list site creation invites")?;
    SiteCreationInviteService::list_tokens(ctx).await
}

pub async fn site_creation_invite_revoke(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteCreationInviteSummary> {
    let mut input: RevokeSiteCreationInviteInput = parse!(params, BadRequest);
    let actor = require_platform_admin(ctx, "revoke site creation invite")?;
    input.actor_user_id = actor;
    SiteCreationInviteService::revoke_token(ctx, input).await
}
