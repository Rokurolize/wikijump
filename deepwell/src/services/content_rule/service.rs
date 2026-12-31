use super::structs::{ContentRuleViolation, CreateContentRule};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::content_rule::{
    self, Entity as ContentRule, Model as ContentRuleModel,
};
use crate::services::ServiceContext;
use crate::services::permission::PermissionService;
use crate::types::ContentRuleKind;
use crate::utils::now;
use pastey::paste;
use regex::{Regex, RegexBuilder};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};

pub const CONTENT_RULE_PATTERN_MAX_BYTES: usize = 4096;
pub const CONTENT_RULE_REGEX_COMPILED_SIZE_LIMIT: usize = 1024 * 1024;

#[derive(Debug)]
pub struct ContentRuleService;

pub fn is_exempt_system_page_slug(slug: &str) -> bool {
    let page_name = slug.rsplit_once(':').map_or(slug, |(_, name)| name).trim();
    page_name.starts_with('_')
}

fn normalize_category_slug(category_slug: Option<String>) -> Option<String> {
    category_slug.and_then(|value| {
        let trimmed = value.trim().to_ascii_lowercase();
        if trimmed.is_empty() || trimmed == "*" {
            None
        } else {
            Some(trimmed)
        }
    })
}

fn normalize_description(description: Option<String>) -> Option<String> {
    description.and_then(|value| {
        let trimmed = value.trim().to_owned();
        (!trimmed.is_empty()).then_some(trimmed)
    })
}

fn compile_rule_regex(pattern: &str) -> Result<Regex> {
    RegexBuilder::new(pattern)
        .size_limit(CONTENT_RULE_REGEX_COMPILED_SIZE_LIMIT)
        .build()
        .or_raise(|| {
            Error::new(
                format!("failed to compile content rule regex pattern '{}'", pattern),
                ErrorType::ContentRuleRegexInvalid {
                    regex: str!(pattern),
                },
            )
        })
}

fn normalize_pattern(kind: ContentRuleKind, pattern: &str) -> Result<String> {
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        bail!(Error::new(
            "content rule pattern cannot be empty",
            ErrorType::ContentRuleRegexInvalid {
                regex: str!(pattern),
            },
        ));
    }
    if trimmed.len() > CONTENT_RULE_PATTERN_MAX_BYTES {
        bail!(Error::new(
            format!(
                "content rule pattern exceeds {} bytes",
                CONTENT_RULE_PATTERN_MAX_BYTES,
            ),
            ErrorType::ContentRuleRegexInvalid {
                regex: str!(trimmed),
            },
        ));
    }
    if kind == ContentRuleKind::RequiredRegex {
        let _ = compile_rule_regex(trimmed)?;
    }
    Ok(str!(trimmed))
}

fn wikitext_has_module(wikitext: &str, module_name: &str) -> bool {
    let escaped = regex::escape(module_name.trim());
    let pattern = format!(r"(?i)\[\[module[ \t]+{}(?:\b|[ \t\]])", escaped);
    Regex::new(&pattern)
        .map(|re| re.is_match(wikitext))
        .unwrap_or(false)
}

fn wikitext_has_include(wikitext: &str, include_target: &str) -> bool {
    let escaped = regex::escape(include_target.trim());
    let pattern = format!(
        r"(?i)\[\[include[ \t]+(?::[a-z0-9-]+:)?{}(?:[ \t\]\r\n]|$)",
        escaped
    );
    Regex::new(&pattern)
        .map(|re| re.is_match(wikitext))
        .unwrap_or(false)
}

fn rule_applies_to_category(rule_category: Option<&str>, category_slug: &str) -> bool {
    match rule_category {
        None => true,
        Some(target) => target.eq_ignore_ascii_case(category_slug),
    }
}

fn rule_violation_message(rule: &ContentRuleModel) -> String {
    if let Some(description) = rule.description.as_deref()
        && !description.trim().is_empty()
    {
        return description.trim().to_owned();
    }
    match rule.kind {
        ContentRuleKind::RequiredSubstring => {
            format!("Page must contain '{}'", rule.pattern)
        }
        ContentRuleKind::RequiredRegex => {
            format!("Page must match pattern '{}'", rule.pattern)
        }
        ContentRuleKind::RequiredModule => {
            format!("Page must include [[module {}]]", rule.pattern)
        }
        ContentRuleKind::RequiredInclude => {
            format!("Page must include [[include {}]]", rule.pattern)
        }
    }
}

pub fn evaluate_content_rules(
    rules: &[ContentRuleModel],
    category_slug: &str,
    wikitext: &str,
    actor_is_staff: bool,
) -> Result<Vec<ContentRuleViolation>> {
    let mut violations = Vec::new();
    for rule in rules {
        if rule.deleted_at.is_some() {
            continue;
        }
        if actor_is_staff && rule.staff_bypass {
            continue;
        }
        if !rule_applies_to_category(rule.category_slug.as_deref(), category_slug) {
            continue;
        }

        let satisfied = match rule.kind {
            ContentRuleKind::RequiredSubstring => wikitext.contains(&rule.pattern),
            ContentRuleKind::RequiredRegex => {
                let regex = compile_rule_regex(&rule.pattern)?;
                regex.is_match(wikitext)
            }
            ContentRuleKind::RequiredModule => {
                wikitext_has_module(wikitext, &rule.pattern)
            }
            ContentRuleKind::RequiredInclude => {
                wikitext_has_include(wikitext, &rule.pattern)
            }
        };

        if !satisfied {
            violations.push(ContentRuleViolation {
                content_rule_id: rule.content_rule_id,
                kind: rule.kind,
                pattern: rule.pattern.clone(),
                message: rule_violation_message(rule),
            });
        }
    }
    Ok(violations)
}

impl ContentRuleService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        input: CreateContentRule,
    ) -> Result<ContentRuleModel> {
        let txn = ctx.transaction();
        let pattern = normalize_pattern(input.kind, &input.pattern)?;
        let category_slug = normalize_category_slug(input.category_slug);
        let description = normalize_description(input.description);

        let model = content_rule::ActiveModel {
            site_id: Set(site_id),
            category_slug: Set(category_slug),
            kind: Set(input.kind),
            pattern: Set(pattern),
            description: Set(description),
            staff_bypass: Set(input.staff_bypass),
            created_by: Set(user_id),
            ..Default::default()
        };

        model.insert(txn).await.or_raise(|| {
            Error::new(
                format!("failed to create content rule for site ID {}", site_id),
                ErrorType::ContentRule,
            )
        })
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        content_rule_id: i64,
    ) -> Result<Option<ContentRuleModel>> {
        let txn = ctx.transaction();
        ContentRule::find_by_id(content_rule_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to get content rule ID {}", content_rule_id),
                    ErrorType::ContentRuleNotFound,
                )
            })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        content_rule_id: i64,
    ) -> Result<ContentRuleModel> {
        find_or_error!(
            Self::get_optional(ctx, content_rule_id),
            "content rule",
            ContentRule
        )
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<ContentRuleModel>> {
        let txn = ctx.transaction();
        ContentRule::find()
            .filter(
                Condition::all()
                    .add(content_rule::Column::SiteId.eq(site_id))
                    .add(content_rule::Column::DeletedAt.is_null()),
            )
            .order_by_asc(content_rule::Column::ContentRuleId)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to list content rules for site ID {}", site_id),
                    ErrorType::ContentRule,
                )
            })
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        content_rule_id: i64,
    ) -> Result<ContentRuleModel> {
        let txn = ctx.transaction();
        let rule = Self::get(ctx, content_rule_id).await?;
        if rule.deleted_at.is_some() {
            bail!(Error::new(
                format!(
                    "cannot delete content rule ID {}, is already deleted",
                    content_rule_id,
                ),
                ErrorType::ContentRuleNotFound,
            ));
        }

        let model = content_rule::ActiveModel {
            content_rule_id: Set(content_rule_id),
            deleted_at: Set(Some(now())),
            ..Default::default()
        };

        model.update(txn).await.or_raise(|| {
            Error::new(
                format!("failed to delete content rule ID {}", content_rule_id),
                ErrorType::ContentRuleNotFound,
            )
        })
    }

    pub async fn check_content_allowed(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        slug: &str,
        category_slug: &str,
        wikitext: &str,
        user_id: i64,
    ) -> Result<()> {
        if is_exempt_system_page_slug(slug) {
            return Ok(());
        }
        let rules = Self::list(ctx, site_id).await?;
        if rules.is_empty() {
            return Ok(());
        }
        let actor_is_staff = Self::is_staff(ctx, site_id, user_id).await?;
        let violations =
            evaluate_content_rules(&rules, category_slug, wikitext, actor_is_staff)?;
        if !violations.is_empty() {
            let missing = violations.into_iter().map(|v| v.message).collect();
            bail!(Error::new(
                "page content does not satisfy required site content rules",
                ErrorType::PageContentRuleViolation { missing },
            ));
        }
        Ok(())
    }

    pub async fn check_violations(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        slug: &str,
        category_slug: &str,
        wikitext: &str,
        user_id: i64,
    ) -> Result<Vec<ContentRuleViolation>> {
        if is_exempt_system_page_slug(slug) {
            return Ok(Vec::new());
        }
        let rules = Self::list(ctx, site_id).await?;
        if rules.is_empty() {
            return Ok(Vec::new());
        }
        let actor_is_staff = Self::is_staff(ctx, site_id, user_id).await?;
        evaluate_content_rules(&rules, category_slug, wikitext, actor_is_staff)
    }

    async fn is_staff(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<bool> {
        if user_id == crate::constants::ADMIN_USER_ID
            || user_id == crate::constants::SYSTEM_USER_ID
        {
            return Ok(true);
        }
        PermissionService::check_user_can_access_admin(ctx, Some(user_id), site_id)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check content rule bypass permission",
                    ErrorType::Permission,
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
    use crate::models::role_permission::Model as GrantModel;
    use crate::services::context::test_state::{sample_role, sample_site};
    use crate::services::user::test_support::Script;
    use crate::types::{Action, Resource};
    use time::OffsetDateTime;

    fn make_rule(
        id: i64,
        category_slug: Option<&str>,
        kind: ContentRuleKind,
        pattern: &str,
        description: Option<&str>,
        staff_bypass: bool,
    ) -> ContentRuleModel {
        ContentRuleModel {
            content_rule_id: id,
            site_id: 1,
            category_slug: category_slug.map(str::to_owned),
            kind,
            pattern: pattern.to_owned(),
            description: description.map(str::to_owned),
            staff_bypass,
            created_by: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            deleted_at: None,
        }
    }

    #[test]
    fn evaluates_required_module_include_substring_and_regex() {
        let rules = vec![
            make_rule(
                1,
                Some("_default"),
                ContentRuleKind::RequiredModule,
                "Rate",
                Some("Must contain a rating module"),
                true,
            ),
            make_rule(
                2,
                Some("_default"),
                ContentRuleKind::RequiredInclude,
                "component:license-box",
                None,
                true,
            ),
            make_rule(
                3,
                None,
                ContentRuleKind::RequiredSubstring,
                "Item #:",
                None,
                false,
            ),
            make_rule(
                4,
                Some("scp"),
                ContentRuleKind::RequiredRegex,
                r"Object Class:\s*\S+",
                None,
                true,
            ),
        ];

        let empty_violations = evaluate_content_rules(&rules, "_default", "Hello", false)
            .expect("evaluation succeeds");
        assert_eq!(empty_violations.len(), 3);
        assert_eq!(empty_violations[0].message, "Must contain a rating module");
        assert_eq!(
            empty_violations[1].message,
            "Page must include [[include component:license-box]]"
        );
        assert_eq!(empty_violations[2].message, "Page must contain 'Item #:'");

        let valid_wikitext = "[[>]]\n[[module Rate]]\n[[/>]]\nItem #: SCP-999\n[[include :scp-wiki:component:license-box]]";
        let none = evaluate_content_rules(&rules, "_default", valid_wikitext, false)
            .expect("valid page passes");
        assert!(none.is_empty());

        // Staff bypass skips staff_bypass=true rules, but still enforces staff_bypass=false
        let staff_violations = evaluate_content_rules(&rules, "_default", "Hello", true)
            .expect("staff evaluation succeeds");
        assert_eq!(staff_violations.len(), 1);
        assert_eq!(staff_violations[0].content_rule_id, 3);

        // Category-scoped regex rule applies only to 'scp'
        let scp_violations =
            evaluate_content_rules(&rules, "scp", "Item #: SCP-173", false)
                .expect("scp evaluation succeeds");
        assert_eq!(scp_violations.len(), 1);
        assert_eq!(scp_violations[0].content_rule_id, 4);
    }

    #[test]
    fn system_and_template_pages_are_exempt_from_content_rules() {
        assert!(is_exempt_system_page_slug("_template"));
        assert!(is_exempt_system_page_slug("scp:_template"));
        assert!(is_exempt_system_page_slug("_404"));
        assert!(!is_exempt_system_page_slug("scp-173"));
        assert!(!is_exempt_system_page_slug("tale:my-story"));
    }

    #[test]
    fn invalid_regex_rule_pattern_is_rejected() {
        let err = normalize_pattern(ContentRuleKind::RequiredRegex, "[unclosed")
            .expect_err("invalid regex should fail");
        assert!(matches!(
            err.error_type,
            ErrorType::ContentRuleRegexInvalid { .. }
        ));
    }

    #[test]
    fn category_and_description_drop_padding_and_empty_values() {
        for (category, expected) in [
            (None, None),
            (Some("  "), None),
            (Some(" * "), None),
            (Some(" SCP "), Some("scp")),
        ] {
            let normalized = normalize_category_slug(category.map(str::to_owned));
            assert_eq!(normalized.as_deref(), expected);
        }
        for (description, expected) in [
            (None, None),
            (Some(" \n"), None),
            (Some(" Add a Rate module "), Some("Add a Rate module")),
        ] {
            let normalized = normalize_description(description.map(str::to_owned));
            assert_eq!(normalized.as_deref(), expected);
        }
    }

    #[test]
    fn patterns_are_trimmed_and_limited_in_size() {
        let longest = "a".repeat(CONTENT_RULE_PATTERN_MAX_BYTES);
        let padded = format!(" {longest}\n");
        for kind in [
            ContentRuleKind::RequiredSubstring,
            ContentRuleKind::RequiredRegex,
        ] {
            assert_eq!(normalize_pattern(kind, &padded).unwrap(), longest);
            let too_long = format!("{longest}a");
            for refused in [" ", too_long.as_str()] {
                let error = normalize_pattern(kind, refused).unwrap_err();
                let regex = str!(refused);
                assert_eq!(
                    error.error_type,
                    ErrorType::ContentRuleRegexInvalid { regex },
                );
            }
        }
        let literal = normalize_pattern(ContentRuleKind::RequiredSubstring, "[unclosed");
        assert_eq!(literal.unwrap(), "[unclosed");
    }

    #[test]
    fn modules_and_includes_are_matched_by_whole_name() {
        for (wikitext, expected) in [
            ("[[module Rate]]", true),
            ("[[MODULE  rate align=\"right\"]]", true),
            ("[[module RateList]]", false),
            ("module Rate", false),
        ] {
            assert_eq!(wikitext_has_module(wikitext, " Rate "), expected);
        }
        for (wikitext, expected) in [
            ("[[include box]]", true),
            ("[[include :scp-wiki:box |a=b]]", true),
            ("[[include box\n|a=b]]", true),
            ("[[include box-large]]", false),
            ("[[include component:box]]", false),
        ] {
            assert_eq!(wikitext_has_include(wikitext, "box"), expected);
        }
    }

    #[test]
    fn violation_messages_describe_the_missing_part() {
        for (kind, message) in [
            (ContentRuleKind::RequiredSubstring, "Page must contain 'X'"),
            (
                ContentRuleKind::RequiredRegex,
                "Page must match pattern 'X'",
            ),
            (
                ContentRuleKind::RequiredModule,
                "Page must include [[module X]]",
            ),
            (
                ContentRuleKind::RequiredInclude,
                "Page must include [[include X]]",
            ),
        ] {
            let rule = make_rule(1, None, kind, "X", Some(" "), true);
            assert_eq!(rule_violation_message(&rule), message);
            let described = make_rule(1, None, kind, "X", Some(" Add X "), true);
            assert_eq!(rule_violation_message(&described), "Add X");
        }
    }

    #[test]
    fn deleted_rules_are_ignored_and_a_broken_stored_regex_is_an_error() {
        let violations = evaluate_content_rules(&[deleted_rule()], "_default", "", false);
        assert!(violations.unwrap().is_empty());

        let broken = make_rule(1, None, ContentRuleKind::RequiredRegex, "(", None, true);
        let error = evaluate_content_rules(&[broken], "_default", "", false).unwrap_err();
        let regex = str!("(");
        assert_eq!(
            error.error_type,
            ErrorType::ContentRuleRegexInvalid { regex },
        );
    }

    fn item_number_rule(staff_bypass: bool) -> ContentRuleModel {
        let kind = ContentRuleKind::RequiredSubstring;
        make_rule(1, None, kind, "Item #:", None, staff_bypass)
    }

    fn deleted_rule() -> ContentRuleModel {
        ContentRuleModel {
            deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..item_number_rule(true)
        }
    }

    async fn create(ctx: &ServiceContext<'_>) -> Result<ContentRuleModel> {
        let input = CreateContentRule {
            category_slug: Some(str!(" SCP ")),
            kind: ContentRuleKind::RequiredModule,
            pattern: str!(" Rate "),
            description: Some(str!(" ")),
            staff_bypass: true,
        };
        ContentRuleService::create(ctx, 1, 42, input).await
    }

    #[tokio::test]
    async fn creation_stores_the_normalized_rule() {
        let script = Script::default().rows([item_number_rule(true)]);
        let (rule, sql) = script.run(create).await;
        assert_eq!(rule.unwrap(), item_number_rule(true));
        assert!(sql[0].starts_with(r#"INSERT INTO "content_rule""#));
        let values = "VALUES (1, 'scp', 'required_module', 'Rate', NULL, TRUE, 42)";
        assert!(sql[0].contains(values), "{}", sql[0]);
        script
            .assert_failures_surface(ErrorType::ContentRule, create)
            .await;
    }

    #[tokio::test]
    async fn an_invalid_rule_is_refused_before_any_statement() {
        let input = CreateContentRule {
            category_slug: None,
            kind: ContentRuleKind::RequiredRegex,
            pattern: str!("("),
            description: None,
            staff_bypass: true,
        };
        let (rule, _) = Script::default()
            .run(async |ctx| ContentRuleService::create(ctx, 1, 42, input).await)
            .await;
        let regex = str!("(");
        assert_eq!(
            rule.unwrap_err().error_type,
            ErrorType::ContentRuleRegexInvalid { regex },
        );
    }

    async fn list(ctx: &ServiceContext<'_>) -> Result<Vec<ContentRuleModel>> {
        ContentRuleService::list(ctx, 1).await
    }

    #[tokio::test]
    async fn listing_returns_the_live_rules_of_a_site_in_order() {
        let script = Script::default().rows([item_number_rule(true)]);
        let (rules, sql) = script.run(list).await;
        assert_eq!(rules.unwrap(), [item_number_rule(true)]);
        assert!(sql[0].contains(r#""content_rule"."site_id" = 1"#));
        assert!(sql[0].contains(r#""content_rule"."deleted_at" IS NULL"#));
        assert!(sql[0].ends_with(r#"ORDER BY "content_rule"."content_rule_id" ASC"#));
        script
            .assert_failures_surface(ErrorType::ContentRule, list)
            .await;
    }

    async fn delete(ctx: &ServiceContext<'_>) -> Result<ContentRuleModel> {
        ContentRuleService::delete(ctx, 1).await
    }

    #[tokio::test]
    async fn deletion_marks_a_live_rule_once() {
        let script = Script::default()
            .rows([item_number_rule(true)])
            .rows([deleted_rule()]);
        let (rule, sql) = script.run(delete).await;
        assert_eq!(rule.unwrap(), deleted_rule());
        assert!(sql[1].starts_with(r#"UPDATE "content_rule" SET "deleted_at" = '"#));
        assert!(sql[1].contains(r#"WHERE "content_rule"."content_rule_id" = 1"#));
        script
            .assert_failures_surface(ErrorType::ContentRuleNotFound, delete)
            .await;

        for script in [
            Script::default().no_rows(),
            Script::default().rows([deleted_rule()]),
        ] {
            let (rule, sql) = script.run(delete).await;
            assert_eq!(rule.unwrap_err().error_type, ErrorType::ContentRuleNotFound,);
            assert!(sql[0].starts_with("SELECT"));
        }
    }

    /// Answers, in order: the site's rules, no site ban, the user's one role, no virtual roles, no membership, that role's grant, the site.
    fn checked_member(rule: ContentRuleModel, action: Action) -> Script {
        let role = sample_role();
        let grant = GrantModel {
            permission_id: 1,
            role_id: role.role_id,
            site_id: 1,
            resource_type: Resource::Site,
            resource_category_id: None,
            action,
        };
        Script::default()
            .rows([rule])
            .no_rows()
            .rows([role])
            .no_rows()
            .no_rows()
            .rows([grant])
            .rows([sample_site()])
    }

    async fn check(ctx: &ServiceContext<'_>, user_id: i64) -> Result<()> {
        ContentRuleService::check_content_allowed(
            ctx, 1, "scp-173", "_default", "Hello", user_id,
        )
        .await
    }

    async fn violated_rules(ctx: &ServiceContext<'_>, user_id: i64) -> Result<Vec<i64>> {
        let violations = ContentRuleService::check_violations(
            ctx, 1, "scp-173", "_default", "Hello", user_id,
        )
        .await?;
        Ok(violations
            .iter()
            .map(|violation| violation.content_rule_id)
            .collect())
    }

    #[tokio::test]
    async fn only_staff_bypass_the_rules_that_allow_it() {
        let rule_only =
            |staff_bypass| Script::default().rows([item_number_rule(staff_bypass)]);
        for (case, script, user_id, allowed) in [
            (
                "site editor",
                checked_member(item_number_rule(true), Action::Edit),
                42,
                true,
            ),
            (
                "site editor, strict rule",
                checked_member(item_number_rule(false), Action::Edit),
                42,
                false,
            ),
            (
                "ordinary member",
                checked_member(item_number_rule(true), Action::View),
                42,
                false,
            ),
            ("platform admin", rule_only(true), ADMIN_USER_ID, true),
            ("system", rule_only(true), SYSTEM_USER_ID, true),
            (
                "system, strict rule",
                rule_only(false),
                SYSTEM_USER_ID,
                false,
            ),
        ] {
            let (checked, _) = script.run(async |ctx| check(ctx, user_id).await).await;
            let refusal = checked.err().map(|error| error.error_type.clone());
            let expected = ErrorType::PageContentRuleViolation {
                missing: vec![str!("Page must contain 'Item #:'")],
            };
            assert_eq!(refusal, (!allowed).then_some(expected), "{case}");

            let (violated, _) = script
                .run(async |ctx| violated_rules(ctx, user_id).await)
                .await;
            assert_eq!(violated.unwrap().is_empty(), allowed, "{case}");
        }
    }

    #[tokio::test]
    async fn exempt_pages_and_sites_without_rules_are_not_checked_further() {
        for (slug, script) in [
            ("scp:_template", Script::default()),
            ("scp-173", Script::default().no_rows().no_rows()),
        ] {
            let ((checked, violations), _) = script
                .run(async |ctx| {
                    let category = "_default";
                    let checked = ContentRuleService::check_content_allowed(
                        ctx, 1, slug, category, "", 42,
                    );
                    let violations = ContentRuleService::check_violations(
                        ctx, 1, slug, category, "", 42,
                    );
                    (checked.await, violations.await)
                })
                .await;
            checked.unwrap();
            assert!(violations.unwrap().is_empty(), "{slug}");
        }
    }

    #[tokio::test]
    async fn a_failed_staff_check_refuses_the_page() {
        let script = checked_member(item_number_rule(true), Action::Edit);
        for index in 0..7 {
            let expected = if index == 0 {
                ErrorType::ContentRule
            } else {
                ErrorType::Permission
            };
            let failing = script.failing_at(index);
            let (checked, _) = failing.run(async |ctx| check(ctx, 42).await).await;
            assert_eq!(checked.unwrap_err().error_type, expected);
            let (violated, _) =
                failing.run(async |ctx| violated_rules(ctx, 42).await).await;
            assert_eq!(violated.unwrap_err().error_type, expected);
        }
    }
}
