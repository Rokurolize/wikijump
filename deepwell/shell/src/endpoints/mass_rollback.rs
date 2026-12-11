use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::mass_rollback::{
    MassRollbackBatchView, MassRollbackExecuteInput, MassRollbackPreviewInput,
    MassRollbackPreviewOutput, MassRollbackUndoInput,
};
use crate::services::{MassRollbackService, MutationAuthorization, PermissionService};
use sea_orm::EntityTrait;

async fn require_site_admin(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    action: &str,
) -> Result<i64> {
    let actor = MutationAuthorization::require_authenticated(ctx, action)?;
    if actor != ADMIN_USER_ID {
        let allowed =
            PermissionService::check_user_can_access_admin(ctx, Some(actor), site_id)
                .await?;
        if !allowed {
            bail!(Error::new(
                format!("{action} requires site administrator privileges"),
                ErrorType::PermissionDenied,
            ));
        }
    }
    Ok(actor)
}

pub async fn mass_rollback_preview(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MassRollbackPreviewOutput> {
    let input: MassRollbackPreviewInput = parse!(params, BadRequest);
    let _actor = require_site_admin(ctx, input.site_id, "preview mass rollback").await?;
    MassRollbackService::preview(ctx, input).await
}

pub async fn mass_rollback_execute(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MassRollbackBatchView> {
    let mut input: MassRollbackExecuteInput = parse!(params, BadRequest);
    let actor = require_site_admin(ctx, input.site_id, "execute mass rollback").await?;
    input.actor_user_id = actor;
    MassRollbackService::execute(ctx, input).await
}

pub async fn mass_rollback_undo(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MassRollbackBatchView> {
    let mut input: MassRollbackUndoInput = parse!(params, BadRequest);
    let actor = MutationAuthorization::require_authenticated(ctx, "undo mass rollback")?;
    let batch = crate::models::mass_rollback_batch::Entity::find_by_id(input.batch_id)
        .one(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to load mass rollback batch",
                ErrorType::DatabaseQuery,
            )
        })?
        .ok_or_else(|| {
            Error::new("mass rollback batch not found", ErrorType::BadRequest)
        })?;
    let _ = require_site_admin(ctx, batch.site_id, "undo mass rollback").await?;
    input.actor_user_id = actor;
    MassRollbackService::undo_batch(ctx, input).await
}
