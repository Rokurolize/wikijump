use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::MutationAuthorization;
use crate::services::category_policy::{
    CategoryPolicyService, CategoryPolicyView, CheckCategoryCreationInput,
    GetCategoryPolicyInput, ListCategoryPoliciesInput, UpsertCategoryPolicyInput,
};
use crate::services::permission::PermissionService;

pub async fn category_policy_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CategoryPolicyView> {
    let input: GetCategoryPolicyInput = parse!(params, PageCategory);
    CategoryPolicyService::get(ctx, input.site_id, &input.category_slug).await
}

pub async fn category_policy_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<CategoryPolicyView>> {
    let input: ListCategoryPoliciesInput = parse!(params, PageCategory);
    CategoryPolicyService::list_for_site(ctx, input.site_id).await
}

pub async fn category_policy_upsert(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CategoryPolicyView> {
    let input: UpsertCategoryPolicyInput = parse!(params, PageCategory);
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "update category policy and template settings",
    )?;
    if actor_user_id != ADMIN_USER_ID
        && !PermissionService::check_user_can_access_admin(
            ctx,
            Some(actor_user_id),
            input.site_id,
        )
        .await?
    {
        return Err(Error::new(
            "site admin privileges required to update category policy",
            ErrorType::Permission,
        )
        .into());
    }
    CategoryPolicyService::upsert(ctx, input).await
}

pub async fn category_policy_check_creation(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: CheckCategoryCreationInput = parse!(params, PageCategory);
    CategoryPolicyService::check_creation_allowed(
        ctx,
        input.site_id,
        &input.category_slug,
    )
    .await
}
