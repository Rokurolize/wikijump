/*
 * services/filter/matcher.rs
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

use crate::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService, ObjectScope};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::types::{Action, Permission, Resource};
use regex::RegexSet;
use std::collections::BTreeSet;
use std::fmt;
use std::net::IpAddr;

#[derive(Serialize, Deserialize, Clone, Hash, PartialEq, Eq)]
pub struct FilterSummary {
    pub filter_id: i64,
    pub site_id: Option<i64>,
    pub regex: String,
    pub description: String,
}

impl fmt::Debug for FilterSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilterSummary")
            .field("filter_id", &self.filter_id)
            .field("site_id", &self.site_id)
            .field("regex", &"<redacted>")
            .field("description", &"<redacted>")
            .finish()
    }
}

#[derive(Debug)]
pub struct FilterMatcher {
    regex_set: RegexSet,
    filter_data: Vec<FilterSummary>,
}

impl FilterMatcher {
    #[inline]
    pub fn new(regex_set: RegexSet, filter_data: Vec<FilterSummary>) -> Self {
        FilterMatcher {
            regex_set,
            filter_data,
        }
    }

    pub async fn verify(
        &self,
        ctx: &ServiceContext<'_>,
        field: &'static str,
        value: &str,
        object: ObjectScope,
        ip_address: IpAddr,
    ) -> Result<()> {
        let failed = self.matched_filters(value);
        if failed.is_empty() {
            info!("String passed all filters, is clear");
            return Ok(());
        }

        let mut failed_owned = Vec::new();
        for info in failed {
            error!("String failed filter: {info:?}");

            if let Err(audit_error) = AuditService::log_durable_rejection(
                ctx,
                ip_address,
                AuditEvent::FilterViolation {
                    object,
                    info,
                    field,
                    value,
                },
            )
            .await
            {
                error!(
                    "failed to durably record rejected filter violation: {}",
                    audit_error,
                );
            }

            failed_owned.push(info.clone());
        }

        bail!(Error::new(
            format!("filter failure for field '{field}'"),
            ErrorType::FilterViolation {
                field: str!(field),
                value: str!(value),
                failed: failed_owned,
            },
        ));
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn verify_or_override(
        &self,
        ctx: &ServiceContext<'_>,
        field: &'static str,
        value: &str,
        object: ObjectScope,
        site_id: Option<i64>,
        ip_address: IpAddr,
        override_requested: bool,
    ) -> Result<()> {
        if !override_requested {
            return self.verify(ctx, field, value, object, ip_address).await;
        }

        let failed: Vec<FilterSummary> =
            self.matched_filters(value).into_iter().cloned().collect();
        if failed.is_empty() {
            return Ok(());
        }

        let actor_user_id = ctx.request().user_id.unwrap_or(SYSTEM_USER_ID);
        if actor_user_id != ADMIN_USER_ID && actor_user_id != SYSTEM_USER_ID {
            if failed.iter().any(|filter| filter.site_id.is_none()) {
                return Err(Error::new(
                    "user does not have permission to bypass platform filters",
                    ErrorType::PermissionDenied,
                )
                .into());
            }

            let site_ids: BTreeSet<i64> =
                failed.iter().filter_map(|filter| filter.site_id).collect();
            for failed_site_id in site_ids {
                let can_bypass = PermissionService::check_user_can(
                    ctx,
                    &CheckPermissionContext {
                        user_id: Some(actor_user_id),
                        site_id: failed_site_id,
                        page_reference: None,
                    },
                    Permission {
                        resource_type: Resource::Filter,
                        resource_category: None,
                        action: Action::Bypass,
                    },
                )
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to check filter bypass permission",
                        ErrorType::Permission,
                    )
                })?;
                if !can_bypass {
                    return Err(Error::new(
                        "user does not have permission to bypass site filters",
                        ErrorType::PermissionDenied,
                    )
                    .into());
                }
            }
        }

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::FilterOverride {
                user_id: actor_user_id,
                site_id,
                object,
                filters: failed,
                field,
                value,
            },
        )
        .await
        .or_raise(|| Error::new("failed to audit filter override", ErrorType::Filter))?;

        Ok(())
    }

    fn matched_filters<'a>(&'a self, value: &str) -> Vec<&'a FilterSummary> {
        self.regex_set
            .matches(value)
            .into_iter()
            .map(|index| &self.filter_data[index])
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_summary_debug_redacts_private_filter_details() {
        let summary = FilterSummary {
            filter_id: 7,
            site_id: Some(12),
            regex: str!("SECRET_ADMIN_REGEX"),
            description: str!("PRIVATE admin-only filter description"),
        };

        let debug = format!("{summary:?}");

        assert!(debug.contains("filter_id: 7"));
        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("SECRET_ADMIN_REGEX"));
        assert!(!debug.contains("PRIVATE admin-only filter description"));
    }
}
