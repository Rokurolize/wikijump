/*
 * endpoints/audit.rs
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
use crate::services::audit::{
    self, AuditEventView, AuditLogListView, AuditLogQuery, AuditMonitorView,
    AuditQueryScope,
};
use crate::types::Maybe;
use std::net::IpAddr;

#[derive(Deserialize, Debug)]
struct AuditLogListInput {
    query: AuditLogQuery,
}

#[derive(Deserialize, Debug)]
struct AuditLogGetInput {
    event_id: i64,
}

#[derive(Deserialize, Debug)]
struct AuditMonitorCreateInput {
    name: String,
    query: AuditLogQuery,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug)]
struct AuditMonitorListInput {
    #[serde(flatten)]
    scope: AuditQueryScope,
}

#[derive(Deserialize, Debug)]
struct AuditMonitorUpdateInput {
    monitor_id: i64,
    #[serde(default)]
    name: Maybe<String>,
    #[serde(default)]
    query: Maybe<AuditLogQuery>,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug)]
struct AuditMonitorDeleteInput {
    monitor_id: i64,
    ip_address: IpAddr,
}

pub async fn audit_log_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<AuditLogListView> {
    let input: AuditLogListInput = parse!(params, BadRequest);
    audit::list_audit_events(ctx, input.query).await
}

pub async fn audit_log_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<AuditEventView> {
    let input: AuditLogGetInput = parse!(params, BadRequest);
    audit::get_audit_event(ctx, input.event_id).await
}

pub async fn audit_monitor_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<AuditMonitorView> {
    let input: AuditMonitorCreateInput = parse!(params, BadRequest);
    audit::create_audit_monitor(ctx, input.name, input.query, input.ip_address).await
}

pub async fn audit_monitor_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<AuditMonitorView>> {
    let input: AuditMonitorListInput = parse!(params, BadRequest);
    audit::list_audit_monitors(ctx, input.scope).await
}

pub async fn audit_monitor_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<AuditMonitorView> {
    let input: AuditMonitorUpdateInput = parse!(params, BadRequest);
    audit::update_audit_monitor(
        ctx,
        input.monitor_id,
        input.name,
        input.query,
        input.ip_address,
    )
    .await
}

pub async fn audit_monitor_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<AuditMonitorView> {
    let input: AuditMonitorDeleteInput = parse!(params, BadRequest);
    audit::delete_audit_monitor(ctx, input.monitor_id, input.ip_address).await
}

#[derive(Deserialize, Debug, Clone)]
struct SiteSharedIpAlertsInput {
    site_id: i64,
    limit: Option<u64>,
}

pub async fn site_shared_ip_alerts(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<crate::services::SiteSharedIpAlertView>> {
    let input: SiteSharedIpAlertsInput = parse!(params, BadRequest);
    crate::services::MutationAuthorization::require_permission(
        ctx,
        input.site_id,
        None,
        crate::types::Permission {
            resource_type: crate::types::Resource::Site,
            resource_category: None,
            action: crate::types::Action::Edit,
        },
        "view site shared-IP registration alerts",
    )
    .await?;
    crate::services::SharedIpRegistrationService::list_for_site(
        ctx,
        input.site_id,
        input.limit,
    )
    .await
}

#[derive(Deserialize, Debug)]
struct AuditMonitorRunInput {
    monitor_id: i64,
    #[serde(default)]
    cursor: Option<i64>,
    #[serde(default)]
    limit: Option<u64>,
}

pub async fn audit_monitor_run(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<AuditLogListView> {
    let input: AuditMonitorRunInput = parse!(params, BadRequest);
    audit::run_audit_monitor(ctx, input.monitor_id, input.cursor, input.limit).await
}
