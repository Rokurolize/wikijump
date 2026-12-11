use rand::distr::{Alphanumeric, SampleString};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use sha2::{Digest, Sha256};
use time::Duration;

use super::structs::{
    IssueSiteCreationInviteInput, IssuedSiteCreationInvite,
    RevokeSiteCreationInviteInput, SiteCreationInviteSummary, SiteCreationPolicyOutput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::platform_setting::{self, Entity as PlatformSetting};
use crate::models::site_creation_invite::{self, Entity as SiteCreationInvite};
use crate::services::audit::AuditEvent;
use crate::services::{AuditService, ServiceContext};
use crate::utils::{assert_is_csprng, now};

pub const SITE_CREATION_INVITE_ONLY_KEY: &str = "site_creation_invite_only";
const GENERATED_TOKEN_LEN: usize = 32;
const MIN_TOKEN_LEN: usize = 12;
const MAX_TOKEN_LEN: usize = 128;
const DEFAULT_TTL_SECONDS: i64 = 7 * 86_400;
const MAX_TTL_SECONDS: i64 = 365 * 86_400;

pub fn validate_invite_token_format(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.len() < MIN_TOKEN_LEN || trimmed.len() > MAX_TOKEN_LEN {
        bail!(Error::new(
            "invalid site creation invite token format",
            ErrorType::BadRequest,
        ));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        bail!(Error::new(
            "site creation invite token contains invalid characters",
            ErrorType::BadRequest,
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn hash_invite_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn generate_raw_invite_token() -> String {
    let mut rng = rand::rng();
    assert_is_csprng(&rng);
    format!(
        "wjinv_{}",
        Alphanumeric.sample_string(&mut rng, GENERATED_TOKEN_LEN)
    )
}

fn to_summary(m: site_creation_invite::Model) -> SiteCreationInviteSummary {
    SiteCreationInviteSummary {
        invite_id: m.invite_id,
        token_prefix: m.token_prefix,
        created_by: m.created_by,
        intended_for_user_id: m.intended_for_user_id,
        note: m.note,
        expires_at: m.expires_at,
        consumed_at: m.consumed_at,
        consumed_by: m.consumed_by,
        created_site_id: m.created_site_id,
        revoked_at: m.revoked_at,
        revoked_by: m.revoked_by,
        created_at: m.created_at,
    }
}

#[derive(Debug)]
pub struct SiteCreationInviteService;

impl SiteCreationInviteService {
    /// Reads whether the Wikijump instance restricts site creation to invite-only.
    pub async fn is_invite_only(ctx: &ServiceContext<'_>) -> Result<bool> {
        let txn = ctx.transaction();
        let setting = PlatformSetting::find_by_id(SITE_CREATION_INVITE_ONLY_KEY)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query site_creation_invite_only platform setting",
                    ErrorType::DatabaseQuery,
                )
            })?;
        Ok(setting.and_then(|s| s.value.as_bool()).unwrap_or(false))
    }

    /// Updates the platform-level invite-only site creation policy.
    pub async fn set_invite_only(
        ctx: &ServiceContext<'_>,
        invite_only: bool,
    ) -> Result<SiteCreationPolicyOutput> {
        let txn = ctx.transaction();
        let existing = PlatformSetting::find_by_id(SITE_CREATION_INVITE_ONLY_KEY)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load platform setting", ErrorType::DatabaseQuery)
            })?;

        if let Some(model) = existing {
            let mut active: platform_setting::ActiveModel = model.into();
            active.value = Set(serde_json::Value::Bool(invite_only));
            active.updated_at = Set(now());
            active.update(txn).await.or_raise(|| {
                Error::new(
                    "failed to update site_creation_invite_only",
                    ErrorType::DatabaseQuery,
                )
            })?;
        } else {
            platform_setting::ActiveModel {
                key: Set(SITE_CREATION_INVITE_ONLY_KEY.to_owned()),
                value: Set(serde_json::Value::Bool(invite_only)),
                updated_at: Set(now()),
                updated_by: Set(None),
            }
            .insert(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to insert site_creation_invite_only",
                    ErrorType::DatabaseQuery,
                )
            })?;
        }

        Ok(SiteCreationPolicyOutput { invite_only })
    }

    /// Issues a single-use site creation invitation token (platform admin only).
    /// The raw token is returned once and only its K12 hash is stored.
    pub async fn issue_token(
        ctx: &ServiceContext<'_>,
        input: IssueSiteCreationInviteInput,
    ) -> Result<IssuedSiteCreationInvite> {
        let ttl = input
            .ttl_seconds
            .unwrap_or(DEFAULT_TTL_SECONDS)
            .clamp(60, MAX_TTL_SECONDS);
        let created_at = now();
        let expires_at = Some(created_at + Duration::seconds(ttl));

        let raw_token = generate_raw_invite_token();
        let token_hash = hash_invite_token(&raw_token);
        let token_prefix = raw_token.chars().take(12).collect::<String>();

        let note = input
            .note
            .map(|n| n.trim().to_owned())
            .filter(|n| !n.is_empty());
        if let Some(ref n) = note
            && n.chars().count() > 500
        {
            bail!(Error::new(
                "invite note must be at most 500 characters",
                ErrorType::BadRequest,
            ));
        }

        let txn = ctx.transaction();
        let row = site_creation_invite::ActiveModel {
            token_hash: Set(token_hash),
            token_prefix: Set(token_prefix.clone()),
            created_by: Set(input.actor_user_id),
            intended_for_user_id: Set(input.intended_for_user_id),
            note: Set(note.clone()),
            expires_at: Set(expires_at),
            consumed_at: Set(None),
            consumed_by: Set(None),
            created_site_id: Set(None),
            revoked_at: Set(None),
            revoked_by: Set(None),
            created_at: Set(created_at),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to issue site creation invite token",
                ErrorType::DatabaseQuery,
            )
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::SiteCreationInviteIssued {
                invite_id: row.invite_id,
                intended_for_user_id: row.intended_for_user_id,
                actor_user_id: input.actor_user_id,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit site creation invite issuance",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(IssuedSiteCreationInvite {
            invite_id: row.invite_id,
            token: raw_token,
            token_prefix,
            intended_for_user_id: row.intended_for_user_id,
            note,
            expires_at,
            created_at,
        })
    }

    /// Lists all issued site creation invite tokens (metadata only; hashes/tokens are never exposed).
    pub async fn list_tokens(
        ctx: &ServiceContext<'_>,
    ) -> Result<Vec<SiteCreationInviteSummary>> {
        let txn = ctx.transaction();
        let rows = SiteCreationInvite::find()
            .order_by_desc(site_creation_invite::Column::InviteId)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list site creation invites",
                    ErrorType::DatabaseQuery,
                )
            })?;
        Ok(rows.into_iter().map(to_summary).collect())
    }

    /// Revokes an unused site creation invite token.
    pub async fn revoke_token(
        ctx: &ServiceContext<'_>,
        input: RevokeSiteCreationInviteInput,
    ) -> Result<SiteCreationInviteSummary> {
        let txn = ctx.transaction();
        let existing = SiteCreationInvite::find_by_id(input.invite_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site creation invite",
                    ErrorType::DatabaseQuery,
                )
            })?
            .ok_or_else(|| {
                Error::new("site creation invite not found", ErrorType::BadRequest)
            })?;

        if existing.consumed_at.is_some() {
            bail!(Error::new(
                "cannot revoke a site creation invite that has already been consumed",
                ErrorType::BadRequest,
            ));
        }
        if existing.revoked_at.is_some() {
            return Ok(to_summary(existing));
        }

        let mut active: site_creation_invite::ActiveModel = existing.into();
        active.revoked_at = Set(Some(now()));
        active.revoked_by = Set(Some(input.actor_user_id));
        let updated = active.update(txn).await.or_raise(|| {
            Error::new(
                "failed to revoke site creation invite",
                ErrorType::DatabaseQuery,
            )
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::SiteCreationInviteRevoked {
                invite_id: updated.invite_id,
                actor_user_id: input.actor_user_id,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit site creation invite revocation",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(to_summary(updated))
    }

    /// Validates a single-use site creation invite token for `actor_user_id` and marks it consumed.
    /// Returns the `invite_id` so the newly created `site_id` can be linked back once created.
    pub async fn consume_token(
        ctx: &ServiceContext<'_>,
        raw_token: &str,
        actor_user_id: i64,
    ) -> Result<i64> {
        let normalized = validate_invite_token_format(raw_token)?;
        let token_hash = hash_invite_token(&normalized);
        let txn = ctx.transaction();

        let invite = SiteCreationInvite::find()
            .filter(site_creation_invite::Column::TokenHash.eq(token_hash))
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to look up site creation invite token",
                    ErrorType::DatabaseQuery,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    "invalid or unknown site creation invite token",
                    ErrorType::PermissionDenied,
                )
            })?;

        let current_time = now();
        if invite.revoked_at.is_some() {
            bail!(Error::new(
                "site creation invite token has been revoked",
                ErrorType::PermissionDenied,
            ));
        }
        if invite.consumed_at.is_some() {
            bail!(Error::new(
                "site creation invite token has already been used",
                ErrorType::PermissionDenied,
            ));
        }
        if invite.expires_at.is_some_and(|exp| exp <= current_time) {
            bail!(Error::new(
                "site creation invite token has expired",
                ErrorType::PermissionDenied,
            ));
        }
        if let Some(intended) = invite.intended_for_user_id
            && intended != actor_user_id
        {
            bail!(Error::new(
                "site creation invite token is restricted to a different user",
                ErrorType::PermissionDenied,
            ));
        }

        let invite_id = invite.invite_id;
        let mut active: site_creation_invite::ActiveModel = invite.into();
        active.consumed_at = Set(Some(current_time));
        active.consumed_by = Set(Some(actor_user_id));
        active.update(txn).await.or_raise(|| {
            Error::new(
                "failed to consume site creation invite token",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(invite_id)
    }

    /// Records the created site ID on a consumed invite token.
    pub async fn link_created_site(
        ctx: &ServiceContext<'_>,
        invite_id: i64,
        site_id: i64,
    ) -> Result<()> {
        let txn = ctx.transaction();
        if let Some(invite) = SiteCreationInvite::find_by_id(invite_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load consumed invite", ErrorType::DatabaseQuery)
            })?
        {
            let mut active: site_creation_invite::ActiveModel = invite.into();
            active.created_site_id = Set(Some(site_id));
            active.update(txn).await.or_raise(|| {
                Error::new(
                    "failed to link created site to invite",
                    ErrorType::DatabaseQuery,
                )
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_token_validation_and_hashing() {
        assert!(validate_invite_token_format("short").is_err());
        assert!(validate_invite_token_format("bad token with spaces!").is_err());
        let valid = validate_invite_token_format("  wjinv_AbCdEf1234567890  ").unwrap();
        assert_eq!(valid, "wjinv_AbCdEf1234567890");

        let h1 = hash_invite_token(&valid);
        let h2 = hash_invite_token(&valid);
        assert_eq!(h1.len(), 64);
        assert_eq!(h1, h2);
        assert_ne!(h1, hash_invite_token("wjinv_DifferentToken1234"));
    }
}
