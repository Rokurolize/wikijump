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

    let is_https = trimmed.starts_with("https://");
    let is_loopback_http = trimmed.starts_with("http://localhost:")
        || trimmed.starts_with("http://localhost/")
        || trimmed == "http://localhost"
        || trimmed.starts_with("http://127.0.0.1:")
        || trimmed.starts_with("http://127.0.0.1/")
        || trimmed == "http://127.0.0.1";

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

        let mut active: oauth2_token::ActiveModel = existing.clone().into();
        active.revoked_at = Set(Some(current_time));
        active.update(ctx.transaction()).await.or_raise(|| {
            Error::new("failed to rotate OAuth2 refresh token", ErrorType::OAuth2)
        })?;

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
}
