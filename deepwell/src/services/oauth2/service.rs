use super::structs::{
    AuthorizeOAuth2Input, AuthorizeOAuth2Output, ExchangeOAuth2CodeInput,
    OAuth2ClientSummary, OAuth2PkceMethod, OAuth2Scope, OAuth2TokenIntrospection,
    OAuth2TokenResponse, OAuth2UserInfo, RefreshOAuth2TokenInput,
    RegisterOAuth2ClientInput, RegisteredOAuth2Client, RevokeOAuth2TokenInput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::hash::{k12_hash, text_hash_to_hex};
use crate::models::oauth2_authorization_code::{self, Entity as OAuth2AuthorizationCode};
use crate::models::oauth2_client::{
    self, Entity as OAuth2Client, Model as OAuth2ClientModel,
};
use crate::models::oauth2_token::{self, Entity as OAuth2Token};
use crate::models::user::{self, Entity as WikijumpUser, Model as UserModel};
use crate::services::ServiceContext;
use crate::utils::{assert_is_csprng, now};
use data_encoding::BASE64URL_NOPAD;
use rand::distr::{Alphanumeric, SampleString};
use reqwest::Url;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::str::FromStr;
use subtle::ConstantTimeEq;
use time::Duration;

const CLIENT_ID_PREFIX: &str = "wj_client_";
const CLIENT_ID_RANDOM_LEN: usize = 24;
const CLIENT_SECRET_LEN: usize = 48;
const AUTH_CODE_LEN: usize = 48;
const ACCESS_TOKEN_LEN: usize = 48;
const REFRESH_TOKEN_LEN: usize = 48;
const AUTH_CODE_TTL: Duration = Duration::minutes(10);
const ACCESS_TOKEN_TTL: Duration = Duration::hours(1);
const REFRESH_TOKEN_TTL: Duration = Duration::days(30);
const MAX_CLIENT_NAME_LEN: usize = 128;
const MAX_REDIRECT_URIS: usize = 16;

#[derive(Debug)]
pub struct OAuth2Service;

pub fn validate_redirect_uri(uri: &str) -> Result<String> {
    let trimmed = uri.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        bail!(Error::new(
            "OAuth2 redirect URI must be between 1 and 2048 characters",
            ErrorType::BadRequest,
        ));
    }
    if trimmed.contains('#') || trimmed.chars().any(char::is_whitespace) {
        bail!(Error::new(
            "OAuth2 redirect URI must not contain fragments or whitespace",
            ErrorType::BadRequest,
        ));
    }

    let Ok(parsed) = Url::parse(trimmed) else {
        bail!(Error::new(
            "OAuth2 redirect URI must use https:// (or http://localhost / http://127.0.0.1 for local development)",
            ErrorType::BadRequest,
        ));
    };
    let is_https = parsed.scheme() == "https";
    let is_loopback_http = parsed.scheme() == "http"
        && matches!(parsed.host_str(), Some("localhost" | "127.0.0.1"));

    if !is_https && !is_loopback_http {
        bail!(Error::new(
            "OAuth2 redirect URI must use https:// (or http://localhost / http://127.0.0.1 for local development)",
            ErrorType::BadRequest,
        ));
    }

    Ok(trimmed.to_owned())
}

pub fn normalize_and_validate_scopes(
    raw_scopes: &[String],
    allowed_scopes: Option<&[String]>,
) -> Result<Vec<String>> {
    let mut normalized = BTreeSet::new();
    for entry in raw_scopes {
        for token in entry.split_whitespace() {
            let scope = OAuth2Scope::from_str(token).map_err(|()| {
                Error::new(
                    format!("unsupported OAuth2 scope '{token}'"),
                    ErrorType::BadRequest,
                )
            })?;
            normalized.insert(scope.as_str().to_owned());
        }
    }

    if normalized.is_empty() {
        bail!(Error::new(
            "at least one OAuth2 scope is required",
            ErrorType::BadRequest,
        ));
    }

    if let Some(allowed) = allowed_scopes {
        let allowed_set: BTreeSet<&str> = allowed.iter().map(String::as_str).collect();
        for scope in &normalized {
            if !allowed_set.contains(scope.as_str()) {
                bail!(Error::new(
                    format!("OAuth2 scope '{scope}' is not allowed for this client"),
                    ErrorType::PermissionDenied,
                ));
            }
        }
    }

    Ok(normalized.into_iter().collect())
}

pub fn verify_pkce_challenge(
    code_verifier: &str,
    code_challenge: &str,
    method: OAuth2PkceMethod,
) -> bool {
    if code_verifier.len() < 43 || code_verifier.len() > 128 {
        return false;
    }
    if !code_verifier
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
    {
        return false;
    }

    let computed = match method {
        OAuth2PkceMethod::S256 => {
            let digest = Sha256::digest(code_verifier.as_bytes());
            BASE64URL_NOPAD.encode(&digest)
        }
        OAuth2PkceMethod::Plain => code_verifier.to_owned(),
    };

    computed.as_bytes().ct_eq(code_challenge.as_bytes()).into()
}

fn hash_secret(secret: &str) -> String {
    text_hash_to_hex(&k12_hash(secret.as_bytes())).to_string()
}

fn verify_secret_hash(secret: &str, expected_hash: &str) -> bool {
    let actual = hash_secret(secret);
    actual.as_bytes().ct_eq(expected_hash.as_bytes()).into()
}

fn random_token(len: usize) -> String {
    let mut rng = rand::rng();
    assert_is_csprng(&rng);
    Alphanumeric.sample_string(&mut rng, len)
}

fn build_userinfo(user: &UserModel, scopes: &[String]) -> OAuth2UserInfo {
    let has_email = scopes.iter().any(|s| s == OAuth2Scope::Email.as_str());
    let has_profile = scopes.iter().any(|s| s == OAuth2Scope::Profile.as_str());

    OAuth2UserInfo {
        sub: user.user_id.to_string(),
        user_id: user.user_id,
        username: user.name.clone(),
        slug: user.slug.clone(),
        email: has_email.then(|| user.email.clone()),
        email_verified: has_email.then(|| user.email_verified_at.is_some()),
        real_name: if has_profile {
            user.real_name.clone()
        } else {
            None
        },
        website: if has_profile {
            user.website.clone()
        } else {
            None
        },
    }
}

fn verify_client_authentication(
    client: &OAuth2ClientModel,
    client_secret: Option<&str>,
) -> Result<()> {
    if client.revoked_at.is_some() {
        bail!(Error::new(
            "OAuth2 client has been revoked",
            ErrorType::InvalidAuthentication,
        ));
    }

    if client.is_confidential {
        let Some(expected_hash) = client.client_secret_hash.as_deref() else {
            bail!(Error::new(
                "OAuth2 confidential client is missing a secret",
                ErrorType::InvalidAuthentication,
            ));
        };
        let Some(provided) = client_secret else {
            bail!(Error::new(
                "OAuth2 client_secret is required for confidential clients",
                ErrorType::InvalidAuthentication,
            ));
        };
        if !verify_secret_hash(provided, expected_hash) {
            bail!(Error::new(
                "invalid OAuth2 client credentials",
                ErrorType::InvalidAuthentication,
            ));
        }
    }

    Ok(())
}

impl OAuth2Service {
    pub async fn register_client(
        ctx: &ServiceContext<'_>,
        owner_user_id: i64,
        input: RegisterOAuth2ClientInput,
    ) -> Result<RegisteredOAuth2Client> {
        let name = input.name.trim();
        if name.is_empty() || name.len() > MAX_CLIENT_NAME_LEN {
            bail!(Error::new(
                "OAuth2 client name must be between 1 and 128 characters",
                ErrorType::BadRequest,
            ));
        }
        if input.redirect_uris.is_empty() || input.redirect_uris.len() > MAX_REDIRECT_URIS
        {
            bail!(Error::new(
                "OAuth2 client must declare between 1 and 16 redirect URIs",
                ErrorType::BadRequest,
            ));
        }

        let mut redirect_uris = Vec::with_capacity(input.redirect_uris.len());
        let mut seen_uris = BTreeSet::new();
        for uri in &input.redirect_uris {
            let validated = validate_redirect_uri(uri)?;
            if seen_uris.insert(validated.clone()) {
                redirect_uris.push(validated);
            }
        }

        let allowed_scopes = normalize_and_validate_scopes(&input.allowed_scopes, None)?;
        let client_id =
            format!("{CLIENT_ID_PREFIX}{}", random_token(CLIENT_ID_RANDOM_LEN));
        let (client_secret, client_secret_hash) = if input.is_confidential {
            let secret = random_token(CLIENT_SECRET_LEN);
            let hash = hash_secret(&secret);
            (Some(secret), Some(hash))
        } else {
            (None, None)
        };

        let current_time = now();
        let active = oauth2_client::ActiveModel {
            client_id: Set(client_id),
            owner_user_id: Set(owner_user_id),
            name: Set(name.to_owned()),
            description: Set(input.description.trim().to_owned()),
            client_secret_hash: Set(client_secret_hash),
            redirect_uris: Set(redirect_uris),
            allowed_scopes: Set(allowed_scopes),
            is_confidential: Set(input.is_confidential),
            revoked_at: Set(None),
            created_at: Set(current_time),
            updated_at: Set(None),
        };

        let inserted = active.insert(ctx.transaction()).await.or_raise(|| {
            Error::new("failed to register OAuth2 client", ErrorType::OAuth2)
        })?;

        Ok(RegisteredOAuth2Client {
            client: OAuth2ClientSummary::from(inserted),
            client_secret,
        })
    }

    pub async fn list_clients_for_owner(
        ctx: &ServiceContext<'_>,
        owner_user_id: i64,
    ) -> Result<Vec<OAuth2ClientSummary>> {
        let rows = OAuth2Client::find()
            .filter(oauth2_client::Column::OwnerUserId.eq(owner_user_id))
            .order_by_desc(oauth2_client::Column::CreatedAt)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to list OAuth2 clients", ErrorType::OAuth2)
            })?;

        Ok(rows.into_iter().map(OAuth2ClientSummary::from).collect())
    }

    pub async fn revoke_client(
        ctx: &ServiceContext<'_>,
        owner_user_id: i64,
        client_id: &str,
    ) -> Result<OAuth2ClientSummary> {
        let Some(client) = OAuth2Client::find_by_id(client_id.to_owned())
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load OAuth2 client", ErrorType::OAuth2))?
        else {
            bail!(Error::new(
                "OAuth2 client not found",
                ErrorType::OAuth2ClientNotFound,
            ));
        };

        if client.owner_user_id != owner_user_id {
            bail!(Error::new(
                "only the OAuth2 client owner can revoke it",
                ErrorType::PermissionDenied,
            ));
        }

        let current_time = now();
        let mut active: oauth2_client::ActiveModel = client.into();
        active.revoked_at = Set(Some(current_time));
        active.updated_at = Set(Some(current_time));
        let updated = active.update(ctx.transaction()).await.or_raise(|| {
            Error::new("failed to revoke OAuth2 client", ErrorType::OAuth2)
        })?;

        OAuth2Token::update_many()
            .col_expr(
                oauth2_token::Column::RevokedAt,
                Expr::value(Some(current_time)),
            )
            .filter(oauth2_token::Column::ClientId.eq(client_id))
            .filter(oauth2_token::Column::RevokedAt.is_null())
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to revoke tokens for OAuth2 client",
                    ErrorType::OAuth2,
                )
            })?;

        Ok(OAuth2ClientSummary::from(updated))
    }

    pub async fn authorize(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        input: AuthorizeOAuth2Input,
    ) -> Result<AuthorizeOAuth2Output> {
        let Some(client) = OAuth2Client::find_by_id(input.client_id.clone())
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load OAuth2 client", ErrorType::OAuth2))?
        else {
            bail!(Error::new(
                "OAuth2 client not found",
                ErrorType::OAuth2ClientNotFound,
            ));
        };

        if client.revoked_at.is_some() {
            bail!(Error::new(
                "OAuth2 client has been revoked",
                ErrorType::InvalidAuthentication,
            ));
        }

        let redirect_uri = validate_redirect_uri(&input.redirect_uri)?;
        if !client.redirect_uris.iter().any(|u| u == &redirect_uri) {
            bail!(Error::new(
                "redirect_uri is not registered for this OAuth2 client",
                ErrorType::BadRequest,
            ));
        }

        let scopes =
            normalize_and_validate_scopes(&input.scopes, Some(&client.allowed_scopes))?;

        let pkce_method = if let Some(challenge) = input.code_challenge.as_deref() {
            if challenge.trim().is_empty() {
                bail!(Error::new(
                    "OAuth2 code_challenge cannot be empty",
                    ErrorType::BadRequest,
                ));
            }
            Some(
                input
                    .code_challenge_method
                    .unwrap_or(OAuth2PkceMethod::S256),
            )
        } else if !client.is_confidential {
            bail!(Error::new(
                "public OAuth2 clients must supply a PKCE code_challenge",
                ErrorType::BadRequest,
            ));
        } else {
            None
        };

        let code = random_token(AUTH_CODE_LEN);
        let current_time = now();
        let expires_at = current_time + AUTH_CODE_TTL;

        let active = oauth2_authorization_code::ActiveModel {
            code_hash: Set(hash_secret(&code)),
            client_id: Set(client.client_id),
            user_id: Set(user_id),
            redirect_uri: Set(redirect_uri.clone()),
            scopes: Set(scopes.clone()),
            code_challenge: Set(input.code_challenge),
            code_challenge_method: Set(pkce_method.map(|m| m.as_str().to_owned())),
            nonce: Set(input.nonce),
            created_at: Set(current_time),
            expires_at: Set(expires_at),
            consumed_at: Set(None),
        };
        active.insert(ctx.transaction()).await.or_raise(|| {
            Error::new(
                "failed to issue OAuth2 authorization code",
                ErrorType::OAuth2,
            )
        })?;

        Ok(AuthorizeOAuth2Output {
            code,
            redirect_uri,
            scopes,
            state: input.state,
            expires_at,
        })
    }

    pub async fn exchange_code(
        ctx: &ServiceContext<'_>,
        input: ExchangeOAuth2CodeInput,
    ) -> Result<OAuth2TokenResponse> {
        let Some(client) = OAuth2Client::find_by_id(input.client_id.clone())
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load OAuth2 client", ErrorType::OAuth2))?
        else {
            bail!(Error::new(
                "invalid OAuth2 client",
                ErrorType::InvalidAuthentication,
            ));
        };

        verify_client_authentication(&client, input.client_secret.as_deref())?;

        let current_time = now();
        let code_hash = hash_secret(&input.code);
        let Some(record) = OAuth2AuthorizationCode::find_by_id(code_hash.clone())
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to look up OAuth2 authorization code",
                    ErrorType::OAuth2,
                )
            })?
        else {
            bail!(Error::new(
                "invalid or expired OAuth2 authorization code",
                ErrorType::InvalidAuthentication,
            ));
        };

        if record.client_id != client.client_id
            || record.redirect_uri != input.redirect_uri
            || record.consumed_at.is_some()
            || record.expires_at <= current_time
        {
            bail!(Error::new(
                "invalid or expired OAuth2 authorization code",
                ErrorType::InvalidAuthentication,
            ));
        }

        if let Some(challenge) = record.code_challenge.as_deref() {
            let method = record
                .code_challenge_method
                .as_deref()
                .and_then(|m| OAuth2PkceMethod::from_str(m).ok())
                .unwrap_or(OAuth2PkceMethod::S256);
            let Some(verifier) = input.code_verifier.as_deref() else {
                bail!(Error::new(
                    "PKCE code_verifier is required",
                    ErrorType::InvalidAuthentication,
                ));
            };
            if !verify_pkce_challenge(verifier, challenge, method) {
                bail!(Error::new(
                    "invalid PKCE code_verifier",
                    ErrorType::InvalidAuthentication,
                ));
            }
        }

        let affected = OAuth2AuthorizationCode::update_many()
            .col_expr(
                oauth2_authorization_code::Column::ConsumedAt,
                Expr::value(Some(current_time)),
            )
            .filter(oauth2_authorization_code::Column::CodeHash.eq(code_hash))
            .filter(oauth2_authorization_code::Column::ConsumedAt.is_null())
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to consume OAuth2 authorization code",
                    ErrorType::OAuth2,
                )
            })?;
        if affected.rows_affected != 1 {
            bail!(Error::new(
                "OAuth2 authorization code has already been used",
                ErrorType::InvalidAuthentication,
            ));
        }

        Self::issue_token_pair(ctx, &client.client_id, record.user_id, record.scopes)
            .await
    }

    pub async fn refresh_token(
        ctx: &ServiceContext<'_>,
        input: RefreshOAuth2TokenInput,
    ) -> Result<OAuth2TokenResponse> {
        let Some(client) = OAuth2Client::find_by_id(input.client_id.clone())
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load OAuth2 client", ErrorType::OAuth2))?
        else {
            bail!(Error::new(
                "invalid OAuth2 client",
                ErrorType::InvalidAuthentication,
            ));
        };

        verify_client_authentication(&client, input.client_secret.as_deref())?;

        let current_time = now();
        let refresh_hash = hash_secret(&input.refresh_token);
        let Some(existing) = OAuth2Token::find()
            .filter(oauth2_token::Column::RefreshTokenHash.eq(refresh_hash))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to look up OAuth2 refresh token", ErrorType::OAuth2)
            })?
        else {
            bail!(Error::new(
                "invalid or expired OAuth2 refresh token",
                ErrorType::InvalidAuthentication,
            ));
        };

        if existing.client_id != client.client_id
            || existing.revoked_at.is_some()
            || existing
                .refresh_expires_at
                .is_none_or(|exp| exp <= current_time)
        {
            bail!(Error::new(
                "invalid or expired OAuth2 refresh token",
                ErrorType::InvalidAuthentication,
            ));
        }

        let scopes = match input.scopes.as_deref() {
            Some(requested) => {
                normalize_and_validate_scopes(requested, Some(&existing.scopes))?
            }
            None => existing.scopes.clone(),
        };

        let affected = OAuth2Token::update_many()
            .col_expr(
                oauth2_token::Column::RevokedAt,
                Expr::value(Some(current_time)),
            )
            .filter(oauth2_token::Column::TokenId.eq(existing.token_id))
            .filter(oauth2_token::Column::RevokedAt.is_null())
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to rotate OAuth2 refresh token", ErrorType::OAuth2)
            })?;
        if affected.rows_affected != 1 {
            bail!(Error::new(
                "OAuth2 refresh token has already been used",
                ErrorType::InvalidAuthentication,
            ));
        }

        Self::issue_token_pair(ctx, &client.client_id, existing.user_id, scopes).await
    }

    pub async fn introspect_token(
        ctx: &ServiceContext<'_>,
        access_token: &str,
    ) -> Result<OAuth2TokenIntrospection> {
        let current_time = now();
        let access_hash = hash_secret(access_token);
        let Some(token) = OAuth2Token::find()
            .filter(oauth2_token::Column::AccessTokenHash.eq(access_hash))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to introspect OAuth2 token", ErrorType::OAuth2)
            })?
        else {
            return Ok(OAuth2TokenIntrospection {
                active: false,
                client_id: None,
                user_id: None,
                scopes: Vec::new(),
                exp: None,
                iat: None,
            });
        };

        if token.revoked_at.is_some() || token.access_expires_at <= current_time {
            return Ok(OAuth2TokenIntrospection {
                active: false,
                client_id: None,
                user_id: None,
                scopes: Vec::new(),
                exp: None,
                iat: None,
            });
        }

        Ok(OAuth2TokenIntrospection {
            active: true,
            client_id: Some(token.client_id),
            user_id: Some(token.user_id),
            scopes: token.scopes,
            exp: Some(token.access_expires_at.unix_timestamp()),
            iat: Some(token.created_at.unix_timestamp()),
        })
    }

    pub async fn userinfo(
        ctx: &ServiceContext<'_>,
        access_token: &str,
    ) -> Result<OAuth2UserInfo> {
        let introspection = Self::introspect_token(ctx, access_token).await?;
        if !introspection.active {
            bail!(Error::new(
                "OAuth2 access token is invalid or expired",
                ErrorType::InvalidAuthentication,
            ));
        }
        if !introspection
            .scopes
            .iter()
            .any(|s| s == OAuth2Scope::Identify.as_str())
        {
            bail!(Error::new(
                "OAuth2 access token lacks required 'identify' scope",
                ErrorType::PermissionDenied,
            ));
        }

        let user_id = introspection.user_id.ok_or_else(|| {
            Error::new(
                "OAuth2 token is missing subject user ID",
                ErrorType::InvalidAuthentication,
            )
        })?;
        let Some(user) = WikijumpUser::find()
            .filter(user::Column::UserId.eq(user_id))
            .filter(user::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load user for OAuth2 userinfo", ErrorType::OAuth2)
            })?
        else {
            bail!(Error::new(
                "OAuth2 token subject user no longer exists",
                ErrorType::UserNotFound,
            ));
        };

        Ok(build_userinfo(&user, &introspection.scopes))
    }

    pub async fn revoke_token(
        ctx: &ServiceContext<'_>,
        input: RevokeOAuth2TokenInput,
    ) -> Result<bool> {
        let Some(client) = OAuth2Client::find_by_id(input.client_id.clone())
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load OAuth2 client", ErrorType::OAuth2))?
        else {
            bail!(Error::new(
                "invalid OAuth2 client",
                ErrorType::InvalidAuthentication,
            ));
        };
        verify_client_authentication(&client, input.client_secret.as_deref())?;

        let token_hash = hash_secret(&input.token);
        let current_time = now();
        let result = OAuth2Token::update_many()
            .col_expr(
                oauth2_token::Column::RevokedAt,
                Expr::value(Some(current_time)),
            )
            .filter(oauth2_token::Column::ClientId.eq(client.client_id))
            .filter(oauth2_token::Column::RevokedAt.is_null())
            .filter(
                Condition::any()
                    .add(oauth2_token::Column::AccessTokenHash.eq(token_hash.clone()))
                    .add(oauth2_token::Column::RefreshTokenHash.eq(token_hash)),
            )
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to revoke OAuth2 token", ErrorType::OAuth2)
            })?;

        Ok(result.rows_affected > 0)
    }

    async fn issue_token_pair(
        ctx: &ServiceContext<'_>,
        client_id: &str,
        user_id: i64,
        scopes: Vec<String>,
    ) -> Result<OAuth2TokenResponse> {
        let access_token = random_token(ACCESS_TOKEN_LEN);
        let refresh_token = random_token(REFRESH_TOKEN_LEN);
        let current_time = now();
        let access_expires_at = current_time + ACCESS_TOKEN_TTL;
        let refresh_expires_at = current_time + REFRESH_TOKEN_TTL;

        let active = oauth2_token::ActiveModel {
            token_id: sea_orm::ActiveValue::NotSet,
            client_id: Set(client_id.to_owned()),
            user_id: Set(user_id),
            access_token_hash: Set(hash_secret(&access_token)),
            refresh_token_hash: Set(Some(hash_secret(&refresh_token))),
            scopes: Set(scopes.clone()),
            created_at: Set(current_time),
            access_expires_at: Set(access_expires_at),
            refresh_expires_at: Set(Some(refresh_expires_at)),
            revoked_at: Set(None),
        };
        active.insert(ctx.transaction()).await.or_raise(|| {
            Error::new("failed to persist OAuth2 token", ErrorType::OAuth2)
        })?;

        let scope = scopes.join(" ");
        Ok(OAuth2TokenResponse {
            token_type: str!("Bearer"),
            access_token,
            refresh_token,
            expires_in: ACCESS_TOKEN_TTL.whole_seconds(),
            scope,
            scopes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::user::test_support::Script;
    use crate::types::{UserColorScheme, UserFontPreference, UserType};
    use time::macros::datetime;

    fn sample_user() -> UserModel {
        UserModel {
            user_id: 42,
            user_type: UserType::Regular,
            created_at: datetime!(2026-01-01 00:00:00 UTC),
            updated_at: None,
            revision: 1,
            deleted_at: None,
            platform_banned_at: None,
            platform_banned_by: None,
            platform_ban_reason: None,
            name: str!("Alice Example"),
            slug: str!("alice-example"),
            name_changes_left: 3,
            last_name_change_added_at: datetime!(2026-01-01 00:00:00 UTC),
            last_renamed_at: None,
            email: str!("alice@example.org"),
            email_verified_at: Some(datetime!(2026-01-02 00:00:00 UTC)),
            email_validation_info: None,
            email_validation_at: None,
            password: str!("hash"),
            multi_factor_secret: None,
            multi_factor_recovery_codes: None,
            multi_factor_last_totp_step: None,
            locales: vec![str!("en")],
            color_scheme: UserColorScheme::System,
            font_preference: UserFontPreference::Default,
            no_redirect: false,
            desktop_notifications_enabled: false,
            notify_forum_replies: true,
            message_email_forwarding: str!("none"),
            notification_display_mode: Default::default(),
            avatar_s3_hash: None,
            tinyavatar_s3_hash: None,
            forum_signature: None,
            real_name: Some(str!("Alice E.")),
            pronouns: None,
            birthday: None,
            location: None,
            biography: None,
            website: Some(str!("https://alice.example.org")),
            user_page: None,
            analytics_opt_out: false,
            data_processing_consent_at: None,
            privacy_policy_version: None,
        }
    }

    #[test]
    fn redirect_uri_validation_allows_https_and_loopback() {
        assert_eq!(
            validate_redirect_uri("https://app.example.org/callback").unwrap(),
            "https://app.example.org/callback"
        );
        assert_eq!(
            validate_redirect_uri("http://localhost:3000/oauth/cb").unwrap(),
            "http://localhost:3000/oauth/cb"
        );
        assert_eq!(
            validate_redirect_uri("http://127.0.0.1:8080/cb").unwrap(),
            "http://127.0.0.1:8080/cb"
        );
        assert!(validate_redirect_uri("http://example.org/cb").is_err());
        assert!(validate_redirect_uri("http://localhost.evil.example/cb").is_err());
        assert!(validate_redirect_uri("http://127.0.0.1.evil.example/cb").is_err());
        assert!(validate_redirect_uri("http://localhost@evil.example/cb").is_err());
        assert!(validate_redirect_uri("https://").is_err());
        assert!(validate_redirect_uri("https://app.example.org/cb#frag").is_err());
        assert!(validate_redirect_uri("javascript:alert(1)").is_err());
    }

    #[test]
    fn scope_normalization_deduplicates_and_enforces_allowlist() {
        let scopes = normalize_and_validate_scopes(
            &[str!("identify email"), str!("identify")],
            None,
        )
        .unwrap();
        assert_eq!(scopes, vec![str!("email"), str!("identify")]);

        let allowed = vec![str!("identify"), str!("read")];
        assert!(
            normalize_and_validate_scopes(&[str!("identify")], Some(&allowed)).is_ok()
        );
        assert!(normalize_and_validate_scopes(&[str!("write")], Some(&allowed)).is_err());
        assert!(normalize_and_validate_scopes(&[str!("admin")], None).is_err());
        assert!(normalize_and_validate_scopes(&[], None).is_err());
    }

    #[test]
    fn pkce_s256_and_plain_verification() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = BASE64URL_NOPAD.encode(&Sha256::digest(verifier.as_bytes()));
        assert!(verify_pkce_challenge(
            verifier,
            &challenge,
            OAuth2PkceMethod::S256
        ));
        assert!(!verify_pkce_challenge(
            "wrong-verifier-with-sufficient-length-1234567890",
            &challenge,
            OAuth2PkceMethod::S256
        ));
        assert!(verify_pkce_challenge(
            verifier,
            verifier,
            OAuth2PkceMethod::Plain
        ));
        assert!(!verify_pkce_challenge(
            "too-short",
            "too-short",
            OAuth2PkceMethod::Plain
        ));
    }

    #[test]
    fn userinfo_respects_granted_scopes() {
        let user = sample_user();
        let minimal = build_userinfo(&user, &[str!("identify")]);
        assert_eq!(minimal.sub, "42");
        assert_eq!(minimal.username, "Alice Example");
        assert_eq!(minimal.email, None);
        assert_eq!(minimal.real_name, None);

        let full =
            build_userinfo(&user, &[str!("identify"), str!("email"), str!("profile")]);
        assert_eq!(full.email.as_deref(), Some("alice@example.org"));
        assert_eq!(full.email_verified, Some(true));
        assert_eq!(full.real_name.as_deref(), Some("Alice E."));
        assert_eq!(full.website.as_deref(), Some("https://alice.example.org"));
    }

    #[test]
    fn secret_hashing_and_verification() {
        let secret = "super-secret-oauth-client-token";
        let hash = hash_secret(secret);
        assert!(verify_secret_hash(secret, &hash));
        assert!(!verify_secret_hash("other-secret", &hash));
    }

    const CLIENT_ID: &str = "wj_client_test";
    const CLIENT_SECRET: &str = "client-secret";
    const REDIRECT_URI: &str = "https://app.example.org/cb";
    const CODE: &str = "authorization-code";
    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const CREATED_AT: time::OffsetDateTime = datetime!(2026-01-01 00:00:00 UTC);

    fn confidential_client() -> OAuth2ClientModel {
        OAuth2ClientModel {
            client_id: str!(CLIENT_ID),
            owner_user_id: 42,
            name: str!("Test App"),
            description: String::new(),
            client_secret_hash: Some(hash_secret(CLIENT_SECRET)),
            redirect_uris: vec![str!(REDIRECT_URI)],
            allowed_scopes: vec![str!("email"), str!("identify")],
            is_confidential: true,
            revoked_at: None,
            created_at: CREATED_AT,
            updated_at: None,
        }
    }

    fn public_client() -> OAuth2ClientModel {
        OAuth2ClientModel {
            client_secret_hash: None,
            is_confidential: false,
            ..confidential_client()
        }
    }

    fn revoked_client() -> OAuth2ClientModel {
        OAuth2ClientModel {
            revoked_at: Some(CREATED_AT),
            ..confidential_client()
        }
    }

    fn assert_only_reads(sql: &[String]) {
        assert!(sql.iter().all(|sql| sql.starts_with("SELECT")), "{sql:?}");
    }

    fn assert_error<T: std::fmt::Debug>(
        result: Result<T>,
        expected: ErrorType,
        reason: &str,
    ) {
        let error = result.unwrap_err();
        assert_eq!(error.error_type, expected, "{reason}");
        assert!(error.message.contains(reason), "{}", error.message);
    }

    #[test]
    fn redirect_uri_length_and_characters_are_bounded() {
        let longest = format!("https://{}", "a".repeat(2040));
        assert_eq!(validate_redirect_uri(&longest).unwrap(), longest);
        for uri in [
            format!("{longest}a"),
            str!("  "),
            str!("https://a.example/a b"),
        ] {
            assert_error(
                validate_redirect_uri(&uri),
                ErrorType::BadRequest,
                "OAuth2 redirect URI must",
            );
        }
    }

    #[test]
    fn pkce_verifier_length_and_alphabet_are_bounded() {
        for (verifier, accepted) in [
            ("a".repeat(42), false),
            ("a".repeat(43), true),
            ("a".repeat(128), true),
            ("a".repeat(129), false),
            (format!("{}+", "a".repeat(43)), false),
            (format!("{}-._~", "a".repeat(43)), true),
        ] {
            let matched =
                verify_pkce_challenge(&verifier, &verifier, OAuth2PkceMethod::Plain);
            assert_eq!(matched, accepted, "{verifier}");
        }
    }

    fn registration() -> RegisterOAuth2ClientInput {
        RegisterOAuth2ClientInput {
            name: str!(" Test App "),
            description: str!(" About "),
            redirect_uris: vec![str!(REDIRECT_URI), format!(" {REDIRECT_URI} ")],
            allowed_scopes: vec![str!("identify email")],
            is_confidential: true,
        }
    }

    async fn register(ctx: &ServiceContext<'_>) -> Result<RegisteredOAuth2Client> {
        OAuth2Service::register_client(ctx, 42, registration()).await
    }

    #[tokio::test]
    async fn confidential_registration_returns_the_secret_and_stores_its_hash() {
        let script = Script::default().rows([confidential_client()]);
        let (registered, sql) = script.run(register).await;
        let registered = registered.unwrap();
        assert_eq!(registered.client.client_id, CLIENT_ID);
        let secret = registered.client_secret.unwrap();
        assert_eq!(secret.len(), CLIENT_SECRET_LEN);
        assert!(sql[0].starts_with(r#"INSERT INTO "oauth2_client""#));
        let written = format!(
            "42, 'Test App', 'About', '{}', ARRAY ['{REDIRECT_URI}'], ARRAY ['email','identify'], TRUE",
            hash_secret(&secret),
        );
        assert!(sql[0].contains(&written), "{}", sql[0]);
        assert!(!sql[0].contains(&secret));

        script
            .assert_failures_surface(ErrorType::OAuth2, register)
            .await;
    }

    #[tokio::test]
    async fn public_registration_has_no_secret_and_accepts_the_largest_input() {
        let input = RegisterOAuth2ClientInput {
            name: "n".repeat(MAX_CLIENT_NAME_LEN),
            redirect_uris: (0..MAX_REDIRECT_URIS)
                .map(|index| format!("{REDIRECT_URI}/{index}"))
                .collect(),
            is_confidential: false,
            ..registration()
        };
        let (registered, sql) = Script::default()
            .rows([public_client()])
            .run(async |ctx| OAuth2Service::register_client(ctx, 42, input).await)
            .await;
        assert_eq!(registered.unwrap().client_secret, None);
        assert!(sql[0].contains("'About', NULL, ARRAY ["), "{}", sql[0]);
    }

    #[tokio::test]
    async fn invalid_registrations_are_refused_before_any_statement() {
        for (input, reason) in [
            (
                RegisterOAuth2ClientInput {
                    name: str!("  "),
                    ..registration()
                },
                "client name",
            ),
            (
                RegisterOAuth2ClientInput {
                    name: "n".repeat(MAX_CLIENT_NAME_LEN + 1),
                    ..registration()
                },
                "client name",
            ),
            (
                RegisterOAuth2ClientInput {
                    redirect_uris: Vec::new(),
                    ..registration()
                },
                "between 1 and 16 redirect URIs",
            ),
            (
                RegisterOAuth2ClientInput {
                    redirect_uris: vec![str!(REDIRECT_URI); MAX_REDIRECT_URIS + 1],
                    ..registration()
                },
                "between 1 and 16 redirect URIs",
            ),
            (
                RegisterOAuth2ClientInput {
                    redirect_uris: vec![str!("http://app.example.org/cb")],
                    ..registration()
                },
                "must use https://",
            ),
            (
                RegisterOAuth2ClientInput {
                    allowed_scopes: vec![str!("admin")],
                    ..registration()
                },
                "unsupported OAuth2 scope 'admin'",
            ),
        ] {
            let (registered, _) = Script::default()
                .run(async |ctx| OAuth2Service::register_client(ctx, 42, input).await)
                .await;
            assert_error(registered, ErrorType::BadRequest, reason);
        }
    }

    async fn list(ctx: &ServiceContext<'_>) -> Result<Vec<OAuth2ClientSummary>> {
        OAuth2Service::list_clients_for_owner(ctx, 42).await
    }

    #[tokio::test]
    async fn clients_are_listed_for_their_owner_newest_first() {
        let script = Script::default().rows([public_client(), confidential_client()]);
        let (clients, sql) = script.run(list).await;
        assert_eq!(
            clients.unwrap(),
            [public_client(), confidential_client()].map(OAuth2ClientSummary::from)
        );
        assert!(sql[0].contains(r#"WHERE "oauth2_client"."owner_user_id" = 42"#));
        assert!(sql[0].ends_with(r#"ORDER BY "oauth2_client"."created_at" DESC"#));

        script
            .assert_failures_surface(ErrorType::OAuth2, list)
            .await;
    }

    async fn revoke_as_owner(ctx: &ServiceContext<'_>) -> Result<OAuth2ClientSummary> {
        OAuth2Service::revoke_client(ctx, 42, CLIENT_ID).await
    }

    #[tokio::test]
    async fn revoking_a_client_also_revokes_its_live_tokens() {
        let script = Script::default()
            .rows([confidential_client()])
            .rows([revoked_client()])
            .affected(3);
        let (client, sql) = script.run(revoke_as_owner).await;
        assert_eq!(client.unwrap().revoked_at, Some(CREATED_AT));
        assert!(sql[1].starts_with(r#"UPDATE "oauth2_client" SET "revoked_at" = '"#));
        assert!(sql[1].contains(r#""oauth2_client"."client_id" = 'wj_client_test'"#));
        assert!(sql[2].starts_with(r#"UPDATE "oauth2_token" SET "revoked_at" = '"#));
        assert!(sql[2].ends_with(
            r#"WHERE "oauth2_token"."client_id" = 'wj_client_test' AND "oauth2_token"."revoked_at" IS NULL"#
        ));

        script
            .assert_failures_surface(ErrorType::OAuth2, revoke_as_owner)
            .await;
    }

    #[tokio::test]
    async fn only_the_owner_of_an_existing_client_can_revoke_it() {
        let foreign_client = OAuth2ClientModel {
            owner_user_id: 43,
            ..confidential_client()
        };
        let foreign = Script::default().rows([foreign_client]);
        let (client, sql) = foreign.run(revoke_as_owner).await;
        assert_error(client, ErrorType::PermissionDenied, "owner can revoke");
        assert_only_reads(&sql);

        let missing = Script::default().no_rows();
        let (client, sql) = missing.run(revoke_as_owner).await;
        assert_error(client, ErrorType::OAuth2ClientNotFound, "not found");
        assert_only_reads(&sql);
    }

    fn authorization() -> AuthorizeOAuth2Input {
        AuthorizeOAuth2Input {
            client_id: str!(CLIENT_ID),
            redirect_uri: str!(REDIRECT_URI),
            scopes: vec![str!("identify")],
            code_challenge: Some(str!("challenge")),
            code_challenge_method: None,
            state: Some(str!("state-1")),
            nonce: Some(str!("nonce-1")),
        }
    }

    fn stored_code() -> oauth2_authorization_code::Model {
        let current_time = now();
        oauth2_authorization_code::Model {
            code_hash: hash_secret(CODE),
            client_id: str!(CLIENT_ID),
            user_id: 42,
            redirect_uri: str!(REDIRECT_URI),
            scopes: vec![str!("email"), str!("identify")],
            code_challenge: Some(BASE64URL_NOPAD.encode(&Sha256::digest(VERIFIER))),
            code_challenge_method: Some(str!("S256")),
            nonce: None,
            created_at: current_time,
            expires_at: current_time + Duration::minutes(1),
            consumed_at: None,
        }
    }

    #[tokio::test]
    async fn authorization_issues_a_hashed_ten_minute_code_with_its_pkce_method() {
        let plain = AuthorizeOAuth2Input {
            code_challenge_method: Some(OAuth2PkceMethod::Plain),
            ..authorization()
        };
        let without_pkce = AuthorizeOAuth2Input {
            code_challenge: None,
            ..authorization()
        };
        for (client, input, pkce) in [
            (public_client(), authorization(), "'challenge', 'S256'"),
            (public_client(), plain, "'challenge', 'plain'"),
            (confidential_client(), without_pkce, "NULL, NULL"),
        ] {
            let before = now();
            let script = Script::default().rows([client]).rows([stored_code()]);
            let (authorized, sql) = script
                .run(async |ctx| OAuth2Service::authorize(ctx, 42, input).await)
                .await;
            let authorized = authorized.unwrap();
            assert_eq!(authorized.code.len(), AUTH_CODE_LEN);
            assert_eq!(authorized.redirect_uri, REDIRECT_URI);
            assert_eq!(authorized.scopes, ["identify"]);
            assert_eq!(authorized.state.as_deref(), Some("state-1"));
            assert!(authorized.expires_at >= before + Duration::minutes(10));
            assert!(authorized.expires_at <= now() + Duration::minutes(10));
            let written = format!(
                "'{}', 'wj_client_test', 42, '{REDIRECT_URI}', ARRAY ['identify'], {pkce}, 'nonce-1'",
                hash_secret(&authorized.code),
            );
            assert!(sql[1].contains(&written), "{}", sql[1]);
            assert!(!sql[1].contains(&authorized.code));
        }
    }

    #[tokio::test]
    async fn authorization_reports_database_failures() {
        Script::default()
            .rows([public_client()])
            .rows([stored_code()])
            .assert_failures_surface(ErrorType::OAuth2, async |ctx| {
                OAuth2Service::authorize(ctx, 42, authorization()).await
            })
            .await;
    }

    #[tokio::test]
    async fn authorization_refusals_issue_no_code() {
        let unknown = Script::default().no_rows();
        let revoked = Script::default().rows([revoked_client()]);
        let public = Script::default().rows([public_client()]);
        for (script, input, expected, reason) in [
            (
                &unknown,
                authorization(),
                ErrorType::OAuth2ClientNotFound,
                "client not found",
            ),
            (
                &revoked,
                authorization(),
                ErrorType::InvalidAuthentication,
                "client has been revoked",
            ),
            (
                &public,
                AuthorizeOAuth2Input {
                    redirect_uri: str!("https://app.example.org/cb/other"),
                    ..authorization()
                },
                ErrorType::BadRequest,
                "redirect_uri is not registered",
            ),
            (
                &public,
                AuthorizeOAuth2Input {
                    redirect_uri: str!("https://app.example.org/cb#x"),
                    ..authorization()
                },
                ErrorType::BadRequest,
                "must not contain fragments",
            ),
            (
                &public,
                AuthorizeOAuth2Input {
                    scopes: vec![str!("identify write")],
                    ..authorization()
                },
                ErrorType::PermissionDenied,
                "'write' is not allowed",
            ),
            (
                &public,
                AuthorizeOAuth2Input {
                    code_challenge: Some(str!(" ")),
                    ..authorization()
                },
                ErrorType::BadRequest,
                "code_challenge cannot be empty",
            ),
            (
                &public,
                AuthorizeOAuth2Input {
                    code_challenge: None,
                    ..authorization()
                },
                ErrorType::BadRequest,
                "must supply a PKCE code_challenge",
            ),
        ] {
            let (authorized, sql) = script
                .run(async |ctx| OAuth2Service::authorize(ctx, 42, input).await)
                .await;
            assert_error(authorized, expected, reason);
            assert_only_reads(&sql);
        }
    }

    fn exchange_input() -> ExchangeOAuth2CodeInput {
        ExchangeOAuth2CodeInput {
            client_id: str!(CLIENT_ID),
            client_secret: Some(str!(CLIENT_SECRET)),
            code: str!(CODE),
            redirect_uri: str!(REDIRECT_URI),
            code_verifier: Some(str!(VERIFIER)),
        }
    }

    async fn exchange(ctx: &ServiceContext<'_>) -> Result<OAuth2TokenResponse> {
        OAuth2Service::exchange_code(ctx, exchange_input()).await
    }

    fn stored_token() -> oauth2_token::Model {
        let current_time = now();
        oauth2_token::Model {
            token_id: 9,
            client_id: str!(CLIENT_ID),
            user_id: 42,
            access_token_hash: hash_secret("access-token"),
            refresh_token_hash: Some(hash_secret("refresh-token")),
            scopes: vec![str!("email"), str!("identify")],
            created_at: CREATED_AT,
            access_expires_at: current_time + Duration::minutes(1),
            refresh_expires_at: Some(current_time + Duration::minutes(1)),
            revoked_at: None,
        }
    }

    fn assert_token_pair(tokens: &OAuth2TokenResponse, insert: &str, scopes: &str) {
        assert_eq!(tokens.token_type, "Bearer");
        assert_eq!(tokens.expires_in, 3600);
        assert_eq!(tokens.scope, tokens.scopes.join(" "));
        assert_ne!(tokens.access_token, tokens.refresh_token);
        let written = format!(
            "'wj_client_test', 42, '{}', '{}', ARRAY [{scopes}]",
            hash_secret(&tokens.access_token),
            hash_secret(&tokens.refresh_token),
        );
        assert!(insert.starts_with(r#"INSERT INTO "oauth2_token""#));
        assert!(insert.contains(&written), "{insert}");
        assert!(!insert.contains(&tokens.access_token));
        assert!(!insert.contains(&tokens.refresh_token));
    }

    fn successful_exchange() -> Script {
        Script::default()
            .rows([confidential_client()])
            .rows([stored_code()])
            .affected(1)
            .rows([stored_token()])
    }

    #[tokio::test]
    async fn valid_code_is_consumed_and_exchanged_for_a_hashed_token_pair() {
        let (tokens, sql) = successful_exchange().run(exchange).await;
        assert_token_pair(&tokens.unwrap(), &sql[3], "'email','identify'");
        let code_hash = hash_secret(CODE);
        assert!(sql[1].contains(&format!("'{code_hash}'")));
        assert!(
            sql[2].starts_with(
                r#"UPDATE "oauth2_authorization_code" SET "consumed_at" = '"#
            )
        );
        assert!(sql[2].ends_with(&format!(
            r#""code_hash" = '{code_hash}' AND "oauth2_authorization_code"."consumed_at" IS NULL"#
        )));

        successful_exchange()
            .assert_failures_surface(ErrorType::OAuth2, exchange)
            .await;
    }

    #[tokio::test]
    async fn code_issued_without_pkce_needs_no_verifier() {
        let record = oauth2_authorization_code::Model {
            code_challenge: None,
            code_challenge_method: None,
            ..stored_code()
        };
        let input = ExchangeOAuth2CodeInput {
            code_verifier: None,
            ..exchange_input()
        };
        let (tokens, sql) = Script::default()
            .rows([confidential_client()])
            .rows([record])
            .affected(1)
            .rows([stored_token()])
            .run(async |ctx| OAuth2Service::exchange_code(ctx, input).await)
            .await;
        assert_token_pair(&tokens.unwrap(), &sql[3], "'email','identify'");
    }

    #[tokio::test]
    async fn unusable_codes_are_refused_without_a_write() {
        let unusable = [
            oauth2_authorization_code::Model {
                client_id: str!("wj_client_other"),
                ..stored_code()
            },
            oauth2_authorization_code::Model {
                redirect_uri: str!("https://app.example.org/cb/other"),
                ..stored_code()
            },
            oauth2_authorization_code::Model {
                consumed_at: Some(CREATED_AT),
                ..stored_code()
            },
            oauth2_authorization_code::Model {
                expires_at: now(),
                ..stored_code()
            },
        ];
        let scripts = unusable.map(|record| {
            Script::default()
                .rows([confidential_client()])
                .rows([record])
        });
        let unknown = Script::default().rows([confidential_client()]).no_rows();
        for script in scripts.into_iter().chain([unknown]) {
            let (tokens, sql) = script.run(exchange).await;
            assert_error(
                tokens,
                ErrorType::InvalidAuthentication,
                "invalid or expired OAuth2 authorization code",
            );
            assert_only_reads(&sql);
        }
    }

    #[tokio::test]
    async fn missing_or_wrong_pkce_verifiers_are_refused_without_a_write() {
        for (code_verifier, reason) in [
            (None, "code_verifier is required"),
            (Some("a".repeat(43)), "invalid PKCE code_verifier"),
        ] {
            let input = ExchangeOAuth2CodeInput {
                code_verifier,
                ..exchange_input()
            };
            let (tokens, sql) = Script::default()
                .rows([confidential_client()])
                .rows([stored_code()])
                .run(async |ctx| OAuth2Service::exchange_code(ctx, input).await)
                .await;
            assert_error(tokens, ErrorType::InvalidAuthentication, reason);
            assert_only_reads(&sql);
        }
    }

    #[tokio::test]
    async fn code_consumed_by_a_concurrent_exchange_issues_no_tokens() {
        let (tokens, sql) = Script::default()
            .rows([confidential_client()])
            .rows([stored_code()])
            .affected(0)
            .run(exchange)
            .await;
        assert_error(
            tokens,
            ErrorType::InvalidAuthentication,
            "code has already been used",
        );
        assert!(!sql.iter().any(|sql| sql.starts_with("INSERT")));
    }

    fn refresh_input(scopes: Option<Vec<String>>) -> RefreshOAuth2TokenInput {
        RefreshOAuth2TokenInput {
            client_id: str!(CLIENT_ID),
            client_secret: Some(str!(CLIENT_SECRET)),
            refresh_token: str!("refresh-token"),
            scopes,
        }
    }

    async fn refresh(ctx: &ServiceContext<'_>) -> Result<OAuth2TokenResponse> {
        OAuth2Service::refresh_token(ctx, refresh_input(None)).await
    }

    fn successful_refresh() -> Script {
        Script::default()
            .rows([confidential_client()])
            .rows([stored_token()])
            .affected(1)
            .rows([stored_token()])
    }

    #[tokio::test]
    async fn refresh_revokes_the_old_pair_and_can_only_narrow_its_scopes() {
        for (scopes, granted) in [
            (None, "'email','identify'"),
            (Some(vec![str!("identify")]), "'identify'"),
        ] {
            let input = refresh_input(scopes);
            let (tokens, sql) = successful_refresh()
                .run(async |ctx| OAuth2Service::refresh_token(ctx, input).await)
                .await;
            assert!(sql[1].contains(&format!(
                r#""refresh_token_hash" = '{}'"#,
                hash_secret("refresh-token")
            )));
            assert!(sql[2].starts_with(r#"UPDATE "oauth2_token" SET "revoked_at" = '"#));
            assert!(sql[2].contains(r#""oauth2_token"."token_id" = 9"#));
            assert!(sql[2].ends_with(r#""oauth2_token"."revoked_at" IS NULL"#));
            assert_token_pair(&tokens.unwrap(), &sql[3], granted);
        }

        successful_refresh()
            .assert_failures_surface(ErrorType::OAuth2, refresh)
            .await;
    }

    #[tokio::test]
    async fn refresh_token_consumed_by_a_concurrent_request_issues_no_tokens() {
        let (tokens, sql) = Script::default()
            .rows([confidential_client()])
            .rows([stored_token()])
            .affected(0)
            .run(refresh)
            .await;
        assert_error(
            tokens,
            ErrorType::InvalidAuthentication,
            "refresh token has already been used",
        );
        assert!(!sql.iter().any(|sql| sql.starts_with("INSERT")));
    }

    #[tokio::test]
    async fn refresh_cannot_widen_the_granted_scopes() {
        let input = refresh_input(Some(vec![str!("identify write")]));
        let (tokens, sql) = Script::default()
            .rows([confidential_client()])
            .rows([stored_token()])
            .run(async |ctx| OAuth2Service::refresh_token(ctx, input).await)
            .await;
        assert_error(
            tokens,
            ErrorType::PermissionDenied,
            "'write' is not allowed",
        );
        assert_only_reads(&sql);
    }

    #[tokio::test]
    async fn unusable_refresh_tokens_are_refused_without_a_write() {
        let unusable = [
            oauth2_token::Model {
                client_id: str!("wj_client_other"),
                ..stored_token()
            },
            oauth2_token::Model {
                revoked_at: Some(CREATED_AT),
                ..stored_token()
            },
            oauth2_token::Model {
                refresh_expires_at: Some(now()),
                ..stored_token()
            },
            oauth2_token::Model {
                refresh_expires_at: None,
                ..stored_token()
            },
        ];
        let scripts = unusable.map(|record| {
            Script::default()
                .rows([confidential_client()])
                .rows([record])
        });
        let unknown = Script::default().rows([confidential_client()]).no_rows();
        for script in scripts.into_iter().chain([unknown]) {
            let (tokens, sql) = script.run(refresh).await;
            assert_error(
                tokens,
                ErrorType::InvalidAuthentication,
                "invalid or expired OAuth2 refresh token",
            );
            assert_only_reads(&sql);
        }
    }

    fn revocation(client_secret: Option<String>) -> RevokeOAuth2TokenInput {
        RevokeOAuth2TokenInput {
            client_id: str!(CLIENT_ID),
            client_secret,
            token: str!("access-token"),
        }
    }

    #[tokio::test]
    async fn token_endpoints_refuse_unauthenticated_clients_before_reading_tokens() {
        let secretless_client = OAuth2ClientModel {
            client_secret_hash: None,
            ..confidential_client()
        };
        let known = |client| Script::default().rows([client]);
        let valid_secret = Some(str!(CLIENT_SECRET));
        for (script, client_secret, reason) in [
            (
                Script::default().no_rows(),
                valid_secret.clone(),
                "invalid OAuth2 client",
            ),
            (
                known(revoked_client()),
                valid_secret.clone(),
                "client has been revoked",
            ),
            (
                known(secretless_client),
                valid_secret,
                "client is missing a secret",
            ),
            (
                known(confidential_client()),
                None,
                "client_secret is required",
            ),
            (
                known(confidential_client()),
                Some(str!("guess")),
                "invalid OAuth2 client credentials",
            ),
        ] {
            let exchange = ExchangeOAuth2CodeInput {
                client_secret: client_secret.clone(),
                ..exchange_input()
            };
            let (tokens, sql) = script
                .run(async |ctx| OAuth2Service::exchange_code(ctx, exchange).await)
                .await;
            assert_error(tokens, ErrorType::InvalidAuthentication, reason);
            assert_only_reads(&sql);

            let refresh = RefreshOAuth2TokenInput {
                client_secret: client_secret.clone(),
                ..refresh_input(None)
            };
            let (tokens, sql) = script
                .run(async |ctx| OAuth2Service::refresh_token(ctx, refresh).await)
                .await;
            assert_error(tokens, ErrorType::InvalidAuthentication, reason);
            assert_only_reads(&sql);

            let revoke = revocation(client_secret);
            let (revoked, sql) = script
                .run(async |ctx| OAuth2Service::revoke_token(ctx, revoke).await)
                .await;
            assert_error(revoked, ErrorType::InvalidAuthentication, reason);
            assert_only_reads(&sql);
        }
    }

    async fn revoke_token(ctx: &ServiceContext<'_>) -> Result<bool> {
        OAuth2Service::revoke_token(ctx, revocation(None)).await
    }

    #[tokio::test]
    async fn token_revocation_is_limited_to_the_clients_own_live_tokens() {
        for (affected, expected) in [(1, true), (0, false)] {
            let script = Script::default().rows([public_client()]).affected(affected);
            let (revoked, sql) = script.run(revoke_token).await;
            assert_eq!(revoked.unwrap(), expected);
            let token_hash = hash_secret("access-token");
            assert!(sql[1].starts_with(r#"UPDATE "oauth2_token" SET "revoked_at" = '"#));
            for predicate in [
                r#""oauth2_token"."client_id" = 'wj_client_test' AND"#,
                r#""oauth2_token"."revoked_at" IS NULL AND"#,
                format!(r#""oauth2_token"."access_token_hash" = '{token_hash}' OR"#)
                    .as_str(),
                format!(r#""oauth2_token"."refresh_token_hash" = '{token_hash}'"#)
                    .as_str(),
            ] {
                assert!(sql[1].contains(predicate), "{}", sql[1]);
            }
            script
                .assert_failures_surface(ErrorType::OAuth2, revoke_token)
                .await;
        }
    }

    async fn introspect(ctx: &ServiceContext<'_>) -> Result<OAuth2TokenIntrospection> {
        OAuth2Service::introspect_token(ctx, "access-token").await
    }

    fn inactive_tokens() -> [Script; 3] {
        let revoked = oauth2_token::Model {
            revoked_at: Some(CREATED_AT),
            ..stored_token()
        };
        let expired = oauth2_token::Model {
            access_expires_at: now(),
            ..stored_token()
        };
        [
            Script::default().no_rows(),
            Script::default().rows([revoked]),
            Script::default().rows([expired]),
        ]
    }

    #[tokio::test]
    async fn introspection_describes_live_tokens_and_reveals_nothing_about_others() {
        let token = stored_token();
        let expires_at = token.access_expires_at.unix_timestamp();
        let (introspection, sql) = Script::default().rows([token]).run(introspect).await;
        assert_eq!(
            introspection.unwrap(),
            OAuth2TokenIntrospection {
                active: true,
                client_id: Some(str!(CLIENT_ID)),
                user_id: Some(42),
                scopes: vec![str!("email"), str!("identify")],
                exp: Some(expires_at),
                iat: Some(CREATED_AT.unix_timestamp()),
            }
        );
        assert!(sql[0].contains(&format!(
            r#""access_token_hash" = '{}'"#,
            hash_secret("access-token")
        )));

        for script in inactive_tokens() {
            let (introspection, _) = script.run(introspect).await;
            assert_eq!(
                introspection.unwrap(),
                OAuth2TokenIntrospection {
                    active: false,
                    client_id: None,
                    user_id: None,
                    scopes: Vec::new(),
                    exp: None,
                    iat: None,
                }
            );
        }
    }

    async fn userinfo(ctx: &ServiceContext<'_>) -> Result<OAuth2UserInfo> {
        OAuth2Service::userinfo(ctx, "access-token").await
    }

    #[tokio::test]
    async fn userinfo_returns_the_token_subject_within_its_scopes() {
        let script = Script::default()
            .rows([stored_token()])
            .rows([sample_user()]);
        let (info, sql) = script.run(userinfo).await;
        let info = info.unwrap();
        assert_eq!(info.sub, "42");
        assert_eq!(info.email.as_deref(), Some("alice@example.org"));
        assert_eq!(info.real_name, None);
        assert!(
            sql[1].contains(r#""user"."user_id" = 42 AND "user"."deleted_at" IS NULL"#)
        );

        script
            .assert_failures_surface(ErrorType::OAuth2, userinfo)
            .await;
    }

    #[tokio::test]
    async fn userinfo_refuses_inactive_tokens_missing_scopes_and_deleted_users() {
        for script in inactive_tokens() {
            let (info, _) = script.run(userinfo).await;
            assert_error(info, ErrorType::InvalidAuthentication, "invalid or expired");
        }

        let without_identify = oauth2_token::Model {
            scopes: vec![str!("email")],
            ..stored_token()
        };
        let script = Script::default().rows([without_identify]);
        let (info, _) = script.run(userinfo).await;
        assert_error(
            info,
            ErrorType::PermissionDenied,
            "lacks required 'identify' scope",
        );

        let deleted_subject = Script::default().rows([stored_token()]).no_rows();
        let (info, _) = deleted_subject.run(userinfo).await;
        assert_error(info, ErrorType::UserNotFound, "no longer exists");
    }
}
