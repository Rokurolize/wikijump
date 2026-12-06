use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::vandalism::{VandalismConfig, VandalismConfigService};
use std::net::IpAddr;

#[derive(Deserialize, Debug, Clone)]
struct VandalismConfigUpdateInput {
    config: VandalismConfig,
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
