use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::models::slug_rule::Model as SlugRuleModel;
use crate::services::MutationAuthorization;
use crate::services::audit::{AuditEvent, AuditService, SlugRuleAuditRule};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::slug_rule::{CreateSlugRule, SlugRuleService};
use crate::types::{Action, Permission, Resource, SlugRuleKind};
use sea_orm::entity::prelude::TimeDateTimeWithTimeZone;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Deserialize, Debug)]
struct SlugRuleCreateInput {
    site_id: i64,
    kind: SlugRuleKind,
    pattern: String,
    #[serde(default)]
    note: Option<String>,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug)]
struct SlugRuleDeleteInput {
    slug_rule_id: i64,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug)]
struct SlugRuleListInput {
    site_id: i64,
}

#[derive(Serialize, Debug, Clone)]
pub struct SlugRuleOutput {
    pub slug_rule_id: i64,
    pub site_id: i64,
    pub kind: SlugRuleKind,
    pub pattern: String,
    pub note: Option<String>,
    pub created_by: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub deleted_at: Option<TimeDateTimeWithTimeZone>,
}

impl From<SlugRuleModel> for SlugRuleOutput {
    fn from(rule: SlugRuleModel) -> Self {
        SlugRuleOutput {
            slug_rule_id: rule.slug_rule_id,
            site_id: rule.site_id,
            kind: rule.kind,
            pattern: rule.pattern,
            note: rule.note,
            created_by: rule.created_by,
            created_at: rule.created_at,
            deleted_at: rule.deleted_at,
        }
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct SlugRuleListOutput {
    pub rules: Vec<SlugRuleOutput>,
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

pub async fn slug_rule_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SlugRuleListOutput> {
    let input: SlugRuleListInput = parse!(params, SlugRule);
    require_site_admin_authority(ctx, input.site_id, "read slug rules").await?;

    let rules = SlugRuleService::list(ctx, input.site_id).await?;
    Ok(SlugRuleListOutput {
        rules: rules.into_iter().map(SlugRuleOutput::from).collect(),
    })
}

pub async fn slug_rule_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SlugRuleOutput> {
    let input: SlugRuleCreateInput = parse!(params, SlugRule);
    let actor_user_id =
        require_site_admin_authority(ctx, input.site_id, "manage slug rules").await?;

    let rule = SlugRuleService::create(
        ctx,
        input.site_id,
        actor_user_id,
        CreateSlugRule {
            kind: input.kind,
            pattern: input.pattern,
            note: input.note,
        },
    )
    .await?;

    AuditService::log(
        ctx,
        input.ip_address,
        AuditEvent::SlugRuleCreate {
            user_id: actor_user_id,
            site_id: rule.site_id,
            slug_rule_id: rule.slug_rule_id,
            after: SlugRuleAuditRule::from(&rule),
        },
    )
    .await?;

    Ok(rule.into())
}

pub async fn slug_rule_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SlugRuleOutput> {
    let input: SlugRuleDeleteInput = parse!(params, SlugRule);
    MutationAuthorization::require_authenticated(ctx, "manage slug rules")?;

    let before = SlugRuleService::get(ctx, input.slug_rule_id).await?;
    let actor_user_id =
        require_site_admin_authority(ctx, before.site_id, "manage slug rules").await?;
    let before_audit = SlugRuleAuditRule::from(&before);

    let rule = SlugRuleService::delete(ctx, input.slug_rule_id).await?;

    AuditService::log(
        ctx,
        input.ip_address,
        AuditEvent::SlugRuleDelete {
            user_id: actor_user_id,
            site_id: rule.site_id,
            slug_rule_id: rule.slug_rule_id,
            before: before_audit,
            after: SlugRuleAuditRule::from(&rule),
        },
    )
    .await?;

    Ok(rule.into())
}
