/*
 * endpoints/filter.rs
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
use crate::models::filter::Model as FilterModel;
use crate::services::MutationAuthorization;
use crate::services::audit::{AuditEvent, AuditService, FilterAuditRule};
use crate::services::filter::{
    CreateFilter, FilterClass, FilterService, FilterType, UpdateFilter,
};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::types::{Action, Permission, Reference, Resource};
use sea_orm::entity::prelude::TimeDateTimeWithTimeZone;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Deserialize, Debug)]
struct FilterCreateInput {
    site_id: Option<i64>,
    #[serde(flatten)]
    input: CreateFilter,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug)]
struct FilterUpdateInput {
    filter_id: i64,
    #[serde(flatten)]
    input: UpdateFilter,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug)]
struct FilterIdInput {
    filter_id: i64,
}

#[derive(Deserialize, Debug)]
struct FilterMutationIdInput {
    filter_id: i64,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug)]
struct FilterListInput {
    site_id: Option<i64>,
    filter_type: Option<FilterType>,
    deleted: Option<bool>,
    cursor: Option<i64>,
    limit: Option<u64>,
}

#[derive(Serialize, Debug, Clone)]
pub struct FilterOutput {
    pub filter_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub deleted_at: Option<TimeDateTimeWithTimeZone>,
    pub site_id: Option<i64>,
    pub affects_user: bool,
    pub affects_email: bool,
    pub affects_page: bool,
    pub affects_file: bool,
    pub affects_forum: bool,
    pub affects_message: bool,
    pub match_kind: crate::types::FilterMatchKind,
    pub severity: crate::types::FilterSeverity,
    pub public_reason: Option<String>,
    pub regex: String,
    pub description: String,
}

impl From<FilterModel> for FilterOutput {
    fn from(filter: FilterModel) -> Self {
        FilterOutput {
            filter_id: filter.filter_id,
            created_at: filter.created_at,
            updated_at: filter.updated_at,
            deleted_at: filter.deleted_at,
            site_id: filter.site_id,
            affects_user: filter.affects_user,
            affects_email: filter.affects_email,
            affects_page: filter.affects_page,
            affects_file: filter.affects_file,
            affects_forum: filter.affects_forum,
            affects_message: filter.affects_message,
            match_kind: filter.match_kind,
            severity: filter.severity,
            public_reason: filter.public_reason,
            regex: filter.regex,
            description: filter.description,
        }
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct FilterListOutput {
    pub filters: Vec<FilterOutput>,
    pub next_cursor: Option<i64>,
}

async fn require_filter_management_authority(
    ctx: &ServiceContext<'_>,
    site_id: Option<i64>,
    action: &str,
) -> Result<i64> {
    let actor_user_id = MutationAuthorization::require_authenticated(ctx, action)?;
    if actor_user_id == ADMIN_USER_ID {
        return Ok(actor_user_id);
    }

    let Some(site_id) = site_id else {
        return Err(Error::new(
            format!("{action} requires a platform staff user"),
            ErrorType::PermissionDenied,
        )
        .into());
    };

    let permitted = PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id: Some(actor_user_id),
            site_id,
            page_reference: None,
        },
        Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::Edit,
        },
    )
    .await
    .or_raise(|| {
        Error::new(
            format!("failed to check permission to {action}"),
            ErrorType::Permission,
        )
    })?;

    if !permitted {
        return Err(Error::new(
            format!("user does not have permission to {action}"),
            ErrorType::PermissionDenied,
        )
        .into());
    }

    Ok(actor_user_id)
}

async fn validate_scope(ctx: &ServiceContext<'_>, site_id: Option<i64>) -> Result<()> {
    if let Some(site_id) = site_id
        && (site_id <= 0 || !SiteService::exists(ctx, Reference::Id(site_id)).await?)
    {
        return Err(Error::new(
            "filter scope site does not exist",
            ErrorType::BadRequest,
        )
        .into());
    }
    Ok(())
}

async fn get_filter_after_authorization(
    ctx: &ServiceContext<'_>,
    filter_id: i64,
    action: &str,
) -> Result<(i64, FilterModel)> {
    MutationAuthorization::require_authenticated(ctx, action)?;
    let filter = FilterService::get_optional(ctx, filter_id).await?;
    let Some(filter) = filter else {
        return Err(Error::new(
            format!("filter ID {filter_id} does not exist"),
            ErrorType::FilterNotFound,
        )
        .into());
    };
    let actor_user_id =
        require_filter_management_authority(ctx, filter.site_id, action).await?;
    Ok((actor_user_id, filter))
}

pub async fn filter_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<FilterOutput> {
    let input: FilterCreateInput = parse!(params, Filter);
    MutationAuthorization::require_authenticated(ctx, "manage filters")?;
    validate_scope(ctx, input.site_id).await?;
    let actor_user_id =
        require_filter_management_authority(ctx, input.site_id, "manage filters").await?;
    let filter = FilterService::create(ctx, input.site_id, input.input).await?;
    AuditService::log(
        ctx,
        input.ip_address,
        AuditEvent::FilterCreate {
            user_id: actor_user_id,
            site_id: filter.site_id,
            filter_id: filter.filter_id,
            after: FilterAuditRule::from(&filter),
        },
    )
    .await?;
    Ok(filter.into())
}

#[derive(Deserialize, Debug, Clone)]
struct FilterImportBadwordsInput {
    site_id: Option<i64>,
    toml_content: String,
}

pub async fn filter_import_badwords(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::filter::BadwordsSyncSummary> {
    let input: FilterImportBadwordsInput = parse!(params, Filter);
    MutationAuthorization::require_platform_staff(ctx, "import badwords filter list")?;
    let entries = crate::services::filter::parse_badwords_toml(&input.toml_content)?;
    crate::services::filter::BadwordsService::sync_entries(ctx, input.site_id, entries)
        .await
}

pub async fn filter_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<FilterOutput> {
    let input: FilterUpdateInput = parse!(params, Filter);
    let (actor_user_id, before) =
        get_filter_after_authorization(ctx, input.filter_id, "manage filters").await?;
    let before = FilterAuditRule::from(&before);
    let filter = FilterService::update(ctx, input.filter_id, input.input).await?;
    AuditService::log(
        ctx,
        input.ip_address,
        AuditEvent::FilterUpdate {
            user_id: actor_user_id,
            site_id: filter.site_id,
            filter_id: filter.filter_id,
            before,
            after: FilterAuditRule::from(&filter),
        },
    )
    .await?;
    Ok(filter.into())
}

pub async fn filter_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<FilterOutput> {
    let input: FilterIdInput = parse!(params, Filter);
    let (_, filter) =
        get_filter_after_authorization(ctx, input.filter_id, "read filters").await?;
    Ok(filter.into())
}

pub async fn filter_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<FilterListOutput> {
    let input: FilterListInput = parse!(params, Filter);
    MutationAuthorization::require_authenticated(ctx, "read filters")?;
    validate_scope(ctx, input.site_id).await?;
    require_filter_management_authority(ctx, input.site_id, "read filters").await?;

    let limit = input.limit.unwrap_or(50);
    if limit == 0 || limit > 100 || input.cursor.is_some_and(|cursor| cursor <= 0) {
        return Err(
            Error::new("invalid filter list pagination", ErrorType::BadRequest).into(),
        );
    }
    let filter_class = match input.site_id {
        Some(site_id) => FilterClass::Site(site_id),
        None => FilterClass::Platform,
    };
    let (filters, next_cursor) = FilterService::list_page(
        ctx,
        filter_class,
        input.filter_type,
        input.deleted,
        input.cursor,
        limit,
    )
    .await?;
    Ok(FilterListOutput {
        filters: filters.into_iter().map(FilterOutput::from).collect(),
        next_cursor,
    })
}

pub async fn filter_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<FilterOutput> {
    let input: FilterMutationIdInput = parse!(params, Filter);
    let (actor_user_id, before) =
        get_filter_after_authorization(ctx, input.filter_id, "manage filters").await?;
    let before = FilterAuditRule::from(&before);
    let filter = FilterService::delete(ctx, input.filter_id).await?;
    AuditService::log(
        ctx,
        input.ip_address,
        AuditEvent::FilterDelete {
            user_id: actor_user_id,
            site_id: filter.site_id,
            filter_id: filter.filter_id,
            before,
            after: FilterAuditRule::from(&filter),
        },
    )
    .await?;
    Ok(filter.into())
}

pub async fn filter_restore(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<FilterOutput> {
    let input: FilterMutationIdInput = parse!(params, Filter);
    let (actor_user_id, before) =
        get_filter_after_authorization(ctx, input.filter_id, "manage filters").await?;
    let before = FilterAuditRule::from(&before);
    let filter = FilterService::restore(ctx, input.filter_id).await?;
    AuditService::log(
        ctx,
        input.ip_address,
        AuditEvent::FilterRestore {
            user_id: actor_user_id,
            site_id: filter.site_id,
            filter_id: filter.filter_id,
            before,
            after: FilterAuditRule::from(&filter),
        },
    )
    .await?;
    Ok(filter.into())
}
