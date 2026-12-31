/*
 * services/authorization_token/service.rs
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

use super::structs::{
    AuthorizationTokenSummary, AuthorizedObject, CreateAuthorizationToken,
    ListAuthorizationTokens, PurgeExpiredAuthorizationTokens, RevokeAuthorizationToken,
};
use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::authorization_token::{
    self, Entity as AuthorizationToken, Model as AuthorizationTokenModel,
};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::types::ArrayLength;
use crate::utils::now;
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set};
use std::net::IpAddr;
use time::OffsetDateTime;
use uuid::Uuid;
use uuid::fmt::Hyphenated;

pub const AUTHORIZATION_TOKEN_LENGTH: usize = 38;
pub const MAXIMUM_AUTHORIZATION_TOKEN_DESCRIPTION_LENGTH: usize = 1000;

#[derive(Debug)]
pub struct AuthorizationTokenService;

impl AuthorizationTokenService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        CreateAuthorizationToken {
            r#type: object_type,
            description,
            ip_address,
            expires_at,
        }: CreateAuthorizationToken,
    ) -> Result<String> {
        let creating_user_id = Self::require_platform_staff(ctx)?;
        let description = Self::validate_create_input(&description, expires_at, now())?;
        let token = Self::generate(object_type);
        assert_eq!(token.len(), AUTHORIZATION_TOKEN_LENGTH);

        let make_error = || {
            Error::new(
                format!(
                    "failed to create new authorization token for scope {:?} (created by user ID {})",
                    object_type, creating_user_id,
                ),
                ErrorType::AuthorizationToken,
            )
        };

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::AuthorizationTokenCreate {
                user_id: creating_user_id,
                object_type,
                description: &description,
            },
        )
        .await
        .or_raise(make_error)?;

        let txn = ctx.transaction();
        let model = authorization_token::ActiveModel {
            token_value: Set(token.clone()),
            created_by: Set(creating_user_id),
            description: Set(description),
            expires_at: Set(expires_at),
            ..Default::default()
        };

        AuthorizationToken::insert(model)
            .exec(txn)
            .await
            .or_raise(make_error)?;

        Ok(token)
    }

    pub fn validate_create_input(
        description: &str,
        expires_at: Option<OffsetDateTime>,
        current_time: OffsetDateTime,
    ) -> Result<String> {
        let trimmed = description.trim();
        if trimmed.is_empty() {
            bail!(Error::new(
                "authorization token description cannot be empty",
                ErrorType::BadRequest,
            ));
        }
        if trimmed.chars().count() > MAXIMUM_AUTHORIZATION_TOKEN_DESCRIPTION_LENGTH {
            bail!(Error::new(
                format!(
                    "authorization token description exceeds {MAXIMUM_AUTHORIZATION_TOKEN_DESCRIPTION_LENGTH} characters",
                ),
                ErrorType::BadRequest,
            ));
        }
        if let Some(expires_at) = expires_at
            && expires_at <= current_time
        {
            bail!(Error::new(
                "authorization token expiration must be in the future",
                ErrorType::BadRequest,
            ));
        }
        Ok(trimmed.to_owned())
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        ListAuthorizationTokens {
            r#type: object_type,
            include_expired,
        }: ListAuthorizationTokens,
    ) -> Result<Vec<AuthorizationTokenSummary>> {
        Self::require_platform_staff(ctx)?;
        let current_time = now();
        let make_error = || {
            Error::new(
                "failed to list authorization tokens",
                ErrorType::AuthorizationToken,
            )
        };

        let mut query = AuthorizationToken::find()
            .order_by_desc(authorization_token::Column::CreatedAt)
            .order_by_desc(authorization_token::Column::TokenId);
        if let Some(object_type) = object_type {
            let prefix = format!("{}-", object_type.code());
            query =
                query.filter(authorization_token::Column::TokenValue.starts_with(prefix));
        }
        if !include_expired {
            query = query.filter(
                Condition::any()
                    .add(authorization_token::Column::ExpiresAt.is_null())
                    .add(authorization_token::Column::ExpiresAt.gt(current_time)),
            );
        }

        let models = query.all(ctx.transaction()).await.or_raise(make_error)?;
        Ok(models
            .into_iter()
            .map(|model| AuthorizationTokenSummary::from_model(model, current_time))
            .collect())
    }

    pub async fn revoke(
        ctx: &ServiceContext<'_>,
        RevokeAuthorizationToken {
            token_id,
            ip_address,
        }: RevokeAuthorizationToken,
    ) -> Result<bool> {
        let acting_user_id = Self::require_platform_staff(ctx)?;
        let make_error = || {
            Error::new(
                format!("failed to revoke authorization token ID {token_id}"),
                ErrorType::AuthorizationToken,
            )
        };

        let deleted = AuthorizationToken::delete_many()
            .filter(authorization_token::Column::TokenId.eq(token_id))
            .exec_with_returning(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let Some(deleted_token) = deleted.into_iter().next() else {
            return Ok(false);
        };

        let object_type = deleted_token
            .token_value
            .chars()
            .next()
            .and_then(AuthorizedObject::from_code);

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::AuthorizationTokenRevoke {
                user_id: acting_user_id,
                token_id: deleted_token.token_id,
                object_type,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(true)
    }

    pub async fn purge_expired(
        ctx: &ServiceContext<'_>,
        PurgeExpiredAuthorizationTokens { ip_address: _ }: PurgeExpiredAuthorizationTokens,
    ) -> Result<u64> {
        Self::require_platform_staff(ctx)?;
        let current_time = now();
        let make_error = || {
            Error::new(
                "failed to purge expired authorization tokens",
                ErrorType::AuthorizationToken,
            )
        };

        let result = AuthorizationToken::delete_many()
            .filter(authorization_token::Column::ExpiresAt.lte(current_time))
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(result.rows_affected)
    }

    fn require_platform_staff(ctx: &ServiceContext<'_>) -> Result<i64> {
        let user_id = ctx.request().user_id().or_raise(|| {
            Error::new(
                "issuing authorization tokens requires an admin request context",
                ErrorType::NotAuthenticated,
            )
        })?;

        if user_id != ADMIN_USER_ID {
            bail!(Error::new(
                "issuing authorization tokens requires an admin request context",
                ErrorType::PermissionDenied,
            ));
        }

        Ok(user_id)
    }

    fn generate(object_type: AuthorizedObject) -> String {
        type TokenBuffer = [u8; 36];
        const_assert_eq!(TokenBuffer::LENGTH, Hyphenated::LENGTH);

        let mut buffer: TokenBuffer = [0; 36];
        Uuid::new_v4().hyphenated().encode_upper(&mut buffer);
        let uuid_str = str::from_utf8(&buffer)
            .expect("UUID hyphenated formatter produced non-UTF-8 output");

        format!("{}-{}", object_type.code(), uuid_str)
    }

    pub async fn verify(
        ctx: &ServiceContext<'_>,
        token: &str,
        object_type: AuthorizedObject,
        ip_address: IpAddr,
    ) -> Result<()> {
        info!("Verifying authorization token for scope {:?}", object_type);

        if token.len() != AUTHORIZATION_TOKEN_LENGTH {
            bail!(Error::new(
                format!(
                    "passed authorization token has an invalid length (actual {} ≠ expected {} bytes)",
                    token.len(),
                    AUTHORIZATION_TOKEN_LENGTH,
                ),
                ErrorType::BadRequest
            ));
        }

        let make_error = || {
            Error::new(
                "failed to verify authorization token, already used or invalid",
                ErrorType::InvalidAuthorizationToken,
            )
        };

        let char_code = first_char(token);
        if object_type.code() != char_code {
            error!(
                "Authorization token has char code '{}', but this scope is '{}'",
                char_code,
                object_type.code(),
            );
            bail!(make_error());
        }

        let txn = ctx.transaction();
        let current_time = now();
        let deleted_tokens: Vec<AuthorizationTokenModel> =
            AuthorizationToken::delete_many()
                .filter(authorization_token::Column::TokenValue.eq(token))
                .filter(
                    Condition::any()
                        .add(authorization_token::Column::ExpiresAt.is_null())
                        .add(authorization_token::Column::ExpiresAt.gt(current_time)),
                )
                .exec_with_returning(txn)
                .await
                .or_raise(make_error)?;

        let token_id = match deleted_tokens.as_slice() {
            [deleted_token] => deleted_token.token_id,
            _ => {
                error!(
                    "Authorization token consumption deleted {} rows instead of one",
                    deleted_tokens.len(),
                );
                bail!(make_error());
            }
        };

        info!("Successfully consumed authorization token row ID {token_id}");

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::AuthorizationTokenVerify {
                object_type,
                token_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(())
    }
}

fn first_char(string: &str) -> char {
    string.chars().next().expect("empty string")
}

#[test]
fn generated_tokens_match_authorized_object_format() {
    fn test(object_type: AuthorizedObject) {
        let token = AuthorizationTokenService::generate(object_type);
        assert_eq!(token.len(), AUTHORIZATION_TOKEN_LENGTH);
        assert_eq!(first_char(&token), object_type.code());
        let regex = regex!(
            r"^[A-Z]-[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}$"
        );
        assert!(regex.is_match(&token));
    }

    test(AuthorizedObject::Site);
    test(AuthorizedObject::User);
    test(AuthorizedObject::BotUser);
}

#[test]
fn validate_create_input_enforces_description_and_expiry_rules() {
    let now = OffsetDateTime::UNIX_EPOCH + time::Duration::hours(5);

    assert!(AuthorizationTokenService::validate_create_input("   ", None, now).is_err());
    assert!(
        AuthorizationTokenService::validate_create_input(
            &"a".repeat(MAXIMUM_AUTHORIZATION_TOKEN_DESCRIPTION_LENGTH + 1),
            None,
            now,
        )
        .is_err()
    );
    assert!(
        AuthorizationTokenService::validate_create_input("expired", Some(now), now,)
            .is_err()
    );
    assert!(
        AuthorizationTokenService::validate_create_input(
            "past",
            Some(now - time::Duration::seconds(1)),
            now,
        )
        .is_err()
    );
    assert_eq!(
        AuthorizationTokenService::validate_create_input(
            "  valid bot token  ",
            Some(now + time::Duration::minutes(30)),
            now,
        )
        .unwrap(),
        "valid bot token",
    );
}

#[cfg(test)]
mod tests;
