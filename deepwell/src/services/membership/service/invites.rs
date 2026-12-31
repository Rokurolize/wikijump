/*
 * services/membership/service/invites.rs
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
    AcceptMembershipEmailInvitation, CreateMembershipEmailInvitation,
    MembershipEmailInvitationListView, MembershipEmailInvitationOutcome,
    MembershipEmailInvitationView,
};
use super::MembershipService;
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::site::Entity as Site;
use crate::services::relation::{
    CreateSiteMember, GetSiteMember, SiteMemberAccepted, SiteMemberData,
};
use crate::services::render::MembershipActionKind;
use crate::services::user::User;
use crate::services::{RelationService, ServiceContext, UserService};
use crate::types::Reference;
use sea_orm::{ConnectionTrait, EntityTrait, FromQueryResult, Statement, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const EMAIL_INVITATION_TOKEN_HEX_LENGTH: usize = 20;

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
}

#[cfg(test)]
mod tests;
