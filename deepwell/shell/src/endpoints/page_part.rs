use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::page_part::{
    CreatePagePartInput, DeletePagePartInput, GetPagePartInput, ListPagePartsInput,
    PagePartListOutput, PagePartService, PagePartView, ReorderPagePartsInput,
    UpdatePagePartInput,
};
use crate::services::permission::PermissionService;
use crate::types::{Action, Permission, Reference, Resource};

async fn require_page_view(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_ref: Reference<'_>,
) -> Result<i64> {
    let page = PageService::get(ctx, site_id, page_ref).await?;
    let can_view =
        PermissionService::check_user_can_view_page(ctx, ctx.request().user_id, &page)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check page view permission",
                    ErrorType::Permission,
                )
            })?;
    if !can_view {
        bail!(Error::new(
            "user does not have permission to view this page",
            ErrorType::PermissionDenied,
        ));
    }
    Ok(page.page_id)
}

async fn require_page_edit(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_ref: Reference<'_>,
    action: &str,
) -> Result<i64> {
    let page = PageService::get(ctx, site_id, page_ref).await?;
    MutationAuthorization::require_permission(
        ctx,
        site_id,
        Some(Reference::Id(page.page_id)),
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::Edit,
        },
        action,
    )
    .await?;
    Ok(page.page_id)
}

pub async fn page_part_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PagePartListOutput> {
    let input: ListPagePartsInput<'static> = parse!(params, PagePart);
    let site_id = ctx
        .request()
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PagePart))?;
    let page_id = require_page_view(ctx, site_id, input.page.borrow()).await?;
    PagePartService::list(ctx, site_id, Reference::Id(page_id)).await
}

pub async fn page_part_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PagePartView> {
    let input: GetPagePartInput<'static> = parse!(params, PagePart);
    let site_id = ctx
        .request()
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PagePart))?;
    let page_id = require_page_view(ctx, site_id, input.page.borrow()).await?;
    PagePartService::get(ctx, site_id, Reference::Id(page_id), &input.selector).await
}

pub async fn page_part_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PagePartView> {
    let input: CreatePagePartInput<'static> = parse!(params, PagePart);
    let site_id = ctx
        .request()
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PagePart))?;
    let page_id =
        require_page_edit(ctx, site_id, input.page.borrow(), "create a page part")
            .await?;
    PagePartService::create(
        ctx,
        site_id,
        CreatePagePartInput {
            page: Reference::Id(page_id),
            part_slug: input.part_slug,
            title: input.title,
            wikitext: input.wikitext,
        },
    )
    .await
}

pub async fn page_part_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PagePartView> {
    let input: UpdatePagePartInput<'static> = parse!(params, PagePart);
    let site_id = ctx
        .request()
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PagePart))?;
    let page_id =
        require_page_edit(ctx, site_id, input.page.borrow(), "update a page part")
            .await?;
    PagePartService::update(
        ctx,
        site_id,
        UpdatePagePartInput {
            page: Reference::Id(page_id),
            page_part_id: input.page_part_id,
            part_slug: input.part_slug,
            title: input.title,
            wikitext: input.wikitext,
        },
    )
    .await
}

pub async fn page_part_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: DeletePagePartInput<'static> = parse!(params, PagePart);
    let site_id = ctx
        .request()
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PagePart))?;
    let page_id =
        require_page_edit(ctx, site_id, input.page.borrow(), "delete a page part")
            .await?;
    PagePartService::delete(ctx, site_id, Reference::Id(page_id), input.page_part_id)
        .await
}

pub async fn page_part_reorder(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PagePartListOutput> {
    let input: ReorderPagePartsInput<'static> = parse!(params, PagePart);
    let site_id = ctx
        .request()
        .site_id()
        .or_raise(|| Error::new("no site ID found", ErrorType::PagePart))?;
    let page_id =
        require_page_edit(ctx, site_id, input.page.borrow(), "reorder page parts")
            .await?;
    PagePartService::reorder(
        ctx,
        site_id,
        Reference::Id(page_id),
        &input.ordered_part_ids,
    )
    .await
}
