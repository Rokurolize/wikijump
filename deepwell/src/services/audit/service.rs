/*
 * services/audit/service.rs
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

use super::structs::{
    AuditEvent, PageEditDenialCause, PageEditDeniedMetadata, RawAuditEvent,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::audit_log::{self, Entity as AuditLog};
use crate::services::ServiceContext;
use crate::utils::now;
use sea_orm::prelude::IpNetwork;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set, Statement, TransactionTrait, Value,
};
use std::net::IpAddr;
use time::Duration;

const PAGE_EDIT_DENIAL_WINDOW: Duration = Duration::minutes(15);

#[derive(Debug)]
pub struct AuditService;

impl AuditService {
    async fn insert(
        connection: &impl ConnectionTrait,
        ip_address: IpAddr,
        event: AuditEvent<'_>,
    ) -> Result<i64> {
        let make_error = || Error::new("failed to write audit log", ErrorType::AuditLog);

        let RawAuditEvent {
            event_type,
            ip_address,
            user_id,
            site_id,
            page_id,
            extra_id_1,
            extra_id_2,
            extra_string_1,
            extra_string_2,
            extra_number,
        } = event.extract(ip_address).or_raise(make_error)?;

        let model = audit_log::ActiveModel {
            event_type: Set(str!(event_type)),
            ip_address: Set(IpNetwork::from(ip_address)),
            user_id: Set(user_id),
            site_id: Set(site_id),
            page_id: Set(page_id),
            extra_id_1: Set(extra_id_1),
            extra_id_2: Set(extra_id_2),
            extra_string_1: Set(extra_string_1.map(|s| str!(s))),
            extra_string_2: Set(extra_string_2.map(|s| str!(s))),
            extra_number: Set(extra_number),
            ..Default::default()
        };

        let event_id = AuditLog::insert(model)
            .exec(connection)
            .await
            .or_raise(make_error)?
            .last_insert_id;

        info!("Adding audit log event '{event_type}' (ID {event_id})");
        Ok(event_id)
    }

    pub async fn log(
        ctx: &ServiceContext<'_>,
        ip_address: IpAddr,
        event: AuditEvent<'_>,
    ) -> Result<i64> {
        Self::insert(ctx.transaction(), ip_address, event).await
    }

    pub async fn log_durable_rejection(
        ctx: &ServiceContext<'_>,
        ip_address: IpAddr,
        event: AuditEvent<'_>,
    ) -> Result<i64> {
        let state = ctx.state();
        Self::insert(&state.database, ip_address, event).await
    }

    pub async fn log_durable_page_edit_denial(
        ctx: &ServiceContext<'_>,
        ip_address: IpAddr,
        user_id: Option<i64>,
        site_id: i64,
        page_id: i64,
        action: &'static str,
        cause: PageEditDenialCause,
    ) -> Result<i64> {
        let make_error = || {
            Error::new(
                "failed to write durable page edit denial audit",
                ErrorType::AuditLog,
            )
        };
        let state = ctx.state();
        let txn = state.database.begin().await.or_raise(make_error)?;
        let occurred_at = now();
        let actor_key = match user_id {
            Some(user_id) => format!("user:{user_id}"),
            None => format!("ip:{ip_address}"),
        };
        let lock_key = format!(
            "wikijump-page-edit-denied:{site_id}:{page_id}:{action}:{}:{actor_key}",
            cause.value(),
        );
        txn.execute_raw(Statement::from_sql_and_values(
            txn.get_database_backend(),
            "SELECT pg_advisory_xact_lock(hashtextextended($1::TEXT, 0))",
            [Value::from(lock_key)],
        ))
        .await
        .or_raise(make_error)?;

        let window_start = occurred_at - PAGE_EDIT_DENIAL_WINDOW;
        let query_start = window_start - Duration::minutes(1);
        let mut select = AuditLog::find()
            .filter(audit_log::Column::EventType.eq("page.edit_denied"))
            .filter(audit_log::Column::SiteId.eq(site_id))
            .filter(audit_log::Column::PageId.eq(page_id))
            .filter(audit_log::Column::CreatedAt.gte(query_start));
        select = match user_id {
            Some(user_id) => select.filter(audit_log::Column::UserId.eq(user_id)),
            None => select
                .filter(audit_log::Column::UserId.is_null())
                .filter(audit_log::Column::IpAddress.eq(IpNetwork::from(ip_address))),
        };
        let candidates = select
            .order_by_desc(audit_log::Column::EventId)
            .limit(100)
            .all(&txn)
            .await
            .or_raise(make_error)?;
        let existing = candidates.into_iter().find(|model| {
            model
                .extra_string_1
                .as_deref()
                .and_then(|metadata| {
                    serde_json::from_str::<PageEditDeniedMetadata>(metadata).ok()
                })
                .is_some_and(|metadata| {
                    metadata.action == action
                        && metadata.cause == cause
                        && metadata.first_occurred_at >= window_start
                })
        });

        let event_id = match existing {
            Some(existing) => {
                let event_id = existing.event_id;
                let mut metadata: PageEditDeniedMetadata = serde_json::from_str(
                    existing
                        .extra_string_1
                        .as_deref()
                        .expect("coalesced edit denial should have metadata"),
                )
                .or_raise(make_error)?;
                metadata.last_occurred_at = occurred_at;
                let metadata_json =
                    serde_json::to_string(&metadata).or_raise(make_error)?;
                let occurrence_count = existing.extra_number.unwrap_or(1) + 1;
                audit_log::ActiveModel {
                    event_id: Set(event_id),
                    extra_string_1: Set(Some(metadata_json)),
                    extra_number: Set(Some(occurrence_count)),
                    ..Default::default()
                }
                .update(&txn)
                .await
                .or_raise(make_error)?;
                event_id
            }
            None => {
                let metadata = PageEditDeniedMetadata {
                    action: action.to_owned(),
                    cause,
                    first_occurred_at: occurred_at,
                    last_occurred_at: occurred_at,
                };
                Self::insert(
                    &txn,
                    ip_address,
                    AuditEvent::PageEditDenied {
                        user_id,
                        site_id,
                        page_id,
                        occurrence_count: 1,
                        metadata,
                    },
                )
                .await?
            }
        };

        txn.commit().await.or_raise(make_error)?;

        let page_slug = crate::models::page::Entity::find_by_id(page_id)
            .one(&state.database)
            .await
            .ok()
            .flatten()
            .map(|p| p.slug)
            .unwrap_or_else(|| format!("page-{page_id}"));
        let reason_str = match cause {
            PageEditDenialCause::PageLock => "page_locked",
            PageEditDenialCause::Permission => "permission_denied",
            _ => "other",
        };
        let source_ip_hash = crate::hash::text_hash_to_hex(
            crate::hash::k12_hash(ip_address.to_string().as_bytes()).as_slice(),
        )
        .to_string();
        let _ = crate::models::page_edit_denied_attempt::ActiveModel {
            site_id: Set(site_id),
            page_id: Set(Some(page_id)),
            slug: Set(page_slug),
            user_id: Set(user_id),
            reason: Set(reason_str.to_owned()),
            source_ip_hash: Set(Some(source_ip_hash)),
            attempted_at: Set(occurred_at),
            ..Default::default()
        }
        .insert(&state.database)
        .await;

        Ok(event_id)
    }
}

#[cfg(test)]
mod tests;
