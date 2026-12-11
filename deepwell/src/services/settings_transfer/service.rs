/*
 * services/settings_transfer/service.rs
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

mod export;
mod import;
mod import_forum;
mod import_membership;
mod import_roles;
mod validation;

#[cfg(test)]
mod tests;

use super::structs::{
    CATEGORY_GENERAL, CATEGORY_PAGE_CATEGORIES, SiteSettingsImportOutput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::{ServiceContext, SiteService};
use crate::types::{Bytes, Reference};
use sea_orm::TransactionTrait;
use std::net::IpAddr;

#[derive(Debug)]
pub struct SettingsTransferService;

impl SettingsTransferService {
    pub async fn export(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        requested_categories: Option<Vec<String>>,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<(Bytes<'static>, Vec<String>)> {
        let make_error = || {
            Error::new(
                format!("failed to export site settings for site ID {site_id}"),
                ErrorType::Site,
            )
        };

        let categories =
            Self::resolve_categories(requested_categories).or_raise(make_error)?;
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let document = Self::build_document(ctx, &site, &categories)
            .await
            .or_raise(make_error)?;
        let toml = Self::serialize_document(&document).or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteSettingsExport {
                site_id,
                user_id: actor_user_id,
                categories: categories.clone(),
            },
        )
        .await
        .or_raise(make_error)?;

        Ok((Bytes::from(toml.into_bytes()), categories))
    }

    pub async fn import(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        document_bytes: Bytes<'static>,
        requested_categories: Option<Vec<String>>,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<SiteSettingsImportOutput> {
        let make_error = || {
            Error::new(
                format!("failed to import site settings for site ID {site_id}"),
                ErrorType::Site,
            )
        };

        let document_text =
            std::str::from_utf8(document_bytes.as_ref()).map_err(|_| {
                Error::new(
                    "settings transfer document must be valid UTF-8 TOML",
                    ErrorType::BadRequest,
                )
            })?;
        let document = Self::parse_document(document_text)?;

        let categories =
            Self::resolve_import_categories(requested_categories, &document)?;
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let snapshot_document = Self::build_document(ctx, &site, &categories)
            .await
            .or_raise(make_error)?;
        let snapshot =
            Self::serialize_document(&snapshot_document).or_raise(make_error)?;

        let nested = ctx.transaction().begin().await.or_raise(make_error)?;
        let nested_ctx = ctx.with_transaction(&nested);
        let apply_result = Self::apply_document(
            &nested_ctx,
            site_id,
            &document,
            &categories,
            actor_user_id,
            ip_address,
        )
        .await;

        match apply_result {
            Ok(()) => {
                let post_commit_actions = nested_ctx
                    .drain_post_commit_actions_vec()
                    .or_raise(make_error)?;
                nested.commit().await.or_raise(make_error)?;
                ctx.absorb_post_commit_actions(post_commit_actions)
                    .or_raise(make_error)?;
                if categories.iter().any(|c| c == CATEGORY_GENERAL) {
                    ctx.invalidate_site_read_cache(site_id);
                }
                if categories.iter().any(|c| c == CATEGORY_PAGE_CATEGORIES) {
                    ctx.invalidate_category_read_cache(site_id);
                }
                AuditService::log(
                    ctx,
                    ip_address,
                    AuditEvent::SiteSettingsImport {
                        site_id,
                        user_id: actor_user_id,
                        categories: categories.clone(),
                    },
                )
                .await
                .or_raise(make_error)?;
                Ok(SiteSettingsImportOutput {
                    snapshot: Bytes::from(snapshot.into_bytes()),
                    applied_categories: categories,
                    failed_category: None,
                    failed_field: None,
                    error: None,
                })
            }
            Err(failure) => {
                nested.rollback().await.or_raise(make_error)?;
                Ok(SiteSettingsImportOutput {
                    snapshot: Bytes::from(snapshot.into_bytes()),
                    applied_categories: Vec::new(),
                    failed_category: Some(failure.category),
                    failed_field: failure.field,
                    error: Some(failure.message),
                })
            }
        }
    }
}
