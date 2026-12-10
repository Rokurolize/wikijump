use super::prelude::*;
use crate::services::{
    CreateSiteUsernameRule, MutationAuthorization, SiteUsernameRuleService,
    SiteUsernameRuleView, UsernameRuleMatchKind,
};
use crate::types::{Action, Permission, Resource};
use std::net::IpAddr;

#[derive(Deserialize, Debug, Clone)]
struct ListSiteUsernameRulesInput {
    site_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
struct CreateSiteUsernameRuleInput {
    site_id: i64,
    match_kind: UsernameRuleMatchKind,
    pattern: String,
    #[serde(default)]
    case_sensitive: bool,
    reason: String,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
struct DeleteSiteUsernameRuleInput {
    site_id: i64,
    rule_id: i64,
    ip_address: IpAddr,
}

async fn require_site_username_rule_permission(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    action: &str,
) -> Result<i64> {
    let actor_user_id = MutationAuthorization::require_authenticated(ctx, action)?;
    MutationAuthorization::require_permission(
        ctx,
        site_id,
        None,
        Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::Edit,
        },
        action,
    )
    .await?;
    Ok(actor_user_id)
}

pub async fn site_username_rule_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<SiteUsernameRuleView>> {
    let input: ListSiteUsernameRulesInput = parse!(params, BadRequest);
    require_site_username_rule_permission(ctx, input.site_id, "list site username rules")
        .await?;
    SiteUsernameRuleService::list(ctx, input.site_id).await
}

pub async fn site_username_rule_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteUsernameRuleView> {
    let input: CreateSiteUsernameRuleInput = parse!(params, BadRequest);
    let actor_user_id = require_site_username_rule_permission(
        ctx,
        input.site_id,
        "create site username rule",
    )
    .await?;
    SiteUsernameRuleService::create(
        ctx,
        CreateSiteUsernameRule {
            site_id: input.site_id,
            match_kind: input.match_kind,
            pattern: input.pattern,
            case_sensitive: input.case_sensitive,
            reason: input.reason,
            created_by: actor_user_id,
        },
        input.ip_address,
    )
    .await
}

pub async fn site_username_rule_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: DeleteSiteUsernameRuleInput = parse!(params, BadRequest);
    let actor_user_id = require_site_username_rule_permission(
        ctx,
        input.site_id,
        "delete site username rule",
    )
    .await?;
    SiteUsernameRuleService::delete(
        ctx,
        input.site_id,
        input.rule_id,
        actor_user_id,
        input.ip_address,
    )
    .await
}
