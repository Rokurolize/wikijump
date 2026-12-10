use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::ReadLaterService;
use crate::services::read_later::{
    AddReadLaterInput, ListReadLaterInput, ListReadLaterOutput, MoveReadLaterInput,
    ReadLaterEntry, RemoveReadLaterInput, RemoveReadLaterOutput, ReorderReadLaterInput,
    ReorderReadLaterOutput,
};

fn require_read_later_actor(ctx: &ServiceContext<'_>, target_user_id: i64) -> Result<()> {
    let actor = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            "read-later operations require authentication",
            ErrorType::NotAuthenticated,
        )
    })?;
    if actor != target_user_id && actor != ADMIN_USER_ID {
        bail!(Error::new(
            "user does not have permission to modify another user's read-later list",
            ErrorType::PermissionDenied,
        ));
    }
    Ok(())
}

pub async fn read_later_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ListReadLaterOutput> {
    let input: ListReadLaterInput = parse!(params, User);
    require_read_later_actor(ctx, input.user_id)?;
    ReadLaterService::list(ctx, input).await
}

pub async fn read_later_add(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ReadLaterEntry> {
    let input: AddReadLaterInput = parse!(params, User);
    require_read_later_actor(ctx, input.user_id)?;
    ReadLaterService::add(ctx, input).await
}

pub async fn read_later_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<RemoveReadLaterOutput> {
    let input: RemoveReadLaterInput = parse!(params, User);
    require_read_later_actor(ctx, input.user_id)?;
    ReadLaterService::remove(ctx, input).await
}

pub async fn read_later_reorder(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ReorderReadLaterOutput> {
    let input: ReorderReadLaterInput = parse!(params, User);
    require_read_later_actor(ctx, input.user_id)?;
    ReadLaterService::reorder(ctx, input).await
}

pub async fn read_later_move(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ReorderReadLaterOutput> {
    let input: MoveReadLaterInput = parse!(params, User);
    require_read_later_actor(ctx, input.user_id)?;
    ReadLaterService::move_item(ctx, input).await
}
