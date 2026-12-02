use super::structs::CreateSlugRule;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::slug_rule::{self, Entity as SlugRule, Model as SlugRuleModel};
use crate::services::ServiceContext;
use crate::services::permission::PermissionService;
use crate::types::SlugRuleKind;
use crate::utils::now;
use pastey::paste;
use regex::{Regex, RegexBuilder};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};

pub const SLUG_RULE_REGEX_MAX_BYTES: usize = 4096;
pub const SLUG_RULE_REGEX_COMPILED_SIZE_LIMIT: usize = 1024 * 1024;

#[derive(Debug)]
pub struct SlugRuleService;

impl SlugRuleService {
    fn normalize_pattern(pattern: &str) -> Result<String> {
        let trimmed = pattern.trim();
        if trimmed.is_empty() {
            bail!(Error::new(
                "slug rule pattern cannot be empty",
                ErrorType::SlugRuleRegexInvalid {
                    regex: str!(pattern),
                },
            ));
        }
        if trimmed.len() > SLUG_RULE_REGEX_MAX_BYTES {
            bail!(Error::new(
                format!(
                    "slug rule pattern exceeds {} bytes",
                    SLUG_RULE_REGEX_MAX_BYTES,
                ),
                ErrorType::SlugRuleRegexInvalid {
                    regex: str!(trimmed),
                },
            ));
        }

        let anchored = format!("^(?:{})$", trimmed);
        let _ = RegexBuilder::new(&anchored)
            .size_limit(SLUG_RULE_REGEX_COMPILED_SIZE_LIMIT)
            .build()
            .or_raise(|| {
                Error::new(
                    format!("failed to compile slug rule regex pattern '{}'", trimmed,),
                    ErrorType::SlugRuleRegexInvalid {
                        regex: str!(trimmed),
                    },
                )
            })?;

        Ok(str!(trimmed))
    }

    fn compile_anchored(pattern: &str) -> Result<Regex> {
        let anchored = format!("^(?:{})$", pattern);
        RegexBuilder::new(&anchored)
            .size_limit(SLUG_RULE_REGEX_COMPILED_SIZE_LIMIT)
            .build()
            .or_raise(|| {
                Error::new(
                    format!("failed to compile slug rule regex pattern '{}'", pattern),
                    ErrorType::SlugRuleRegexInvalid {
                        regex: str!(pattern),
                    },
                )
            })
    }

    fn normalize_note(note: Option<String>) -> Option<String> {
        note.and_then(|note| {
            let note = note.trim().to_owned();
            (!note.is_empty()).then_some(note)
        })
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        input: CreateSlugRule,
    ) -> Result<SlugRuleModel> {
        let txn = ctx.transaction();
        let pattern = Self::normalize_pattern(&input.pattern)?;
        let note = Self::normalize_note(input.note);

        let make_error = || {
            Error::new(
                format!(
                    "failed to create slug rule '{}' for site ID {}",
                    pattern, site_id,
                ),
                ErrorType::Site,
            )
        };

        Self::check_conflicts(ctx, site_id, &pattern, None)
            .await
            .or_raise(make_error)?;

        let model = slug_rule::ActiveModel {
            site_id: Set(site_id),
            kind: Set(input.kind),
            pattern: Set(pattern.clone()),
            note: Set(note),
            created_by: Set(user_id),
            ..Default::default()
        };

        match model.insert(txn).await {
            Ok(rule) => Ok(rule),
            Err(error) if is_slug_rule_unique_violation(&error) => Err(Error::new(
                "slug rule already exists",
                ErrorType::SlugRuleExists,
            )
            .into()),
            Err(error) => Err(error).or_raise(make_error),
        }
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        slug_rule_id: i64,
    ) -> Result<Option<SlugRuleModel>> {
        let txn = ctx.transaction();
        SlugRule::find_by_id(slug_rule_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to get slug rule ID {}", slug_rule_id),
                    ErrorType::SlugRuleNotFound,
                )
            })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        slug_rule_id: i64,
    ) -> Result<SlugRuleModel> {
        find_or_error!(Self::get_optional(ctx, slug_rule_id), "slug rule", SlugRule)
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<SlugRuleModel>> {
        let txn = ctx.transaction();
        SlugRule::find()
            .filter(
                Condition::all()
                    .add(slug_rule::Column::SiteId.eq(site_id))
                    .add(slug_rule::Column::DeletedAt.is_null()),
            )
            .order_by_asc(slug_rule::Column::SlugRuleId)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to list slug rules for site ID {}", site_id),
                    ErrorType::Site,
                )
            })
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        slug_rule_id: i64,
    ) -> Result<SlugRuleModel> {
        let txn = ctx.transaction();
        let rule = Self::get(ctx, slug_rule_id).await?;
        if rule.deleted_at.is_some() {
            bail!(Error::new(
                format!(
                    "cannot delete slug rule ID {}, is already deleted",
                    slug_rule_id,
                ),
                ErrorType::SlugRuleNotFound,
            ));
        }

        let model = slug_rule::ActiveModel {
            slug_rule_id: Set(slug_rule_id),
            deleted_at: Set(Some(now())),
            ..Default::default()
        };

        model.update(txn).await.or_raise(|| {
            Error::new(
                format!("failed to delete slug rule ID {}", slug_rule_id),
                ErrorType::SlugRuleNotFound,
            )
        })
    }

    pub async fn check_creation_allowed(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        slug: &str,
        user_id: i64,
    ) -> Result<()> {
        if Self::can_bypass(ctx, site_id, user_id).await? {
            return Ok(());
        }

        let rules = Self::list(ctx, site_id).await?;
        if rules.is_empty() {
            return Ok(());
        }

        let mut has_whitelist = false;
        let mut whitelist_allowed = false;

        for rule in &rules {
            let regex = Self::compile_anchored(&rule.pattern)?;
            let matched = regex.is_match(slug);
            match rule.kind {
                SlugRuleKind::Blacklist => {
                    if matched {
                        bail!(Error::new(
                            "page slug is restricted by a site slug rule",
                            ErrorType::PageSlugRuleBlocked,
                        ));
                    }
                }
                SlugRuleKind::Whitelist => {
                    has_whitelist = true;
                    if matched {
                        whitelist_allowed = true;
                    }
                }
            }
        }

        if has_whitelist && !whitelist_allowed {
            bail!(Error::new(
                "page slug is restricted by a site slug rule",
                ErrorType::PageSlugRuleBlocked,
            ));
        }

        Ok(())
    }

    async fn can_bypass(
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
                    "failed to check slug rule bypass permission",
                    ErrorType::Permission,
                )
            })
    }

    async fn check_conflicts(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        pattern: &str,
        exclude_slug_rule_id: Option<i64>,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let result = SlugRule::find()
            .filter(
                Condition::all()
                    .add(slug_rule::Column::SiteId.eq(site_id))
                    .add(slug_rule::Column::Pattern.eq(pattern))
                    .add(slug_rule::Column::DeletedAt.is_null())
                    .add_option(
                        exclude_slug_rule_id
                            .map(|id| slug_rule::Column::SlugRuleId.ne(id)),
                    ),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed conflict check for slug rule '{}' in site ID {}",
                        pattern, site_id,
                    ),
                    ErrorType::Site,
                )
            })?;

        if result.is_some() {
            bail!(Error::new(
                "slug rule already exists",
                ErrorType::SlugRuleExists,
            ));
        }

        Ok(())
    }
}

fn is_slug_rule_unique_violation(error: &sea_orm::DbErr) -> bool {
    error
        .to_string()
        .contains("slug_rule_active_site_pattern_unique_idx")
}
