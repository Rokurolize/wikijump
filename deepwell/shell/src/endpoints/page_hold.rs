use super::prelude::*;
use crate::models::page_hold::Model as PageHoldModel;
use crate::services::page_hold::{
    CreatePageHoldInput, GetPageHoldInput, LiftPageHoldInput,
};
use crate::services::permission::PermissionService;
use crate::services::{MutationAuthorization, PageHoldService};
use crate::types::{Action, Permission, Reference, Resource};

async fn resolve_page_id(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_ref: Reference<'_>,
) -> Result<i64> {
    PageService::get(ctx, site_id, page_ref)
        .await
        .or_raise(|| Error::new("failed to resolve page for page hold", ErrorType::Page))
        .map(|page| page.page_id)
}

async fn require_page_hold_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_ref: Reference<'_>,
    action: &str,
) -> Result<()> {
    MutationAuthorization::require_permission(
        ctx,
        site_id,
        Some(page_ref),
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::BypassLock,
        },
        action,
    )
    .await?;
    Ok(())
}

async fn require_page_view_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
) -> Result<()> {
    let page = PageService::get(ctx, site_id, Reference::Id(page_id))
        .await
        .or_raise(|| {
            Error::new(
                "failed to load page for hold permission check",
                ErrorType::Permission,
            )
        })?;
    let can_view =
        PermissionService::check_user_can_view_page(ctx, ctx.request().user_id, &page)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check page view permission",
                    ErrorType::Permission,
                )
            })?;

    if can_view {
        Ok(())
    } else {
        Err(Error::new(
            "user does not have permission to view this page hold",
            ErrorType::PermissionDenied,
        )
        .into())
    }
}

pub async fn page_hold_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageHoldModel> {
    let input: CreatePageHoldInput = parse!(params, Page);

    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::Page))?;
    let user_id = request
        .user_id()
        .or_raise(|| Error::new("no user ID found", ErrorType::Page))?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_hold_permission(
        ctx,
        site_id,
        Reference::Id(page_id),
        "create a page hold",
    )
    .await?;
    info!(
        "Creating page hold for page {:?} in site {}",
        page_id, site_id,
    );

    PageHoldService::create(ctx, site_id, user_id, Reference::Id(page_id), input)
        .await
        .or_raise(|| Error::new("failed to create page hold", ErrorType::Page))
}

pub async fn page_hold_lift(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageHoldModel> {
    let input: LiftPageHoldInput = parse!(params, Page);

    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::Page))?;
    let user_id = MutationAuthorization::require_authenticated(ctx, "lift a page hold")?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_hold_permission(
        ctx,
        site_id,
        Reference::Id(page_id),
        "lift a page hold",
    )
    .await?;
    info!(
        "Lifting page hold for page {:?} in site {}",
        page_id, site_id,
    );

    PageHoldService::lift(
        ctx,
        site_id,
        user_id,
        Reference::Id(page_id),
        input.ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to lift page hold", ErrorType::Page))
}

pub async fn page_hold_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<PageHoldModel>> {
    let input: GetPageHoldInput = parse!(params, Page);

    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::Page))?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_view_permission(ctx, site_id, page_id).await?;

    PageHoldService::get_active(ctx, site_id, Reference::Id(page_id))
        .await
        .or_raise(|| Error::new("failed to get page hold", ErrorType::Page))
}

pub async fn page_hold_get_history(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<PageHoldModel>> {
    let input: GetPageHoldInput = parse!(params, Page);

    let request = ctx.request();
    let site_id = request
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::Page))?;
    let page_ref = input.page.clone();
    let page_id = resolve_page_id(ctx, site_id, page_ref.borrow()).await?;
    require_page_view_permission(ctx, site_id, page_id).await?;

    PageHoldService::get_history(ctx, site_id, Reference::Id(page_id))
        .await
        .or_raise(|| Error::new("failed to get page hold history", ErrorType::Page))
}
