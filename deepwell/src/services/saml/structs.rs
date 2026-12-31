use crate::models::saml_identity_provider::Model as SamlProviderModel;
use crate::models::saml_user_link::Model as SamlUserLinkModel;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::net::IpAddr;
use time::OffsetDateTime;

pub const DEFAULT_NAME_ID_FORMAT: &str =
    "urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress";
pub const DEFAULT_ATTRIBUTE_EMAIL: &str = "email";
pub const DEFAULT_ATTRIBUTE_USERNAME: &str = "username";

#[derive(Debug, Clone, Deserialize)]
pub struct CreateSamlProviderInput {
    pub slug: String,
    pub display_name: String,
    pub entity_id: String,
    pub sso_url: String,
    #[serde(default)]
    pub slo_url: Option<String>,
    pub x509_certificate_pem: String,
    #[serde(default)]
    pub name_id_format: Option<String>,
    #[serde(default)]
    pub attribute_email: Option<String>,
    #[serde(default)]
    pub attribute_username: Option<String>,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub allow_auto_link_by_email: bool,
}

const fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSamlProviderInput {
    pub provider_id: i64,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub sso_url: Option<String>,
    #[serde(default)]
    pub slo_url: Option<Option<String>>,
    #[serde(default)]
    pub x509_certificate_pem: Option<String>,
    #[serde(default)]
    pub name_id_format: Option<String>,
    #[serde(default)]
    pub attribute_email: Option<String>,
    #[serde(default)]
    pub attribute_username: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub allow_auto_link_by_email: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SamlProviderView {
    pub provider_id: i64,
    pub slug: String,
    pub display_name: String,
    pub entity_id: String,
    pub sso_url: String,
    pub slo_url: Option<String>,
    pub name_id_format: String,
    pub attribute_email: String,
    pub attribute_username: String,
    pub enabled: bool,
    pub allow_auto_link_by_email: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
}

impl From<SamlProviderModel> for SamlProviderView {
    fn from(model: SamlProviderModel) -> Self {
        Self {
            provider_id: model.provider_id,
            slug: model.slug,
            display_name: model.display_name,
            entity_id: model.entity_id,
            sso_url: model.sso_url,
            slo_url: model.slo_url,
            name_id_format: model.name_id_format,
            attribute_email: model.attribute_email,
            attribute_username: model.attribute_username,
            enabled: model.enabled,
            allow_auto_link_by_email: model.allow_auto_link_by_email,
            created_at: model.created_at,
            updated_at: model.updated_at,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct StartSamlAuthnInput {
    pub provider_slug: String,
    pub sp_entity_id: String,
    pub acs_url: String,
    #[serde(default)]
    pub relay_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SamlAuthnRequestOutput {
    pub request_id: String,
    pub provider_id: i64,
    pub provider_slug: String,
    pub sso_url: String,
    pub saml_request_xml: String,
    pub saml_request_b64: String,
    pub relay_state: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

#[derive(Clone, Deserialize)]
pub struct ConsumeSamlAssertionInput {
    pub provider_slug: String,
    pub sp_entity_id: String,
    pub acs_url: String,
    pub saml_response_b64: String,
    #[serde(default)]
    pub relay_state: Option<String>,
    pub ip_address: IpAddr,
    pub user_agent: String,
}

impl fmt::Debug for ConsumeSamlAssertionInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConsumeSamlAssertionInput")
            .field("provider_slug", &self.provider_slug)
            .field("sp_entity_id", &self.sp_entity_id)
            .field("acs_url", &self.acs_url)
            .field("saml_response_b64", &"..")
            .field("relay_state", &self.relay_state)
            .field("ip_address", &self.ip_address)
            .field("user_agent", &self.user_agent)
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SamlLoginOutput {
    pub user_id: i64,
    pub provider_id: i64,
    pub external_subject: String,
    pub session_token: String,
    pub auto_linked: bool,
    pub relay_state: Option<String>,
}

impl fmt::Debug for SamlLoginOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SamlLoginOutput")
            .field("user_id", &self.user_id)
            .field("provider_id", &self.provider_id)
            .field("external_subject", &self.external_subject)
            .field("session_token", &"..")
            .field("auto_linked", &self.auto_linked)
            .field("relay_state", &self.relay_state)
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct LinkSamlUserInput {
    pub provider_id: i64,
    pub user_id: i64,
    pub external_subject: String,
    #[serde(default)]
    pub external_email: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SamlUserLinkView {
    pub saml_user_link_id: i64,
    pub provider_id: i64,
    pub user_id: i64,
    pub external_subject: String,
    pub external_email: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_login_at: Option<OffsetDateTime>,
}

impl From<SamlUserLinkModel> for SamlUserLinkView {
    fn from(model: SamlUserLinkModel) -> Self {
        Self {
            saml_user_link_id: model.saml_user_link_id,
            provider_id: model.provider_id,
            user_id: model.user_id,
            external_subject: model.external_subject,
            external_email: model.external_email,
            created_at: model.created_at,
            last_login_at: model.last_login_at,
        }
    }
}

#[cfg(test)]
mod tests;
