/*
 * services/user/service/validation.rs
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

use super::{SLUG_UNIQUE_INDEX, UserService, VERIFIED_EMAIL_UNIQUE_INDEX};
use crate::config::Config;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::FilterService;
use crate::services::ServiceContext;
use crate::services::audit::ObjectScope;
use crate::services::email::{EmailClassification, EmailValidationOutput};
use crate::services::filter::{FilterClass, FilterFlag, FilterType};
use crate::types::UserType;
use crate::utils::confusable_skeleton;
use crate::utils::contains_invisible_format_characters;
use sea_orm::sea_query::{Expr, SimpleExpr};
use sea_orm::{ConnectionTrait, DbErr, FromQueryResult, SqlErr, Statement, Value};
use serde_json::Value as JsonValue;
use std::net::IpAddr;

#[derive(Debug, FromQueryResult)]
pub(super) struct LiveUserSlug {
    pub(super) slug: String,
}

pub(super) async fn lock_email_claims(
    ctx: &ServiceContext<'_>,
    email: &str,
) -> Result<()> {
    ctx.transaction()
        .execute_raw(Statement::from_sql_and_values(
            sea_orm::DatabaseBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended('email-claim:' || lower(normalize($1, nfkc)), 0))",
            [Value::from(email.to_owned())],
        ))
        .await
        .or_raise(|| Error::new("failed to serialize email claims", ErrorType::User))?;
    Ok(())
}

pub(super) fn validate_forum_signature(signature: &str) -> Result<()> {
    if signature.chars().count() > 400 {
        bail!(Error::new(
            "forum signature cannot exceed 400 characters",
            ErrorType::BadRequest,
        ));
    }
    if signature.split('\n').count() > 4 {
        bail!(Error::new(
            "forum signature cannot exceed 4 lines",
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UserUniqueViolation {
    Slug,
    VerifiedEmail,
}

pub(super) fn user_unique_violation(error: &DbErr) -> Option<UserUniqueViolation> {
    let message = match error.sql_err() {
        Some(SqlErr::UniqueConstraintViolation(message)) => message,
        _ => return None,
    };

    if message.contains(VERIFIED_EMAIL_UNIQUE_INDEX) {
        Some(UserUniqueViolation::VerifiedEmail)
    } else if message.contains(SLUG_UNIQUE_INDEX) {
        Some(UserUniqueViolation::Slug)
    } else {
        None
    }
}

pub(super) fn get_user_slug(name: &str, user_type: UserType) -> String {
    use crate::utils::{normalize_page_slug, normalize_slug_without_category_separator};

    if user_type == UserType::Site {
        debug_assert!(
            name.starts_with("site:"),
            "Site user slug does not start with 'site:'",
        );

        normalize_page_slug(name)
    } else {
        normalize_slug_without_category_separator(name)
    }
}

pub(super) fn check_user_name(config: &Config, slug: &str, name: &str) -> Result<()> {
    if contains_invisible_format_characters(slug)
        || contains_invisible_format_characters(name)
    {
        error!("User name contains invisible format characters");
        bail!(Error::new(
            "cannot use user name, it contains invisible format characters",
            ErrorType::UserNameInvalidCharacters,
        ));
    }

    if slug.is_empty() {
        error!("Cannot create user with empty slug");
        bail!(Error::new(
            "cannot create user with empty slug",
            ErrorType::UserSlugEmpty
        ));
    }

    if name.len() < config.minimum_name_bytes {
        error!(
            "User's name is not long enough ({} < {} bytes)",
            slug.len(),
            config.minimum_name_bytes,
        );
        bail!(Error::new(
            format!(
                "cannot create user, name is not long enough ({} < {} bytes)",
                slug.len(),
                config.minimum_name_bytes,
            ),
            ErrorType::UserNameTooShort,
        ));
    }

    let char_count = name.chars().count();
    if char_count < config.minimum_name_chars {
        error!(
            "User's name is not long enough ({} < {} chars)",
            char_count, config.minimum_name_chars,
        );
        bail!(Error::new(
            format!(
                "cannot create user, name is not long enough ({} < {} chars)",
                char_count, config.minimum_name_chars,
            ),
            ErrorType::UserNameTooShort,
        ));
    }

    Ok(())
}

pub(crate) fn nfkc_email_eq(email: &str) -> SimpleExpr {
    Expr::cust_with_values(
        "lower(normalize(email, nfkc)) = lower(normalize($1, nfkc))",
        [email.to_owned()],
    )
}

pub(super) fn check_email_validation(
    user_slug: &str,
    validation_output: &EmailValidationOutput,
) -> Result<JsonValue> {
    let make_error = || {
        Error::new(
            format!(
                "failed to validate email for user '{}':\n{:#?}",
                user_slug, validation_output,
            ),
            ErrorType::EmailVerification,
        )
    };

    match validation_output.classification {
        EmailClassification::Normal => {
            info!("User {user_slug}'s email was validated successfully");
        }

        EmailClassification::Alias => {
            info!("User {user_slug}'s email was validated successfully (is an alias)");
        }

        EmailClassification::Role => {
            info!(
                "User {user_slug}'s email was verified successfully (is a role account)"
            );
        }

        EmailClassification::Disposable => {
            error!(
                "User {user_slug}'s email is disposable and did not pass verification",
            );
            bail!(Error::new(
                "cannot create user, disposable emails are not permitted",
                ErrorType::DisallowedEmail,
            ));
        }

        EmailClassification::Spam => {
            error!("User {user_slug}'s email is spam and did not pass verification",);
            bail!(Error::new(
                "cannot create user, email address flagged as spam",
                ErrorType::DisallowedEmail,
            ));
        }

        EmailClassification::Invalid => {
            error!("User {user_slug}'s email is invalid and did not pass verification");
            bail!(Error::new(
                "cannot create user, email appears to be invalid",
                ErrorType::InvalidEmail,
            ));
        }
    }

    let validation_json = serde_json::to_value(validation_output).or_raise(make_error)?;
    Ok(validation_json)
}

pub(super) fn should_check_filter(
    bypass_filter: bool,
    user_type: UserType,
    user_id: Option<i64>,
) -> bool {
    use crate::constants::{
        ADMIN_USER_ID, ANONYMOUS_USER_ID, SAMPLE_USER_ID, SYSTEM_USER_ID,
    };

    if bypass_filter {
        return false;
    }

    if let Some(user_id) = user_id
        && matches!(
            user_id,
            ADMIN_USER_ID | SYSTEM_USER_ID | ANONYMOUS_USER_ID | SAMPLE_USER_ID,
        )
    {
        return false;
    }

    !matches!(user_type, UserType::Site | UserType::System)
}

pub const MAX_PRONOUNS_LENGTH: usize = 99;

pub fn normalize_pronouns(pronouns: Option<String>) -> Result<Option<String>> {
    let Some(raw) = pronouns else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_PRONOUNS_LENGTH {
        bail!(Error::new(
            format!("pronouns must be at most {MAX_PRONOUNS_LENGTH} characters"),
            ErrorType::BadRequest,
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameChangeAllowance {
    AllowedByToken,
    AllowedByCooldown,
    OnCooldown {
        next_available_at: time::OffsetDateTime,
    },
    Exhausted,
}

pub fn evaluate_name_change_allowance(
    name_changes_left: i16,
    last_renamed_at: Option<time::OffsetDateTime>,
    last_name_change_added_at: time::OffsetDateTime,
    cooldown: Option<std::time::Duration>,
    current_time: time::OffsetDateTime,
) -> NameChangeAllowance {
    if name_changes_left > 0 {
        return NameChangeAllowance::AllowedByToken;
    }

    let Some(cooldown) = cooldown else {
        return NameChangeAllowance::Exhausted;
    };

    let reference_time = last_renamed_at.unwrap_or(last_name_change_added_at);
    let next_available_at = reference_time + cooldown;
    if current_time >= next_available_at {
        NameChangeAllowance::AllowedByCooldown
    } else {
        NameChangeAllowance::OnCooldown { next_available_at }
    }
}

pub(super) const MAX_PLATFORM_BAN_REASON_LEN: usize = 500;

pub fn normalize_platform_ban_reason(reason: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = reason else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_PLATFORM_BAN_REASON_LEN {
        bail!(Error::new(
            format!(
                "platform ban reason exceeds maximum length of {MAX_PLATFORM_BAN_REASON_LEN} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

pub fn is_protected_from_platform_ban(user_id: i64) -> bool {
    use crate::constants::{
        ADMIN_USER_ID, ANONYMOUS_USER_ID, SAMPLE_USER_ID, SYSTEM_USER_ID,
    };
    matches!(
        user_id,
        ADMIN_USER_ID | SYSTEM_USER_ID | ANONYMOUS_USER_ID | SAMPLE_USER_ID
    )
}

impl UserService {
    pub(super) async fn check_slug_confusable(
        ctx: &ServiceContext<'_>,
        slug: &str,
        exclude_user_id: Option<i64>,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!("failed to check slug '{slug}' for confusable collisions"),
                ErrorType::User,
            )
        };

        let skeleton = confusable_skeleton(slug);
        let txn = ctx.transaction();

        let rows = LiveUserSlug::find_by_statement(Statement::from_sql_and_values(
            txn.get_database_backend(),
            r#"SELECT slug FROM "user" WHERE deleted_at IS NULL AND user_id <> $1"#,
            [Value::from(exclude_user_id.unwrap_or(i64::MIN))],
        ))
        .all(txn)
        .await
        .or_raise(make_error)?;

        for row in rows {
            if row.slug != slug && confusable_skeleton(&row.slug) == skeleton {
                error!(
                    "Slug '{slug}' is confusable with existing user slug '{}'",
                    row.slug,
                );
                bail!(Error::new(
                    format!(
                        "cannot use slug '{slug}', it is confusable with another user's slug"
                    ),
                    ErrorType::UserExists,
                ));
            }
        }

        Ok(())
    }

    pub(super) async fn run_name_filter(
        ctx: &ServiceContext<'_>,
        name: &str,
        slug: &str,
        object: ObjectScope,
        ip_address: IpAddr,
        override_requested: bool,
    ) -> Result<Vec<FilterFlag>> {
        info!("Checking user name data against filters...");

        let make_error = || Error::new("user failed name filter", ErrorType::User);

        let filter_matcher =
            FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::User)
                .await
                .or_raise(make_error)?;

        let (result1, result2) = join!(
            filter_matcher.verify_or_override(
                ctx,
                "name",
                name,
                object,
                None,
                ip_address,
                override_requested,
            ),
            filter_matcher.verify_or_override(
                ctx,
                "slug",
                slug,
                object,
                None,
                ip_address,
                override_requested,
            ),
        );
        let (flags1, flags2) = raise_multiple!(result1, result2; make_error);

        Ok([flags1, flags2].concat())
    }

    pub(super) async fn run_email_filter(
        ctx: &ServiceContext<'_>,
        email: &str,
        object: ObjectScope,
        ip_address: IpAddr,
        override_requested: bool,
    ) -> Result<Vec<FilterFlag>> {
        info!("Checking user email data against filters...");

        let make_error = || Error::new("user failed email filter", ErrorType::User);

        let filter_matcher =
            FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Email)
                .await
                .or_raise(make_error)?;

        filter_matcher
            .verify_or_override(
                ctx,
                "email",
                email,
                object,
                None,
                ip_address,
                override_requested,
            )
            .await
            .or_raise(make_error)
    }
}

#[cfg(test)]
pub(super) mod tests;
