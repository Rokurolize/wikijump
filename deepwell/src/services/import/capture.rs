/*
 * services/import/capture.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::user::Entity as User;
use crate::models::wikidot_username_capture::{
    self, Entity as WikidotUsernameCapture, Model as WikidotUsernameCaptureModel,
};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CaptureWikidotUsername {
    pub wikidot_username: String,
    pub wikidot_user_id: Option<i64>,
    pub beneficiary_user_id: i64,
    pub approved_by_user_id: i64,
    #[serde(default)]
    pub reason: String,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ReleaseWikidotUsernameCapture {
    pub wikidot_username: String,
    pub actor_user_id: i64,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CheckWikidotBridgeClaim {
    pub wikidot_username: String,
    pub claimant_user_id: i64,
    pub claimant_wikidot_user_id: Option<i64>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum WikidotBridgeClaimCheck {
    Allowed,
    AllowedForBeneficiary {
        capture_id: i64,
        captured_wikidot_slug: String,
    },
    BlockedByCapture {
        capture_id: i64,
        captured_wikidot_slug: String,
        beneficiary_user_id: i64,
    },
}

#[derive(Debug)]
pub struct WikidotUsernameCaptureService;

pub fn normalize_wikidot_capture_slug(username: &str) -> Result<String> {
    let trimmed = username.trim();
    if trimmed.is_empty() {
        return Err(Error::new(
            "captured Wikidot username cannot be empty",
            ErrorType::BadRequest,
        )
        .into());
    }
    let mut slug = trimmed.to_owned();
    wikidot_normalize::normalize(&mut slug);
    if slug.is_empty() {
        return Err(Error::new(
            "captured Wikidot username normalized to an empty slug",
            ErrorType::BadRequest,
        )
        .into());
    }
    Ok(slug)
}

pub fn evaluate_bridge_claim(
    capture: Option<&WikidotUsernameCaptureModel>,
    claimant_user_id: i64,
    _claimant_wikidot_user_id: Option<i64>,
) -> WikidotBridgeClaimCheck {
    let Some(capture) = capture else {
        return WikidotBridgeClaimCheck::Allowed;
    };
    if capture.beneficiary_user_id == claimant_user_id {
        WikidotBridgeClaimCheck::AllowedForBeneficiary {
            capture_id: capture.capture_id,
            captured_wikidot_slug: capture.captured_wikidot_slug.clone(),
        }
    } else {
        WikidotBridgeClaimCheck::BlockedByCapture {
            capture_id: capture.capture_id,
            captured_wikidot_slug: capture.captured_wikidot_slug.clone(),
            beneficiary_user_id: capture.beneficiary_user_id,
        }
    }
}

impl WikidotUsernameCaptureService {
    pub async fn capture(
        ctx: &ServiceContext<'_>,
        CaptureWikidotUsername {
            wikidot_username,
            wikidot_user_id,
            beneficiary_user_id,
            approved_by_user_id,
            reason,
            ip_address,
        }: CaptureWikidotUsername,
    ) -> Result<WikidotUsernameCaptureModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to capture Wikidot username '{wikidot_username}' for user ID {beneficiary_user_id}"
                ),
                ErrorType::DatabaseImport,
            )
        };
        let slug = normalize_wikidot_capture_slug(&wikidot_username)?;
        let txn = ctx.transaction();

        let beneficiary_exists = User::find_by_id(beneficiary_user_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .is_some();
        if !beneficiary_exists {
            bail!(Error::new(
                format!("beneficiary user ID {beneficiary_user_id} not found"),
                ErrorType::UserNotFound,
            ));
        }

        if let Some(existing) = WikidotUsernameCapture::find()
            .filter(wikidot_username_capture::Column::CapturedWikidotSlug.eq(&slug))
            .one(txn)
            .await
            .or_raise(make_error)?
        {
            if existing.beneficiary_user_id == beneficiary_user_id {
                return Ok(existing);
            }
            bail!(Error::new(
                format!(
                    "Wikidot username '{slug}' is already captured by user ID {}",
                    existing.beneficiary_user_id
                ),
                ErrorType::BadRequest,
            ));
        }

        let model = wikidot_username_capture::ActiveModel {
            captured_wikidot_username: Set(wikidot_username.trim().to_owned()),
            captured_wikidot_slug: Set(slug.clone()),
            captured_wikidot_user_id: Set(wikidot_user_id),
            beneficiary_user_id: Set(beneficiary_user_id),
            approved_by_user_id: Set(approved_by_user_id),
            reason: Set(reason.trim().to_owned()),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::WikidotUsernameCapture {
                actor_user_id: approved_by_user_id,
                beneficiary_user_id,
                captured_wikidot_slug: &slug,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(model)
    }

    pub async fn release(
        ctx: &ServiceContext<'_>,
        ReleaseWikidotUsernameCapture {
            wikidot_username,
            actor_user_id,
            ip_address,
        }: ReleaseWikidotUsernameCapture,
    ) -> Result<bool> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to release captured Wikidot username '{wikidot_username}'"
                ),
                ErrorType::DatabaseImport,
            )
        };
        let slug = normalize_wikidot_capture_slug(&wikidot_username)?;
        let txn = ctx.transaction();
        let Some(existing) = WikidotUsernameCapture::find()
            .filter(wikidot_username_capture::Column::CapturedWikidotSlug.eq(&slug))
            .one(txn)
            .await
            .or_raise(make_error)?
        else {
            return Ok(false);
        };

        let beneficiary_user_id = existing.beneficiary_user_id;
        WikidotUsernameCapture::delete_by_id(existing.capture_id)
            .exec(txn)
            .await
            .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::WikidotUsernameCaptureRelease {
                actor_user_id,
                beneficiary_user_id,
                captured_wikidot_slug: &slug,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(true)
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
    ) -> Result<Vec<WikidotUsernameCaptureModel>> {
        WikidotUsernameCapture::find()
            .order_by_desc(wikidot_username_capture::Column::CaptureId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list Wikidot username captures",
                    ErrorType::DatabaseImport,
                )
            })
    }

    pub async fn check_bridge_claim(
        ctx: &ServiceContext<'_>,
        input: CheckWikidotBridgeClaim,
    ) -> Result<WikidotBridgeClaimCheck> {
        let slug = normalize_wikidot_capture_slug(&input.wikidot_username)?;
        let existing = WikidotUsernameCapture::find()
            .filter(wikidot_username_capture::Column::CapturedWikidotSlug.eq(&slug))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to check Wikidot username capture for '{slug}'"),
                    ErrorType::DatabaseImport,
                )
            })?;
        Ok(evaluate_bridge_claim(
            existing.as_ref(),
            input.claimant_user_id,
            input.claimant_wikidot_user_id,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::now;

    fn sample_capture() -> WikidotUsernameCaptureModel {
        WikidotUsernameCaptureModel {
            capture_id: 7,
            created_at: now(),
            captured_wikidot_username: "Jeremy".to_owned(),
            captured_wikidot_slug: "jeremy".to_owned(),
            captured_wikidot_user_id: Some(1001),
            beneficiary_user_id: 42,
            approved_by_user_id: 1,
            reason: "Admin-approved capture of abandoned Wikidot name".to_owned(),
        }
    }

    #[test]
    fn normalizes_wikidot_capture_slug_and_rejects_empty() {
        assert_eq!(
            normalize_wikidot_capture_slug("  Jeremy_1000  ").unwrap(),
            "jeremy-1000"
        );
        assert!(normalize_wikidot_capture_slug("   ").is_err());
    }

    #[test]
    fn captured_username_blocks_returning_legacy_account_but_allows_beneficiary() {
        let capture = sample_capture();

        assert_eq!(
            evaluate_bridge_claim(None, 99, Some(1001)),
            WikidotBridgeClaimCheck::Allowed
        );
        assert_eq!(
            evaluate_bridge_claim(Some(&capture), 42, Some(2002)),
            WikidotBridgeClaimCheck::AllowedForBeneficiary {
                capture_id: 7,
                captured_wikidot_slug: "jeremy".to_owned(),
            }
        );
        assert_eq!(
            evaluate_bridge_claim(Some(&capture), 99, Some(1001)),
            WikidotBridgeClaimCheck::BlockedByCapture {
                capture_id: 7,
                captured_wikidot_slug: "jeremy".to_owned(),
                beneficiary_user_id: 42,
            }
        );
    }
}
