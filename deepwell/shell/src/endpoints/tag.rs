/*
 * endpoints/tag.rs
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
use crate::constants::ADMIN_USER_ID;
use crate::services::MutationAuthorization;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::tag::{
    AddTagRelation, CreateSiteTag, CreateSiteTagRule, DeleteSiteTag, DeleteSiteTagRule,
    RemoveTagRelation, SiteTagRuleDefinition, TagApplicationCheckInput,
    TagApplicationCheckResult, TagDefinition, TagMigrationExecuteInput,
    TagMigrationExecuteResult, TagMigrationPreview, TagMigrationPreviewInput,
    TagRelation, TagService, UpdateSiteTag, UpdateSiteTagRule,
};
use crate::types::{Action, Permission, Resource};
use serde::Deserialize;

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct GetSiteTagInput {
    site_id: i64,
    name: String,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct ListSiteTagsInput {
    site_id: i64,
}

async fn require_site_view_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
) -> Result<()> {
    let user_id = ctx.request().user_id;
    if user_id == Some(ADMIN_USER_ID) {
        return Ok(());
    }
    let permitted = PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id,
            site_id,
            page_reference: None,
        },
        Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::View,
        },
    )
    .await
    .or_raise(make_error)?;
    if !permitted {
        return Err(Error::new(
            "user does not have permission to view site tags",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    Ok(())
}

async fn require_site_tag_admin(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    action: &str,
) -> Result<i64> {
    MutationAuthorization::require_permission(
        ctx,
        site_id,
        None,
        Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::Edit,
        },
        action,
    )
    .await
}

pub async fn site_tag_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<TagDefinition>> {
    let input: GetSiteTagInput = parse!(params, Page);
    require_site_view_permission(ctx, input.site_id).await?;
    TagService::get(ctx, input.site_id, &input.name)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<TagDefinition>> {
    let input: ListSiteTagsInput = parse!(params, Page);
    require_site_view_permission(ctx, input.site_id).await?;
    TagService::list(ctx, input.site_id)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_list_applicable(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<TagDefinition>> {
    let input: ListSiteTagsInput = parse!(params, Page);
    require_site_view_permission(ctx, input.site_id).await?;
    TagService::list_applicable_for_user(ctx, input.site_id, ctx.request().user_id)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TagDefinition> {
    let input: CreateSiteTag = parse!(params, Page);
    let actor_user_id =
        require_site_tag_admin(ctx, input.site_id, "create site tag").await?;
    TagService::create(ctx, input, Some(actor_user_id))
        .await
        .or_raise(make_error)
}

pub async fn site_tag_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TagDefinition> {
    let input: UpdateSiteTag = parse!(params, Page);
    require_site_tag_admin(ctx, input.site_id, "update site tag").await?;
    TagService::update(ctx, input).await.or_raise(make_error)
}

pub async fn site_tag_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: DeleteSiteTag = parse!(params, Page);
    require_site_tag_admin(ctx, input.site_id, "delete site tag").await?;
    TagService::delete(ctx, input).await.or_raise(make_error)
}

pub async fn site_tag_relations(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<TagRelation>> {
    let input: ListSiteTagsInput = parse!(params, Page);
    require_site_view_permission(ctx, input.site_id).await?;
    TagService::list_relations(ctx, input.site_id)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_relation_add(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TagRelation> {
    let input: AddTagRelation = parse!(params, Page);
    require_site_tag_admin(ctx, input.site_id, "add site tag relation").await?;
    TagService::add_relation(ctx, input)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_relation_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: RemoveTagRelation = parse!(params, Page);
    require_site_tag_admin(ctx, input.site_id, "remove site tag relation").await?;
    TagService::remove_relation(ctx, input)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_check_application(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TagApplicationCheckResult> {
    let input: TagApplicationCheckInput = parse!(params, Page);
    require_site_view_permission(ctx, input.site_id).await?;
    TagService::check_tag_application(ctx, input)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_rule_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<SiteTagRuleDefinition>> {
    let input: ListSiteTagsInput = parse!(params, Page);
    require_site_view_permission(ctx, input.site_id).await?;
    TagService::list_rules(ctx, input.site_id)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_rule_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteTagRuleDefinition> {
    let input: CreateSiteTagRule = parse!(params, Page);
    require_site_tag_admin(ctx, input.site_id, "create site tag rule").await?;
    TagService::create_rule(ctx, input)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_rule_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteTagRuleDefinition> {
    let input: UpdateSiteTagRule = parse!(params, Page);
    require_site_tag_admin(ctx, input.site_id, "update site tag rule").await?;
    TagService::update_rule(ctx, input)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_rule_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: DeleteSiteTagRule = parse!(params, Page);
    require_site_tag_admin(ctx, input.site_id, "delete site tag rule").await?;
    TagService::delete_rule(ctx, input)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_migration_preview(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TagMigrationPreview> {
    let input: TagMigrationPreviewInput = parse!(params, Page);
    require_site_tag_admin(ctx, input.site_id, "preview site tag migration").await?;
    TagService::preview_migration(ctx, input)
        .await
        .or_raise(make_error)
}

pub async fn site_tag_migration_execute(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TagMigrationExecuteResult> {
    let input: TagMigrationExecuteInput = parse!(params, Page);
    let actor_user_id =
        require_site_tag_admin(ctx, input.site_id, "execute site tag migration").await?;
    TagService::execute_migration(ctx, input, actor_user_id)
        .await
        .or_raise(make_error)
}

fn make_error() -> Error {
    Error::new("failed to access site tags", ErrorType::Page)
}
