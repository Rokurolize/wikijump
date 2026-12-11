use super::prelude::*;
use deepwell_core::services::translation::{
    LinkTranslationInput, ListOutdatedTranslationsInput, ListTranslationsForSourceInput,
    MarkTranslationSyncedInput, OutdatedTranslationSummary, TranslationLinkSummary,
    TranslationService, UnlinkTranslationInput,
};

pub async fn translation_link(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TranslationLinkSummary> {
    let input: LinkTranslationInput = parse!(params);
    TranslationService::link_translation(ctx, input).await
}

pub async fn translation_unlink(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: UnlinkTranslationInput = parse!(params);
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
    TranslationService::list_outdated_translations(ctx, input).await
}

pub async fn translation_mark_synced(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TranslationLinkSummary> {
    let input: MarkTranslationSyncedInput = parse!(params);
    TranslationService::mark_translation_synced(ctx, input).await
}
