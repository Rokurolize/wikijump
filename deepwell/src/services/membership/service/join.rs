/*
 * services/membership/service/join.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::super::structs::{
    JoinActorState, JoinMembership, JoinModuleState, MembershipApplicationData,
    MembershipApplicationStatus, MembershipJoinOutcome, MembershipPasswordOutcome,
    MembershipPolicy, SubmitMembershipPassword,
};
use super::MembershipService;
use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{OptionExt, Result, ResultExt};
use crate::models::site::{Entity as Site, Model as SiteModel};
use crate::services::action_throttle::{
    MEMBERSHIP_PASSWORD_THROTTLE, MEMBERSHIP_SELF_JOIN_THROTTLE,
};
use crate::services::relation::{
    CreateSiteMember, GetSiteBan, GetSiteMember, RelationObject, RelationReference,
    SiteMemberAccepted, SiteMemberData,
};
use crate::services::render::{MembershipActionKind, MembershipActionRegistry};
use crate::services::{
    ActionThrottleService, MutationAuthorization, PageRevisionService, PageService,
    PasswordService, RelationService, ServiceContext, TextService,
};
use crate::types::{Action, Permission, Reference, RelationType, Resource};
use sea_orm::{EntityTrait, QuerySelect};

impl MembershipService {
    pub(super) async fn authorize_renderer_action(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        last_revision_id: i64,
        action_kind: MembershipActionKind,
        action_index: usize,
        action_fingerprint: &str,
    ) -> Result<(SiteModel, i64)> {
        let site_id = ctx.request().site_id().or_raise(Self::denied)?;
        let route_page_reference = ctx
            .request()
            .page_reference()
            .or_raise(Self::denied)?
            .clone();
        let route_page = PageService::get(ctx, site_id, route_page_reference)
            .await
            .or_raise(Self::denied)?;
        let actor_user_id = MutationAuthorization::require_permission(
            ctx,
            site_id,
            Some(Reference::Id(route_page.page_id)),
            Permission {
                resource_type: Resource::Page,
                resource_category: Some(Reference::Id(route_page.page_category_id)),
                action: Action::View,
            },
            "use this membership action",
        )
        .await
        .or_raise(Self::denied)?;
        if route_page.page_id != page_id {
            return Err(Self::denied().into());
        }

        let site = Site::find_by_id(site_id)
            .lock_exclusive()
            .one(ctx.transaction())
            .await
            .or_raise(Self::denied)?
            .ok_or_raise(Self::denied)?;
        let Some(page) = PageService::get_direct_optional_for_update(ctx, page_id, false)
            .await
            .or_raise(Self::denied)?
        else {
            return Err(Self::denied().into());
        };
        if page.site_id != site_id
            || page.page_id != route_page.page_id
            || page.latest_revision_id != Some(last_revision_id)
        {
            return Err(Self::denied().into());
        }
        let revision = PageRevisionService::get_latest(ctx, site_id, page.page_id)
            .await
            .or_raise(Self::denied)?;
        if revision.revision_id != last_revision_id {
            return Err(Self::denied().into());
        }
        let source = TextService::get(ctx, &revision.wikitext_hash)
            .await
            .or_raise(Self::denied)?;
        if !MembershipActionRegistry::from_wikidot_source(&source).resolve_kind(
            action_kind,
            action_index,
            action_fingerprint,
        ) {
            return Err(Self::denied().into());
        }

        Ok((site, actor_user_id))
    }

    /// Resolve whether a site allows direct self-join.
    ///
    /// A locally created site is open to self-join unless its settings
    /// enable a gated route instead: membership by application or by
    /// password. Sites imported from Wikidot stay closed, because their
    /// membership belongs to the source wiki, and deleted sites are
    /// always closed.
    pub fn policy(site: &SiteModel) -> MembershipPolicy {
        if site.deleted_at.is_none()
            && !site.from_wikidot
            && !site.membership_by_application
            && !site.membership_by_password
        {
            MembershipPolicy::Open
        } else {
            MembershipPolicy::Closed
        }
    }

    pub const fn join_module_state(actor: JoinActorState) -> JoinModuleState {
        match actor {
            JoinActorState::Anonymous
            | JoinActorState::Eligible
            | JoinActorState::Invited => JoinModuleState::Show,
            JoinActorState::Pending
            | JoinActorState::Member
            | JoinActorState::Banned
            | JoinActorState::Admin => JoinModuleState::Hidden,
        }
    }

    pub const fn join_module_preview_state(actor: JoinActorState) -> JoinModuleState {
        match actor {
            JoinActorState::Member => JoinModuleState::Show,
            actor => Self::join_module_state(actor),
        }
    }

    pub async fn current_application_status(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<Option<MembershipApplicationStatus>> {
        let Some(relation) = RelationService::get_optional(
            ctx,
            RelationReference::Relationship {
                relation_type: RelationType::SiteApplication,
                dest: RelationObject::Site(site_id),
                from: RelationObject::User(user_id),
            },
        )
        .await?
        else {
            return Ok(None);
        };
        let status =
            serde_json::from_value::<MembershipApplicationData>(relation.metadata)
                .map_or(MembershipApplicationStatus::Pending, |data| data.status);
        Ok(Some(status))
    }

    pub async fn actor_state(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: Option<i64>,
    ) -> Result<JoinActorState> {
        let Some(user_id) = user_id else {
            return Ok(JoinActorState::Anonymous);
        };
        if user_id == ADMIN_USER_ID {
            return Ok(JoinActorState::Admin);
        }
        if RelationService::active_site_ban_exists(ctx, GetSiteBan { site_id, user_id })
            .await?
        {
            return Ok(JoinActorState::Banned);
        }
        if RelationService::site_member_exists(ctx, GetSiteMember { site_id, user_id })
            .await?
        {
            return Ok(JoinActorState::Member);
        }
        let application_status =
            Self::current_application_status(ctx, site_id, user_id).await?;
        Ok(match application_status {
            Some(MembershipApplicationStatus::Pending)
            | Some(MembershipApplicationStatus::Accepted) => JoinActorState::Pending,
            Some(MembershipApplicationStatus::Declined)
            | Some(MembershipApplicationStatus::Withdrawn)
            | None => JoinActorState::Eligible,
        })
    }

    pub async fn join(
        ctx: &ServiceContext<'_>,
        input: JoinMembership,
    ) -> Result<MembershipJoinOutcome> {
        let (site, actor_user_id) = Self::authorize_renderer_action(
            ctx,
            input.page_id,
            input.last_revision_id,
            MembershipActionKind::Join,
            input.action_index,
            &input.action_fingerprint,
        )
        .await?;
        let site_id = site.site_id;
        if Self::policy(&site) != MembershipPolicy::Open {
            return Err(Self::denied().into());
        }

        if !ActionThrottleService::consume(
            ctx,
            MEMBERSHIP_SELF_JOIN_THROTTLE,
            site_id,
            actor_user_id,
        )
        .await
        .or_raise(Self::denied)?
        {
            return Err(Self::denied().into());
        }

        match Self::actor_state(ctx, site_id, Some(actor_user_id)).await? {
            JoinActorState::Member | JoinActorState::Admin => {
                return Ok(MembershipJoinOutcome::AlreadyMember);
            }
            JoinActorState::Eligible | JoinActorState::Invited => {}
            JoinActorState::Anonymous
            | JoinActorState::Pending
            | JoinActorState::Banned => return Err(Self::denied().into()),
        }

        RelationService::create_site_member(
            ctx,
            CreateSiteMember {
                site_id,
                user_id: actor_user_id,
                metadata: SiteMemberData {
                    accepted: SiteMemberAccepted::SelfJoined,
                },
                created_by: actor_user_id,
            },
            input.ip_address,
        )
        .await
        .or_raise(Self::denied)?;
        Ok(MembershipJoinOutcome::Joined)
    }

    pub async fn submit_password(
        ctx: &ServiceContext<'_>,
        input: SubmitMembershipPassword,
    ) -> Result<MembershipPasswordOutcome> {
        let (site, actor_user_id) = Self::authorize_renderer_action(
            ctx,
            input.page_id,
            input.last_revision_id,
            MembershipActionKind::Password,
            input.action_index,
            &input.action_fingerprint,
        )
        .await?;
        let site_id = site.site_id;
        if !site.membership_by_password {
            return Err(Self::denied().into());
        }

        if !ActionThrottleService::consume(
            ctx,
            MEMBERSHIP_PASSWORD_THROTTLE,
            site_id,
            actor_user_id,
        )
        .await
        .or_raise(Self::denied)?
        {
            return Err(Self::denied().into());
        }
        if RelationService::site_member_exists(
            ctx,
            GetSiteMember {
                site_id,
                user_id: actor_user_id,
            },
        )
        .await?
        {
            return Ok(MembershipPasswordOutcome::AlreadyMember);
        }
        if RelationService::active_site_ban_exists(
            ctx,
            GetSiteBan {
                site_id,
                user_id: actor_user_id,
            },
        )
        .await?
        {
            return Err(Self::denied().into());
        }
        let Some(password_hash) = site.membership_password_hash.as_deref() else {
            return Err(Self::denied().into());
        };
        if PasswordService::verify_no_sleep(ctx, &input.password, password_hash)
            .await
            .is_err()
        {
            return Ok(MembershipPasswordOutcome::WrongPassword);
        }

        RelationService::create_site_member(
            ctx,
            CreateSiteMember {
                site_id,
                user_id: actor_user_id,
                metadata: SiteMemberData {
                    accepted: SiteMemberAccepted::Password,
                },
                created_by: actor_user_id,
            },
            input.ip_address,
        )
        .await
        .or_raise(Self::denied)?;

        let application = RelationReference::Relationship {
            relation_type: RelationType::SiteApplication,
            dest: RelationObject::Site(site_id),
            from: RelationObject::User(actor_user_id),
        };
        if RelationService::exists(ctx, application).await? {
            RelationService::remove(ctx, application, actor_user_id)
                .await
                .or_raise(Self::denied)?;
        }
        Ok(MembershipPasswordOutcome::Joined)
    }
}

#[cfg(test)]
mod tests;
