use super::prelude::*;
use crate::services::moderation_review::{
    GetModerationReviewItem, ListModerationReviewItems, ModerationReviewItemDetailView,
    ModerationReviewItemListView, ModerationReviewItemView, ModerationReviewService,
    ResolveModerationReviewItem,
};

pub async fn moderation_review_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ModerationReviewItemListView> {
    let input: ListModerationReviewItems = parse!(params, ModerationReview);
    ModerationReviewService::list(ctx, input).await
}

pub async fn moderation_review_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ModerationReviewItemDetailView> {
    let input: GetModerationReviewItem = parse!(params, ModerationReview);
    ModerationReviewService::get(ctx, input).await
}

pub async fn moderation_review_resolve(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ModerationReviewItemView> {
    let input: ResolveModerationReviewItem = parse!(params, ModerationReview);
    ModerationReviewService::resolve(ctx, input).await
}
