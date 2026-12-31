use crate::models::oauth2_client::Model as OAuth2ClientModel;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use time::OffsetDateTime;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum OAuth2Scope {
    Identify,
    Email,
    Profile,
    Read,
    Write,
}

impl OAuth2Scope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Identify => "identify",
            Self::Email => "email",
            Self::Profile => "profile",
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

impl FromStr for OAuth2Scope {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim() {
            "identify" => Ok(Self::Identify),
            "email" => Ok(Self::Email),
            "profile" => Ok(Self::Profile),
            "read" => Ok(Self::Read),
            "write" => Ok(Self::Write),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OAuth2PkceMethod {
    #[serde(rename = "S256")]
    S256,
    #[serde(rename = "plain")]
    Plain,
}

impl OAuth2PkceMethod {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::S256 => "S256",
            Self::Plain => "plain",
        }
    }
}

impl FromStr for OAuth2PkceMethod {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "S256" => Ok(Self::S256),
            "plain" => Ok(Self::Plain),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RegisterOAuth2ClientInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub redirect_uris: Vec<String>,
    pub allowed_scopes: Vec<String>,
    #[serde(default = "default_is_confidential")]
    pub is_confidential: bool,
}

const fn default_is_confidential() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuth2ClientSummary {
    pub client_id: String,
    pub owner_user_id: i64,
    pub name: String,
    pub description: String,
    pub redirect_uris: Vec<String>,
    pub allowed_scopes: Vec<String>,
    pub is_confidential: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
}

impl From<OAuth2ClientModel> for OAuth2ClientSummary {
    fn from(model: OAuth2ClientModel) -> Self {
        Self {
            client_id: model.client_id,
            owner_user_id: model.owner_user_id,
            name: model.name,
            description: model.description,
            redirect_uris: model.redirect_uris,
            allowed_scopes: model.allowed_scopes,
            is_confidential: model.is_confidential,
            revoked_at: model.revoked_at,
            created_at: model.created_at,
            updated_at: model.updated_at,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RegisteredOAuth2Client {
    pub client: OAuth2ClientSummary,
    pub client_secret: Option<String>,
}

impl fmt::Debug for RegisteredOAuth2Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegisteredOAuth2Client")
            .field("client", &self.client)
            .field("client_secret", &self.client_secret.as_ref().map(|_| ".."))
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthorizeOAuth2Input {
    pub client_id: String,
    pub redirect_uri: String,
    pub scopes: Vec<String>,
    #[serde(default)]
    pub code_challenge: Option<String>,
    #[serde(default)]
    pub code_challenge_method: Option<OAuth2PkceMethod>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub nonce: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AuthorizeOAuth2Output {
    pub code: String,
    pub redirect_uri: String,
    pub scopes: Vec<String>,
    pub state: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

impl fmt::Debug for AuthorizeOAuth2Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthorizeOAuth2Output")
            .field("code", &"..")
            .field("redirect_uri", &self.redirect_uri)
            .field("scopes", &self.scopes)
            .field("state", &self.state)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Clone, Deserialize)]
pub struct ExchangeOAuth2CodeInput {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    pub code: String,
    pub redirect_uri: String,
    #[serde(default)]
    pub code_verifier: Option<String>,
}

impl fmt::Debug for ExchangeOAuth2CodeInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExchangeOAuth2CodeInput")
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| ".."))
            .field("code", &"..")
            .field("redirect_uri", &self.redirect_uri)
            .field("code_verifier", &self.code_verifier.as_ref().map(|_| ".."))
            .finish()
    }
}

#[derive(Clone, Deserialize)]
pub struct RefreshOAuth2TokenInput {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    pub refresh_token: String,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
}

impl fmt::Debug for RefreshOAuth2TokenInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RefreshOAuth2TokenInput")
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| ".."))
            .field("refresh_token", &"..")
            .field("scopes", &self.scopes)
            .finish()
    }
}

#[derive(Clone, Deserialize)]
pub struct RevokeOAuth2TokenInput {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    pub token: String,
}

impl fmt::Debug for RevokeOAuth2TokenInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevokeOAuth2TokenInput")
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| ".."))
            .field("token", &"..")
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct OAuth2TokenResponse {
    pub token_type: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: i64,
    pub scope: String,
    pub scopes: Vec<String>,
}

impl fmt::Debug for OAuth2TokenResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuth2TokenResponse")
            .field("token_type", &self.token_type)
            .field("access_token", &"..")
            .field("refresh_token", &"..")
            .field("expires_in", &self.expires_in)
            .field("scope", &self.scope)
            .field("scopes", &self.scopes)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuth2TokenIntrospection {
    pub active: bool,
    pub client_id: Option<String>,
    pub user_id: Option<i64>,
    pub scopes: Vec<String>,
    pub exp: Option<i64>,
    pub iat: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuth2UserInfo {
    pub sub: String,
    pub user_id: i64,
    pub username: String,
    pub slug: String,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub real_name: Option<String>,
    pub website: Option<String>,
}

#[cfg(test)]
mod tests;
