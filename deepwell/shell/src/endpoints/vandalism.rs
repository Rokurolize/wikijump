use super::prelude::*;
use crate::services::vandalism::{
    VandalismActionService, VandalismActionView, VandalismConfig, VandalismConfigService,
    VandalismReviewDecision, VandalismUserRestrictionView,
};
use crate::services::{MutationAuthorization, RevertMonitorConfig, RevertMonitorService};
use std::net::IpAddr;

#[derive(Deserialize, Debug, Clone)]
struct VandalismConfigUpdateInput {
    config: VandalismConfig,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
struct VandalismToggleInput {
    site_id: Option<i64>,
    enabled: bool,
    automatic_action_enabled: Option<bool>,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
struct VandalismActionListInput {
    site_id: Option<i64>,
    status: Option<String>,
    limit: Option<u64>,
}

#[derive(Deserialize, Debug, Clone)]
struct VandalismActionReviewInput {
    action_id: i64,
    decision: VandalismReviewDecision,
    note: Option<String>,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
struct VandalismUserRestrictionGetInput {
    user_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
struct RevertMonitorConfigUpdateInput {
    config: RevertMonitorConfig,
    ip_address: IpAddr,
}

pub async fn vandalism_config_get(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<VandalismConfig> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "view vandalism scoring configuration",
    )?;
    VandalismConfigService::get(ctx).await
}

pub async fn vandalism_config_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<VandalismConfig> {
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "update vandalism scoring configuration",
    )?;
    let input: VandalismConfigUpdateInput = parse!(params, Vandalism);
    VandalismConfigService::set(ctx, actor_user_id, &input.config, input.ip_address)
        .await?;
    VandalismConfigService::get(ctx).await
}

pub async fn vandalism_toggle(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<VandalismConfig> {
    let actor_user_id =
        MutationAuthorization::require_platform_staff(ctx, "toggle vandalism detection")?;
    let input: VandalismToggleInput = parse!(params, Vandalism);
    VandalismConfigService::toggle(
        ctx,
        actor_user_id,
        input.site_id,
        input.enabled,
        input.automatic_action_enabled,
        input.ip_address,
    )
    .await
}

pub async fn vandalism_action_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<VandalismActionView>> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "list vandalism automatic action queue",
    )?;
    let input: VandalismActionListInput = parse!(params, Vandalism);
    VandalismActionService::list_queue(ctx, input.site_id, input.status, input.limit)
        .await
}

pub async fn vandalism_action_review(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<VandalismActionView> {
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "review vandalism automatic action",
    )?;
    let input: VandalismActionReviewInput = parse!(params, Vandalism);
    VandalismActionService::review_action(
        ctx,
        input.action_id,
        input.decision,
        actor_user_id,
        input.note,
        input.ip_address,
    )
    .await
}

pub async fn vandalism_user_restriction_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<VandalismUserRestrictionView>> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "view vandalism user restriction",
    )?;
    let input: VandalismUserRestrictionGetInput = parse!(params, Vandalism);
    VandalismActionService::get_active_user_restriction(ctx, input.user_id).await
}

pub async fn revert_monitor_config_get(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<RevertMonitorConfig> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "view revert monitor configuration",
    )?;
    RevertMonitorService::get_config(ctx).await
}

pub async fn revert_monitor_config_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<RevertMonitorConfig> {
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "update revert monitor configuration",
    )?;
    let input: RevertMonitorConfigUpdateInput = parse!(params, BadRequest);
    RevertMonitorService::set_config(ctx, actor_user_id, input.config, input.ip_address)
        .await
}
