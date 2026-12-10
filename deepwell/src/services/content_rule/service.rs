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
}
