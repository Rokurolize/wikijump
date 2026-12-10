use super::prelude::*;
use deepwell_core::services::role::RolePreviewTier;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
pub struct RolePreviewListTargetsInput {
    pub viewer_tier: RolePreviewTier,
}

#[derive(Clone, Debug, Serialize)]
pub struct RolePreviewTargetsOutput {
    pub viewer_tier: RolePreviewTier,
    pub previewable_tiers: Vec<RolePreviewTier>,
}

pub async fn role_preview_list_targets(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<RolePreviewTargetsOutput> {
    let input: RolePreviewListTargetsInput = parse!(params);
    Ok(RolePreviewTargetsOutput {
        viewer_tier: input.viewer_tier,
        previewable_tiers: input.viewer_tier.previewable_tiers(),
    })
}
