use super::prelude::*;
use crate::models::page_translation_link::{self, Entity as PageTranslationLink};
use crate::services::MutationAuthorization;
use crate::types::{Action, Permission, Reference, Resource};
use deepwell_core::services::translation::{
    LinkTranslationInput, ListOutdatedTranslationsInput, ListTranslationsForSourceInput,
    MarkTranslationSyncedInput, OutdatedTranslationSummary, TranslationLinkSummary,
    TranslationService, UnlinkTranslationInput,
};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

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

async fn require_translation_page_edit_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
    action: &str,
) -> Result<i64> {
    ensure_request_site_matches(ctx.request().site_id, site_id, action)?;
    MutationAuthorization::require_permission(
        ctx,
        site_id,
        Some(Reference::Id(page_id)),
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::Edit,
        },
        action,
    )
    .await
}

pub async fn translation_link(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TranslationLinkSummary> {
    let input: LinkTranslationInput = parse!(params);
    require_translation_page_edit_permission(
        ctx,
        input.target_site_id,
        input.target_page_id,
        "link a page translation",
    )
    .await?;
    let _source_page = PageService::get(
        ctx,
        input.source_site_id,
        Reference::Id(input.source_page_id),
    )
    .await?;
    let _target_page = PageService::get(
        ctx,
        input.target_site_id,
        Reference::Id(input.target_page_id),
    )
    .await?;
    TranslationService::link_translation(ctx, input).await
}

pub async fn translation_unlink(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: UnlinkTranslationInput = parse!(params);
    MutationAuthorization::require_authenticated(ctx, "unlink a page translation")?;
    let Some(existing) = PageTranslationLink::find()
        .filter(page_translation_link::Column::SourcePageId.eq(input.source_page_id))
        .filter(page_translation_link::Column::TargetPageId.eq(input.target_page_id))
        .one(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to load translation link", ErrorType::DatabaseQuery)
        })?
    else {
        return Ok(false);
    };
    require_translation_page_edit_permission(
        ctx,
        existing.target_site_id,
        existing.target_page_id,
        "unlink a page translation",
    )
    .await?;
    TranslationService::unlink_translation(ctx, input).await
}

pub async fn translation_list_for_source(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<TranslationLinkSummary>> {
    let input: ListTranslationsForSourceInput = parse!(params);
    TranslationService::list_translations_for_source(ctx, input).await
}

pub async fn translation_list_outdated(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<OutdatedTranslationSummary>> {
    let input: ListOutdatedTranslationsInput = parse!(params);
    ensure_request_site_matches(
        ctx.request().site_id,
        input.target_site_id,
        "list outdated translations",
    )?;
    TranslationService::list_outdated_translations(ctx, input).await
}

pub async fn translation_mark_synced(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TranslationLinkSummary> {
    let input: MarkTranslationSyncedInput = parse!(params);
    MutationAuthorization::require_authenticated(
        ctx,
        "mark a page translation as synced",
    )?;
    let existing = PageTranslationLink::find_by_id(input.translation_link_id)
        .one(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to load translation link", ErrorType::DatabaseQuery)
        })?
        .ok_or_else(|| {
            Error::new("translation link not found", ErrorType::PageNotFound)
        })?;
    require_translation_page_edit_permission(
        ctx,
        existing.target_site_id,
        existing.target_page_id,
        "mark a page translation as synced",
    )
    .await?;
    TranslationService::mark_translation_synced(ctx, input).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_site_guard_rejects_cross_site_translation_mutations() {
        assert!(ensure_request_site_matches(None, 10, "link a page translation").is_ok());
        assert!(
            ensure_request_site_matches(Some(10), 10, "link a page translation").is_ok()
        );
        let err = ensure_request_site_matches(Some(11), 10, "link a page translation")
            .expect_err("mismatched request site_id must fail");
        assert_eq!(err.error_type, ErrorType::BadRequest);
    }
}
