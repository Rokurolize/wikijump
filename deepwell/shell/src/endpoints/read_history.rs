use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::ReadHistoryService;
use crate::services::read_history::{
    CheckReadHistoryInput, CheckReadHistoryOutput, ClearReadHistoryInput,
    ClearReadHistoryOutput, ListReadHistoryInput, ListReadHistoryOutput, MarkReadInput,
    ReadHistoryEntry, UnmarkReadInput, UnmarkReadOutput,
};

fn require_read_history_actor(
    ctx: &ServiceContext<'_>,
    target_user_id: i64,
) -> Result<()> {
    let actor = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            "read-history operations require authentication",
            ErrorType::NotAuthenticated,
        )
    })?;
    if actor != target_user_id && actor != ADMIN_USER_ID {
        bail!(Error::new(
            "user does not have permission to access another user's read history",
            ErrorType::PermissionDenied,
        ));
    }
    Ok(())
}

pub async fn read_history_mark(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ReadHistoryEntry> {
    let input: MarkReadInput = parse!(params, User);
    require_read_history_actor(ctx, input.user_id)?;
    ReadHistoryService::mark_read(ctx, input).await
}

pub async fn read_history_unmark(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UnmarkReadOutput> {
    let input: UnmarkReadInput = parse!(params, User);
    require_read_history_actor(ctx, input.user_id)?;
    ReadHistoryService::unmark_read(ctx, input).await
}

pub async fn read_history_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ListReadHistoryOutput> {
    let input: ListReadHistoryInput = parse!(params, User);
    require_read_history_actor(ctx, input.user_id)?;
    ReadHistoryService::list(ctx, input).await
}

pub async fn read_history_check(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CheckReadHistoryOutput> {
    let input: CheckReadHistoryInput = parse!(params, User);
    require_read_history_actor(ctx, input.user_id)?;
    ReadHistoryService::check(ctx, input).await
}

pub async fn read_history_clear(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ClearReadHistoryOutput> {
    let input: ClearReadHistoryInput = parse!(params, User);
    require_read_history_actor(ctx, input.user_id)?;
    ReadHistoryService::clear_for_user(ctx, input).await
}
