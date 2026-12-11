/*
 * services/authorization_token/structs.rs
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

use crate::models::authorization_token::Model as AuthorizationTokenModel;
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Hash, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum AuthorizedObject {
    Site,

    User,

    BotUser,
}

impl AuthorizedObject {
    #[inline]
    pub fn name(self) -> &'static str {
        match self {
            AuthorizedObject::Site => "site",
            AuthorizedObject::User => "user",
            AuthorizedObject::BotUser => "bot-user",
        }
    }

    #[inline]
    pub fn code(self) -> char {
        match self {
            AuthorizedObject::Site => 'S',
            AuthorizedObject::User => 'U',
            AuthorizedObject::BotUser => 'B',
        }
    }

    #[inline]
    pub fn from_code(code: char) -> Option<Self> {
        match code {
            'S' => Some(AuthorizedObject::Site),
            'U' => Some(AuthorizedObject::User),
            'B' => Some(AuthorizedObject::BotUser),
            _ => None,
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreateAuthorizationToken {
    pub r#type: AuthorizedObject,
    pub description: String,
    pub ip_address: IpAddr,
    #[serde(with = "time::serde::rfc3339::option", default)]
    pub expires_at: Option<OffsetDateTime>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(default)]
pub struct ListAuthorizationTokens {
    pub r#type: Option<AuthorizedObject>,
    pub include_expired: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RevokeAuthorizationToken {
    pub token_id: i32,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct PurgeExpiredAuthorizationTokens {
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct VerifyAuthorizationToken {
    pub token: String,
    pub r#type: AuthorizedObject,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct AuthorizationTokenSummary {
    pub token_id: i32,
    pub object_type: Option<AuthorizedObject>,
    pub created_by: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    pub expired: bool,
    pub description: String,
}

impl AuthorizationTokenSummary {
    pub fn from_model(model: AuthorizationTokenModel, now: OffsetDateTime) -> Self {
        let object_type = model
            .token_value
            .chars()
            .next()
            .and_then(AuthorizedObject::from_code);
        let expired = model.expires_at.is_some_and(|expires_at| expires_at <= now);
        Self {
            token_id: model.token_id,
            object_type,
            created_by: model.created_by,
            created_at: model.created_at,
            expires_at: model.expires_at,
            expired,
            description: model.description,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Duration;

    #[test]
    fn authorized_object_names_and_codes_are_stable() {
        assert_eq!(AuthorizedObject::Site.name(), "site");
        assert_eq!(AuthorizedObject::Site.code(), 'S');
        assert_eq!(
            AuthorizedObject::from_code('S'),
            Some(AuthorizedObject::Site)
        );
        assert_eq!(AuthorizedObject::User.name(), "user");
        assert_eq!(AuthorizedObject::User.code(), 'U');
        assert_eq!(
            AuthorizedObject::from_code('U'),
            Some(AuthorizedObject::User)
        );
        assert_eq!(AuthorizedObject::BotUser.name(), "bot-user");
        assert_eq!(AuthorizedObject::BotUser.code(), 'B');
        assert_eq!(
            AuthorizedObject::from_code('B'),
            Some(AuthorizedObject::BotUser)
        );
        assert_eq!(AuthorizedObject::from_code('X'), None);
    }

    #[test]
    fn summary_omits_secret_and_reports_expiry() {
        let now = OffsetDateTime::UNIX_EPOCH + Duration::hours(2);
        let model = AuthorizationTokenModel {
            token_id: 7,
            token_value: String::from("B-01234567-89AB-CDEF-0123-456789ABCDEF"),
            created_by: -1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            description: String::from("bot onboarding"),
            expires_at: Some(OffsetDateTime::UNIX_EPOCH + Duration::hours(1)),
        };
        let summary = AuthorizationTokenSummary::from_model(model, now);
        assert_eq!(summary.token_id, 7);
        assert_eq!(summary.object_type, Some(AuthorizedObject::BotUser));
        assert!(summary.expired);
        let serialized = serde_json::to_string(&summary).unwrap();
        assert!(!serialized.contains("01234567-89AB-CDEF-0123-456789ABCDEF"));
    }
}
