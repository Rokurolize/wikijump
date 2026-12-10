/*
 * endpoints/collaborative_edit.rs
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
use crate::services::MutationAuthorization;
use crate::services::collaborative_edit::{
    CollabJoinInput, CollabOperationInput, CollabOperationOutput, CollabSessionSnapshot,
    CollaborativeEditService, TextOperation,
};

#[derive(Deserialize, Debug, Clone)]
struct CollabJoinRpcInput {
    site_id: i64,
    page_id: Option<i64>,
    slug: String,
    initial_document: String,
    display_name: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
struct CollabSubmitRpcInput {
    session_id: String,
    base_revision: u64,
    operation: TextOperation,
}

#[derive(Deserialize, Debug, Clone)]
struct CollabCursorRpcInput {
    session_id: String,
    cursor_anchor: usize,
    cursor_head: usize,
}

#[derive(Deserialize, Debug, Clone)]
struct CollabSessionIdInput {
    session_id: String,
}

pub async fn collab_edit_join(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollabSessionSnapshot> {
    let actor = MutationAuthorization::require_authenticated_actor(
        ctx,
        "join a collaborative editing session",
    )?;
    let input: CollabJoinRpcInput = parse!(params);
    CollaborativeEditService::join_or_open(CollabJoinInput {
        site_id: input.site_id,
        page_id: input.page_id,
        slug: input.slug,
        initial_document: input.initial_document,
        user_id: actor,
        display_name: input
            .display_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("user-{actor}")),
    })
}

pub async fn collab_edit_submit_op(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollabOperationOutput> {
    let actor = MutationAuthorization::require_authenticated_actor(
        ctx,
        "submit a collaborative edit operation",
    )?;
    let input: CollabSubmitRpcInput = parse!(params);
    CollaborativeEditService::submit_operation(CollabOperationInput {
        session_id: input.session_id,
        user_id: actor,
        base_revision: input.base_revision,
        operation: input.operation,
    })
}

pub async fn collab_edit_update_cursor(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollabSessionSnapshot> {
    let actor = MutationAuthorization::require_authenticated_actor(
        ctx,
        "update collaborative edit cursor",
    )?;
    let input: CollabCursorRpcInput = parse!(params);
    CollaborativeEditService::update_cursor(
        &input.session_id,
        actor,
        input.cursor_anchor,
        input.cursor_head,
    )
}

pub async fn collab_edit_leave(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<CollabSessionSnapshot>> {
    let actor = MutationAuthorization::require_authenticated_actor(
        ctx,
        "leave a collaborative editing session",
    )?;
    let input: CollabSessionIdInput = parse!(params);
    CollaborativeEditService::leave_session(&input.session_id, actor)
}

pub async fn collab_edit_snapshot(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollabSessionSnapshot> {
    let input: CollabSessionIdInput = parse!(params);
    CollaborativeEditService::get_snapshot(&input.session_id)
}
