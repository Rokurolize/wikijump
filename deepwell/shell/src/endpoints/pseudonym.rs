use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::pseudonym::{
    ListPseudonymRevealsInput, PseudonymPublicView, PseudonymResolveInput,
    PseudonymResolvedView, PseudonymRevealLogEntry, PseudonymTargetType,
    RegisterPseudonymInput,
};
use crate::services::{MutationAuthorization, PermissionService, PseudonymService};

#[derive(Deserialize, Debug)]
struct GetPublicPseudonymInput {
    target_type: PseudonymTargetType,
    target_id: i64,
}

pub async fn pseudonym_register(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PseudonymPublicView> {
    let mut input: RegisterPseudonymInput = parse!(params, BadRequest);
    let actor =
        MutationAuthorization::require_authenticated(ctx, "register pseudonymous post")?;
    input.user_id = actor;
    PseudonymService::register_identity(ctx, input).await
}

pub async fn pseudonym_public_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<PseudonymPublicView>> {
    let input: GetPublicPseudonymInput = parse!(params, BadRequest);
    PseudonymService::get_public_identity(ctx, input.target_type, input.target_id).await
}

pub async fn pseudonym_resolve(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PseudonymResolvedView> {
    let mut input: PseudonymResolveInput = parse!(params, BadRequest);
    let actor =
        MutationAuthorization::require_authenticated(ctx, "resolve pseudonymous author")?;
    let public_view =
        PseudonymService::get_public_identity(ctx, input.target_type, input.target_id)
            .await?
            .ok_or_else(|| {
                Error::new(
                    "no pseudonymous identity found for target",
                    ErrorType::BadRequest,
                )
            })?;
    if actor != ADMIN_USER_ID {
        let allowed = PermissionService::check_user_can_access_admin(
            ctx,
            Some(actor),
            public_view.site_id,
        )
        .await?;
        if !allowed {
            bail!(Error::new(
                "resolving a pseudonymous author requires site staff permissions",
                ErrorType::PermissionDenied,
            ));
        }
    }
    input.actor_user_id = actor;
    PseudonymService::resolve_author(ctx, input).await
}

pub async fn pseudonym_reveal_logs_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<PseudonymRevealLogEntry>> {
    let input: ListPseudonymRevealsInput = parse!(params, BadRequest);
    let actor =
        MutationAuthorization::require_authenticated(ctx, "list pseudonym reveal logs")?;
    if actor != ADMIN_USER_ID {
        let allowed = PermissionService::check_user_can_access_admin(
            ctx,
            Some(actor),
            input.site_id,
        )
        .await?;
        if !allowed {
            bail!(Error::new(
                "listing pseudonym reveal logs requires site staff permissions",
                ErrorType::PermissionDenied,
            ));
        }
    }
    PseudonymService::list_reveal_logs(ctx, input).await
}
