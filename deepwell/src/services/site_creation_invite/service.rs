use rand::distr::{Alphanumeric, SampleString};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set,
};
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
            .lock_exclusive()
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
    use crate::services::user::test_support::Script;
    use serde_json::json;
    use std::net::{IpAddr, Ipv4Addr};
    use time::OffsetDateTime;

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const TOKEN: &str = "wjinv_AbCdEf1234567890";

    fn invite() -> site_creation_invite::Model {
        site_creation_invite::Model {
            invite_id: 5,
            token_hash: hash_invite_token(TOKEN),
            token_prefix: str!("wjinv_AbCdEf"),
            created_by: 7,
            intended_for_user_id: Some(42),
            note: Some(str!("for the team")),
            expires_at: None,
            consumed_at: None,
            consumed_by: None,
            created_site_id: None,
            revoked_at: None,
            revoked_by: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn revoked_invite() -> site_creation_invite::Model {
        site_creation_invite::Model {
            revoked_at: Some(OffsetDateTime::UNIX_EPOCH),
            revoked_by: Some(7),
            ..invite()
        }
    }

    fn consumed_invite() -> site_creation_invite::Model {
        site_creation_invite::Model {
            consumed_at: Some(OffsetDateTime::UNIX_EPOCH),
            consumed_by: Some(42),
            ..invite()
        }
    }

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
    #[test]
    fn token_length_limits_are_inclusive() {
        for (length, accepted) in [
            (MIN_TOKEN_LEN - 1, false),
            (MIN_TOKEN_LEN, true),
            (MAX_TOKEN_LEN, true),
            (MAX_TOKEN_LEN + 1, false),
        ] {
            let token = validate_invite_token_format(&"a".repeat(length));
            assert_eq!(token.is_ok(), accepted, "{length}");
        }
    }

    fn policy(value: serde_json::Value) -> platform_setting::Model {
        platform_setting::Model {
            key: SITE_CREATION_INVITE_ONLY_KEY.to_owned(),
            value,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            updated_by: None,
        }
    }

    #[tokio::test]
    async fn site_creation_is_open_unless_the_setting_is_true() {
        for (stored, expected) in [
            (vec![policy(json!(true))], true),
            (vec![policy(json!(false))], false),
            (vec![policy(json!("true"))], false),
            (vec![], false),
        ] {
            let (invite_only, sql) = Script::default()
                .rows(stored)
                .run(SiteCreationInviteService::is_invite_only)
                .await;
            assert_eq!(invite_only.unwrap(), expected);
            assert!(sql[0].contains(r#""key" = 'site_creation_invite_only'"#));
        }
    }

    async fn close_site_creation(
        ctx: &ServiceContext<'_>,
    ) -> Result<SiteCreationPolicyOutput> {
        SiteCreationInviteService::set_invite_only(ctx, true).await
    }

    #[tokio::test]
    async fn invite_only_policy_updates_the_stored_setting_or_creates_it() {
        let updating = Script::default()
            .rows([policy(json!(false))])
            .rows([policy(json!(true))]);
        let (output, sql) = updating.run(close_site_creation).await;
        assert!(output.unwrap().invite_only);
        assert!(
            sql[1].starts_with(r#"UPDATE "platform_setting" SET "value" = 'true', "#)
        );
        assert!(sql[1].contains(r#""key" = 'site_creation_invite_only'"#));

        let creating = Script::default().no_rows().rows([policy(json!(true))]);
        let (output, sql) = creating.run(close_site_creation).await;
        assert!(output.unwrap().invite_only);
        assert!(sql[1].starts_with(r#"INSERT INTO "platform_setting""#));
        assert!(sql[1].contains("('site_creation_invite_only', 'true', "));

        for script in [updating, creating] {
            script
                .assert_failures_surface(ErrorType::DatabaseQuery, close_site_creation)
                .await;
        }
    }

    #[tokio::test]
    async fn invite_only_policy_can_be_switched_off() {
        let (output, sql) = Script::default()
            .rows([policy(json!(true))])
            .rows([policy(json!(false))])
            .run(async |ctx| SiteCreationInviteService::set_invite_only(ctx, false).await)
            .await;
        assert!(!output.unwrap().invite_only);
        assert!(sql[1].contains(r#"SET "value" = 'false', "#));
    }

    #[tokio::test]
    async fn invite_only_lookup_reports_a_database_failure() {
        Script::default()
            .rows([policy(json!(true))])
            .assert_failures_surface(
                ErrorType::DatabaseQuery,
                SiteCreationInviteService::is_invite_only,
            )
            .await;
    }

    fn issue_input() -> IssueSiteCreationInviteInput {
        IssueSiteCreationInviteInput {
            intended_for_user_id: Some(42),
            note: Some(str!("  for the team ")),
            ttl_seconds: None,
            actor_user_id: 7,
            ip_address: IP,
        }
    }

    fn issuance() -> Script {
        Script::default().rows([invite()]).value("event_id", 1i64)
    }

    async fn issue(ctx: &ServiceContext<'_>) -> Result<IssuedSiteCreationInvite> {
        SiteCreationInviteService::issue_token(ctx, issue_input()).await
    }

    #[tokio::test]
    async fn issued_token_is_returned_once_and_only_its_hash_is_stored() {
        let (issued, sql) = issuance().run(issue).await;
        let issued = issued.unwrap();
        assert_eq!(issued.invite_id, 5);
        assert_eq!(issued.intended_for_user_id, Some(42));
        assert_eq!(issued.note.as_deref(), Some("for the team"));
        assert_eq!(
            issued.expires_at,
            Some(issued.created_at + Duration::days(7))
        );
        assert!(issued.token.starts_with("wjinv_"));
        assert_eq!(issued.token.len(), 6 + GENERATED_TOKEN_LEN);
        assert_eq!(issued.token_prefix, &issued.token[..12]);
        assert_eq!(
            validate_invite_token_format(&issued.token).unwrap(),
            issued.token,
        );

        assert!(sql[0].starts_with(r#"INSERT INTO "site_creation_invite""#));
        assert!(sql[0].contains(&hash_invite_token(&issued.token)));
        assert!(sql[0].contains("7, 42, 'for the team', "));
        assert!(sql[1].contains("'platform.site_creation_invite_issued'"));
        assert!(!sql.iter().any(|sql| sql.contains(&issued.token)));
    }

    #[tokio::test]
    async fn invite_lifetime_is_kept_between_a_minute_and_a_year() {
        for (requested, granted) in [
            (-1, 60),
            (59, 60),
            (61, 61),
            (MAX_TTL_SECONDS, MAX_TTL_SECONDS),
            (MAX_TTL_SECONDS + 1, MAX_TTL_SECONDS),
        ] {
            let input = IssueSiteCreationInviteInput {
                ttl_seconds: Some(requested),
                ..issue_input()
            };
            let (issued, _) = issuance()
                .run(async |ctx| SiteCreationInviteService::issue_token(ctx, input).await)
                .await;
            let issued = issued.unwrap();
            assert_eq!(
                issued.expires_at,
                Some(issued.created_at + Duration::seconds(granted)),
                "{requested}",
            );
        }
    }

    #[tokio::test]
    async fn invite_note_may_be_blank_or_up_to_500_characters() {
        let longest = "\u{e9}".repeat(500);
        for (note, expected) in [
            (Some(str!("  ")), None),
            (None, None),
            (Some(longest.clone()), Some(longest)),
        ] {
            let input = IssueSiteCreationInviteInput {
                note,
                ..issue_input()
            };
            let (issued, _) = issuance()
                .run(async |ctx| SiteCreationInviteService::issue_token(ctx, input).await)
                .await;
            assert_eq!(issued.unwrap().note, expected);
        }

        let input = IssueSiteCreationInviteInput {
            note: Some("n".repeat(501)),
            ..issue_input()
        };
        let (issued, sql) = Script::default()
            .run(async |ctx| SiteCreationInviteService::issue_token(ctx, input).await)
            .await;
        assert_eq!(issued.unwrap_err().error_type, ErrorType::BadRequest);
        assert!(sql.is_empty());
    }

    #[tokio::test]
    async fn issuing_an_invite_reports_database_failures() {
        issuance()
            .assert_failures_surface(ErrorType::DatabaseQuery, issue)
            .await;
    }

    #[tokio::test]
    async fn listed_invites_carry_their_state_but_never_the_token_hash() {
        let used = site_creation_invite::Model {
            invite_id: 6,
            expires_at: Some(OffsetDateTime::UNIX_EPOCH),
            created_site_id: Some(9),
            revoked_at: Some(OffsetDateTime::UNIX_EPOCH),
            revoked_by: Some(8),
            ..consumed_invite()
        };
        let script = Script::default().rows([used, invite()]);
        let (invites, sql) = script.run(SiteCreationInviteService::list_tokens).await;
        let invites = invites.unwrap();
        assert_eq!(
            invites[0],
            SiteCreationInviteSummary {
                invite_id: 6,
                token_prefix: str!("wjinv_AbCdEf"),
                created_by: 7,
                intended_for_user_id: Some(42),
                note: Some(str!("for the team")),
                expires_at: Some(OffsetDateTime::UNIX_EPOCH),
                consumed_at: Some(OffsetDateTime::UNIX_EPOCH),
                consumed_by: Some(42),
                created_site_id: Some(9),
                revoked_at: Some(OffsetDateTime::UNIX_EPOCH),
                revoked_by: Some(8),
                created_at: OffsetDateTime::UNIX_EPOCH,
            },
        );
        assert_eq!(invites[1], to_summary(invite()));
        assert!(sql[0].ends_with(r#"ORDER BY "site_creation_invite"."invite_id" DESC"#));
        let response = serde_json::to_string(&invites).unwrap();
        assert!(!response.contains(&hash_invite_token(TOKEN)));

        script
            .assert_failures_surface(
                ErrorType::DatabaseQuery,
                SiteCreationInviteService::list_tokens,
            )
            .await;
    }

    async fn revoke(ctx: &ServiceContext<'_>) -> Result<SiteCreationInviteSummary> {
        let input = RevokeSiteCreationInviteInput {
            invite_id: 5,
            actor_user_id: 7,
            ip_address: IP,
        };
        SiteCreationInviteService::revoke_token(ctx, input).await
    }

    #[tokio::test]
    async fn revoking_an_unused_invite_records_who_revoked_it() {
        let script = Script::default()
            .rows([invite()])
            .rows([revoked_invite()])
            .value("event_id", 1i64);
        let (summary, sql) = script.run(revoke).await;
        assert_eq!(summary.unwrap(), to_summary(revoked_invite()));
        assert!(
            sql[1].starts_with(r#"UPDATE "site_creation_invite" SET "revoked_at" = '"#)
        );
        assert!(sql[1].contains(r#""revoked_by" = 7 WHERE"#));
        assert!(sql[1].contains(r#""site_creation_invite"."invite_id" = 5"#));
        assert!(sql[2].contains("'platform.site_creation_invite_revoked'"));

        script
            .assert_failures_surface(ErrorType::DatabaseQuery, revoke)
            .await;
    }

    #[tokio::test]
    async fn revoking_a_revoked_invite_again_writes_nothing() {
        let (summary, sql) = Script::default().rows([revoked_invite()]).run(revoke).await;
        assert_eq!(summary.unwrap(), to_summary(revoked_invite()));
        assert!(sql[0].starts_with("SELECT"));
    }

    #[tokio::test]
    async fn missing_and_consumed_invites_cannot_be_revoked() {
        for (stored, message) in [
            (vec![], "not found"),
            (vec![consumed_invite()], "already been consumed"),
        ] {
            let (summary, sql) = Script::default().rows(stored).run(revoke).await;
            let error = summary.unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest);
            assert!(error.message.contains(message), "{message}");
            assert!(sql[0].starts_with("SELECT"));
        }
    }

    async fn consume(ctx: &ServiceContext<'_>) -> Result<i64> {
        SiteCreationInviteService::consume_token(ctx, TOKEN, 42).await
    }

    #[tokio::test]
    async fn usable_invites_are_locked_and_marked_consumed_by_the_actor() {
        for usable in [
            invite(),
            site_creation_invite::Model {
                intended_for_user_id: None,
                expires_at: Some(now() + Duration::hours(1)),
                ..invite()
            },
        ] {
            let script = Script::default().rows([usable]).rows([consumed_invite()]);
            let (invite_id, sql) = script.run(consume).await;
            assert_eq!(invite_id.unwrap(), 5);
            assert!(sql[0].contains(&hash_invite_token(TOKEN)));
            assert!(sql[0].ends_with("FOR UPDATE"));
            assert!(
                sql[1].starts_with(
                    r#"UPDATE "site_creation_invite" SET "consumed_at" = '"#
                )
            );
            assert!(sql[1].contains(r#""consumed_by" = 42 WHERE"#));
            assert!(sql[1].contains(r#""site_creation_invite"."invite_id" = 5"#));

            script
                .assert_failures_surface(ErrorType::DatabaseQuery, consume)
                .await;
        }
    }

    #[tokio::test]
    async fn unusable_invites_are_refused_without_being_consumed() {
        let expired = site_creation_invite::Model {
            expires_at: Some(now()),
            ..invite()
        };
        let for_someone_else = site_creation_invite::Model {
            intended_for_user_id: Some(43),
            ..invite()
        };
        for (stored, message) in [
            (vec![], "invalid or unknown"),
            (vec![revoked_invite()], "has been revoked"),
            (vec![consumed_invite()], "already been used"),
            (vec![expired], "has expired"),
            (vec![for_someone_else], "restricted to a different user"),
        ] {
            let (invite_id, sql) = Script::default().rows(stored).run(consume).await;
            let error = invite_id.unwrap_err();
            assert_eq!(error.error_type, ErrorType::PermissionDenied);
            assert!(error.message.contains(message), "{message}");
            assert!(sql[0].starts_with("SELECT"));
        }
    }

    #[tokio::test]
    async fn malformed_token_is_refused_before_any_lookup() {
        let (invite_id, sql) = Script::default()
            .run(async |ctx| {
                SiteCreationInviteService::consume_token(ctx, "wjinv_' OR 1=1", 42).await
            })
            .await;
        assert_eq!(invite_id.unwrap_err().error_type, ErrorType::BadRequest);
        assert!(sql.is_empty());
    }

    async fn link(ctx: &ServiceContext<'_>) -> Result<()> {
        SiteCreationInviteService::link_created_site(ctx, 5, 9).await
    }

    #[tokio::test]
    async fn created_site_is_recorded_on_its_invite() {
        let script = Script::default()
            .rows([consumed_invite()])
            .rows([consumed_invite()]);
        let (linked, sql) = script.run(link).await;
        assert!(linked.is_ok());
        assert!(sql[1].starts_with(
            r#"UPDATE "site_creation_invite" SET "created_site_id" = 9 WHERE"#
        ));
        assert!(sql[1].contains(r#""site_creation_invite"."invite_id" = 5"#));

        script
            .assert_failures_surface(ErrorType::DatabaseQuery, link)
            .await;
    }

    #[tokio::test]
    async fn linking_a_missing_invite_writes_nothing() {
        let (linked, sql) = Script::default().no_rows().run(link).await;
        assert!(linked.is_ok());
        assert!(sql[0].starts_with("SELECT"));
    }
}
