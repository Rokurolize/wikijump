/*
 * endpoints/recommendation.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use super::prelude::*;
use crate::services::recommendation::{
    RecommendationService, RecommendedPage, SimilarPagesInput, UserRecommendationsInput,
};

pub async fn page_recommendations_similar(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<RecommendedPage>> {
    let input: SimilarPagesInput = parse!(params, Page);
    RecommendationService::similar_pages(ctx, input).await
}

pub async fn page_recommendations_for_user(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<RecommendedPage>> {
    let input: UserRecommendationsInput = parse!(params, Page);
    let actor = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            "personalized recommendations require authentication",
            ErrorType::NotAuthenticated,
        )
    })?;
    if actor != input.user_id && actor != crate::constants::ADMIN_USER_ID {
        bail!(Error::new(
            "cannot request personalized recommendations for another user",
            ErrorType::PermissionDenied,
        ));
    }
    RecommendationService::recommend_for_user(ctx, input).await
}
