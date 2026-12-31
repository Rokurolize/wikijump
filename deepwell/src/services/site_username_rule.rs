/*
 * services/site_username_rule.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::relation::{self, Entity as Relation};
use crate::models::site_username_rule::{
    self, ActiveModel as RuleActiveModel, Entity as SiteUsernameRule, Model as RuleModel,
};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::filter::{FILTER_REGEX_COMPILED_SIZE_LIMIT, FILTER_REGEX_MAX_BYTES};
use crate::services::relation::relation_type_condition;
use crate::types::{RelationObjectType, RelationType};
use crate::utils::now;
use regex::RegexBuilder;
use sea_orm::prelude::TimeDateTimeWithTimeZone;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use unicode_normalization::UnicodeNormalization;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UsernameRuleMatchKind {
    Regex,
    Substring,
    Prefix,
    Suffix,
}

impl UsernameRuleMatchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Regex => "regex",
            Self::Substring => "substring",
            Self::Prefix => "prefix",
            Self::Suffix => "suffix",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "regex" => Ok(Self::Regex),
            "substring" => Ok(Self::Substring),
            "prefix" => Ok(Self::Prefix),
            "suffix" => Ok(Self::Suffix),
            other => bail!(Error::new(
                format!("invalid username rule match kind: {other}"),
                ErrorType::BadRequest,
            )),
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreateSiteUsernameRule {
    pub site_id: i64,
    pub match_kind: UsernameRuleMatchKind,
    pub pattern: String,
    #[serde(default)]
    pub case_sensitive: bool,
    pub reason: String,
    pub created_by: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteUsernameRuleView {
    pub rule_id: i64,
    pub site_id: i64,
    pub match_kind: String,
    pub pattern: String,
    pub case_sensitive: bool,
    pub reason: String,
    pub created_by: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
}

impl From<RuleModel> for SiteUsernameRuleView {
    fn from(model: RuleModel) -> Self {
        Self {
            rule_id: model.rule_id,
            site_id: model.site_id,
            match_kind: model.match_kind,
            pattern: model.pattern,
            case_sensitive: model.case_sensitive,
            reason: model.reason,
            created_by: model.created_by,
            created_at: model.created_at,
        }
    }
}

fn normalize_for_match(input: &str, case_sensitive: bool) -> String {
    let nfkc: String = input.nfkc().collect();
    if case_sensitive {
        nfkc
    } else {
        nfkc.to_lowercase()
    }
}

pub fn validate_username_rule_pattern(
    match_kind: UsernameRuleMatchKind,
    pattern: &str,
    case_sensitive: bool,
) -> Result<String> {
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        bail!(Error::new(
            "username rule pattern cannot be empty",
            ErrorType::BadRequest,
        ));
    }
    if trimmed.len() > FILTER_REGEX_MAX_BYTES {
        bail!(Error::new(
            "username rule pattern exceeds maximum length",
            ErrorType::BadRequest,
        ));
    }
    if match_kind == UsernameRuleMatchKind::Regex {
        RegexBuilder::new(trimmed)
            .case_insensitive(!case_sensitive)
            .size_limit(FILTER_REGEX_COMPILED_SIZE_LIMIT)
            .build()
            .or_raise(|| {
                Error::new(
                    format!("invalid username rule regex '{trimmed}'"),
                    ErrorType::BadRequest,
                )
            })?;
    }
    Ok(trimmed.to_owned())
}

pub fn rule_matches_username(
    username: &str,
    slug: &str,
    match_kind: UsernameRuleMatchKind,
    pattern: &str,
    case_sensitive: bool,
) -> Result<bool> {
    match match_kind {
        UsernameRuleMatchKind::Regex => {
            let re = RegexBuilder::new(pattern)
                .case_insensitive(!case_sensitive)
                .size_limit(FILTER_REGEX_COMPILED_SIZE_LIMIT)
                .build()
                .or_raise(|| {
                    Error::new(
                        "failed to compile site username rule regex",
                        ErrorType::Filter,
                    )
                })?;
            let norm_name: String = username.nfkc().collect();
            let norm_slug: String = slug.nfkc().collect();
            Ok(re.is_match(&norm_name) || re.is_match(&norm_slug))
        }
        UsernameRuleMatchKind::Substring => {
            let needle = normalize_for_match(pattern, case_sensitive);
            let norm_name = normalize_for_match(username, case_sensitive);
            let norm_slug = normalize_for_match(slug, case_sensitive);
            Ok(norm_name.contains(&needle) || norm_slug.contains(&needle))
        }
        UsernameRuleMatchKind::Prefix => {
            let needle = normalize_for_match(pattern, case_sensitive);
            let norm_name = normalize_for_match(username, case_sensitive);
            let norm_slug = normalize_for_match(slug, case_sensitive);
            Ok(norm_name.starts_with(&needle) || norm_slug.starts_with(&needle))
        }
        UsernameRuleMatchKind::Suffix => {
            let needle = normalize_for_match(pattern, case_sensitive);
            let norm_name = normalize_for_match(username, case_sensitive);
            let norm_slug = normalize_for_match(slug, case_sensitive);
            Ok(norm_name.ends_with(&needle) || norm_slug.ends_with(&needle))
        }
    }
}

pub fn find_violated_username_rule<'a>(
    username: &str,
    slug: &str,
    rules: &'a [RuleModel],
) -> Result<Option<&'a RuleModel>> {
    for rule in rules {
        let kind = UsernameRuleMatchKind::parse(&rule.match_kind)?;
        if rule_matches_username(
            username,
            slug,
            kind,
            &rule.pattern,
            rule.case_sensitive,
        )? {
            return Ok(Some(rule));
        }
    }
    Ok(None)
}

#[derive(Debug)]
pub struct SiteUsernameRuleService;

impl SiteUsernameRuleService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateSiteUsernameRule,
        ip_address: IpAddr,
    ) -> Result<SiteUsernameRuleView> {
        let pattern = validate_username_rule_pattern(
            input.match_kind,
            &input.pattern,
            input.case_sensitive,
        )?;
        let reason = input.reason.trim().to_owned();
        if reason.is_empty() {
            bail!(Error::new(
                "username rule reason cannot be empty",
                ErrorType::BadRequest,
            ));
        }

        let created = RuleActiveModel {
            site_id: Set(input.site_id),
            match_kind: Set(str!(input.match_kind.as_str())),
            pattern: Set(pattern.clone()),
            case_sensitive: Set(input.case_sensitive),
            reason: Set(reason.clone()),
            created_by: Set(input.created_by),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to create site username rule",
                ErrorType::DatabaseQuery,
            )
        })?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteUsernameRuleCreate {
                user_id: input.created_by,
                site_id: input.site_id,
                rule_id: created.rule_id,
                match_kind: input.match_kind.as_str(),
                pattern: &pattern,
                reason: &reason,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit site username rule creation",
                ErrorType::AuditLog,
            )
        })?;

        Ok(created.into())
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<SiteUsernameRuleView>> {
        let rules = Self::list_models(ctx, site_id).await?;
        Ok(rules.into_iter().map(Into::into).collect())
    }

    async fn list_models(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<RuleModel>> {
        SiteUsernameRule::find()
            .filter(site_username_rule::Column::SiteId.eq(site_id))
            .filter(site_username_rule::Column::DeletedAt.is_null())
            .order_by_asc(site_username_rule::Column::RuleId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list site username rules",
                    ErrorType::DatabaseQuery,
                )
            })
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        rule_id: i64,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<bool> {
        let txn = ctx.transaction();
        let existing = SiteUsernameRule::find_by_id(rule_id)
            .filter(site_username_rule::Column::SiteId.eq(site_id))
            .filter(site_username_rule::Column::DeletedAt.is_null())
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site username rule",
                    ErrorType::DatabaseQuery,
                )
            })?;
        let Some(model) = existing else {
            return Ok(false);
        };

        RuleActiveModel {
            rule_id: Set(model.rule_id),
            deleted_at: Set(Some(now())),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to delete site username rule",
                ErrorType::DatabaseQuery,
            )
        })?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteUsernameRuleDelete {
                user_id: actor_user_id,
                site_id,
                rule_id,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit site username rule deletion",
                ErrorType::AuditLog,
            )
        })?;

        Ok(true)
    }

    pub async fn check_username_for_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        username: &str,
        slug: &str,
    ) -> Result<()> {
        let rules = Self::list_models(ctx, site_id).await?;
        if let Some(violated) = find_violated_username_rule(username, slug, &rules)? {
            bail!(Error::new(
                format!(
                    "username is not permitted on site {}: {}",
                    site_id, violated.reason
                ),
                ErrorType::BadRequest,
            ));
        }
        Ok(())
    }

    pub async fn check_username_for_user_sites(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        username: &str,
        slug: &str,
    ) -> Result<()> {
        let site_ids: Vec<i64> = Relation::find()
            .filter(relation_type_condition(RelationType::SiteMember))
            .filter(relation::Column::FromType.eq(RelationObjectType::User))
            .filter(relation::Column::FromId.eq(user_id))
            .filter(relation::Column::DestType.eq(RelationObjectType::Site))
            .filter(relation::Column::DeletedAt.is_null())
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load user site memberships for username rule check",
                    ErrorType::DatabaseQuery,
                )
            })?
            .into_iter()
            .map(|rel| rel.dest_id)
            .collect();

        if site_ids.is_empty() {
            return Ok(());
        }

        let rules = SiteUsernameRule::find()
            .filter(site_username_rule::Column::SiteId.is_in(site_ids))
            .filter(site_username_rule::Column::DeletedAt.is_null())
            .order_by_asc(site_username_rule::Column::RuleId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site username rules for rename check",
                    ErrorType::DatabaseQuery,
                )
            })?;

        if let Some(violated) = find_violated_username_rule(username, slug, &rules)? {
            bail!(Error::new(
                format!(
                    "new username is not permitted on site {}: {}",
                    violated.site_id, violated.reason
                ),
                ErrorType::BadRequest,
            ));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::user::test_support::Script;
    use crate::utils::now;
    use std::net::Ipv4Addr;

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn make_rule(
        site_id: i64,
        match_kind: &str,
        pattern: &str,
        case_sensitive: bool,
        reason: &str,
    ) -> RuleModel {
        RuleModel {
            rule_id: 1,
            site_id,
            match_kind: match_kind.to_owned(),
            pattern: pattern.to_owned(),
            case_sensitive,
            reason: reason.to_owned(),
            created_by: 1,
            created_at: now(),
            deleted_at: None,
        }
    }

    #[test]
    fn substring_prefix_suffix_and_regex_rules_match_name_and_slug() {
        let rules = vec![
            make_rule(1, "prefix", "admin", false, "reserved prefix"),
            make_rule(1, "suffix", "_bot", false, "no bot suffix"),
            make_rule(1, "substring", "forbidden", false, "disallowed word"),
            make_rule(
                1,
                "regex",
                r"^scp-\d+$",
                false,
                "no SCP numbers as usernames",
            ),
        ];

        assert_eq!(
            find_violated_username_rule("AdminUser", "adminuser", &rules)
                .unwrap()
                .map(|r| r.reason.as_str()),
            Some("reserved prefix"),
        );
        assert_eq!(
            find_violated_username_rule("Helper_BOT", "helper-bot", &rules)
                .unwrap()
                .map(|r| r.reason.as_str()),
            Some("no bot suffix"),
        );
        assert_eq!(
            find_violated_username_rule("MyForbiddenName", "myforbiddenname", &rules)
                .unwrap()
                .map(|r| r.reason.as_str()),
            Some("disallowed word"),
        );
        assert_eq!(
            find_violated_username_rule("SCP-173", "scp-173", &rules)
                .unwrap()
                .map(|r| r.reason.as_str()),
            Some("no SCP numbers as usernames"),
        );
        assert!(
            find_violated_username_rule("Dr Clef", "dr-clef", &rules)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn case_sensitive_rule_respects_case_and_nfkc_normalizes_fullwidth() {
        let cs_rule = make_rule(1, "prefix", "Staff", true, "exact case");
        assert!(
            find_violated_username_rule(
                "staffmember",
                "staffmember",
                std::slice::from_ref(&cs_rule),
            )
            .unwrap()
            .is_none()
        );
        assert!(
            find_violated_username_rule("StaffMember", "staffmember", &[cs_rule])
                .unwrap()
                .is_some()
        );

        let ci_rule = make_rule(1, "substring", "admin", false, "no admin");
        assert!(
            find_violated_username_rule("ＡＤＭＩＮ", "admin", &[ci_rule])
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn validate_pattern_rejects_empty_and_invalid_regex() {
        assert!(
            validate_username_rule_pattern(
                UsernameRuleMatchKind::Substring,
                "   ",
                false
            )
            .is_err()
        );
        assert!(
            validate_username_rule_pattern(
                UsernameRuleMatchKind::Regex,
                "[unclosed",
                false
            )
            .is_err()
        );
        assert!(
            validate_username_rule_pattern(
                UsernameRuleMatchKind::Regex,
                "^[a-z]+$",
                false
            )
            .is_ok()
        );
    }
    #[test]
    fn pattern_length_limit_is_inclusive_for_every_kind() {
        for kind in [
            UsernameRuleMatchKind::Regex,
            UsernameRuleMatchKind::Substring,
        ] {
            let longest = "a".repeat(FILTER_REGEX_MAX_BYTES);
            assert_eq!(
                validate_username_rule_pattern(kind, &format!(" {longest} "), true)
                    .unwrap(),
                longest,
            );
            let error =
                validate_username_rule_pattern(kind, &format!("{longest}a"), true)
                    .unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest);
            assert!(error.message.contains("exceeds maximum length"));
        }
    }

    #[test]
    fn corrupt_stored_rules_are_errors_rather_than_silent_passes() {
        for (kind, pattern, expected) in [
            ("glob", "admin*", ErrorType::BadRequest),
            ("regex", "[unclosed", ErrorType::Filter),
        ] {
            let rules = [make_rule(1, kind, pattern, false, "corrupt")];
            let error = find_violated_username_rule("user", "user", &rules).unwrap_err();
            assert_eq!(error.error_type, expected, "{kind}");
        }
    }

    fn input(kind: UsernameRuleMatchKind) -> CreateSiteUsernameRule {
        CreateSiteUsernameRule {
            site_id: 1,
            match_kind: kind,
            pattern: str!(" admin "),
            case_sensitive: true,
            reason: str!(" reserved "),
            created_by: 7,
        }
    }

    fn creation() -> Script {
        Script::default()
            .rows([make_rule(1, "prefix", "admin", true, "reserved")])
            .value("event_id", 1i64)
    }

    #[tokio::test]
    async fn created_rule_is_stored_trimmed_and_audited() {
        for (kind, stored) in [
            (UsernameRuleMatchKind::Regex, "regex"),
            (UsernameRuleMatchKind::Substring, "substring"),
            (UsernameRuleMatchKind::Prefix, "prefix"),
            (UsernameRuleMatchKind::Suffix, "suffix"),
        ] {
            assert_eq!(UsernameRuleMatchKind::parse(stored).unwrap(), kind);
            let (_, sql) = creation()
                .run(async |ctx| {
                    SiteUsernameRuleService::create(ctx, input(kind), IP)
                        .await
                        .unwrap()
                })
                .await;
            assert!(sql[0].starts_with(r#"INSERT INTO "site_username_rule""#));
            assert!(
                sql[0]
                    .contains(&format!("(1, '{stored}', 'admin', TRUE, 'reserved', 7)"))
            );
            assert!(sql[1].contains("'site_username_rule.create'"));
        }
    }

    #[tokio::test]
    async fn rules_are_returned_as_stored() {
        let rule = make_rule(1, "prefix", "admin", true, "reserved");
        let view = SiteUsernameRuleView {
            rule_id: 1,
            site_id: 1,
            match_kind: str!("prefix"),
            pattern: str!("admin"),
            case_sensitive: true,
            reason: str!("reserved"),
            created_by: 1,
            created_at: rule.created_at,
        };

        let (created, _) = Script::default()
            .rows([rule.clone()])
            .value("event_id", 1i64)
            .run(async |ctx| {
                let input = input(UsernameRuleMatchKind::Prefix);
                SiteUsernameRuleService::create(ctx, input, IP).await
            })
            .await;
        assert_eq!(created.unwrap(), view);

        let (listed, sql) = Script::default()
            .rows([rule])
            .run(async |ctx| SiteUsernameRuleService::list(ctx, 1).await)
            .await;
        assert_eq!(listed.unwrap(), [view]);
        assert!(sql[0].ends_with(concat!(
            r#"WHERE "site_username_rule"."site_id" = 1 "#,
            r#"AND "site_username_rule"."deleted_at" IS NULL "#,
            r#"ORDER BY "site_username_rule"."rule_id" ASC"#,
        )));
    }

    #[tokio::test]
    async fn rule_without_a_pattern_or_reason_is_not_stored() {
        let kind = UsernameRuleMatchKind::Prefix;
        for (input, message) in [
            (
                CreateSiteUsernameRule {
                    pattern: str!(" "),
                    ..input(kind)
                },
                "pattern cannot be empty",
            ),
            (
                CreateSiteUsernameRule {
                    reason: str!(" "),
                    ..input(kind)
                },
                "reason cannot be empty",
            ),
        ] {
            let (created, sql) = Script::default()
                .run(async |ctx| SiteUsernameRuleService::create(ctx, input, IP).await)
                .await;
            let error = created.unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest);
            assert!(error.message.contains(message), "{message}");
            assert!(sql.is_empty());
        }
    }

    #[tokio::test]
    async fn rule_creation_reports_database_and_audit_failures() {
        for (index, expected) in [(0, ErrorType::DatabaseQuery), (1, ErrorType::AuditLog)]
        {
            let (created, _) = creation()
                .failing_at(index)
                .run(async |ctx| {
                    let input = input(UsernameRuleMatchKind::Prefix);
                    SiteUsernameRuleService::create(ctx, input, IP).await
                })
                .await;
            assert_eq!(created.unwrap_err().error_type, expected);
        }
    }

    async fn delete(ctx: &ServiceContext<'_>) -> Result<bool> {
        SiteUsernameRuleService::delete(ctx, 1, 3, 7, IP).await
    }

    fn deletion() -> Script {
        let rule = RuleModel {
            rule_id: 3,
            ..make_rule(1, "prefix", "admin", false, "reserved")
        };
        Script::default()
            .rows([rule.clone()])
            .rows([rule])
            .value("event_id", 1i64)
    }

    #[tokio::test]
    async fn deleted_rule_is_kept_and_marked() {
        let (deleted, sql) = deletion().run(delete).await;
        assert!(deleted.unwrap());
        assert!(sql[0].contains(r#""site_username_rule"."rule_id" = 3"#));
        assert!(sql[0].contains(r#""site_username_rule"."site_id" = 1"#));
        assert!(sql[0].contains(r#""site_username_rule"."deleted_at" IS NULL"#));
        assert!(
            sql[1].starts_with(r#"UPDATE "site_username_rule" SET "deleted_at" = '"#)
        );
        assert!(sql[1].contains(r#"WHERE "site_username_rule"."rule_id" = 3"#));
        assert!(sql[2].contains("'site_username_rule.delete'"));
    }

    #[tokio::test]
    async fn rule_that_is_not_active_on_the_site_is_not_deleted() {
        let (deleted, sql) = Script::default().no_rows().run(delete).await;
        assert!(!deleted.unwrap());
        assert!(sql[0].starts_with("SELECT"));
    }

    #[tokio::test]
    async fn rule_deletion_reports_database_and_audit_failures() {
        for (index, expected) in [
            (0, ErrorType::DatabaseQuery),
            (1, ErrorType::DatabaseQuery),
            (2, ErrorType::AuditLog),
        ] {
            let (deleted, _) = deletion().failing_at(index).run(delete).await;
            assert_eq!(deleted.unwrap_err().error_type, expected);
        }
    }

    #[tokio::test]
    async fn username_that_breaks_a_site_rule_is_refused_with_its_reason() {
        let script = Script::default().rows([make_rule(
            1,
            "prefix",
            "admin",
            false,
            "reserved prefix",
        )]);
        let (refused, _) = script
            .run(async |ctx| {
                SiteUsernameRuleService::check_username_for_site(
                    ctx,
                    1,
                    "AdminUser",
                    "adminuser",
                )
                .await
            })
            .await;
        let error = refused.unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.message.contains("on site 1: reserved prefix"));

        script
            .assert_failures_surface(ErrorType::DatabaseQuery, async |ctx| {
                SiteUsernameRuleService::check_username_for_site(
                    ctx, 1, "Example", "example",
                )
                .await
            })
            .await;
    }

    fn membership(site_id: i64) -> relation::Model {
        relation::Model {
            relation_id: site_id,
            relation_type: RelationType::SiteMember,
            dest_type: RelationObjectType::Site,
            dest_id: site_id,
            from_type: RelationObjectType::User,
            from_id: 42,
            metadata: serde_json::json!({}),
            created_by: 42,
            created_at: now(),
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        }
    }

    async fn check_rename(ctx: &ServiceContext<'_>) -> Result<()> {
        SiteUsernameRuleService::check_username_for_user_sites(
            ctx,
            42,
            "AdminUser",
            "adminuser",
        )
        .await
    }

    #[tokio::test]
    async fn rename_is_checked_against_the_active_rules_of_every_joined_site() {
        let script = Script::default()
            .rows([membership(1), membership(2)])
            .rows([make_rule(2, "suffix", "_bot", false, "no bot suffix")]);
        let (allowed, sql) = script.run(check_rename).await;
        assert!(allowed.is_ok());
        assert!(
            sql[0].contains(r#""relation"."relation_type" IN ('member', 'site-member')"#)
        );
        assert!(sql[0].contains(r#""relation"."from_id" = 42"#));
        assert!(sql[0].contains(r#""relation"."deleted_at" IS NULL"#));
        assert!(sql[1].contains(r#""site_username_rule"."site_id" IN (1, 2)"#));
        assert!(sql[1].contains(r#""site_username_rule"."deleted_at" IS NULL"#));

        script
            .assert_failures_surface(ErrorType::DatabaseQuery, check_rename)
            .await;
    }

    #[tokio::test]
    async fn rename_that_breaks_a_rule_of_one_joined_site_is_refused() {
        let (refused, _) = Script::default()
            .rows([membership(1), membership(2)])
            .rows([
                make_rule(1, "suffix", "_bot", false, "no bot suffix"),
                make_rule(2, "prefix", "admin", false, "reserved prefix"),
            ])
            .run(check_rename)
            .await;
        let error = refused.unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.message.contains("on site 2: reserved prefix"));
    }

    #[tokio::test]
    async fn rename_of_a_user_without_sites_loads_no_rules() {
        let (allowed, sql) = Script::default().no_rows().run(check_rename).await;
        assert!(allowed.is_ok());
        assert!(sql[0].contains(r#"FROM "relation""#));
    }
}
