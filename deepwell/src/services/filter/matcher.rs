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
use crate::types::{Action, FilterSeverity, Permission, Resource};
use regex::RegexSet;
use std::collections::BTreeSet;
use std::fmt;
use std::net::IpAddr;
use unicode_normalization::UnicodeNormalization;

#[derive(Serialize, Deserialize, Clone, Hash, PartialEq, Eq)]
pub struct FilterSummary {
    pub filter_id: i64,
    pub site_id: Option<i64>,
    pub match_kind: crate::types::FilterMatchKind,
    pub severity: FilterSeverity,
    pub public_reason: Option<String>,
    pub regex: String,
    pub description: String,
}

impl fmt::Debug for FilterSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilterSummary")
            .field("filter_id", &self.filter_id)
            .field("site_id", &self.site_id)
            .field("match_kind", &self.match_kind)
            .field("severity", &self.severity)
            .field("public_reason", &self.public_reason)
            .field("regex", &"<redacted>")
            .field("description", &"<redacted>")
            .finish()
    }
}

#[derive(Clone)]
pub struct FilterFlag {
    pub info: FilterSummary,
    pub field: String,
    pub value: String,
}

impl fmt::Debug for FilterFlag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilterFlag")
            .field("info", &self.info)
            .field("field", &self.field)
            .field("value", &"<redacted>")
            .finish()
    }
}

pub(crate) fn normalize_substring_text(value: &str) -> String {
    value.nfkc().collect::<String>().to_lowercase()
}

#[derive(Debug)]
pub struct FilterMatcher {
    regex_set: RegexSet,
    regex_filters: Vec<FilterSummary>,
    literal_filters: Vec<FilterSummary>,
}

impl FilterMatcher {
    #[inline]
    pub fn new(
        regex_set: RegexSet,
        regex_filters: Vec<FilterSummary>,
        literal_filters: Vec<FilterSummary>,
    ) -> Self {
        FilterMatcher {
            regex_set,
            regex_filters,
            literal_filters,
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
        self.verify_or_override(ctx, field, value, object, None, ip_address, false)
            .await
            .map(|_| ())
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
    ) -> Result<Vec<FilterFlag>> {
        let failed: Vec<FilterSummary> =
            self.matched_filters(value).into_iter().cloned().collect();
        if failed.is_empty() {
            info!("String passed all filters, is clear");
            return Ok(Vec::new());
        }

        if override_requested {
            self.check_override_authority(ctx, &failed).await?;
            let actor_user_id = ctx.request().user_id.unwrap_or(SYSTEM_USER_ID);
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
            .or_raise(|| {
                Error::new("failed to audit filter override", ErrorType::Filter)
            })?;
            return Ok(Vec::new());
        }

        let blocks: Vec<FilterSummary> = failed
            .iter()
            .filter(|info| info.severity == FilterSeverity::Block)
            .cloned()
            .collect();
        if !blocks.is_empty() {
            let mut failed_owned = Vec::new();
            for info in blocks {
                error!("String failed filter: {info:?}");

                if let Err(audit_error) = AuditService::log_durable_rejection(
                    ctx,
                    ip_address,
                    AuditEvent::FilterViolation {
                        object,
                        info: &info,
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

                failed_owned.push(info);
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

        Ok(failed
            .into_iter()
            .filter(|info| info.severity == FilterSeverity::Flag)
            .map(|info| FilterFlag {
                info,
                field: str!(field),
                value: str!(value),
            })
            .collect())
    }

    async fn check_override_authority(
        &self,
        ctx: &ServiceContext<'_>,
        failed: &[FilterSummary],
    ) -> Result<()> {
        let actor_user_id = ctx.request().user_id.unwrap_or(SYSTEM_USER_ID);
        if actor_user_id == ADMIN_USER_ID || actor_user_id == SYSTEM_USER_ID {
            return Ok(());
        }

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

        Ok(())
    }

    pub(crate) fn matched_filters<'a>(&'a self, value: &str) -> Vec<&'a FilterSummary> {
        let normalized = normalize_substring_text(value);
        let mut matched: Vec<&FilterSummary> = self
            .regex_set
            .matches(value)
            .into_iter()
            .map(|index| &self.regex_filters[index])
            .collect();
        matched.extend(
            self.literal_filters
                .iter()
                .filter(|filter| normalized.contains(&filter.regex)),
        );
        matched.sort_by_key(|filter| filter.filter_id);
        matched
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::role_permission::Model as GrantModel;
    use crate::services::context::RequestContext;
    use crate::services::context::test_state::{sample_role, sample_site};
    use crate::services::user::test_support::Script;
    use crate::types::FilterMatchKind;
    use std::net::Ipv4Addr;

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn literal(
        filter_id: i64,
        site_id: Option<i64>,
        severity: FilterSeverity,
        text: &str,
    ) -> FilterSummary {
        FilterSummary {
            filter_id,
            site_id,
            match_kind: FilterMatchKind::Substring,
            severity,
            public_reason: Some(str!("not allowed here")),
            regex: str!(text),
            description: str!("test filter"),
        }
    }

    fn block(filter_id: i64, site_id: Option<i64>, text: &str) -> FilterSummary {
        literal(filter_id, site_id, FilterSeverity::Block, text)
    }

    fn matcher(filters: &[FilterSummary]) -> FilterMatcher {
        FilterMatcher::new(RegexSet::empty(), Vec::new(), filters.to_vec())
    }

    async fn verify_title(ctx: &ServiceContext<'_>, value: &str) -> Result<()> {
        let filters = [
            block(1, None, "slur"),
            literal(2, None, FilterSeverity::Flag, "apple"),
            block(3, Some(1), "spam"),
        ];
        matcher(&filters)
            .verify(ctx, "title", value, ObjectScope::Page(10), IP)
            .await
    }

    #[tokio::test]
    async fn verification_lets_clean_and_flagged_text_through_without_a_statement() {
        for value in ["a tale", "an Apple"] {
            let (verified, _) = Script::default()
                .run(async |ctx| verify_title(ctx, value).await)
                .await;
            verified.unwrap();
        }
    }

    #[tokio::test]
    async fn verification_records_and_reports_every_blocking_filter() {
        let script = Script::default()
            .value("event_id", 1i64)
            .value("event_id", 2i64);
        let (verified, sql) = script
            .run(async |ctx| verify_title(ctx, "apple slur spam").await)
            .await;
        let violation = ErrorType::FilterViolation {
            field: str!("title"),
            value: str!("apple slur spam"),
            failed: vec![block(1, None, "slur"), block(3, Some(1), "spam")],
        };
        assert_eq!(verified.unwrap_err().error_type, violation);
        for (statement, filter_id) in sql.iter().zip([1, 3]) {
            assert!(statement.contains("'filter.violation'"));
            assert!(statement.contains(&format!(r#""filter_id":{filter_id},"#)));
            assert!(
                statement.contains(r#""field":"title","value":"apple slur spam""#),
                "{statement}"
            );
        }
    }

    #[tokio::test]
    async fn a_violation_is_refused_even_when_it_cannot_be_recorded() {
        let (verified, _) = Script::default()
            .value("event_id", 1i64)
            .failing_at(0)
            .run(async |ctx| verify_title(ctx, "slur").await)
            .await;
        let violation = ErrorType::FilterViolation {
            field: str!("title"),
            value: str!("slur"),
            failed: vec![block(1, None, "slur")],
        };
        assert_eq!(verified.unwrap_err().error_type, violation);
    }

    async fn override_spam(
        ctx: &ServiceContext<'_>,
        filters: &[FilterSummary],
    ) -> Result<Vec<FilterFlag>> {
        let object = ObjectScope::Page(10);
        matcher(filters)
            .verify_or_override(ctx, "title", "spam", object, Some(1), IP, true)
            .await
    }

    async fn override_site_filter(ctx: &ServiceContext<'_>) -> Result<Vec<FilterFlag>> {
        override_spam(ctx, &[block(3, Some(1), "spam")]).await
    }

    fn requested_by(user_id: i64) -> Script {
        Script::default().request(RequestContext {
            user_id: Some(user_id),
            ..Default::default()
        })
    }

    /// Answers, in order: no site ban, the user's one role, no virtual roles, no membership, that role's grants.
    fn granting(script: Script, actions: &[Action]) -> Script {
        let role = sample_role();
        let grants = actions.iter().map(|action| GrantModel {
            permission_id: 1,
            role_id: role.role_id,
            site_id: 1,
            resource_type: Resource::Filter,
            resource_category_id: None,
            action: *action,
        });
        script
            .no_rows()
            .rows([role.clone()])
            .no_rows()
            .no_rows()
            .rows(grants.collect::<Vec<_>>())
    }

    #[tokio::test]
    async fn a_granted_override_passes_the_filter_and_is_audited() {
        let member = granting(requested_by(42), &[Action::Bypass]).rows([sample_site()]);
        for (script, actor) in [
            (member, 42),
            (requested_by(ADMIN_USER_ID), ADMIN_USER_ID),
            (requested_by(SYSTEM_USER_ID), SYSTEM_USER_ID),
        ] {
            let checks = script.clone();
            let script = script.value("event_id", 1i64);
            let (flags, sql) = script.run(override_site_filter).await;
            assert!(flags.unwrap().is_empty());
            let audit = sql.last().unwrap();
            assert!(audit.contains("'filter.override'"));
            assert!(audit.contains(&format!(", {actor}, 1, 10, ")), "{audit}");
            assert!(audit.contains(r#""field":"title","value":"spam""#));

            let (flags, _) = script
                .failing_at(sql.len() - 1)
                .run(override_site_filter)
                .await;
            assert_eq!(flags.unwrap_err().error_type, ErrorType::Filter);
            for index in 0..sql.len() - 1 {
                let (flags, _) = checks.failing_at(index).run(override_site_filter).await;
                assert_eq!(flags.unwrap_err().error_type, ErrorType::Permission);
            }
        }
    }

    #[tokio::test]
    async fn an_override_needs_the_bypass_grant_on_every_filter_scope() {
        let member = requested_by(42);
        let site_filter = block(3, Some(1), "spam");
        let first_site =
            granting(member.clone(), &[Action::Bypass]).rows([sample_site()]);
        for (case, script, filters) in [
            (
                "platform filter",
                member.clone(),
                vec![block(1, None, "spam"), site_filter.clone()],
            ),
            (
                "no grant",
                granting(member.clone(), &[]),
                vec![site_filter.clone()],
            ),
            (
                "another grant",
                granting(member, &[Action::Edit]).rows([sample_site()]),
                vec![site_filter.clone()],
            ),
            (
                "one site of two",
                granting(first_site, &[]),
                vec![block(4, Some(2), "spam"), site_filter],
            ),
        ] {
            let (flags, sql) = script
                .run(async |ctx| override_spam(ctx, &filters).await)
                .await;
            let error = flags.unwrap_err();
            assert_eq!(error.error_type, ErrorType::PermissionDenied, "{case}");
            assert!(!sql.iter().any(|sql| sql.starts_with("INSERT")), "{case}");
        }
    }

    #[test]
    fn filter_flag_debug_redacts_the_submitted_value() {
        let flag = FilterFlag {
            info: block(1, None, "SECRET_RULE"),
            field: str!("title"),
            value: str!("SUBMITTED TEXT"),
        };
        let debug = format!("{flag:?}");
        assert!(debug.contains(r#"field: "title""#));
        assert!(debug.contains(r#"value: "<redacted>""#));
        assert!(!debug.contains("SECRET_RULE"));
        assert!(!debug.contains("SUBMITTED TEXT"));
    }

    #[test]
    fn filter_summary_debug_redacts_private_filter_details() {
        let summary = FilterSummary {
            filter_id: 7,
            site_id: Some(12),
            match_kind: crate::types::FilterMatchKind::Regex,
            severity: FilterSeverity::Block,
            public_reason: None,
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
