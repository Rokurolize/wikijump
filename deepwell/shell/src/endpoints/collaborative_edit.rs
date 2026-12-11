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
use crate::types::{Action, Permission, Reference, Resource};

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

async fn require_collab_edit_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: Option<i64>,
    action: &str,
) -> Result<i64> {
    ensure_request_site_matches(ctx.request().site_id, site_id, action)?;
    MutationAuthorization::require_permission(
        ctx,
        site_id,
        page_id.map(Reference::Id),
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::Edit,
        },
        action,
    )
    .await
}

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
    let input: CollabJoinRpcInput = parse!(params);
    let actor = require_collab_edit_permission(
        ctx,
        input.site_id,
        input.page_id,
        "join a collaborative editing session",
    )
    .await?;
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
    let input: CollabSubmitRpcInput = parse!(params);
    MutationAuthorization::require_authenticated(
        ctx,
        "submit a collaborative edit operation",
    )?;
    let snapshot = CollaborativeEditService::get_snapshot(&input.session_id)?;
    let actor = require_collab_edit_permission(
        ctx,
        snapshot.site_id,
        snapshot.page_id,
        "submit a collaborative edit operation",
    )
    .await?;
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
    let input: CollabCursorRpcInput = parse!(params);
    MutationAuthorization::require_authenticated(
        ctx,
        "update collaborative edit cursor",
    )?;
    let snapshot = CollaborativeEditService::get_snapshot(&input.session_id)?;
    let actor = require_collab_edit_permission(
        ctx,
        snapshot.site_id,
        snapshot.page_id,
        "update collaborative edit cursor",
    )
    .await?;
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
    let input: CollabSessionIdInput = parse!(params);
    let actor = MutationAuthorization::require_authenticated(
        ctx,
        "leave a collaborative editing session",
    )?;
    let snapshot = CollaborativeEditService::get_snapshot(&input.session_id)?;
    ensure_request_site_matches(
        ctx.request().site_id,
        snapshot.site_id,
        "leave a collaborative editing session",
    )?;
    CollaborativeEditService::leave_session(&input.session_id, actor)
}

pub async fn collab_edit_snapshot(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CollabSessionSnapshot> {
    let input: CollabSessionIdInput = parse!(params);
    MutationAuthorization::require_authenticated(
        ctx,
        "read a collaborative editing snapshot",
    )?;
    let snapshot = CollaborativeEditService::get_snapshot(&input.session_id)?;
    require_collab_edit_permission(
        ctx,
        snapshot.site_id,
        snapshot.page_id,
        "read a collaborative editing snapshot",
    )
    .await?;
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_site_guard_rejects_cross_site_collaborative_edit_requests() {
        assert!(
            ensure_request_site_matches(None, 3, "join a collaborative editing session")
                .is_ok()
        );
        assert!(
            ensure_request_site_matches(
                Some(3),
                3,
                "join a collaborative editing session"
            )
            .is_ok()
        );
        let err = ensure_request_site_matches(
            Some(4),
            3,
            "read a collaborative editing snapshot",
        )
        .expect_err("mismatched request site_id must fail");
        assert_eq!(err.error_type, ErrorType::BadRequest);
    }
}
