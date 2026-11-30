/*
 * endpoints/content_warning.rs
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
use crate::services::content_warning::UserContentWarningTagPreference;
use crate::services::{ContentWarningPreferenceService, MutationAuthorization};
use crate::types::UserContentWarningMode;

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct UserContentWarningTagWrite {
    tag: String,
    mode: UserContentWarningMode,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct UserContentWarningTagDelete {
    tag: String,
}

fn require_self_session(ctx: &ServiceContext<'_>) -> Result<i64> {
    MutationAuthorization::require_authenticated(ctx, "content-warning preferences")
}

pub async fn user_content_warning_tags_get(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<Vec<UserContentWarningTagPreference>> {
    let user_id = require_self_session(ctx)?;
    ContentWarningPreferenceService::list(ctx, user_id).await
}

pub async fn user_content_warning_tag_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserContentWarningTagPreference> {
    let UserContentWarningTagWrite { tag, mode } = parse!(params, User);
    let user_id = require_self_session(ctx)?;
    ContentWarningPreferenceService::set(ctx, user_id, &tag, mode).await
}

pub async fn user_content_warning_tag_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let UserContentWarningTagDelete { tag } = parse!(params, User);
    let user_id = require_self_session(ctx)?;
    ContentWarningPreferenceService::remove(ctx, user_id, &tag).await
}
