/*
 * services/authentication/structs.rs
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

use crate::error::prelude::{Error, ErrorType, ExnError, Result};
use crate::models::user::Model as UserModel;
use crate::services::PasswordService;
use std::net::IpAddr;
use std::sync::LazyLock;

#[derive(Deserialize, Debug, Clone)]
pub struct AuthenticateUser {
    pub name_or_email: String,
    pub password: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct AuthenticateUserOutput {
    pub needs_mfa: bool,
    pub user_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct LoginUser {
    pub ip_address: IpAddr,
    pub user_agent: String,

    #[serde(flatten)]
    pub authenticate: AuthenticateUser,
}

#[derive(Debug)]
pub enum LoginOutcome {
    Authenticated(AuthenticateUserOutput),
    InvalidAuthentication(ExnError),
    Failed(ExnError),
}

impl LoginOutcome {
    pub fn from_result(result: Result<AuthenticateUserOutput>) -> Self {
        match result {
            Ok(output) => LoginOutcome::Authenticated(output),
            Err(error) if error.error_type == ErrorType::InvalidAuthentication => {
                LoginOutcome::InvalidAuthentication(error)
            }
            Err(error) => LoginOutcome::Failed(
                error.raise(Error::new("failed to perform login", ErrorType::Login)),
            ),
        }
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct LoginUserOutput {
    pub session_token: String,
    pub needs_mfa: bool,
}

#[derive(Debug, Clone)]
pub struct MultiFactorAuthenticateUser<'a> {
    pub session_token: &'a str,
    pub totp_or_code: &'a str,
}

#[derive(Debug, Clone)]
pub enum MultiFactorAuthenticateOutput {
    Authenticated(Box<UserModel>),
    Rejected,
}

#[derive(Deserialize, Debug, Clone)]
pub struct LoginUserMfa {
    pub session_token: String,
    pub totp_or_code: String,
    pub ip_address: IpAddr,
    pub user_agent: String,
}

pub static INVALID_PASSWORD_HASH: LazyLock<String> = LazyLock::new(|| {
    PasswordService::new_hash("wikijump-invalid-account-password-dummy")
        .expect("generating the dummy authentication hash should succeed")
});

#[derive(Debug, Clone)]
pub struct UserAuthInfo {
    pub user_id: i64,
    pub password_hash: String,
    pub multi_factor_secret: Option<String>,
    pub valid: bool,
}

impl UserAuthInfo {
    pub fn valid(user: UserModel) -> Self {
        if user.deleted_at.is_some()
            || user.platform_banned_at.is_some()
            || user.user_type != crate::types::UserType::Regular
        {
            return Self::invalid();
        }
        UserAuthInfo {
            user_id: user.user_id,
            password_hash: user.password,
            multi_factor_secret: user.multi_factor_secret,
            valid: true,
        }
    }

    #[inline]
    pub fn invalid() -> Self {
        UserAuthInfo {
            user_id: 0,
            password_hash: INVALID_PASSWORD_HASH.clone(),
            multi_factor_secret: None,
            valid: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::UserType;
    use time::OffsetDateTime;

    fn user_model() -> UserModel {
        UserModel {
            user_id: 123,
            user_type: UserType::Regular,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            revision: 0,
            deleted_at: None,
            platform_banned_at: None,
            platform_ban_reason: None,
            platform_banned_by: None,
            name: str!("Example User"),
            slug: str!("example-user"),
            name_changes_left: 2,
            last_name_change_added_at: OffsetDateTime::UNIX_EPOCH,
            last_renamed_at: None,
            email: str!("user@example.com"),
            email_verified_at: None,
            email_validation_info: None,
            email_validation_at: None,
            password: str!("stored-password-hash"),
            multi_factor_secret: Some(str!("mfa-secret")),
            multi_factor_recovery_codes: None,
            multi_factor_last_totp_step: None,
            locales: vec![str!("en")],
            color_scheme: crate::types::UserColorScheme::System,
            font_preference: crate::types::UserFontPreference::Default,
            no_redirect: false,
            desktop_notifications_enabled: false,
            notify_forum_replies: true,
            message_email_forwarding: str!("disabled"),
            notification_display_mode:
                crate::types::UserNotificationDisplayMode::Standard,
            avatar_s3_hash: None,
            tinyavatar_s3_hash: None,
            forum_signature: None,
            real_name: None,
            pronouns: None,
            birthday: None,
            location: None,
            biography: None,
            website: None,
            user_page: None,
            analytics_opt_out: false,
            data_processing_consent_at: None,
            privacy_policy_version: None,
        }
    }

    #[test]
    fn user_auth_info_keeps_valid_user_credentials() {
        let auth = UserAuthInfo::valid(user_model());

        assert_eq!(auth.user_id, 123);
        assert_eq!(auth.password_hash, "stored-password-hash");
        assert_eq!(auth.multi_factor_secret.as_deref(), Some("mfa-secret"));
        assert!(auth.valid);
    }

    #[test]
    fn invalid_user_auth_info_uses_dummy_hash() {
        let auth = UserAuthInfo::invalid();

        assert_eq!(auth.user_id, 0);
        assert_eq!(auth.password_hash, INVALID_PASSWORD_HASH.as_str());
        assert_eq!(auth.multi_factor_secret, None);
        assert!(!auth.valid);

        let real_hash = PasswordService::new_hash("test account password").unwrap();
        let argon_parameters =
            |hash: &str| hash.split('$').take(4).collect::<Vec<_>>().join("$");
        assert_eq!(
            argon_parameters(&auth.password_hash),
            argon_parameters(&real_hash),
            "unknown identifiers should use the same encoded Argon2 cost as real accounts",
        );
    }

    #[test]
    fn user_auth_info_rejects_platform_banned_and_deleted_users() {
        let mut banned = user_model();
        banned.platform_banned_at = Some(OffsetDateTime::UNIX_EPOCH);
        let banned_auth = UserAuthInfo::valid(banned);
        assert!(!banned_auth.valid);
        assert_eq!(banned_auth.user_id, 0);
        assert_eq!(banned_auth.password_hash, INVALID_PASSWORD_HASH.as_str());

        let mut deleted = user_model();
        deleted.deleted_at = Some(OffsetDateTime::UNIX_EPOCH);
        let deleted_auth = UserAuthInfo::valid(deleted);
        assert!(!deleted_auth.valid);
        assert_eq!(deleted_auth.user_id, 0);
    }

    #[test]
    fn login_outcome_separates_rejected_credentials_from_failures() {
        let outcome = LoginOutcome::from_result(Ok(AuthenticateUserOutput {
            needs_mfa: true,
            user_id: 123,
        }));
        assert!(matches!(
            outcome,
            LoginOutcome::Authenticated(output)
                if output.needs_mfa && output.user_id == 123
        ));

        let rejected = Error::new("rejected", ErrorType::InvalidAuthentication);
        assert!(matches!(
            LoginOutcome::from_result(Err(rejected.into())),
            LoginOutcome::InvalidAuthentication(error) if error.message == "rejected"
        ));

        let failure = Error::new("database offline", ErrorType::DatabaseQuery);
        assert!(matches!(
            LoginOutcome::from_result(Err(failure.into())),
            LoginOutcome::Failed(error) if error.error_type == ErrorType::Login
        ));
    }
}
