/*
 * endpoints/user_contact.rs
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
use crate::services::relation::{
    UserContactListView, UserContactRequestView, UserContactView, UserFollowListView,
    UserFollowView,
};

#[derive(Deserialize, Debug, Copy, Clone)]
#[serde(deny_unknown_fields)]
struct ContactTargetInput {
    user_id: i64,
}

#[derive(Deserialize, Debug, Copy, Clone)]
#[serde(deny_unknown_fields)]
struct ContactRelationInput {
    relation_id: i64,
}

pub async fn contact_request_send(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserContactRequestView> {
    let input: ContactTargetInput = parse!(params, Relation);
    RelationService::send_user_contact_request(ctx, input.user_id).await
}

pub async fn contact_request_accept(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserContactView> {
    let input: ContactRelationInput = parse!(params, Relation);
    RelationService::accept_user_contact_request(ctx, input.relation_id).await
}

pub async fn contact_request_decline(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: ContactRelationInput = parse!(params, Relation);
    RelationService::decline_user_contact_request(ctx, input.relation_id).await
}

pub async fn contact_request_cancel(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: ContactRelationInput = parse!(params, Relation);
    RelationService::cancel_user_contact_request(ctx, input.relation_id).await
}

pub async fn contact_list(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<UserContactListView> {
    RelationService::list_user_contacts(ctx).await
}

pub async fn contact_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: ContactRelationInput = parse!(params, Relation);
    RelationService::remove_user_contact(ctx, input.relation_id).await
}

pub async fn user_follow_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserFollowView> {
    let input: ContactTargetInput = parse!(params, Relation);
    RelationService::follow_user(ctx, input.user_id).await
}

pub async fn user_follow_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: ContactTargetInput = parse!(params, Relation);
    RelationService::unfollow_user(ctx, input.user_id).await
}

pub async fn user_follow_list(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<UserFollowListView> {
    RelationService::list_user_follows(ctx).await
}
