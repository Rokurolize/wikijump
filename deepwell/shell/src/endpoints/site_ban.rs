/*
 * endpoints/site_ban.rs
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

use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::models::relation::Model as RelationModel;
use crate::services::MutationAuthorization;
use crate::services::action_throttle::{
    ActionThrottleService, BAN_SEARCH_LOOKUP_THROTTLE, SITE_BAN_BATCH_THROTTLE,
};
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::permission::PermissionService;
use crate::services::relation::{
    CreateSiteBan, CreateSiteBanBatch, GetSiteBan, GetSiteMember, RemoveSiteBan,
    RemoveSiteBanBatch, RemoveSiteBanSync, RemoveSiteBanSyncOutput, SetSiteBanSync,
    SiteBanBatchResult, SiteBanData, SiteBanRemoveBatchResult, SiteBanSyncConfig,
    SiteBanSyncOutput, SiteBanSyncSummary,
};
use crate::services::user::User;
use crate::types::{Action, Permission, Reference, Resource};
use crate::utils::now;
use std::borrow::Cow;
use std::net::IpAddr;

async fn authorize_site_ban_mutation(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    submitted_actor_user_id: i64,
    action: &str,
) -> Result<()> {
    MutationAuthorization::require_matching_actor(ctx, submitted_actor_user_id, action)?;
    let site = SiteService::get(ctx, Reference::Id(site_id))
        .await
        .or_raise(|| {
            Error::new(
                "failed to validate the site for a site-ban mutation",
                ErrorType::SiteBanRelation,
            )
        })?;
    if site.deleted_at.is_some() {
        return Err(Error::new("site does not exist", ErrorType::SiteNotFound).into());
    }
    MutationAuthorization::require_permission(
        ctx,
        site_id,
        None,
        Permission {
            resource_type: Resource::Role,
            resource_category: None,
            action: Action::Assign,
        },
        action,
    )
    .await?;
    Ok(())
}

async fn require_active_site_ban_target(
    ctx: &ServiceContext<'_>,
    target_user_id: i64,
) -> Result<()> {
    let target = UserService::get(ctx, Reference::Id(target_user_id))
        .await
        .or_raise(|| {
            Error::new(
                "failed to validate the target user for a site-ban mutation",
                ErrorType::SiteBanRelation,
            )
        })?;
    let target_is_active = match target {
        User::Wikijump(user) => user.deleted_at.is_none(),
        User::Wikidot(user) => !user.is_deleted,
    };
    if !target_is_active {
        return Err(Error::new("user does not exist", ErrorType::UserNotFound).into());
    }
    Ok(())
}

#[derive(Deserialize, Debug, Clone)]
struct CreateSiteBanInput {
    site_id: i64,
    user_id: i64,
    metadata: SiteBanData,
    created_by: i64,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
struct CreateSiteBanBatchInput {
    #[serde(flatten)]
    input: CreateSiteBanBatch,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
struct RemoveSiteBanBatchInput {
    #[serde(flatten)]
    input: RemoveSiteBanBatch,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
struct SiteBanSyncGetInput {
    site_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
struct SiteBanSyncRunInput {
    target_site_id: i64,
    actor_user_id: i64,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
struct RemoveSiteBanInput {
    site_id: i64,
    user_id: i64,
    removed_by: i64,
    reason: String,
    ip_address: IpAddr,
}

pub async fn site_ban_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<RelationModel>> {
    let input: GetSiteBan = parse!(params, SiteBanRelation);
    let user_id = input.user_id;
    let site_id = input.site_id;
    let actor = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            "user does not have permission to view site ban data",
            ErrorType::PermissionDenied,
        )
    })?;
    let staff = actor == ADMIN_USER_ID
        || PermissionService::check_user_can_access_admin(ctx, Some(actor), site_id)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check permission to view site ban data",
                    ErrorType::SiteBanRelation,
                )
            })?;

    if !staff && actor != user_id {
        return Err(Error::new(
            "user does not have permission to view site ban data",
            ErrorType::PermissionDenied,
        )
        .into());
    }

    let mut relation = RelationService::get_optional_site_ban(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to get site ban data for user ID {} on site ID {}",
                    user_id, site_id,
                ),
                ErrorType::SiteBanRelation,
            )
        })?;
    if !staff && let Some(model) = relation.as_mut() {
        let make_error = || {
            Error::new(
                "failed to redact site ban data for non-staff subject access",
                ErrorType::SiteBanRelation,
            )
        };
        let mut metadata: SiteBanData =
            serde_json::from_value(model.metadata.clone()).or_raise(make_error)?;
        metadata.private_reason.clear();
        model.metadata = serde_json::to_value(metadata).or_raise(make_error)?;
    }
    Ok(relation)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WikidotBanSearchModuleInput {
    site_id: i64,
    user: String,
    ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "snake_case")]
pub struct WikidotBanSearchModuleOutput {
    pub status: String,
    pub outcome: String,
    pub public_reason: Option<String>,
}

pub async fn wikidot_ban_search_module(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<WikidotBanSearchModuleOutput> {
    let input: WikidotBanSearchModuleInput = parse!(params, SiteBanRelation);
    let make_error = || {
        Error::new(
            "failed to perform ban-search lookup",
            ErrorType::SiteBanRelation,
        )
    };
    let actor_user_id = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            "ban search requires authentication",
            ErrorType::NotAuthenticated,
        )
    })?;
    let query = input.user.trim();
    if query.is_empty()
        || query.chars().count() > 128
        || query
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, ',' | '*' | '?'))
    {
        bail!(Error::new(
            "ban search requires exactly one nonempty user name of at most 128 characters",
            ErrorType::BadRequest,
        ));
    }

    let allowed = ActionThrottleService::consume(
        ctx,
        BAN_SEARCH_LOOKUP_THROTTLE,
        input.site_id,
        actor_user_id,
    )
    .await
    .or_raise(make_error)?;
    if !allowed {
        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::BanSearchLookup {
                site_id: input.site_id,
                actor_user_id,
                subject_user_id: None,
                outcome: "rate_limited",
            },
        )
        .await
        .or_raise(make_error)?;
        return Ok(WikidotBanSearchModuleOutput {
            status: str!("ok"),
            outcome: str!("rate_limited"),
            public_reason: None,
        });
    }

    let site = SiteService::get(ctx, Reference::Id(input.site_id))
        .await
        .or_raise(make_error)?;
    if !site.ban_search_enabled {
        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::BanSearchLookup {
                site_id: input.site_id,
                actor_user_id,
                subject_user_id: None,
                outcome: "unavailable",
            },
        )
        .await
        .or_raise(make_error)?;
        return Ok(WikidotBanSearchModuleOutput {
            status: str!("ok"),
            outcome: str!("unavailable"),
            public_reason: None,
        });
    }

    let target = UserService::get_optional(ctx, Reference::Slug(Cow::Borrowed(query)))
        .await
        .or_raise(make_error)?;
    let active_target = target.and_then(|user| {
        let active = match &user {
            User::Wikijump(model) => model.deleted_at.is_none(),
            User::Wikidot(model) => !model.is_deleted,
        };
        active.then_some(user)
    });
    let subject_user_id = active_target.as_ref().map(|user| user.user_id());
    let mut outcome = "guest";
    let mut public_reason = None;

    if let Some(user_id) = subject_user_id {
        if let Some(ban) = RelationService::get_optional_site_ban(
            ctx,
            GetSiteBan {
                site_id: input.site_id,
                user_id,
            },
        )
        .await
        .or_raise(make_error)?
        {
            let metadata: SiteBanData =
                serde_json::from_value(ban.metadata).or_raise(make_error)?;
            let active = metadata
                .banned_until
                .is_none_or(|banned_until| banned_until >= now().date());
            if active {
                outcome = "banned";
                if !metadata.public_reason.is_empty() {
                    public_reason = Some(metadata.public_reason);
                }
            }
        }

        if outcome != "banned"
            && RelationService::get_optional_site_member(
                ctx,
                GetSiteMember {
                    site_id: input.site_id,
                    user_id,
                },
            )
            .await
            .or_raise(make_error)?
            .is_some()
        {
            outcome = "member";
        }
    }

    AuditService::log(
        ctx,
        input.ip_address,
        AuditEvent::BanSearchLookup {
            site_id: input.site_id,
            actor_user_id,
            subject_user_id,
            outcome,
        },
    )
    .await
    .or_raise(make_error)?;

    Ok(WikidotBanSearchModuleOutput {
        status: str!("ok"),
        outcome: str!(outcome),
        public_reason,
    })
}

pub async fn site_ban_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let CreateSiteBanInput {
        site_id,
        user_id,
        metadata,
        created_by,
        ip_address,
    } = parse!(params, SiteBanRelation);

    authorize_site_ban_mutation(ctx, site_id, created_by, "create a site ban").await?;
    require_active_site_ban_target(ctx, user_id).await?;

    RelationService::create_site_ban(
        ctx,
        CreateSiteBan {
            site_id,
            user_id,
            metadata,
            created_by,
        },
        ip_address,
    )
    .await
    .or_raise(|| {
        Error::new(
            format!("failed to ban user ID {} from site ID {}", user_id, site_id),
            ErrorType::SiteBanRelation,
        )
    })
}

pub async fn site_ban_set_batch(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteBanBatchResult> {
    let CreateSiteBanBatchInput { input, ip_address } = parse!(params, SiteBanRelation);
    RelationService::validate_site_ban_batch_user_ids(&input.user_ids)?;
    authorize_site_ban_mutation(ctx, input.site_id, input.created_by, "create site bans")
        .await?;

    if !ActionThrottleService::consume(
        ctx,
        SITE_BAN_BATCH_THROTTLE,
        input.site_id,
        input.created_by,
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check site-ban batch rate limit",
            ErrorType::SiteBanRelation,
        )
    })? {
        return Err(
            Error::new("too many site-ban batches", ErrorType::RateLimited).into(),
        );
    }

    let site_id = input.site_id;
    RelationService::create_site_ban_batch(ctx, input, ip_address)
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to create batch bans for site ID {}", site_id),
                ErrorType::SiteBanRelation,
            )
        })
}

pub async fn site_ban_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<RelationModel> {
    let RemoveSiteBanInput {
        site_id,
        user_id,
        removed_by,
        reason,
        ip_address,
    } = parse!(params, SiteBanRelation);

    authorize_site_ban_mutation(ctx, site_id, removed_by, "remove a site ban").await?;

    RelationService::remove_site_ban(
        ctx,
        RemoveSiteBan {
            site_id,
            user_id,
            removed_by,
        },
        ip_address,
        &reason,
    )
    .await
    .or_raise(|| {
        Error::new(
            format!(
                "failed to remove site ban for user ID {} from site ID {}",
                user_id, site_id,
            ),
            ErrorType::SiteBanRelation,
        )
    })
}

pub async fn site_ban_remove_batch(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteBanRemoveBatchResult> {
    let RemoveSiteBanBatchInput { input, ip_address } = parse!(params, SiteBanRelation);
    RelationService::validate_site_ban_batch_user_ids(&input.user_ids)?;
    authorize_site_ban_mutation(ctx, input.site_id, input.removed_by, "remove site bans")
        .await?;

    if !ActionThrottleService::consume(
        ctx,
        SITE_BAN_BATCH_THROTTLE,
        input.site_id,
        input.removed_by,
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check site-ban batch rate limit",
            ErrorType::SiteBanRelation,
        )
    })? {
        return Err(
            Error::new("too many site-ban batches", ErrorType::RateLimited).into(),
        );
    }

    let site_id = input.site_id;
    RelationService::remove_site_ban_batch(ctx, input, ip_address)
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to remove batch bans for site ID {site_id}"),
                ErrorType::SiteBanRelation,
            )
        })
}

pub async fn site_ban_sync_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<SiteBanSyncConfig>> {
    let SiteBanSyncGetInput { site_id } = parse!(params, SiteBanRelation);
    let actor = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            "viewing ban sync configuration requires authentication",
            ErrorType::NotAuthenticated,
        )
    })?;
    let staff = actor == ADMIN_USER_ID
        || PermissionService::check_user_can_access_admin(ctx, Some(actor), site_id)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check permission to view ban sync configuration",
                    ErrorType::SiteBanRelation,
                )
            })?;
    if !staff {
        return Err(Error::new(
            "user does not have permission to view ban sync configuration",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    RelationService::get_site_ban_sync(ctx, site_id).await
}

pub async fn site_ban_sync_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteBanSyncOutput> {
    let input: SetSiteBanSync = parse!(params, SiteBanRelation);
    authorize_site_ban_mutation(
        ctx,
        input.target_site_id,
        input.actor_user_id,
        "configure ban list synchronization",
    )
    .await?;
    authorize_site_ban_mutation(
        ctx,
        input.source_site_id,
        input.actor_user_id,
        "read source site ban list for synchronization",
    )
    .await?;
    RelationService::set_site_ban_sync(ctx, input).await
}

pub async fn site_ban_sync_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<RemoveSiteBanSyncOutput> {
    let input: RemoveSiteBanSync = parse!(params, SiteBanRelation);
    authorize_site_ban_mutation(
        ctx,
        input.target_site_id,
        input.actor_user_id,
        "remove ban list synchronization",
    )
    .await?;
    RelationService::remove_site_ban_sync(ctx, input).await
}

pub async fn site_ban_sync_run(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SiteBanSyncSummary> {
    let input: SiteBanSyncRunInput = parse!(params, SiteBanRelation);
    authorize_site_ban_mutation(
        ctx,
        input.target_site_id,
        input.actor_user_id,
        "synchronize ban list",
    )
    .await?;
    RelationService::sync_site_bans_from_source(
        ctx,
        input.target_site_id,
        input.actor_user_id,
        input.ip_address,
    )
    .await
}
