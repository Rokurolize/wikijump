use super::prelude::*;
use deepwell_core::services::lifetime_stats::{
    GetLifetimeStatsInput, LifetimeStatsService, UserLifetimeStatsReport,
};

pub async fn user_lifetime_stats_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserLifetimeStatsReport> {
    let input: GetLifetimeStatsInput = parse!(params);
    LifetimeStatsService::get_user_stats(ctx, input).await
}
