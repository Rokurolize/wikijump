use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::MutationAuthorization;
use crate::services::category_policy::{
    CategoryPolicyService, CategoryPolicyView, CheckCategoryCreationInput,
    GetCategoryPolicyInput, ListCategoryPoliciesInput, UpsertCategoryPolicyInput,
};
use crate::services::permission::PermissionService;

fn ensure_request_site_matches(
    request_site_id: Option<i64>,
    target_site_id: i64,
    action: &str,
) -> Result<()> {
    if request_site_id.is_some_and(|site_id| site_id != target_site_id) {
        bail!(Error::new(
            format!("{action} target site does not match request site"),
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

fn ensure_category_policy_admin(is_admin: bool) -> Result<()> {
    if !is_admin {
        return Err(Error::new(
            "site admin privileges required to update category policy",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    Ok(())
}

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
    ensure_request_site_matches(
        ctx.request().site_id,
        input.site_id,
        "category policy upsert",
    )?;
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "update category policy and template settings",
    )?;
    let is_admin = actor_user_id == ADMIN_USER_ID
        || PermissionService::check_user_can_access_admin(
            ctx,
            Some(actor_user_id),
            input.site_id,
        )
        .await?;
    ensure_category_policy_admin(is_admin)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_policy_authz_guards_reject_cross_site_and_return_permission_denied() {
        assert!(ensure_request_site_matches(None, 5, "category policy upsert").is_ok());
        assert!(
            ensure_request_site_matches(Some(5), 5, "category policy upsert").is_ok()
        );
        let site_err = ensure_request_site_matches(Some(6), 5, "category policy upsert")
            .expect_err("mismatched request site_id must fail");
        assert_eq!(site_err.error_type, ErrorType::BadRequest);

        assert!(ensure_category_policy_admin(true).is_ok());
        let perm_err = ensure_category_policy_admin(false)
            .expect_err("non-admin category policy upsert must fail");
        assert_eq!(perm_err.error_type, ErrorType::PermissionDenied);
    }
}
