use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::wikidot_bridge::{
    LinkWikidotBridgeInput, SyncWikidotBridgeInput, WikidotBridgeService,
    WikidotBridgeSyncResult, WikidotBridgeView,
};

#[derive(Debug, Default, Deserialize)]
struct BridgeUserParam {
    #[serde(default)]
    wikijump_user_id: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
struct ListBridgesParam {
    #[serde(default)]
    offset: u64,
    #[serde(default = "default_limit")]
    limit: u64,
}

const fn default_limit() -> u64 {
    50
}

pub async fn wikidot_bridge_link(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<WikidotBridgeSyncResult> {
    let input: LinkWikidotBridgeInput = parse!(params, WikidotBridge);
    MutationAuthorization::require_platform_staff(ctx, "link a Wikidot user bridge")?;
    WikidotBridgeService::link_account(ctx, input).await
}

pub async fn wikidot_bridge_sync(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<WikidotBridgeSyncResult> {
    let input: SyncWikidotBridgeInput = parse!(params, WikidotBridge);
    MutationAuthorization::require_platform_staff(ctx, "sync a Wikidot user bridge")?;
    WikidotBridgeService::sync_bridged_user(ctx, input).await
}

pub async fn wikidot_bridge_status(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<WikidotBridgeView>> {
    let input: BridgeUserParam = params.parse().unwrap_or_default();
    let target_user_id = match input.wikijump_user_id {
        Some(user_id) => {
            MutationAuthorization::require_matching_actor(
                ctx,
                user_id,
                "inspect Wikidot bridge status",
            )?;
            user_id
        }
        None => MutationAuthorization::require_authenticated(
            ctx,
            "inspect Wikidot bridge status",
        )?,
    };
    WikidotBridgeService::get_status(ctx, target_user_id).await
}

pub async fn wikidot_bridge_unlink(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: BridgeUserParam = params.parse().unwrap_or_default();
    let target_user_id = match input.wikijump_user_id {
        Some(user_id) => {
            MutationAuthorization::require_matching_actor(
                ctx,
                user_id,
                "unlink a Wikidot user bridge",
            )?;
            user_id
        }
        None => MutationAuthorization::require_authenticated(
            ctx,
            "unlink a Wikidot user bridge",
        )?,
    };
    WikidotBridgeService::unlink_account(ctx, target_user_id).await
}

pub async fn wikidot_bridge_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<WikidotBridgeView>> {
    let input: ListBridgesParam = params.parse().unwrap_or_default();
    MutationAuthorization::require_platform_staff(ctx, "list Wikidot user bridges")?;
    WikidotBridgeService::list_bridges(ctx, input.offset, input.limit).await
}
