use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::models::content_rule::Model as ContentRuleModel;
use crate::services::MutationAuthorization;
use crate::services::content_rule::{
    ContentRuleService, ContentRuleViolation, CreateContentRule,
};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::types::{Action, ContentRuleKind, Permission, Resource};
use crate::utils::get_category_name;
use sea_orm::entity::prelude::TimeDateTimeWithTimeZone;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Debug)]
struct ContentRuleCreateInput {
    site_id: i64,
    #[serde(default)]
    category_slug: Option<String>,
    kind: ContentRuleKind,
    pattern: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default = "default_staff_bypass")]
    staff_bypass: bool,
}

const fn default_staff_bypass() -> bool {
    true
}

#[derive(Deserialize, Debug)]
struct ContentRuleDeleteInput {
    content_rule_id: i64,
}

#[derive(Deserialize, Debug)]
struct ContentRuleListInput {
    site_id: i64,
}

#[derive(Deserialize, Debug)]
struct ContentRuleCheckInput {
    site_id: i64,
    slug: String,
    wikitext: String,
    user_id: i64,
}

#[derive(Serialize, Debug, Clone)]
pub struct ContentRuleOutput {
    pub content_rule_id: i64,
    pub site_id: i64,
    pub category_slug: Option<String>,
    pub kind: ContentRuleKind,
    pub pattern: String,
    pub description: Option<String>,
    pub staff_bypass: bool,
    pub created_by: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub deleted_at: Option<TimeDateTimeWithTimeZone>,
}

impl From<ContentRuleModel> for ContentRuleOutput {
    fn from(rule: ContentRuleModel) -> Self {
        ContentRuleOutput {
            content_rule_id: rule.content_rule_id,
            site_id: rule.site_id,
            category_slug: rule.category_slug,
            kind: rule.kind,
            pattern: rule.pattern,
            description: rule.description,
            staff_bypass: rule.staff_bypass,
            created_by: rule.created_by,
            created_at: rule.created_at,
            deleted_at: rule.deleted_at,
        }
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct ContentRuleListOutput {
    pub rules: Vec<ContentRuleOutput>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ContentRuleCheckOutput {
    pub allowed: bool,
    pub violations: Vec<ContentRuleViolation>,
}

async fn require_site_admin_authority(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    action: &str,
) -> Result<i64> {
    let actor_user_id = MutationAuthorization::require_authenticated(ctx, action)?;
    if actor_user_id == ADMIN_USER_ID {
        return Ok(actor_user_id);
    }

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

pub async fn content_rule_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ContentRuleListOutput> {
    let input: ContentRuleListInput = parse!(params, ContentRule);
    require_site_admin_authority(ctx, input.site_id, "read content rules").await?;

    let rules = ContentRuleService::list(ctx, input.site_id).await?;
    Ok(ContentRuleListOutput {
        rules: rules.into_iter().map(ContentRuleOutput::from).collect(),
    })
}

pub async fn content_rule_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ContentRuleOutput> {
    let input: ContentRuleCreateInput = parse!(params, ContentRule);
    let actor_user_id =
        require_site_admin_authority(ctx, input.site_id, "create content rules").await?;

    let rule = ContentRuleService::create(
        ctx,
        input.site_id,
        actor_user_id,
        CreateContentRule {
            category_slug: input.category_slug,
            kind: input.kind,
            pattern: input.pattern,
            description: input.description,
            staff_bypass: input.staff_bypass,
        },
    )
    .await?;
    Ok(ContentRuleOutput::from(rule))
}

pub async fn content_rule_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ContentRuleOutput> {
    let input: ContentRuleDeleteInput = parse!(params, ContentRule);
    let existing = ContentRuleService::get(ctx, input.content_rule_id).await?;
    require_site_admin_authority(ctx, existing.site_id, "delete content rules").await?;

    let deleted = ContentRuleService::delete(ctx, input.content_rule_id).await?;
    Ok(ContentRuleOutput::from(deleted))
}

pub async fn content_rule_check(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ContentRuleCheckOutput> {
    let input: ContentRuleCheckInput = parse!(params, ContentRule);
    let category_slug = get_category_name(&input.slug);
    let violations = ContentRuleService::check_violations(
        ctx,
        input.site_id,
        &input.slug,
        category_slug,
        &input.wikitext,
        input.user_id,
    )
    .await?;
    Ok(ContentRuleCheckOutput {
        allowed: violations.is_empty(),
        violations,
    })
}
