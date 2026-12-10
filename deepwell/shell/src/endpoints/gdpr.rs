use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::gdpr::{
    EraseUserDataInput, EraseUserDataOutput, ExportUserDataInput, GdprRequestRecord,
    GdprRetentionPolicy, GdprUserExport, ListGdprRequestsInput, PrivacyPreferencesOutput,
    RetentionPurgeOutput, UpdatePrivacyPreferencesInput,
};
use crate::services::{GdprService, MutationAuthorization};

fn require_self_or_staff(
    ctx: &ServiceContext<'_>,
    target_user_id: i64,
    action: &str,
) -> Result<i64> {
    let actor = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            format!("{action} requires authentication"),
            ErrorType::NotAuthenticated,
        )
    })?;
    if actor != target_user_id && actor != ADMIN_USER_ID {
        bail!(Error::new(
            format!("user does not have permission to {action} for this account"),
            ErrorType::PermissionDenied,
        ));
    }
    Ok(actor)
}

pub async fn gdpr_export_user_data(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<GdprUserExport> {
    let mut input: ExportUserDataInput = parse!(params, User);
    let actor = require_self_or_staff(ctx, input.user_id, "export GDPR user data")?;
    input.actor_user_id = actor;
    GdprService::export_user_data(ctx, input).await
}

pub async fn gdpr_erase_user_data(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<EraseUserDataOutput> {
    let mut input: EraseUserDataInput = parse!(params, User);
    let actor = require_self_or_staff(ctx, input.user_id, "erase GDPR user data")?;
    input.actor_user_id = actor;
    if actor == input.user_id {
        input.self_delete = true;
    }
    GdprService::erase_user_data(ctx, input).await
}

pub async fn gdpr_privacy_preferences_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PrivacyPreferencesOutput> {
    let input: UpdatePrivacyPreferencesInput = parse!(params, User);
    require_self_or_staff(ctx, input.user_id, "update privacy preferences")?;
    GdprService::update_privacy_preferences(ctx, input).await
}

pub async fn gdpr_requests_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<GdprRequestRecord>> {
    let input: ListGdprRequestsInput = parse!(params, User);
    require_self_or_staff(ctx, input.user_id, "list GDPR requests")?;
    GdprService::list_requests(ctx, input).await
}

pub async fn gdpr_retention_purge(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<RetentionPurgeOutput> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "purge expired GDPR retention data",
    )?;
    let policy: GdprRetentionPolicy = parse!(params, User);
    GdprService::purge_expired_retention_data(ctx, &policy).await
}
