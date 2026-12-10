use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set,
};

use super::structs::{
    ListPseudonymRevealsInput, PseudonymPublicView, PseudonymResolveInput,
    PseudonymResolvedView, PseudonymRevealLogEntry, PseudonymTargetType,
    RegisterPseudonymInput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::pseudonym_reveal_log::{self, Entity as PseudonymRevealLog};
use crate::models::user_pseudonym::{self, Entity as UserPseudonym};
use crate::services::audit::AuditEvent;
use crate::services::{AuditService, ServiceContext};
use crate::utils::now;

const DEFAULT_ANONYMOUS_LABEL: &str = "Anonymous";
const MAX_DISPLAY_NAME_LEN: usize = 80;
const MIN_REASON_LEN: usize = 3;
const MAX_REASON_LEN: usize = 1000;
const DEFAULT_LIST_LIMIT: u64 = 50;
const MAX_LIST_LIMIT: u64 = 200;

pub fn normalize_pseudonym_display_name(
    is_anonymous: bool,
    alias_name: Option<&str>,
) -> Result<String> {
    if is_anonymous {
        return Ok(DEFAULT_ANONYMOUS_LABEL.to_owned());
    }

    let raw = alias_name.unwrap_or("").trim();
    if raw.is_empty() {
        bail!(Error::new(
            "pseudonymous post requires a non-empty alias_name when is_anonymous is false",
            ErrorType::BadRequest,
        ));
    }
    if raw.chars().count() > MAX_DISPLAY_NAME_LEN {
        bail!(Error::new(
            format!(
                "pseudonym alias_name must be at most {MAX_DISPLAY_NAME_LEN} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    if raw.chars().any(char::is_control) {
        bail!(Error::new(
            "pseudonym alias_name must not contain control characters",
            ErrorType::BadRequest,
        ));
    }

    Ok(raw.to_owned())
}

pub fn validate_reveal_reason(reason: &str) -> Result<String> {
    let trimmed = reason.trim();
    let len = trimmed.chars().count();
    if !(MIN_REASON_LEN..=MAX_REASON_LEN).contains(&len) {
        bail!(Error::new(
            format!(
                "pseudonym reveal reason must be between {MIN_REASON_LEN} and {MAX_REASON_LEN} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(trimmed.to_owned())
}

fn model_to_public(model: user_pseudonym::Model) -> Result<PseudonymPublicView> {
    let target_type =
        PseudonymTargetType::parse(&model.target_type).ok_or_else(|| {
            Error::new(
                format!("unknown pseudonym target_type '{}'", model.target_type),
                ErrorType::BadRequest,
            )
        })?;
    Ok(PseudonymPublicView {
        pseudonym_id: model.pseudonym_id,
        site_id: model.site_id,
        is_anonymous: model.is_anonymous,
        display_name: model.display_name,
        target_type,
        target_id: model.target_id,
        created_at: model.created_at,
    })
}

#[derive(Debug)]
pub struct PseudonymService;

impl PseudonymService {
    /// Attach an account-linked anonymous or pseudonymous display identity to a target
    /// (page revision, forum post, or forum thread). The real `user_id` is retained privately
    /// so authorized site staff can resolve it for disciplinary or official concerns.
    pub async fn register_identity(
        ctx: &ServiceContext<'_>,
        input: RegisterPseudonymInput,
    ) -> Result<PseudonymPublicView> {
        let display_name = normalize_pseudonym_display_name(
            input.is_anonymous,
            input.alias_name.as_deref(),
        )?;
        let txn = ctx.transaction();

        let active = user_pseudonym::ActiveModel {
            site_id: Set(input.site_id),
            user_id: Set(input.user_id),
            is_anonymous: Set(input.is_anonymous),
            display_name: Set(display_name),
            target_type: Set(input.target_type.as_str().to_owned()),
            target_id: Set(input.target_id),
            created_at: Set(now()),
            ..Default::default()
        };

        let inserted = active.insert(txn).await.or_raise(|| {
            Error::new(
                "failed to register pseudonymous identity",
                ErrorType::DatabaseQuery,
            )
        })?;

        model_to_public(inserted)
    }

    /// Returns the public display label for a target without exposing the real `user_id`.
    pub async fn get_public_identity(
        ctx: &ServiceContext<'_>,
        target_type: PseudonymTargetType,
        target_id: i64,
    ) -> Result<Option<PseudonymPublicView>> {
        let txn = ctx.transaction();
        let found = UserPseudonym::find()
            .filter(user_pseudonym::Column::TargetType.eq(target_type.as_str()))
            .filter(user_pseudonym::Column::TargetId.eq(target_id))
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query pseudonymous identity",
                    ErrorType::DatabaseQuery,
                )
            })?;

        found.map(model_to_public).transpose()
    }

    /// Staff-only audited resolution of the underlying account behind an anonymous/pseudonymous post.
    pub async fn resolve_author(
        ctx: &ServiceContext<'_>,
        input: PseudonymResolveInput,
    ) -> Result<PseudonymResolvedView> {
        let reason = validate_reveal_reason(&input.reason)?;
        let txn = ctx.transaction();

        let record = UserPseudonym::find()
            .filter(user_pseudonym::Column::TargetType.eq(input.target_type.as_str()))
            .filter(user_pseudonym::Column::TargetId.eq(input.target_id))
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to look up pseudonymous identity",
                    ErrorType::DatabaseQuery,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    "no pseudonymous identity found for target",
                    ErrorType::BadRequest,
                )
            })?;

        let revealed_at = now();
        let log_row = pseudonym_reveal_log::ActiveModel {
            pseudonym_id: Set(record.pseudonym_id),
            site_id: Set(record.site_id),
            revealed_by: Set(input.actor_user_id),
            reason: Set(reason.clone()),
            created_at: Set(revealed_at),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to record pseudonym reveal log",
                ErrorType::DatabaseQuery,
            )
        })?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::PseudonymRevealed {
                site_id: record.site_id,
                pseudonym_id: record.pseudonym_id,
                target_user_id: record.user_id,
                actor_user_id: input.actor_user_id,
                reason: &reason,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to write pseudonym reveal audit event",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(PseudonymResolvedView {
            pseudonym_id: record.pseudonym_id,
            site_id: record.site_id,
            target_type: input.target_type,
            target_id: record.target_id,
            is_anonymous: record.is_anonymous,
            display_name: record.display_name,
            real_user_id: record.user_id,
            reveal_id: log_row.reveal_id,
            reason,
            revealed_at,
        })
    }

    /// Lists staff reveal audit entries for a site.
    pub async fn list_reveal_logs(
        ctx: &ServiceContext<'_>,
        input: ListPseudonymRevealsInput,
    ) -> Result<Vec<PseudonymRevealLogEntry>> {
        let limit = input
            .limit
            .unwrap_or(DEFAULT_LIST_LIMIT)
            .clamp(1, MAX_LIST_LIMIT);
        let txn = ctx.transaction();

        let rows = PseudonymRevealLog::find()
            .filter(pseudonym_reveal_log::Column::SiteId.eq(input.site_id))
            .order_by_desc(pseudonym_reveal_log::Column::RevealId)
            .limit(limit)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list pseudonym reveal logs",
                    ErrorType::DatabaseQuery,
                )
            })?;

        Ok(rows
            .into_iter()
            .map(|r| PseudonymRevealLogEntry {
                reveal_id: r.reveal_id,
                pseudonym_id: r.pseudonym_id,
                site_id: r.site_id,
                revealed_by: r.revealed_by,
                reason: r.reason,
                created_at: r.created_at,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anonymous_uses_canonical_label_ignoring_alias() {
        let label = normalize_pseudonym_display_name(true, Some("Pen Name")).unwrap();
        assert_eq!(label, "Anonymous");
    }

    #[test]
    fn pseudonymous_trims_and_validates_alias() {
        let label =
            normalize_pseudonym_display_name(false, Some("  Dr. Clef  ")).unwrap();
        assert_eq!(label, "Dr. Clef");

        assert!(normalize_pseudonym_display_name(false, None).is_err());
        assert!(normalize_pseudonym_display_name(false, Some("   ")).is_err());
        assert!(normalize_pseudonym_display_name(false, Some("bad\nname")).is_err());
        assert!(normalize_pseudonym_display_name(false, Some(&"a".repeat(81))).is_err());
    }

    #[test]
    fn reveal_reason_requires_meaningful_justification() {
        assert!(validate_reveal_reason("  ").is_err());
        assert!(validate_reveal_reason("ab").is_err());
        assert_eq!(
            validate_reveal_reason("  Harassment investigation #42  ").unwrap(),
            "Harassment investigation #42"
        );
    }

    #[test]
    fn target_type_round_trip() {
        for t in [
            PseudonymTargetType::PageRevision,
            PseudonymTargetType::ForumPost,
            PseudonymTargetType::ForumThread,
        ] {
            assert_eq!(PseudonymTargetType::parse(t.as_str()), Some(t));
        }
        assert_eq!(PseudonymTargetType::parse("unknown"), None);
    }
}
