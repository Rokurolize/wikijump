/*
 * services/membership/service.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::structs::{
    AcceptMembershipEmailInvitation, AgeRequirementBanReevaluationResult,
    AgeRequirementBanUpdate, AgeRequirementBanView, ApplicationPreviousAttemptView,
    ApplicationPreviousUsernameView, ApplicationRevocationView, ApplicationSiteBanView,
    CreateMembershipEmailInvitation, JoinActorState, JoinMembership, JoinModuleState,
    ListSiteMembers, MembershipApplicationData, MembershipApplicationOutcome,
    MembershipApplicationReviewDecision, MembershipApplicationStatus,
    MembershipApplicationUserHistory, MembershipApplicationView,
    MembershipEmailInvitationListView, MembershipEmailInvitationOutcome,
    MembershipEmailInvitationView, MembershipHistoryEntry, MembershipHistoryView,
    MembershipJoinOutcome, MembershipPasswordOutcome, MembershipPolicy,
    PromoteSiteMember, PromoteSiteMemberOutput, ReviewMembershipApplication,
    SiteMemberListView, SiteMemberRoleView, SiteMemberView, SubmitMembershipApplication,
    SubmitMembershipPassword,
};
use crate::constants::{ADMIN_USER_ID, SYSTEM_IP_ADDRESS, SYSTEM_USER_ID};
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::relation::{self, Entity as RelationEntry};
use crate::models::role::{self, Entity as Role};
use crate::models::site as site_model;
use crate::models::site::{Entity as Site, Model as SiteModel};
use crate::models::user_role::{self, Entity as UserRole};
use crate::services::action_throttle::{
    MEMBERSHIP_PASSWORD_THROTTLE, MEMBERSHIP_SELF_JOIN_THROTTLE,
};
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::relation::{
    CreateSiteBan, CreateSiteMember, GetSiteBan, GetSiteMember, RelationDirection,
    RelationObject, RelationReference, RemoveSiteBan, SiteBanData, SiteMemberAccepted,
    SiteMemberData, SiteMemberRemovalKind, SiteMemberStoredMetadata,
    relation_type_condition,
};
use crate::services::render::{MembershipActionKind, MembershipActionRegistry};
use crate::services::role::{
    GrantUserRoleInput, RoleService, is_staff_role_name,
    normalize_role_name_for_reservation, user_has_staff_designation,
};
use crate::services::user::User;
use crate::services::{
    ActionThrottleService, MutationAuthorization, PageRevisionService, PageService,
    PasswordService, RelationService, ServiceContext, TextService, UserService,
};
use crate::types::{Action, Permission, Reference, RelationType, Resource};
use crate::utils::{normalize_slug_without_category_separator, now};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, FromQueryResult,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Statement, Value,
};
use sha2::{Digest, Sha256};
use std::net::IpAddr;
use time::{Date, Duration, Month, OffsetDateTime};
use uuid::Uuid;

const EMAIL_INVITATION_TOKEN_HEX_LENGTH: usize = 20;
pub const MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS: usize = 2_000;
pub const MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS: usize = 2_000;
pub const MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS: usize = 200;
pub const MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS: usize =
    MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS;
pub const MIN_MEMBERSHIP_MINIMUM_AGE: i16 = 1;
pub const MAX_MEMBERSHIP_MINIMUM_AGE: i16 = 120;
pub const MAX_MEMBERSHIP_APPLICATION_COOLDOWN_DAYS: i32 = 3_650;
pub const MAX_MEMBERSHIP_APPLICATION_INSTRUCTIONS_CHARS: usize = 4_000;
pub const DEFAULT_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE: &str = "Your application was automatically declined because it did not include the required site passcode.";

fn normalize_passcode_match_text(text: &str) -> String {
    text.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn normalize_promotion_role_name(role_name: &str) -> Result<String> {
    let normalized = normalize_role_name_for_reservation(role_name);
    if normalized.is_empty() {
        bail!(Error::new(
            "role name for member promotion cannot be empty",
            ErrorType::BadRequest,
        ));
    }
    Ok(normalized)
}

#[derive(Debug, FromQueryResult)]
struct EmailInvitationRow {
    invitation_id: i64,
    site_id: i64,
    sender_user_id: i64,
    recipient_name: String,
    email: String,
}

#[derive(Debug, FromQueryResult)]
struct EmailInvitationCreatedRow {
    invitation_id: i64,
}

#[derive(Debug, FromQueryResult)]
struct MemberSearchNormalizedRow {
    normalized: String,
}

#[derive(Debug, FromQueryResult)]
struct MemberSearchCountRow {
    total: i64,
}

#[derive(Debug, FromQueryResult)]
struct MemberSearchRelationRow {
    relation_id: i64,
}

const MEMBER_SEARCH_MATCHED_CTE: &str = r#"
WITH matched AS (
    SELECT r.relation_id, r.created_at
    FROM "user" AS wj
    JOIN relation AS r
      ON r.from_id = wj.user_id
     AND r.relation_type IN ('member', 'site-member')
     AND r.dest_type = 'site'
     AND r.dest_id = $1
     AND r.from_type = 'user'
     AND r.overwritten_at IS NULL
     AND r.deleted_at IS NULL
     AND ($6::BIGINT IS NULL OR r.from_id = $6)
    WHERE ($2::TEXT IS NOT NULL AND wj.slug = $2)
       OR ($3::TEXT IS NOT NULL AND wj.slug LIKE $3 ESCAPE '\')
       OR lower(normalize(wj.name, nfkc)) LIKE $4 ESCAPE '\'
    UNION ALL
    SELECT r.relation_id, r.created_at
    FROM wikidot_user AS wdu
    JOIN relation AS r
      ON r.from_id = wdu.user_id::BIGINT
     AND r.relation_type IN ('member', 'site-member')
     AND r.dest_type = 'site'
     AND r.dest_id = $1
     AND r.from_type = 'user'
     AND r.overwritten_at IS NULL
     AND r.deleted_at IS NULL
     AND ($6::BIGINT IS NULL OR r.from_id = $6)
    WHERE NOT EXISTS (
        SELECT 1
        FROM "user" AS wj_existing
        WHERE wj_existing.user_id = r.from_id
    )
      AND (
        ($2::TEXT IS NOT NULL AND wdu.slug = $2)
        OR ($3::TEXT IS NOT NULL AND wdu.slug LIKE $3 ESCAPE '\')
        OR lower(normalize(wdu.name, nfkc)) LIKE $4 ESCAPE '\'
      )
    UNION ALL
    SELECT r.relation_id, r.created_at
    FROM relation AS r
    WHERE $5::BIGINT IS NOT NULL
      AND r.from_id = $5
      AND r.relation_type IN ('member', 'site-member')
      AND r.dest_type = 'site'
      AND r.dest_id = $1
      AND r.from_type = 'user'
      AND r.overwritten_at IS NULL
      AND r.deleted_at IS NULL
      AND ($6::BIGINT IS NULL OR r.from_id = $6)
), unique_matches AS (
    SELECT DISTINCT relation_id, created_at
    FROM matched
)
"#;

fn escape_member_search_like_literal(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

#[derive(Debug)]
pub struct MembershipService;

impl MembershipService {
    fn email_invitation_token_digest(token: &str) -> String {
        hex::encode(Sha256::digest(token.as_bytes()))
    }

    fn generate_email_invitation_token() -> String {
        let uuid = Uuid::new_v4().simple().to_string();
        uuid[..EMAIL_INVITATION_TOKEN_HEX_LENGTH].to_owned()
    }

    pub async fn create_email_invitation(
        ctx: &ServiceContext<'_>,
        input: CreateMembershipEmailInvitation<'_>,
    ) -> Result<(i64, String)> {
        let email = input.email.trim();
        let recipient_name = input.recipient_name.trim();
        if email.is_empty() || recipient_name.is_empty() {
            return Err(Error::new(
                "membership email invitation requires recipient identity",
                ErrorType::BadRequest,
            )
            .into());
        }
        if let Some(recipient) =
            UserService::get_real_optional_by_email(ctx, email).await?
        {
            RelationService::check_user_block(
                ctx,
                input.sender_user_id,
                recipient.user_id,
                "invite",
            )
            .await?;
        }
        let token = Self::generate_email_invitation_token();
        let digest = Self::email_invitation_token_digest(&token);
        let transaction = ctx.transaction();
        let row =
            EmailInvitationCreatedRow::find_by_statement(Statement::from_sql_and_values(
                transaction.get_database_backend(),
                r#"
INSERT INTO membership_email_invitation (
    site_id,
    sender_user_id,
    token_digest,
    email,
    recipient_name,
    message,
    to_contacts
)
VALUES ($1, $2, $3, $4, $5, $6, $7)
RETURNING invitation_id
                "#,
                [
                    Value::from(input.site_id),
                    Value::from(input.sender_user_id),
                    Value::from(digest),
                    Value::from(email.to_owned()),
                    Value::from(recipient_name.to_owned()),
                    Value::from(input.message.to_owned()),
                    Value::from(input.to_contacts),
                ],
            ))
            .one(transaction)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to create membership email invitation",
                    ErrorType::SiteMembership,
                )
            })?
            .ok_or_raise(|| {
                Error::new(
                    "membership email invitation insert returned no row",
                    ErrorType::SiteMembership,
                )
            })?;
        Ok((row.invitation_id, token))
    }

    async fn email_invitation_row(
        ctx: &ServiceContext<'_>,
        token: &str,
        lock: bool,
    ) -> Result<Option<EmailInvitationRow>> {
        if token.len() != EMAIL_INVITATION_TOKEN_HEX_LENGTH
            || !token.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Ok(None);
        }
        let transaction = ctx.transaction();
        let sql = if lock {
            concat!(
                "SELECT invitation_id, site_id, sender_user_id, recipient_name, email ",
                "FROM membership_email_invitation ",
                "WHERE token_digest = $1 AND accepted = FALSE FOR UPDATE",
            )
        } else {
            concat!(
                "SELECT invitation_id, site_id, sender_user_id, recipient_name, email ",
                "FROM membership_email_invitation ",
                "WHERE token_digest = $1 AND accepted = FALSE",
            )
        };
        EmailInvitationRow::find_by_statement(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            sql,
            [Value::from(Self::email_invitation_token_digest(token))],
        ))
        .one(transaction)
        .await
        .or_raise(|| {
            Error::new(
                "failed to resolve membership email invitation",
                ErrorType::SiteMembership,
            )
        })
    }

    pub async fn resolve_email_invitation(
        ctx: &ServiceContext<'_>,
        token: &str,
    ) -> Result<Option<MembershipEmailInvitationView>> {
        let Some(invitation) = Self::email_invitation_row(ctx, token, false).await?
        else {
            return Ok(None);
        };
        let site = Site::find_by_id(invitation.site_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to resolve membership invitation site",
                    ErrorType::SiteMembership,
                )
            })?
            .filter(|site| site.deleted_at.is_none());
        let Some(site) = site else {
            return Ok(None);
        };
        let sender = UserService::get(ctx, Reference::Id(invitation.sender_user_id))
            .await?
            .into_public_identity();
        let Some(sender) = sender else {
            return Ok(None);
        };
        Ok(Some(MembershipEmailInvitationView {
            invitation_id: invitation.invitation_id,
            site_id: invitation.site_id,
            site_name: site.name,
            site_slug: site.slug,
            sender_user_id: invitation.sender_user_id,
            sender_user_name: sender.user_name.into_owned(),
            sender_profile_url: sender.user_profile_url.into_owned(),
            recipient_name: invitation.recipient_name,
        }))
    }

    pub async fn accept_email_invitation(
        ctx: &ServiceContext<'_>,
        input: AcceptMembershipEmailInvitation,
    ) -> Result<MembershipEmailInvitationOutcome> {
        let (_renderer_site, actor_user_id) = Self::authorize_renderer_action(
            ctx,
            input.page_id,
            input.last_revision_id,
            MembershipActionKind::Invitation,
            input.action_index,
            &input.action_fingerprint,
        )
        .await?;
        let Some(invitation) = Self::email_invitation_row(ctx, &input.hash, true).await?
        else {
            return Ok(MembershipEmailInvitationOutcome::Unavailable);
        };
        let actor = UserService::get(ctx, Reference::Id(actor_user_id)).await?;
        let recipient_matches = match &actor {
            User::Wikijump(user) => user
                .email
                .trim()
                .eq_ignore_ascii_case(invitation.email.trim()),
            User::Wikidot(_) => false,
        };
        if !recipient_matches {
            return Ok(MembershipEmailInvitationOutcome::Unavailable);
        }
        if RelationService::site_member_exists(
            ctx,
            GetSiteMember {
                site_id: invitation.site_id,
                user_id: actor_user_id,
            },
        )
        .await?
        {
            return Ok(MembershipEmailInvitationOutcome::AlreadyMember);
        }
        RelationService::create_site_member(
            ctx,
            CreateSiteMember {
                site_id: invitation.site_id,
                user_id: actor_user_id,
                metadata: SiteMemberData {
                    accepted: SiteMemberAccepted::Invitation(invitation.sender_user_id),
                },
                created_by: invitation.sender_user_id,
            },
            input.ip_address,
        )
        .await?;

        let invitation_site = Site::find_by_id(invitation.site_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to resolve accepted invitation site",
                    ErrorType::SiteMembership,
                )
            })?
            .ok_or_raise(|| {
                Error::new(
                    "accepted invitation site no longer exists",
                    ErrorType::SiteMembership,
                )
            })?;

        let transaction = ctx.transaction();
        transaction
            .execute_raw(Statement::from_sql_and_values(
                transaction.get_database_backend(),
                r#"
UPDATE membership_email_invitation
SET accepted = TRUE, accepted_at = NOW()
WHERE invitation_id = $1 AND accepted = FALSE
                "#,
                [Value::from(invitation.invitation_id)],
            ))
            .await
            .or_raise(|| {
                Error::new(
                    "failed to consume membership email invitation",
                    ErrorType::SiteMembership,
                )
            })?;
        Ok(MembershipEmailInvitationOutcome::Accepted {
            site_name: invitation_site.name,
            site_slug: invitation_site.slug,
        })
    }

    pub async fn email_invitation_sender(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        invitation_id: i64,
    ) -> Result<Option<i64>> {
        #[derive(Debug, FromQueryResult)]
        struct SenderRow {
            sender_user_id: i64,
        }

        let transaction = ctx.transaction();
        let row = SenderRow::find_by_statement(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "SELECT sender_user_id FROM membership_email_invitation WHERE invitation_id = $1 AND site_id = $2",
            [Value::from(invitation_id), Value::from(site_id)],
        ))
        .one(transaction)
        .await
        .or_raise(|| {
            Error::new(
                "failed to look up membership email invitation sender",
                ErrorType::SiteMembership,
            )
        })?;
        Ok(row.map(|row| row.sender_user_id))
    }

    pub async fn cancel_email_invitation(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        invitation_id: i64,
    ) -> Result<bool> {
        let transaction = ctx.transaction();
        let result = transaction
            .execute_raw(Statement::from_sql_and_values(
                transaction.get_database_backend(),
                "DELETE FROM membership_email_invitation WHERE invitation_id = $1 AND site_id = $2",
                [Value::from(invitation_id), Value::from(site_id)],
            ))
            .await
            .or_raise(|| {
                Error::new(
                    "failed to cancel membership email invitation",
                    ErrorType::SiteMembership,
                )
            })?;
        Ok(result.rows_affected() == 1)
    }

    async fn authorize_renderer_action(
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

    pub fn validate_application_comment(comment: &str) -> Result<Option<&str>> {
        let trimmed = comment.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let char_count = trimmed.chars().count();
        if char_count > MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS {
            return Err(Error::new(
                format!(
                    "membership application comment is {char_count} characters, which exceeds the maximum of {MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS} characters"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(trimmed))
    }

    pub fn validate_application_reply(reply: &str) -> Result<&str> {
        let char_count = reply.chars().count();
        if char_count > MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS {
            return Err(Error::new(
                format!(
                    "membership application reply is {char_count} characters, which exceeds the maximum of {MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS} characters"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(reply)
    }

    pub fn validate_application_passcode(
        passcode: Option<&str>,
    ) -> Result<Option<String>> {
        let Some(trimmed) = passcode.map(str::trim).filter(|value| !value.is_empty())
        else {
            return Ok(None);
        };
        let char_count = trimmed.chars().count();
        if char_count > MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS {
            return Err(Error::new(
                format!(
                    "membership application passcode is {char_count} characters, which exceeds the maximum of {MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS} characters"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(trimmed.to_owned()))
    }

    pub fn validate_application_decline_message(
        message: Option<&str>,
    ) -> Result<Option<String>> {
        let Some(trimmed) = message.map(str::trim).filter(|value| !value.is_empty())
        else {
            return Ok(None);
        };
        let char_count = trimmed.chars().count();
        if char_count > MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS {
            return Err(Error::new(
                format!(
                    "membership application decline message is {char_count} characters, which exceeds the maximum of {MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS} characters"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(trimmed.to_owned()))
    }

    pub fn application_matches_passcode(
        comment: &str,
        required_passcode: Option<&str>,
    ) -> bool {
        let Some(passcode) = required_passcode else {
            return true;
        };
        let normalized_passcode = normalize_passcode_match_text(passcode);
        if normalized_passcode.is_empty() {
            return true;
        }
        let normalized_comment = normalize_passcode_match_text(comment);
        normalized_comment.contains(&normalized_passcode)
    }

    pub fn evaluate_application_passcode(
        required_passcode: Option<&str>,
        decline_message: Option<&str>,
        comment: &str,
    ) -> Option<String> {
        if Self::application_matches_passcode(comment, required_passcode) {
            return None;
        }
        Some(
            decline_message
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or(DEFAULT_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE)
                .to_owned(),
        )
    }

    pub fn validate_minimum_age(minimum_age: Option<i16>) -> Result<Option<i16>> {
        let Some(age) = minimum_age else {
            return Ok(None);
        };
        if !(MIN_MEMBERSHIP_MINIMUM_AGE..=MAX_MEMBERSHIP_MINIMUM_AGE).contains(&age) {
            return Err(Error::new(
                format!(
                    "membership minimum age must be between {MIN_MEMBERSHIP_MINIMUM_AGE} and {MAX_MEMBERSHIP_MINIMUM_AGE}"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(age))
    }

    pub fn validate_application_cooldown_days(days: Option<i32>) -> Result<Option<i32>> {
        let Some(days) = days else {
            return Ok(None);
        };
        if days <= 0 || days > MAX_MEMBERSHIP_APPLICATION_COOLDOWN_DAYS {
            return Err(Error::new(
                format!(
                    "membership application cooldown days must be between 1 and {MAX_MEMBERSHIP_APPLICATION_COOLDOWN_DAYS}"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(days))
    }

    pub fn validate_application_instructions(
        instructions: Option<&str>,
    ) -> Result<Option<String>> {
        let Some(trimmed) = instructions.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(None);
        };
        let char_count = trimmed.chars().count();
        if char_count > MAX_MEMBERSHIP_APPLICATION_INSTRUCTIONS_CHARS {
            return Err(Error::new(
                format!(
                    "membership application instructions are {char_count} characters, which exceeds the maximum of {MAX_MEMBERSHIP_APPLICATION_INSTRUCTIONS_CHARS} characters"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(trimmed.to_owned()))
    }

    pub fn validate_required_read_page(slug: Option<&str>) -> Result<Option<String>> {
        let Some(raw) = slug else {
            return Ok(None);
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let mut normalized = trimmed.to_owned();
        wikidot_normalize::normalize(&mut normalized);
        if normalized.is_empty() {
            return Err(Error::new(
                "required read page slug is invalid",
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(normalized))
    }

    pub fn has_acknowledged_required_read_page(
        required_read_page: Option<&str>,
        required_page_read: bool,
    ) -> bool {
        match required_read_page.map(str::trim) {
            Some(slug) if !slug.is_empty() => required_page_read,
            _ => true,
        }
    }

    /// Computes the calendar date on which a user born on `birthday` reaches
    /// `minimum_age` full years. For Feb 29 birthdays in non-leap target years,
    /// eligibility starts on March 1 so the user has strictly reached the required age.
    pub fn eligible_date_for_minimum_age(
        birthday: Date,
        minimum_age: i16,
    ) -> Option<Date> {
        if minimum_age <= 0 {
            return Some(birthday);
        }
        let target_year = birthday.year().checked_add(i32::from(minimum_age))?;
        if let Ok(date) =
            Date::from_calendar_date(target_year, birthday.month(), birthday.day())
        {
            return Some(date);
        }
        if birthday.month() == Month::February && birthday.day() == 29 {
            return Date::from_calendar_date(target_year, Month::March, 1).ok();
        }
        None
    }

    /// Returns `Some(banned_until)` if the applicant is younger than `minimum_age`
    /// on `today`, or `None` if they already satisfy the requirement.
    pub fn calculate_age_requirement_ban_until(
        birthday: Date,
        minimum_age: i16,
        today: Date,
    ) -> Option<Date> {
        let eligible_date = Self::eligible_date_for_minimum_age(birthday, minimum_age)?;
        (today < eligible_date).then_some(eligible_date)
    }

    pub fn is_application_cooldown_active(
        previous_status: MembershipApplicationStatus,
        last_reviewed_at: Option<OffsetDateTime>,
        cooldown_days: Option<i32>,
        current_time: OffsetDateTime,
    ) -> bool {
        if previous_status != MembershipApplicationStatus::Declined {
            return false;
        }
        let Some(days) = cooldown_days.filter(|&d| d > 0) else {
            return false;
        };
        let Some(reviewed_at) = last_reviewed_at else {
            return false;
        };
        current_time - reviewed_at < Duration::days(i64::from(days))
    }

    async fn current_application_data(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<Option<MembershipApplicationData>> {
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
        let data =
            serde_json::from_value::<MembershipApplicationData>(relation.metadata).ok();
        Ok(data)
    }

    async fn log_application_submission_events(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        actor_user_id: i64,
        ip_address: IpAddr,
        prior_ban_count: u64,
        outcome: &'static str,
    ) -> Result<()> {
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteApplicationSubmit {
                site_id,
                user_id: actor_user_id,
                outcome,
            },
        )
        .await?;
        if prior_ban_count > 0 {
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::SiteApplicationPreviouslyBanned {
                    site_id,
                    user_id: actor_user_id,
                    prior_ban_count,
                    outcome,
                },
            )
            .await?;
        }
        Ok(())
    }

    pub async fn submit_application(
        ctx: &ServiceContext<'_>,
        input: SubmitMembershipApplication,
    ) -> Result<MembershipApplicationOutcome> {
        let (site, actor_user_id) = Self::authorize_renderer_action(
            ctx,
            input.page_id,
            input.last_revision_id,
            MembershipActionKind::Application,
            input.action_index,
            &input.action_fingerprint,
        )
        .await?;
        let site_id = site.site_id;
        let ip_address = input.ip_address.unwrap_or(SYSTEM_IP_ADDRESS);
        if !site.membership_by_application {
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
            return Ok(MembershipApplicationOutcome::AlreadyMember);
        }
        if !Self::has_acknowledged_required_read_page(
            site.membership_required_read_page.as_deref(),
            input.required_page_read,
        ) {
            return Ok(MembershipApplicationOutcome::RequiredPageNotRead);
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
        let Some(comment) = Self::validate_application_comment(&input.comment)? else {
            return Ok(MembershipApplicationOutcome::NoText);
        };
        let submitted_at = now();
        if let Some(existing) =
            Self::current_application_data(ctx, site_id, actor_user_id).await?
        {
            match existing.status {
                MembershipApplicationStatus::Pending
                | MembershipApplicationStatus::Accepted => {
                    return Ok(MembershipApplicationOutcome::AlreadyApplied);
                }
                MembershipApplicationStatus::Declined => {
                    if Self::is_application_cooldown_active(
                        existing.status,
                        existing.reviewed_at,
                        site.membership_application_cooldown_days,
                        submitted_at,
                    ) {
                        return Ok(MembershipApplicationOutcome::CooldownActive);
                    }
                }
                MembershipApplicationStatus::Withdrawn => {}
            }
        }

        let prior_ban_count =
            RelationService::count_prior_site_bans(ctx, site_id, actor_user_id).await?;
        let previously_banned = prior_ban_count > 0;

        if let Some(minimum_age) = site.membership_minimum_age {
            let applicant = UserService::get(ctx, Reference::Id(actor_user_id)).await?;
            if let Some(birthday) = applicant.birthday()
                && let Some(banned_until) = Self::calculate_age_requirement_ban_until(
                    birthday,
                    minimum_age,
                    submitted_at.date(),
                )
            {
                let public_reason = format!(
                    "Automatic temporary ban: applicant does not meet the site minimum age requirement ({minimum_age})."
                );
                let private_reason = format!(
                    "Automatic age-requirement ban until {banned_until} (minimum_age={minimum_age})."
                );
                RelationService::create_site_ban(
                    ctx,
                    CreateSiteBan {
                        site_id,
                        user_id: actor_user_id,
                        created_by: SYSTEM_USER_ID,
                        metadata: SiteBanData {
                            banned_until: Some(banned_until),
                            public_reason: public_reason.clone(),
                            private_reason,
                            age_requirement_ban: true,
                        },
                    },
                    ip_address,
                )
                .await
                .or_raise(Self::denied)?;
                RelationService::create(
                    ctx,
                    RelationType::SiteApplication,
                    RelationObject::Site(site_id),
                    RelationObject::User(actor_user_id),
                    SYSTEM_USER_ID,
                    &MembershipApplicationData {
                        status: MembershipApplicationStatus::Declined,
                        comment: comment.to_owned(),
                        reply: Some(public_reason),
                        submitted_at: Some(submitted_at),
                        reviewed_at: Some(submitted_at),
                        reviewed_by: Some(SYSTEM_USER_ID),
                        previously_banned,
                        prior_ban_count,
                    },
                )
                .await
                .or_raise(Self::denied)?;
                Self::log_application_submission_events(
                    ctx,
                    site_id,
                    actor_user_id,
                    ip_address,
                    prior_ban_count,
                    "underage_temp_banned",
                )
                .await?;
                return Ok(MembershipApplicationOutcome::UnderageTempBanned);
            }
        }

        if let Some(decline_reply) = Self::evaluate_application_passcode(
            site.membership_application_passcode.as_deref(),
            site.membership_application_decline_message.as_deref(),
            comment,
        ) {
            RelationService::create(
                ctx,
                RelationType::SiteApplication,
                RelationObject::Site(site_id),
                RelationObject::User(actor_user_id),
                SYSTEM_USER_ID,
                &MembershipApplicationData {
                    status: MembershipApplicationStatus::Declined,
                    comment: comment.to_owned(),
                    reply: Some(decline_reply),
                    submitted_at: Some(submitted_at),
                    reviewed_at: Some(submitted_at),
                    reviewed_by: Some(SYSTEM_USER_ID),
                    previously_banned,
                    prior_ban_count,
                },
            )
            .await
            .or_raise(Self::denied)?;
            Self::log_application_submission_events(
                ctx,
                site_id,
                actor_user_id,
                ip_address,
                prior_ban_count,
                "declined",
            )
            .await?;
            return Ok(MembershipApplicationOutcome::Declined);
        }
        RelationService::create(
            ctx,
            RelationType::SiteApplication,
            RelationObject::Site(site_id),
            RelationObject::User(actor_user_id),
            actor_user_id,
            &MembershipApplicationData {
                status: MembershipApplicationStatus::Pending,
                comment: comment.to_owned(),
                reply: None,
                submitted_at: Some(submitted_at),
                reviewed_at: None,
                reviewed_by: None,
                previously_banned,
                prior_ban_count,
            },
        )
        .await
        .or_raise(Self::denied)?;
        Self::log_application_submission_events(
            ctx,
            site_id,
            actor_user_id,
            ip_address,
            prior_ban_count,
            "submitted",
        )
        .await?;
        Ok(MembershipApplicationOutcome::Submitted)
    }

    pub async fn withdraw_application(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<bool> {
        let Some(current) =
            Self::current_application_data(ctx, site_id, actor_user_id).await?
        else {
            return Ok(false);
        };
        if current.status != MembershipApplicationStatus::Pending {
            return Ok(false);
        }
        RelationService::create(
            ctx,
            RelationType::SiteApplication,
            RelationObject::Site(site_id),
            RelationObject::User(actor_user_id),
            actor_user_id,
            &MembershipApplicationData {
                status: MembershipApplicationStatus::Withdrawn,
                comment: current.comment,
                reply: current.reply,
                submitted_at: current.submitted_at,
                reviewed_at: Some(now()),
                reviewed_by: Some(actor_user_id),
                previously_banned: current.previously_banned,
                prior_ban_count: current.prior_ban_count,
            },
        )
        .await?;
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteApplicationWithdraw {
                site_id,
                user_id: actor_user_id,
            },
        )
        .await?;
        Ok(true)
    }

    pub async fn get_user_application(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<Option<MembershipApplicationView>> {
        let Some(data) = Self::current_application_data(ctx, site_id, user_id).await?
        else {
            return Ok(None);
        };
        let mut ids = std::collections::BTreeSet::new();
        ids.insert(user_id);
        let identities = UserService::get_public_identities(ctx, &ids).await?;
        let user_name = identities
            .get(&user_id)
            .map(|id| id.user_name.to_string())
            .unwrap_or_default();
        Ok(Some(MembershipApplicationView {
            user_id,
            user_name,
            status: data.status,
            comment: data.comment,
            reply: data.reply,
            submitted_at: data.submitted_at,
            reviewed_at: data.reviewed_at,
            reviewed_by: data.reviewed_by,
            previously_banned: data.previously_banned,
            prior_ban_count: data.prior_ban_count,
            history: MembershipApplicationUserHistory::default(),
        }))
    }

    pub async fn review_application(
        ctx: &ServiceContext<'_>,
        input: ReviewMembershipApplication,
        reviewer_user_id: i64,
    ) -> Result<MembershipApplicationStatus> {
        let reply = Self::validate_application_reply(&input.reply)?;
        let reference = RelationReference::Relationship {
            relation_type: RelationType::SiteApplication,
            dest: RelationObject::Site(input.site_id),
            from: RelationObject::User(input.user_id),
        };
        let relation = RelationService::get(ctx, reference).await.or_raise(|| {
            Error::new(
                "membership application does not exist",
                ErrorType::SiteMembership,
            )
        })?;
        let current: MembershipApplicationData =
            serde_json::from_value(relation.metadata).or_raise(|| {
                Error::new(
                    "membership application metadata is invalid",
                    ErrorType::SiteMembership,
                )
            })?;
        if current.status != MembershipApplicationStatus::Pending {
            return Err(Error::new(
                "membership application has already been reviewed",
                ErrorType::BadRequest,
            )
            .into());
        }
        let status = match input.decision {
            MembershipApplicationReviewDecision::Accept => {
                if !RelationService::site_member_exists(
                    ctx,
                    GetSiteMember {
                        site_id: input.site_id,
                        user_id: input.user_id,
                    },
                )
                .await?
                {
                    RelationService::create_site_member(
                        ctx,
                        CreateSiteMember {
                            site_id: input.site_id,
                            user_id: input.user_id,
                            metadata: SiteMemberData {
                                accepted: SiteMemberAccepted::Accepted(reviewer_user_id),
                            },
                            created_by: reviewer_user_id,
                        },
                        input.ip_address,
                    )
                    .await?;
                }
                MembershipApplicationStatus::Accepted
            }
            MembershipApplicationReviewDecision::Decline => {
                MembershipApplicationStatus::Declined
            }
        };
        RelationService::create(
            ctx,
            RelationType::SiteApplication,
            RelationObject::Site(input.site_id),
            RelationObject::User(input.user_id),
            reviewer_user_id,
            &MembershipApplicationData {
                status,
                comment: current.comment,
                reply: Some(reply.to_owned()),
                submitted_at: current.submitted_at,
                reviewed_at: Some(now()),
                reviewed_by: Some(reviewer_user_id),
                previously_banned: current.previously_banned,
                prior_ban_count: current.prior_ban_count,
            },
        )
        .await?;
        let decision_label = match input.decision {
            MembershipApplicationReviewDecision::Accept => "accept",
            MembershipApplicationReviewDecision::Decline => "decline",
        };
        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::SiteApplicationReview {
                site_id: input.site_id,
                user_id: input.user_id,
                reviewer_user_id,
                decision: decision_label,
            },
        )
        .await?;
        Ok(status)
    }

    pub async fn list_applications(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        status_filter: Option<MembershipApplicationStatus>,
    ) -> Result<Vec<MembershipApplicationView>> {
        let relations = RelationService::get_entries(
            ctx,
            RelationType::SiteApplication,
            RelationObject::Site(site_id),
            RelationDirection::Dest,
        )
        .await?;
        let mut listed = Vec::new();
        let mut applicant_ids = std::collections::BTreeSet::new();
        for relation in relations {
            let relation_id = relation.relation_id;
            let metadata: MembershipApplicationData =
                serde_json::from_value(relation.metadata).or_raise(|| {
                    Error::new(
                        "membership application metadata is invalid",
                        ErrorType::SiteMembership,
                    )
                })?;
            match status_filter {
                Some(filter) => {
                    if metadata.status != filter {
                        continue;
                    }
                }
                None => {
                    if matches!(
                        metadata.status,
                        MembershipApplicationStatus::Accepted
                            | MembershipApplicationStatus::Withdrawn
                    ) {
                        continue;
                    }
                }
            }
            applicant_ids.insert(relation.from_id);
            listed.push((relation_id, relation.from_id, metadata));
        }

        let identities = UserService::get_public_identities(ctx, &applicant_ids).await?;
        let mut applications = Vec::with_capacity(listed.len());
        for (current_relation_id, user_id, metadata) in listed {
            let Some(identity) = identities.get(&user_id) else {
                continue;
            };
            let history = Self::get_application_user_history(
                ctx,
                site_id,
                user_id,
                Some(current_relation_id),
            )
            .await?;
            applications.push(MembershipApplicationView {
                user_id,
                user_name: identity.user_name.to_string(),
                status: metadata.status,
                comment: metadata.comment,
                reply: metadata.reply,
                submitted_at: metadata.submitted_at,
                reviewed_at: metadata.reviewed_at,
                reviewed_by: metadata.reviewed_by,
                previously_banned: metadata.previously_banned,
                prior_ban_count: metadata.prior_ban_count,
                history,
            });
        }
        Ok(applications)
    }

    pub async fn list_age_requirement_bans(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<AgeRequirementBanView>> {
        let active_bans =
            RelationService::list_active_age_requirement_bans(ctx, site_id).await?;
        let user_ids: std::collections::BTreeSet<i64> =
            active_bans.iter().map(|(rel, _)| rel.from_id).collect();
        let identities = UserService::get_public_identities(ctx, &user_ids).await?;
        let mut views = Vec::with_capacity(active_bans.len());
        for (rel, meta) in active_bans {
            let user_name = identities
                .get(&rel.from_id)
                .map(|id| id.user_name.to_string())
                .unwrap_or_default();
            views.push(AgeRequirementBanView {
                user_id: rel.from_id,
                user_name,
                banned_until: meta.banned_until,
                public_reason: meta.public_reason,
            });
        }
        Ok(views)
    }

    pub async fn reevaluate_age_requirement_bans(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        new_minimum_age: Option<i16>,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<AgeRequirementBanReevaluationResult> {
        let active_bans =
            RelationService::list_active_age_requirement_bans(ctx, site_id).await?;
        let today = now().date();
        let mut lifted_user_ids = Vec::new();
        let mut updated_bans = Vec::new();
        let mut unchanged_user_ids = Vec::new();
        let mut missing_birthday_user_ids = Vec::new();

        for (rel, meta) in active_bans {
            let user_id = rel.from_id;
            let Some(min_age) = new_minimum_age else {
                RelationService::remove_site_ban(
                    ctx,
                    RemoveSiteBan {
                        site_id,
                        user_id,
                        removed_by: actor_user_id,
                    },
                    ip_address,
                    "Site minimum age requirement removed",
                )
                .await?;
                lifted_user_ids.push(user_id);
                continue;
            };

            let user = UserService::get(ctx, Reference::Id(user_id)).await?;
            let Some(birthday) = user.birthday() else {
                missing_birthday_user_ids.push(user_id);
                continue;
            };

            match Self::calculate_age_requirement_ban_until(birthday, min_age, today) {
                None => {
                    RelationService::remove_site_ban(
                        ctx,
                        RemoveSiteBan {
                            site_id,
                            user_id,
                            removed_by: actor_user_id,
                        },
                        ip_address,
                        "Applicant now meets updated site minimum age requirement",
                    )
                    .await?;
                    lifted_user_ids.push(user_id);
                }
                Some(new_until) => {
                    if meta.banned_until == Some(new_until) {
                        unchanged_user_ids.push(user_id);
                    } else {
                        let previous_banned_until = meta.banned_until;
                        RelationService::create_site_ban(
                            ctx,
                            CreateSiteBan {
                                site_id,
                                user_id,
                                created_by: actor_user_id,
                                metadata: SiteBanData {
                                    banned_until: Some(new_until),
                                    public_reason: format!(
                                        "Automatic temporary ban: applicant does not meet the site minimum age requirement ({min_age})."
                                    ),
                                    private_reason: format!(
                                        "Re-evaluated age-requirement ban until {new_until} (minimum_age={min_age})."
                                    ),
                                    age_requirement_ban: true,
                                },
                            },
                            ip_address,
                        )
                        .await?;
                        updated_bans.push(AgeRequirementBanUpdate {
                            user_id,
                            previous_banned_until,
                            new_banned_until: new_until,
                        });
                    }
                }
            }
        }

        Ok(AgeRequirementBanReevaluationResult {
            site_id,
            minimum_age: new_minimum_age,
            lifted_user_ids,
            updated_bans,
            unchanged_user_ids,
            missing_birthday_user_ids,
        })
    }

    pub async fn get_application_user_history(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        exclude_application_relation_id: Option<i64>,
    ) -> Result<MembershipApplicationUserHistory> {
        let app_relations = RelationService::get_history(
            ctx,
            RelationType::SiteApplication,
            RelationObject::Site(site_id),
            RelationObject::User(user_id),
        )
        .await?;
        let previous_applications = Self::extract_previous_applications(
            &app_relations,
            exclude_application_relation_id,
        );

        let member_relations = RelationService::get_history(
            ctx,
            RelationType::SiteMember,
            RelationObject::Site(site_id),
            RelationObject::User(user_id),
        )
        .await?;
        let previous_revocations =
            Self::extract_previous_revocations(&member_relations, user_id);

        let ban_relations = RelationService::get_history(
            ctx,
            RelationType::SiteBan,
            RelationObject::Site(site_id),
            RelationObject::User(user_id),
        )
        .await?;
        let previous_site_bans =
            Self::extract_previous_site_bans(&ban_relations, crate::utils::now());

        let rename_audit_rows = crate::models::audit_log::Entity::find()
            .filter(crate::models::audit_log::Column::EventType.eq("user.update"))
            .filter(crate::models::audit_log::Column::UserId.eq(user_id))
            .order_by_asc(crate::models::audit_log::Column::CreatedAt)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load username history for user ID {user_id}"),
                    ErrorType::SiteMembership,
                )
            })?;
        let previous_usernames = Self::extract_previous_usernames(&rename_audit_rows);

        Ok(MembershipApplicationUserHistory {
            previous_applications,
            previous_revocations,
            previous_site_bans,
            previous_usernames,
        })
    }

    pub(crate) fn extract_previous_applications(
        relations: &[crate::models::relation::Model],
        exclude_relation_id: Option<i64>,
    ) -> Vec<ApplicationPreviousAttemptView> {
        let mut attempts = Vec::new();
        for relation in relations {
            if exclude_relation_id == Some(relation.relation_id) {
                continue;
            }
            let Ok(metadata) = serde_json::from_value::<MembershipApplicationData>(
                relation.metadata.clone(),
            ) else {
                continue;
            };
            attempts.push(ApplicationPreviousAttemptView {
                relation_id: relation.relation_id,
                status: metadata.status,
                comment: metadata.comment,
                reply: metadata.reply,
                submitted_at: relation.created_at,
            });
        }
        attempts
    }

    pub(crate) fn extract_previous_revocations(
        relations: &[crate::models::relation::Model],
        user_id: i64,
    ) -> Vec<ApplicationRevocationView> {
        let mut revocations = Vec::new();
        for relation in relations {
            let Some(deleted_at) = relation.deleted_at else {
                continue;
            };
            let stored = serde_json::from_value::<SiteMemberStoredMetadata>(
                relation.metadata.clone(),
            )
            .ok();
            let removal_kind = Self::infer_removal_kind(
                stored.as_ref().and_then(|meta| meta.removed_kind),
                user_id,
                relation.deleted_by,
            );
            if removal_kind == SiteMemberRemovalKind::Revoked {
                revocations.push(ApplicationRevocationView {
                    relation_id: relation.relation_id,
                    revoked_at: deleted_at,
                    revoked_by_user_id: relation.deleted_by,
                    reason: stored.and_then(|meta| meta.removed_reason),
                });
            }
        }
        revocations
    }

    pub(crate) fn extract_previous_site_bans(
        relations: &[crate::models::relation::Model],
        reference_time: time::OffsetDateTime,
    ) -> Vec<ApplicationSiteBanView> {
        let mut bans = Vec::new();
        for relation in relations {
            let Ok(data) =
                serde_json::from_value::<SiteBanData>(relation.metadata.clone())
            else {
                continue;
            };
            let lifted_at = relation.deleted_at.or(relation.overwritten_at);
            let expired = data
                .banned_until
                .is_some_and(|expiration| expiration <= reference_time.date());
            let is_active = lifted_at.is_none() && !expired;
            bans.push(ApplicationSiteBanView {
                relation_id: relation.relation_id,
                created_at: relation.created_at,
                lifted_at,
                expiration: data.banned_until,
                public_reason: data.public_reason,
                private_reason: data.private_reason,
                is_active,
            });
        }
        bans
    }

    pub(crate) fn extract_previous_usernames(
        audit_rows: &[crate::models::audit_log::Model],
    ) -> Vec<ApplicationPreviousUsernameView> {
        let mut names = Vec::new();
        for row in audit_rows {
            let Some(previous_json) = row.extra_string_1.as_deref() else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(previous_json)
            else {
                continue;
            };
            let Some(previous_name) =
                value.get("name").and_then(serde_json::Value::as_str)
            else {
                continue;
            };
            let trimmed = previous_name.trim();
            if trimmed.is_empty() {
                continue;
            }
            names.push(ApplicationPreviousUsernameView {
                previous_name: trimmed.to_owned(),
                changed_at: row.created_at,
            });
        }
        names
    }

    async fn search_member_relation_ids(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        explicit_user_id: Option<i64>,
        search: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(u64, Vec<i64>)> {
        let make_error = || {
            Error::new(
                format!("failed to search members for site ID {}", site_id),
                ErrorType::SiteMembership,
            )
        };
        let txn = ctx.transaction();
        let normalized =
            MemberSearchNormalizedRow::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                "SELECT lower(normalize($1, nfkc)) AS normalized",
                [Value::String(Some(search.to_owned()))],
            ))
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_raise(make_error)?
            .normalized;
        let slug = normalize_slug_without_category_separator(search);
        let slug = (!slug.is_empty()).then_some(slug);
        let slug_prefix = slug
            .as_ref()
            .map(|slug| format!("{}%", escape_member_search_like_literal(slug)));
        let display_pattern =
            format!("%{}%", escape_member_search_like_literal(&normalized));
        let search_user_id = search.parse::<i64>().ok();
        let base_values = vec![
            Value::BigInt(Some(site_id)),
            Value::String(slug),
            Value::String(slug_prefix),
            Value::String(Some(display_pattern)),
            Value::BigInt(search_user_id),
            Value::BigInt(explicit_user_id),
        ];
        let count_sql = format!(
            "{MEMBER_SEARCH_MATCHED_CTE}\nSELECT COUNT(*)::BIGINT AS total FROM unique_matches"
        );
        let count =
            MemberSearchCountRow::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                count_sql,
                base_values.clone(),
            ))
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_raise(make_error)?;
        let mut page_values = base_values;
        page_values.push(Value::BigInt(Some(
            i64::try_from(offset).unwrap_or(i64::MAX),
        )));
        page_values.push(Value::BigInt(Some(i64::try_from(limit).unwrap_or(100))));
        let page_sql = format!(
            "{MEMBER_SEARCH_MATCHED_CTE}\nSELECT relation_id FROM unique_matches ORDER BY created_at ASC, relation_id ASC OFFSET $7 LIMIT $8"
        );
        let rows =
            MemberSearchRelationRow::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                page_sql,
                page_values,
            ))
            .all(txn)
            .await
            .or_raise(make_error)?;
        Ok((
            count.total as u64,
            rows.into_iter().map(|row| row.relation_id).collect(),
        ))
    }

    pub async fn list_members(
        ctx: &ServiceContext<'_>,
        input: ListSiteMembers,
    ) -> Result<SiteMemberListView> {
        let make_error = || {
            Error::new(
                format!("failed to list members for site ID {}", input.site_id),
                ErrorType::SiteMembership,
            )
        };
        let limit = input.limit.unwrap_or(25).clamp(1, 100);
        let offset = input.offset.unwrap_or(0);
        let txn = ctx.transaction();
        let member_filter = || {
            let mut condition = Condition::all()
                .add(relation_type_condition(RelationType::SiteMember))
                .add(
                    relation::Column::DestType.eq(crate::types::RelationObjectType::Site),
                )
                .add(relation::Column::DestId.eq(input.site_id))
                .add(
                    relation::Column::FromType.eq(crate::types::RelationObjectType::User),
                )
                .add(relation::Column::OverwrittenAt.is_null())
                .add(relation::Column::DeletedAt.is_null());
            if let Some(user_id) = input.user_id {
                condition = condition.add(relation::Column::FromId.eq(user_id));
            }
            condition
        };
        let search = input
            .search
            .as_deref()
            .map(str::trim)
            .filter(|search| !search.is_empty());
        let (total, relations) = if let Some(search) = search {
            let (total, relation_ids) = Self::search_member_relation_ids(
                ctx,
                input.site_id,
                input.user_id,
                search,
                offset,
                limit,
            )
            .await?;
            let relation_rows = if relation_ids.is_empty() {
                Vec::new()
            } else {
                RelationEntry::find()
                    .filter(
                        relation::Column::RelationId.is_in(relation_ids.iter().copied()),
                    )
                    .all(txn)
                    .await
                    .or_raise(make_error)?
            };
            let mut relations_by_id = relation_rows
                .into_iter()
                .map(|relation| (relation.relation_id, relation))
                .collect::<std::collections::BTreeMap<_, _>>();
            let mut ordered = Vec::with_capacity(relation_ids.len());
            for relation_id in relation_ids {
                let Some(relation) = relations_by_id.remove(&relation_id) else {
                    return Err(make_error().into());
                };
                ordered.push(relation);
            }
            (total, ordered)
        } else {
            let total = RelationEntry::find()
                .filter(member_filter())
                .count(txn)
                .await
                .or_raise(make_error)?;
            let relations = RelationEntry::find()
                .filter(member_filter())
                .order_by_asc(relation::Column::CreatedAt)
                .order_by_asc(relation::Column::RelationId)
                .offset(offset)
                .limit(limit)
                .all(txn)
                .await
                .or_raise(make_error)?;
            (total, relations)
        };

        let user_ids = relations
            .iter()
            .map(|relation| relation.from_id)
            .collect::<std::collections::BTreeSet<_>>();
        let mut identities =
            UserService::get_public_identities_or_tombstones(ctx, &user_ids)
                .await
                .or_raise(make_error)?;
        let assignments = if user_ids.is_empty() {
            Vec::new()
        } else {
            UserRole::find()
                .filter(
                    Condition::all()
                        .add(user_role::Column::SiteId.eq(input.site_id))
                        .add(user_role::Column::UserId.is_in(user_ids.iter().copied()))
                        .add(user_role::Column::DeletedAt.is_null())
                        .add(
                            Condition::any()
                                .add(user_role::Column::ExpiresAt.is_null())
                                .add(
                                    user_role::Column::ExpiresAt.gt(crate::utils::now()),
                                ),
                        ),
                )
                .all(txn)
                .await
                .or_raise(make_error)?
        };
        let role_ids = assignments
            .iter()
            .map(|assignment| assignment.role_id)
            .collect::<std::collections::BTreeSet<_>>();
        let roles = if role_ids.is_empty() {
            Vec::new()
        } else {
            Role::find()
                .filter(
                    Condition::all()
                        .add(role::Column::RoleId.is_in(role_ids.iter().copied()))
                        .add(role::Column::DeletedAt.is_null()),
                )
                .all(txn)
                .await
                .or_raise(make_error)?
        };
        let role_names = roles
            .into_iter()
            .map(|role| (role.role_id, role.name))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut roles_by_user: std::collections::BTreeMap<i64, Vec<SiteMemberRoleView>> =
            std::collections::BTreeMap::new();
        for assignment in assignments {
            let Some(name) = role_names.get(&assignment.role_id) else {
                continue;
            };
            roles_by_user.entry(assignment.user_id).or_default().push(
                SiteMemberRoleView {
                    role_id: assignment.role_id,
                    name: name.clone(),
                    assigned_at: assignment.assigned_at,
                    expires_at: assignment.expires_at,
                },
            );
        }
        for roles in roles_by_user.values_mut() {
            roles.sort_by(|left, right| {
                left.name
                    .cmp(&right.name)
                    .then(left.role_id.cmp(&right.role_id))
            });
        }

        let mut members = Vec::with_capacity(relations.len());
        for relation in relations {
            let Some(identity) = identities.remove(&relation.from_id) else {
                return Err(make_error().into());
            };
            let metadata: SiteMemberData =
                serde_json::from_value(relation.metadata).or_raise(make_error)?;
            let member_roles = roles_by_user
                .get(&relation.from_id)
                .cloned()
                .unwrap_or_default();
            let role_name_refs: Vec<&str> =
                member_roles.iter().map(|role| role.name.as_str()).collect();
            let is_staff = user_has_staff_designation(&role_name_refs);
            members.push(SiteMemberView {
                user_id: relation.from_id,
                user_name: identity
                    .as_ref()
                    .map(|identity| identity.user_name.to_string()),
                user_slug: identity
                    .as_ref()
                    .map(|identity| identity.user_slug.to_string()),
                joined_at: relation.created_at,
                accepted: metadata.accepted,
                roles: member_roles,
                is_staff,
            });
        }

        Ok(SiteMemberListView {
            members,
            total,
            offset,
            limit,
        })
    }

    pub async fn promote_member_role(
        ctx: &ServiceContext<'_>,
        input: PromoteSiteMember,
        acting_user_id: i64,
    ) -> Result<PromoteSiteMemberOutput> {
        let normalized_role = normalize_promotion_role_name(&input.role_name)?;
        let target = if let Some(user_id) = input.user_id {
            let list = Self::list_members(
                ctx,
                ListSiteMembers {
                    site_id: input.site_id,
                    user_id: Some(user_id),
                    search: None,
                    offset: Some(0),
                    limit: Some(1),
                },
            )
            .await?;
            list.members.into_iter().next().ok_or_raise(|| {
                Error::new(
                    format!(
                        "user ID {user_id} is not an active member of site ID {}",
                        input.site_id
                    ),
                    ErrorType::UserNotFound,
                )
            })?
        } else if let Some(query) = input
            .member_query
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let list = Self::list_members(
                ctx,
                ListSiteMembers {
                    site_id: input.site_id,
                    user_id: None,
                    search: Some(query.to_owned()),
                    offset: Some(0),
                    limit: Some(10),
                },
            )
            .await?;
            let query_lower = query.to_lowercase();
            let query_slug = normalize_slug_without_category_separator(query);
            let exact = list.members.iter().find(|member| {
                member
                    .user_slug
                    .as_deref()
                    .is_some_and(|slug| slug == query_slug || slug == query_lower)
                    || member
                        .user_name
                        .as_deref()
                        .is_some_and(|name| name.to_lowercase() == query_lower)
                    || member.user_id.to_string() == query
            });
            if let Some(member) = exact {
                member.clone()
            } else if list.members.len() == 1 {
                list.members[0].clone()
            } else if list.members.is_empty() {
                bail!(Error::new(
                    format!(
                        "no site member matched '{query}' in site ID {}",
                        input.site_id
                    ),
                    ErrorType::UserNotFound,
                ));
            } else {
                bail!(Error::new(
                    format!(
                        "multiple site members matched '{query}'; specify an exact username, slug, or user ID"
                    ),
                    ErrorType::BadRequest,
                ));
            }
        } else {
            bail!(Error::new(
                "promoting a member requires either user_id or member_query",
                ErrorType::BadRequest,
            ));
        };

        let role = if is_staff_role_name(&normalized_role) {
            RoleService::ensure_staff_role(
                ctx,
                input.site_id,
                acting_user_id,
                input.ip_address,
            )
            .await?
        } else {
            RoleService::get(
                ctx,
                input.site_id,
                Reference::Slug(std::borrow::Cow::Owned(normalized_role)),
            )
            .await?
        };

        if role.is_virtual {
            bail!(Error::new(
                format!("cannot directly assign virtual role '{}'", role.name),
                ErrorType::BadRequest,
            ));
        }

        let already_held = target
            .roles
            .iter()
            .any(|existing| existing.role_id == role.role_id);
        if !already_held {
            RoleService::grant_role_to_user(
                ctx,
                GrantUserRoleInput {
                    user_id: target.user_id,
                    role_id: role.role_id,
                    site_id: input.site_id,
                    assigning_user_id: acting_user_id,
                    expires_at: None,
                    ip_address: input.ip_address,
                },
            )
            .await?;
        }

        Ok(PromoteSiteMemberOutput {
            user_id: target.user_id,
            user_name: target.user_name,
            role_id: role.role_id,
            role_name: role.name,
            already_held,
        })
    }

    pub async fn list_email_invitations(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<MembershipEmailInvitationListView>> {
        #[derive(Debug, FromQueryResult)]
        struct InvitationListRow {
            invitation_id: i64,
            sender_user_id: i64,
            email: String,
            recipient_name: String,
            created_at: time::OffsetDateTime,
        }

        let transaction = ctx.transaction();
        let rows = InvitationListRow::find_by_statement(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            r#"
SELECT invitation_id, sender_user_id, email, recipient_name, created_at
FROM membership_email_invitation
WHERE site_id = $1 AND accepted = FALSE
ORDER BY created_at DESC, invitation_id DESC
            "#,
            [Value::from(site_id)],
        ))
        .all(transaction)
        .await
        .or_raise(|| {
            Error::new(
                "failed to list membership email invitations",
                ErrorType::SiteMembership,
            )
        })?;
        let sender_ids = rows
            .iter()
            .map(|row| row.sender_user_id)
            .collect::<std::collections::BTreeSet<_>>();
        let identities = UserService::get_public_identities(ctx, &sender_ids).await?;
        Ok(rows
            .into_iter()
            .map(|row| MembershipEmailInvitationListView {
                invitation_id: row.invitation_id,
                site_id,
                email: row.email,
                recipient_name: row.recipient_name,
                sender_user_name: identities
                    .get(&row.sender_user_id)
                    .map(|identity| identity.user_name.to_string())
                    .unwrap_or_default(),
                created_at: row.created_at,
            })
            .collect())
    }

    fn denied() -> Error {
        Error::new(
            "membership action is unavailable",
            ErrorType::PermissionDenied,
        )
    }

    pub fn infer_removal_kind(
        explicit: Option<SiteMemberRemovalKind>,
        user_id: i64,
        ended_by_user_id: Option<i64>,
    ) -> SiteMemberRemovalKind {
        if let Some(kind) = explicit {
            return kind;
        }
        match ended_by_user_id {
            Some(actor) if actor == user_id => SiteMemberRemovalKind::Left,
            _ => SiteMemberRemovalKind::Revoked,
        }
    }

    pub async fn get_user_membership_history(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        site_id: Option<i64>,
    ) -> Result<MembershipHistoryView> {
        let relations =
            RelationService::list_site_member_history(ctx, user_id, site_id).await?;
        if relations.is_empty() {
            return Ok(MembershipHistoryView {
                user_id,
                site_id,
                entries: Vec::new(),
            });
        }

        let site_ids = relations
            .iter()
            .map(|rel| rel.dest_id)
            .collect::<std::collections::BTreeSet<_>>();
        let sites = Site::find()
            .filter(site_model::Column::SiteId.is_in(site_ids))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load sites for membership history",
                    ErrorType::SiteMembership,
                )
            })?
            .into_iter()
            .map(|site| (site.site_id, site))
            .collect::<std::collections::BTreeMap<_, _>>();

        let mut entries = Vec::with_capacity(relations.len());
        for relation in relations {
            let Some(site) = sites.get(&relation.dest_id) else {
                continue;
            };
            let Ok(meta) =
                serde_json::from_value::<SiteMemberStoredMetadata>(relation.metadata)
            else {
                continue;
            };

            let ended_at = relation.deleted_at.or(relation.overwritten_at);
            let ended_by_user_id = relation.deleted_by.or(relation.overwritten_by);
            let is_active = ended_at.is_none();
            let ended_kind = if is_active {
                None
            } else {
                Some(Self::infer_removal_kind(
                    meta.removed_kind,
                    user_id,
                    ended_by_user_id,
                ))
            };

            entries.push(MembershipHistoryEntry {
                relation_id: relation.relation_id,
                site_id: site.site_id,
                site_slug: site.slug.clone(),
                site_name: site.name.clone(),
                user_id,
                accepted: meta.accepted,
                admitted_by_user_id: relation.created_by,
                joined_at: relation.created_at,
                ended_at,
                ended_by_user_id,
                ended_kind,
                ended_reason: meta.removed_reason,
                is_active,
            });
        }

        Ok(MembershipHistoryView {
            user_id,
            site_id,
            entries,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_visibility_is_table_driven_and_fail_closed() {
        for (actor, expected) in [
            (JoinActorState::Anonymous, JoinModuleState::Show),
            (JoinActorState::Eligible, JoinModuleState::Show),
            (JoinActorState::Invited, JoinModuleState::Show),
            (JoinActorState::Pending, JoinModuleState::Hidden),
            (JoinActorState::Member, JoinModuleState::Hidden),
            (JoinActorState::Banned, JoinModuleState::Hidden),
            (JoinActorState::Admin, JoinModuleState::Hidden),
        ] {
            assert_eq!(MembershipService::join_module_state(actor), expected);
        }
    }

    fn site_for_policy(
        from_wikidot: bool,
        by_application: bool,
        by_password: bool,
        deleted: bool,
    ) -> SiteModel {
        SiteModel {
            site_id: 1,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: deleted.then_some(time::OffsetDateTime::UNIX_EPOCH),
            from_wikidot,
            access_policy: crate::types::AccessPolicy::Open,
            slug: "policy-test".to_owned(),
            name: "policy-test".to_owned(),
            tagline: String::new(),
            description: String::new(),
            locale: "en".to_owned(),
            default_page: "main".to_owned(),
            top_bar_page: "nav:top".to_owned(),
            side_bar_page: "nav:side".to_owned(),
            preferred_domain: None,
            layout: None,
            license: crate::types::License::CcBySa30,
            forum_max_nest_level: 10,
            favicon_source: None,
            ios_icon_source: None,
            windows_tile_source: None,
            settings_revision: 0,
            welcome_page: "system:welcome".to_owned(),
            google_analytics_enabled: false,
            google_analytics_profile: None,
            show_top_toolbar: false,
            show_bottom_toolbar: false,
            master_admin_user_id: None,
            educational: false,
            educational_organization: None,
            educational_purpose: None,
            membership_by_application: by_application,
            ban_search_enabled: true,
            forum_enabled: true,
            mailto_enabled: true,
            forum_signatures_enabled: true,
            forum_allow_self_delete: false,
            forum_necropost_threshold_days: None,
            forum_necropost_block: false,
            forum_collapsible_word_limit: None,
            block_cross_site_includes: false,
            enable_legacy_includes: true,
            allow_ad_hoc_tags: true,
            enable_section_editing: true,
            enable_append_editing: true,
            enable_data_forms: true,
            page_tags_help_copy: None,
            initial_score: 0,
            require_deletion_message: false,
            restrict_new_category_creation: false,
            exclude_deleted_user_votes: false,
            exclude_banned_user_votes: false,
            exclude_departed_user_votes: false,
            nice_score_easter_egg: false,
            custom_js_enabled: false,
            custom_js: None,
            delete_fragments_with_parent: false,
            hide_individual_votes: false,
            karma_enabled: true,
            max_image_file_size_bytes: None,
            max_image_width: None,
            max_image_height: None,
            forum_summary_wrap_length: None,
            forum_post_wrap_length: None,
            hide_score_before_vote: false,
            self_vote_blocked_values: Vec::new(),
            editor_layout: None,
            deny_empty_pages: false,
            drafts_enabled: true,
            draft_expiry_days: None,
            draft_require_discard_confirm: false,
            membership_by_password: by_password,
            membership_password_hash: None,
            membership_application_passcode: None,
            membership_application_decline_message: None,
            membership_minimum_age: None,
            membership_application_cooldown_days: None,
            membership_application_instructions: None,
            membership_required_read_page: None,
            promote_on_other_sites: false,
            watchers_imported_at: None,
        }
    }

    #[test]
    fn membership_policy_follows_site_settings() {
        for (case, site, expected) in [
            (
                "locally created site with no gated route is open",
                site_for_policy(false, false, false, false),
                MembershipPolicy::Open,
            ),
            (
                "imported Wikidot mirror stays closed",
                site_for_policy(true, false, false, false),
                MembershipPolicy::Closed,
            ),
            (
                "application-gated site is closed to direct join",
                site_for_policy(false, true, false, false),
                MembershipPolicy::Closed,
            ),
            (
                "password-gated site is closed to direct join",
                site_for_policy(false, false, true, false),
                MembershipPolicy::Closed,
            ),
            (
                "deleted site is closed",
                site_for_policy(false, false, false, true),
                MembershipPolicy::Closed,
            ),
        ] {
            assert_eq!(MembershipService::policy(&site), expected, "{case}");
        }
    }

    #[test]
    fn join_preview_shows_members_while_saved_states_stay_hidden() {
        for (actor, expected) in [
            (JoinActorState::Anonymous, JoinModuleState::Show),
            (JoinActorState::Eligible, JoinModuleState::Show),
            (JoinActorState::Invited, JoinModuleState::Show),
            (JoinActorState::Pending, JoinModuleState::Hidden),
            (JoinActorState::Member, JoinModuleState::Show),
            (JoinActorState::Banned, JoinModuleState::Hidden),
            (JoinActorState::Admin, JoinModuleState::Hidden),
        ] {
            assert_eq!(
                MembershipService::join_module_preview_state(actor),
                expected,
            );
        }
    }

    #[test]
    fn application_comment_validation_enforces_character_limit() {
        assert_eq!(
            MembershipService::validate_application_comment("")
                .expect("empty comment should return None"),
            None
        );
        assert_eq!(
            MembershipService::validate_application_comment("  \n\t  ")
                .expect("whitespace-only comment should return None"),
            None
        );

        let exact_ascii = "a".repeat(MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS);
        assert_eq!(
            MembershipService::validate_application_comment(&exact_ascii)
                .expect("comment at exact character limit should pass"),
            Some(exact_ascii.as_str())
        );

        let padded_exact = format!("  {exact_ascii}\n");
        assert_eq!(
            MembershipService::validate_application_comment(&padded_exact)
                .expect("trimmed comment at exact character limit should pass"),
            Some(exact_ascii.as_str())
        );

        let exact_multibyte = "\u{3042}".repeat(MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS);
        assert_eq!(
            MembershipService::validate_application_comment(&exact_multibyte)
                .expect("multibyte comment at exact character limit should pass"),
            Some(exact_multibyte.as_str())
        );

        let over_ascii = "a".repeat(MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS + 1);
        let err = MembershipService::validate_application_comment(&over_ascii)
            .expect_err("comment over ASCII character limit should fail");
        assert_eq!(err.error_type, ErrorType::BadRequest);

        let over_multibyte =
            "\u{3042}".repeat(MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS + 1);
        let err = MembershipService::validate_application_comment(&over_multibyte)
            .expect_err("comment over multibyte character limit should fail");
        assert_eq!(err.error_type, ErrorType::BadRequest);

        let oversized_300kb = "x".repeat(300 * 1024);
        let err = MembershipService::validate_application_comment(&oversized_300kb)
            .expect_err("300KB application body should be rejected");
        assert_eq!(err.error_type, ErrorType::BadRequest);
    }

    #[test]
    fn application_reply_validation_enforces_character_limit() {
        assert_eq!(
            MembershipService::validate_application_reply("")
                .expect("empty reply should pass"),
            ""
        );

        let exact_ascii = "r".repeat(MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS);
        assert_eq!(
            MembershipService::validate_application_reply(&exact_ascii)
                .expect("reply at exact limit should pass"),
            exact_ascii.as_str()
        );

        let exact_multibyte = "\u{3044}".repeat(MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS);
        assert_eq!(
            MembershipService::validate_application_reply(&exact_multibyte)
                .expect("multibyte reply at exact limit should pass"),
            exact_multibyte.as_str()
        );

        let over_limit = "r".repeat(MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS + 1);
        let err = MembershipService::validate_application_reply(&over_limit)
            .expect_err("reply over limit should fail");
        assert_eq!(err.error_type, ErrorType::BadRequest);
    }

    #[test]
    fn application_passcode_validation_trims_clears_and_enforces_limit() {
        assert_eq!(
            MembershipService::validate_application_passcode(None)
                .expect("None passcode should clear"),
            None
        );
        assert_eq!(
            MembershipService::validate_application_passcode(Some("   \n\t "))
                .expect("whitespace passcode should clear"),
            None
        );
        assert_eq!(
            MembershipService::validate_application_passcode(Some("  pine apple  "))
                .expect("valid passcode should trim"),
            Some("pine apple".to_owned())
        );

        let exact_ascii = "p".repeat(MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS);
        assert_eq!(
            MembershipService::validate_application_passcode(Some(&exact_ascii))
                .expect("passcode at exact ASCII limit should pass"),
            Some(exact_ascii)
        );

        let exact_multibyte =
            "\u{79d8}".repeat(MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS);
        assert_eq!(
            MembershipService::validate_application_passcode(Some(&exact_multibyte))
                .expect("passcode at exact multibyte limit should pass"),
            Some(exact_multibyte)
        );

        let over_limit = "p".repeat(MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS + 1);
        let err = MembershipService::validate_application_passcode(Some(&over_limit))
            .expect_err("passcode over limit should fail");
        assert_eq!(err.error_type, ErrorType::BadRequest);
    }

    #[test]
    fn application_decline_message_validation_trims_clears_and_enforces_limit() {
        assert_eq!(
            MembershipService::validate_application_decline_message(None)
                .expect("None decline message should clear"),
            None
        );
        assert_eq!(
            MembershipService::validate_application_decline_message(Some("  \n\t "))
                .expect("whitespace decline message should clear"),
            None
        );
        assert_eq!(
            MembershipService::validate_application_decline_message(Some(
                "  Please read the rules and include the passcode.  "
            ))
            .expect("valid decline message should trim"),
            Some("Please read the rules and include the passcode.".to_owned())
        );

        let exact_limit = "d".repeat(MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS);
        assert_eq!(
            MembershipService::validate_application_decline_message(Some(&exact_limit))
                .expect("decline message at exact limit should pass"),
            Some(exact_limit)
        );

        let over_limit = "d".repeat(MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS + 1);
        let err =
            MembershipService::validate_application_decline_message(Some(&over_limit))
                .expect_err("decline message over limit should fail");
        assert_eq!(err.error_type, ErrorType::BadRequest);
    }

    #[test]
    fn application_passcode_matching_handles_case_whitespace_and_unicode() {
        assert!(MembershipService::application_matches_passcode(
            "Any application text",
            None
        ));
        assert!(MembershipService::application_matches_passcode(
            "Any application text",
            Some("   \t ")
        ));
        assert!(MembershipService::application_matches_passcode(
            "Hello, I read the guide. PINEAPPLE! Thanks.",
            Some("pineapple")
        ));
        assert!(MembershipService::application_matches_passcode(
            "I read the rules:\nthe   blue\towl flies at dawn.",
            Some("The Blue Owl")
        ));
        assert!(MembershipService::application_matches_passcode(
            "規約を読みました。秘密の合言葉です。",
            Some("秘密の合言葉")
        ));
        assert!(!MembershipService::application_matches_passcode(
            "I really want to join this wiki!",
            Some("pineapple")
        ));
        assert!(!MembershipService::application_matches_passcode(
            "pine only without the rest",
            Some("pine apple")
        ));
    }

    #[test]
    fn evaluate_application_passcode_returns_custom_or_default_decline_message() {
        assert_eq!(
            MembershipService::evaluate_application_passcode(
                None,
                Some("Custom decline"),
                "No passcode needed"
            ),
            None
        );
        assert_eq!(
            MembershipService::evaluate_application_passcode(
                Some("amber fox"),
                Some("Custom decline"),
                "My application includes Amber Fox."
            ),
            None
        );
        assert_eq!(
            MembershipService::evaluate_application_passcode(
                Some("amber fox"),
                Some("  Please reread the joining guide for the passcode.  "),
                "Please let me join!"
            ),
            Some("Please reread the joining guide for the passcode.".to_owned())
        );
        assert_eq!(
            MembershipService::evaluate_application_passcode(
                Some("amber fox"),
                None,
                "Please let me join!"
            ),
            Some(DEFAULT_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE.to_owned())
        );
        assert_eq!(
            MembershipService::evaluate_application_passcode(
                Some("amber fox"),
                Some("   "),
                "Please let me join!"
            ),
            Some(DEFAULT_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE.to_owned())
        );
    }

    #[test]
    fn site_model_serialization_omits_application_passcode_and_outcome_serializes_declined()
     {
        let mut site = site_for_policy(false, true, false, false);
        site.membership_application_passcode = Some("super-secret-passcode".to_owned());
        site.membership_application_decline_message =
            Some("Read the rules first.".to_owned());
        let serialized =
            serde_json::to_value(&site).expect("site model should serialize");
        assert!(serialized.get("membership_application_passcode").is_none());
        assert_eq!(
            serialized
                .get("membership_application_decline_message")
                .and_then(serde_json::Value::as_str),
            Some("Read the rules first.")
        );

        assert_eq!(
            serde_json::to_value(MembershipApplicationOutcome::Declined)
                .expect("outcome should serialize"),
            serde_json::json!("declined")
        );

        let pending_view = serde_json::to_value(MembershipApplicationView {
            user_id: 42,
            user_name: "applicant".to_owned(),
            status: MembershipApplicationStatus::Pending,
            comment: "hi".to_owned(),
            reply: None,
            submitted_at: None,
            reviewed_at: None,
            reviewed_by: None,
            previously_banned: false,
            prior_ban_count: 0,
            history: MembershipApplicationUserHistory::default(),
        })
        .expect("pending view should serialize");
        assert!(pending_view.get("reply").is_none());

        let declined_view = serde_json::to_value(MembershipApplicationView {
            user_id: 42,
            user_name: "applicant".to_owned(),
            status: MembershipApplicationStatus::Declined,
            comment: "hi".to_owned(),
            reply: Some("Missing passcode".to_owned()),
            submitted_at: None,
            reviewed_at: None,
            reviewed_by: None,
            previously_banned: true,
            prior_ban_count: 2,
            history: MembershipApplicationUserHistory::default(),
        })
        .expect("declined view should serialize");
        assert_eq!(
            declined_view
                .get("reply")
                .and_then(serde_json::Value::as_str),
            Some("Missing passcode")
        );
    }

    #[test]
    fn infer_removal_kind_preserves_explicit_and_infers_legacy_rows() {
        assert_eq!(
            MembershipService::infer_removal_kind(
                Some(SiteMemberRemovalKind::Banned),
                10,
                Some(10),
            ),
            SiteMemberRemovalKind::Banned,
        );
        assert_eq!(
            MembershipService::infer_removal_kind(None, 10, Some(10)),
            SiteMemberRemovalKind::Left,
        );
        assert_eq!(
            MembershipService::infer_removal_kind(None, 10, Some(99)),
            SiteMemberRemovalKind::Revoked,
        );
    }

    #[test]
    fn stored_membership_metadata_backward_compatible_with_legacy_json() {
        let legacy = serde_json::json!({ "accepted": { "cause": "password" } });
        let parsed: SiteMemberStoredMetadata =
            serde_json::from_value(legacy).expect("parse legacy metadata");
        assert_eq!(parsed.accepted, SiteMemberAccepted::Password);
        assert_eq!(parsed.removed_kind, None);
        assert_eq!(parsed.removed_reason, None);

        let updated = parsed.with_removal(SiteMemberRemovalKind::Banned, "  Rule 1  ");
        let serialized = serde_json::to_value(&updated).expect("serialize");
        assert_eq!(serialized["removed_kind"], "banned");
        assert_eq!(serialized["removed_reason"], "Rule 1");
    }

    #[test]
    fn age_requirement_ban_until_handles_underage_eligible_and_leap_day() {
        let today = Date::from_calendar_date(2026, Month::December, 10).unwrap();
        // Born 2012-05-15 -> turns 18 on 2030-05-15
        let underage_dob = Date::from_calendar_date(2012, Month::May, 15).unwrap();
        assert_eq!(
            MembershipService::calculate_age_requirement_ban_until(
                underage_dob,
                18,
                today
            ),
            Some(Date::from_calendar_date(2030, Month::May, 15).unwrap())
        );

        // Born 2008-12-10 -> turns 18 today -> eligible
        let exact_dob = Date::from_calendar_date(2008, Month::December, 10).unwrap();
        assert_eq!(
            MembershipService::calculate_age_requirement_ban_until(exact_dob, 18, today),
            None
        );

        // Born 2008-12-11 -> turns 18 tomorrow -> banned until tomorrow
        let tomorrow_dob = Date::from_calendar_date(2008, Month::December, 11).unwrap();
        assert_eq!(
            MembershipService::calculate_age_requirement_ban_until(
                tomorrow_dob,
                18,
                today
            ),
            Some(Date::from_calendar_date(2026, Month::December, 11).unwrap())
        );

        // Leap day birth 2012-02-29 + 18 years = 2030 (non-leap) -> eligible 2030-03-01
        let leap_dob = Date::from_calendar_date(2012, Month::February, 29).unwrap();
        assert_eq!(
            MembershipService::calculate_age_requirement_ban_until(leap_dob, 18, today),
            Some(Date::from_calendar_date(2030, Month::March, 1).unwrap())
        );

        // Leap day birth 2012-02-29 + 16 years = 2028 (leap) -> eligible 2028-02-29
        assert_eq!(
            MembershipService::calculate_age_requirement_ban_until(leap_dob, 16, today),
            Some(Date::from_calendar_date(2028, Month::February, 29).unwrap())
        );
    }

    #[test]
    fn application_cooldown_and_validation_helpers_enforce_bounds() {
        let base = OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
        assert!(MembershipService::is_application_cooldown_active(
            MembershipApplicationStatus::Declined,
            Some(base),
            Some(7),
            base + Duration::days(3),
        ));
        assert!(!MembershipService::is_application_cooldown_active(
            MembershipApplicationStatus::Declined,
            Some(base),
            Some(7),
            base + Duration::days(7),
        ));
        assert!(!MembershipService::is_application_cooldown_active(
            MembershipApplicationStatus::Withdrawn,
            Some(base),
            Some(7),
            base + Duration::days(1),
        ));
        assert!(!MembershipService::is_application_cooldown_active(
            MembershipApplicationStatus::Declined,
            Some(base),
            None,
            base + Duration::days(1),
        ));

        assert_eq!(MembershipService::validate_minimum_age(None).unwrap(), None);
        assert_eq!(
            MembershipService::validate_minimum_age(Some(18)).unwrap(),
            Some(18)
        );
        assert!(MembershipService::validate_minimum_age(Some(0)).is_err());
        assert!(MembershipService::validate_minimum_age(Some(121)).is_err());

        assert_eq!(
            MembershipService::validate_application_cooldown_days(Some(14)).unwrap(),
            Some(14)
        );
        assert!(MembershipService::validate_application_cooldown_days(Some(0)).is_err());
        assert!(
            MembershipService::validate_application_cooldown_days(Some(4000)).is_err()
        );

        assert_eq!(
            MembershipService::validate_application_instructions(Some(
                "  Read the rules  "
            ))
            .unwrap(),
            Some("Read the rules".to_owned())
        );
        assert_eq!(
            MembershipService::validate_application_instructions(Some("   ")).unwrap(),
            None
        );
        assert_eq!(
            MembershipService::validate_required_read_page(Some("  Guide:Join-Rules  "))
                .unwrap(),
            Some(str!("guide:join-rules"))
        );
        assert_eq!(
            MembershipService::validate_required_read_page(Some("   ")).unwrap(),
            None
        );
        assert!(MembershipService::has_acknowledged_required_read_page(
            None, false
        ));
        assert!(!MembershipService::has_acknowledged_required_read_page(
            Some("guide:join-rules"),
            false
        ));
        assert!(MembershipService::has_acknowledged_required_read_page(
            Some("guide:join-rules"),
            true
        ));
    }

    #[test]
    fn application_data_and_outcomes_are_backward_compatible() {
        let legacy: MembershipApplicationData =
            serde_json::from_value(serde_json::json!({
                "status": "pending",
                "comment": "Please let me join",
                "reply": null
            }))
            .unwrap();
        assert_eq!(legacy.status, MembershipApplicationStatus::Pending);
        assert!(!legacy.previously_banned);
        assert_eq!(legacy.prior_ban_count, 0);
        assert!(legacy.submitted_at.is_none());

        assert_eq!(
            serde_json::to_value(MembershipApplicationOutcome::UnderageTempBanned)
                .unwrap(),
            serde_json::json!("underage_temp_banned")
        );
        assert_eq!(
            serde_json::to_value(MembershipApplicationOutcome::CooldownActive).unwrap(),
            serde_json::json!("cooldown_active")
        );
        assert_eq!(
            serde_json::to_value(MembershipApplicationStatus::Withdrawn).unwrap(),
            serde_json::json!("withdrawn")
        );
    }

    #[test]
    fn promotion_role_name_normalization_handles_moderator_admin_staff_and_rejects_empty()
    {
        assert_eq!(
            normalize_promotion_role_name(" Moderator ").unwrap(),
            "moderator"
        );
        assert_eq!(normalize_promotion_role_name("ADMIN").unwrap(), "admin");
        assert_eq!(normalize_promotion_role_name("staff").unwrap(), "staff");
        assert!(normalize_promotion_role_name("   ").is_err());
    }

    #[test]
    fn application_history_extractors_collect_prior_apps_revocations_bans_and_names() {
        use crate::models::{audit_log, relation};
        use crate::types::{RelationObjectType, RelationType};
        use sea_orm::prelude::IpNetwork;
        use std::net::{IpAddr, Ipv4Addr};

        let now_ts = time::OffsetDateTime::UNIX_EPOCH + time::Duration::days(100);
        let make_rel = |id: i64,
                        rel_type: RelationType,
                        metadata: serde_json::Value,
                        deleted_at: Option<time::OffsetDateTime>,
                        deleted_by: Option<i64>| relation::Model {
            relation_id: id,
            relation_type: rel_type,
            dest_type: RelationObjectType::Site,
            dest_id: 1,
            from_type: RelationObjectType::User,
            from_id: 42,
            metadata,
            created_at: time::OffsetDateTime::UNIX_EPOCH + time::Duration::days(id),
            created_by: 42,
            overwritten_at: None,
            overwritten_by: None,
            deleted_at,
            deleted_by,
        };

        let app_rows = vec![
            make_rel(
                10,
                RelationType::SiteApplication,
                serde_json::json!({"status": "declined", "comment": "first try", "reply": "no passcode"}),
                None,
                None,
            ),
            make_rel(
                11,
                RelationType::SiteApplication,
                serde_json::json!({"status": "pending", "comment": "second try", "reply": null}),
                None,
                None,
            ),
        ];
        let prev_apps =
            MembershipService::extract_previous_applications(&app_rows, Some(11));
        assert_eq!(prev_apps.len(), 1);
        assert_eq!(prev_apps[0].relation_id, 10);
        assert_eq!(prev_apps[0].status, MembershipApplicationStatus::Declined);

        let member_rows = vec![
            make_rel(
                20,
                RelationType::SiteMember,
                serde_json::json!({"accepted": {"cause": "accepted", "user_id": 99}, "removed_kind": "left"}),
                Some(now_ts),
                Some(42),
            ),
            make_rel(
                21,
                RelationType::SiteMember,
                serde_json::json!({"accepted": {"cause": "accepted", "user_id": 99}, "removed_kind": "revoked", "removed_reason": "Rule violation"}),
                Some(now_ts),
                Some(99),
            ),
        ];
        let revocations =
            MembershipService::extract_previous_revocations(&member_rows, 42);
        assert_eq!(revocations.len(), 1);
        assert_eq!(revocations[0].relation_id, 21);
        assert_eq!(revocations[0].revoked_by_user_id, Some(99));
        assert_eq!(revocations[0].reason.as_deref(), Some("Rule violation"));

        let ban_rows = vec![make_rel(
            30,
            RelationType::SiteBan,
            serde_json::json!({
                "public_reason": "Spam",
                "private_reason": "Repeat offense",
                "banned_until": null
            }),
            Some(now_ts),
            Some(99),
        )];
        let bans = MembershipService::extract_previous_site_bans(&ban_rows, now_ts);
        assert_eq!(bans.len(), 1);
        assert!(!bans[0].is_active);
        assert_eq!(bans[0].public_reason, "Spam");
        assert_eq!(bans[0].private_reason, "Repeat offense");

        let audit_rows = vec![
            audit_log::Model {
                event_id: 1,
                event_type: "user.update".to_owned(),
                created_at: now_ts,
                ip_address: IpNetwork::from(IpAddr::V4(Ipv4Addr::LOCALHOST)),
                user_id: Some(42),
                site_id: None,
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(r#"{"name":"OldHandle"}"#.to_owned()),
                extra_string_2: Some(r#"{"name":"NewHandle"}"#.to_owned()),
                extra_number: None,
            },
            audit_log::Model {
                event_id: 2,
                event_type: "user.update".to_owned(),
                created_at: now_ts,
                ip_address: IpNetwork::from(IpAddr::V4(Ipv4Addr::LOCALHOST)),
                user_id: Some(42),
                site_id: None,
                page_id: None,
                extra_id_1: None,
                extra_id_2: None,
                extra_string_1: Some(r#"{"email":"old@example.com"}"#.to_owned()),
                extra_string_2: Some(r#"{"email":"new@example.com"}"#.to_owned()),
                extra_number: None,
            },
        ];
        let names = MembershipService::extract_previous_usernames(&audit_rows);
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].previous_name, "OldHandle");
    }
}
