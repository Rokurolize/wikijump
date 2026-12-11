/*
 * services/settings_transfer/service/import_membership.rs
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

use super::SettingsTransferService;
use super::validation::ImportFailure;
use crate::models::relation;
use crate::services::relation::{
    CreateSiteMember, RelationObject, RelationReference, SiteMemberAccepted,
    SiteMemberData,
};
use crate::services::settings_transfer::structs::{
    CATEGORY_MEMBERSHIP, MembershipCategoryDocument, MembershipInvitationDocument,
    MembershipRecordDocument,
};
use crate::services::{RelationService, ServiceContext};
use crate::types::RelationType;
use sea_orm::{ActiveModelTrait, ConnectionTrait, Set, Statement, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::net::IpAddr;
use uuid::Uuid;

struct ResolvedMembershipRecord {
    user_id: i64,
    metadata: SiteMemberData,
    joined_at: Option<time::OffsetDateTime>,
}

struct ResolvedMembershipInvitation {
    email: String,
    sender_user_id: i64,
    recipient_name: String,
    message: String,
    to_contacts: bool,
    delivered: bool,
    attempts: i16,
    created_at: time::OffsetDateTime,
}

impl SettingsTransferService {
    pub(super) async fn apply_membership(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        membership: &MembershipCategoryDocument,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        Self::apply_membership_records(
            ctx,
            site_id,
            &membership.members,
            actor_user_id,
            ip_address,
        )
        .await?;
        Self::apply_membership_invitations(ctx, site_id, &membership.invitations).await?;
        Ok(())
    }

    pub(super) async fn apply_membership_records(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        members: &[MembershipRecordDocument],
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        let mut seen_slugs = BTreeSet::new();
        let mut resolved = Vec::with_capacity(members.len());
        for (index, member) in members.iter().enumerate() {
            let slug = member.user_slug.trim();
            if slug.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("user_slug"),
                    format!("membership record {index}: user_slug cannot be empty"),
                ));
            }
            if !seen_slugs.insert(slug.to_string()) {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("user_slug"),
                    format!("membership record {index}: duplicate user_slug '{slug}'"),
                ));
            }

            let user = Self::resolve_active_transfer_user(
                ctx,
                index,
                "user_slug",
                slug,
                "membership record",
            )
            .await?;
            let accepted_user_slug = member.accepted_user_slug.as_deref().map(str::trim);
            let accepted = match member.accepted_cause.as_str() {
                "created_site" | "self_joined" | "password" | "imported" => {
                    if accepted_user_slug.is_some() {
                        return Err(ImportFailure::new(
                            CATEGORY_MEMBERSHIP,
                            Some("accepted_user_slug"),
                            format!(
                                "membership record {index}: accepted_user_slug is only valid for accepted or invitation causes",
                            ),
                        ));
                    }
                    match member.accepted_cause.as_str() {
                        "created_site" => SiteMemberAccepted::CreatedSite,
                        "self_joined" => SiteMemberAccepted::SelfJoined,
                        "password" => SiteMemberAccepted::Password,
                        _ => SiteMemberAccepted::Imported,
                    }
                }
                "accepted" | "invitation" => {
                    let actor_slug = accepted_user_slug.ok_or_else(|| {
                        ImportFailure::new(
                            CATEGORY_MEMBERSHIP,
                            Some("accepted_user_slug"),
                            format!(
                                "membership record {index}: accepted_user_slug is required for {} causes",
                                member.accepted_cause,
                            ),
                        )
                    })?;
                    if actor_slug.is_empty() {
                        return Err(ImportFailure::new(
                            CATEGORY_MEMBERSHIP,
                            Some("accepted_user_slug"),
                            format!(
                                "membership record {index}: accepted_user_slug cannot be empty",
                            ),
                        ));
                    }
                    let actor = Self::resolve_active_transfer_user(
                        ctx,
                        index,
                        "accepted_user_slug",
                        actor_slug,
                        "membership record",
                    )
                    .await?;
                    if member.accepted_cause == "accepted" {
                        SiteMemberAccepted::Accepted(actor.user_id())
                    } else {
                        SiteMemberAccepted::Invitation(actor.user_id())
                    }
                }
                cause => {
                    return Err(ImportFailure::new(
                        CATEGORY_MEMBERSHIP,
                        Some("accepted_cause"),
                        format!(
                            "membership record {index}: unsupported accepted_cause '{cause}'",
                        ),
                    ));
                }
            };
            let joined_at = Self::parse_optional_timestamp(
                member.joined_at.as_ref(),
                index,
                "joined_at",
                "membership record",
            )?;
            resolved.push(ResolvedMembershipRecord {
                user_id: user.user_id(),
                metadata: SiteMemberData { accepted },
                joined_at,
            });
        }

        for record in resolved {
            RelationService::create_site_member(
                ctx,
                CreateSiteMember {
                    site_id,
                    user_id: record.user_id,
                    metadata: record.metadata,
                    created_by: actor_user_id,
                },
                ip_address,
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("user_slug"),
                    format!(
                        "failed to apply membership for user ID {}: {err}",
                        record.user_id,
                    ),
                )
            })?;

            if let Some(joined_at) = record.joined_at {
                let relation = RelationService::get(
                    ctx,
                    RelationReference::Relationship {
                        relation_type: RelationType::SiteMember,
                        dest: RelationObject::Site(site_id),
                        from: RelationObject::User(record.user_id),
                    },
                )
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_MEMBERSHIP,
                        Some("joined_at"),
                        format!(
                            "failed to reload imported membership for user ID {}: {err}",
                            record.user_id,
                        ),
                    )
                })?;
                relation::ActiveModel {
                    relation_id: Set(relation.relation_id),
                    created_at: Set(joined_at),
                    ..Default::default()
                }
                .update(ctx.transaction())
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_MEMBERSHIP,
                        Some("joined_at"),
                        format!(
                            "failed to preserve joined_at for user ID {}: {err}",
                            record.user_id,
                        ),
                    )
                })?;
            }
        }

        Ok(())
    }

    pub(super) async fn apply_membership_invitations(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        invitations: &[MembershipInvitationDocument],
    ) -> std::result::Result<(), ImportFailure> {
        let mut seen_emails = BTreeSet::new();
        let mut resolved = Vec::with_capacity(invitations.len());
        for (index, invitation) in invitations.iter().enumerate() {
            let email = invitation.email.trim();
            if email.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("email"),
                    format!("invitation record {index}: email cannot be empty"),
                ));
            }
            if !seen_emails.insert(email.to_string()) {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("email"),
                    format!("invitation record {index}: duplicate email '{email}'"),
                ));
            }
            if invitation.accepted {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("accepted"),
                    format!(
                        "invitation record {index}: only pending invitations can be transferred",
                    ),
                ));
            }
            let recipient_name = invitation.recipient_name.trim();
            if recipient_name.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("recipient_name"),
                    format!("invitation record {index}: recipient_name cannot be empty",),
                ));
            }
            if invitation.attempts < 0 {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("attempts"),
                    format!("invitation record {index}: attempts cannot be negative"),
                ));
            }
            let sender_slug = invitation.sender_user_slug.trim();
            if sender_slug.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("sender_user_slug"),
                    format!(
                        "invitation record {index}: sender_user_slug cannot be empty",
                    ),
                ));
            }
            let sender = Self::resolve_active_transfer_user(
                ctx,
                index,
                "sender_user_slug",
                sender_slug,
                "invitation record",
            )
            .await?;
            let created_at = Self::parse_optional_timestamp(
                invitation.created_at.as_ref(),
                index,
                "created_at",
                "invitation record",
            )?
            .unwrap_or_else(crate::utils::now);

            resolved.push(ResolvedMembershipInvitation {
                email: email.to_string(),
                sender_user_id: sender.user_id(),
                recipient_name: recipient_name.to_string(),
                message: invitation.message.clone(),
                to_contacts: invitation.to_contacts,
                delivered: invitation.delivered,
                attempts: invitation.attempts,
                created_at,
            });
        }

        for invitation in resolved {
            let token_secret = Uuid::new_v4().simple().to_string();
            let token_digest = hex::encode(Sha256::digest(token_secret.as_bytes()));
            ctx.transaction()
                .execute_raw(Statement::from_sql_and_values(
                    ctx.transaction().get_database_backend(),
                    r#"
INSERT INTO membership_email_invitation (
    site_id,
    sender_user_id,
    token_digest,
    email,
    recipient_name,
    message,
    to_contacts,
    delivered,
    attempts,
    created_at
)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
ON CONFLICT (site_id, email) DO UPDATE SET
    sender_user_id = EXCLUDED.sender_user_id,
    token_digest = EXCLUDED.token_digest,
    recipient_name = EXCLUDED.recipient_name,
    message = EXCLUDED.message,
    to_contacts = EXCLUDED.to_contacts,
    delivered = EXCLUDED.delivered,
    attempts = EXCLUDED.attempts,
    accepted = FALSE,
    accepted_at = NULL,
    created_at = EXCLUDED.created_at
                    "#,
                    [
                        Value::from(site_id),
                        Value::from(invitation.sender_user_id),
                        Value::from(token_digest),
                        Value::from(invitation.email.clone()),
                        Value::from(invitation.recipient_name.clone()),
                        Value::from(invitation.message.clone()),
                        Value::from(invitation.to_contacts),
                        Value::from(invitation.delivered),
                        Value::from(invitation.attempts),
                        Value::from(invitation.created_at),
                    ],
                ))
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_MEMBERSHIP,
                        Some("email"),
                        format!(
                            "failed to apply invitation for '{}': {err}",
                            invitation.email,
                        ),
                    )
                })?;
        }

        Ok(())
    }
}
