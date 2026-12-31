use super::structs::{
    ConsumeSamlAssertionInput, CreateSamlProviderInput, DEFAULT_ATTRIBUTE_EMAIL,
    DEFAULT_ATTRIBUTE_USERNAME, DEFAULT_NAME_ID_FORMAT, LinkSamlUserInput,
    SamlAuthnRequestOutput, SamlLoginOutput, SamlProviderView, SamlUserLinkView,
    StartSamlAuthnInput, UpdateSamlProviderInput,
};
use super::xml::{
    build_authn_request_xml, normalize_pem_certificate, parse_saml_response,
    validate_saml_assertion,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::saml_authn_request::{self, Entity as SamlAuthnRequest};
use crate::models::saml_identity_provider::{self, Entity as SamlIdentityProvider};
use crate::models::saml_user_link::{self, Entity as SamlUserLink};
use crate::models::user::{self, Entity as WikijumpUser};
use crate::services::session::CreateSession;
use crate::services::{ServiceContext, SessionService};
use crate::utils::{assert_is_csprng, now};
use data_encoding::BASE64;
use rand::distr::{Alphanumeric, SampleString};
use sea_orm::sea_query::Expr;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use time::Duration;

const AUTHN_REQUEST_TTL: Duration = Duration::minutes(10);

#[derive(Debug)]
pub struct SamlService;

fn validate_https_url(url: &str, field: &str) -> Result<String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://")
        || trimmed.starts_with("http://localhost")
        || trimmed.starts_with("http://127.0.0.1"))
    {
        bail!(Error::new(
            format!("SAML {field} must be an https:// URL"),
            ErrorType::BadRequest,
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_provider_slug(slug: &str) -> Result<String> {
    let normalized = slug.trim().to_ascii_lowercase();
    if normalized.is_empty()
        || normalized.len() > 64
        || !normalized
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        bail!(Error::new(
            "SAML provider slug must be 1-64 lowercase ASCII letters, digits, or hyphens",
            ErrorType::BadRequest,
        ));
    }
    Ok(normalized)
}

fn generate_request_id() -> String {
    let mut rng = rand::rng();
    assert_is_csprng(&rng);
    format!("_wj_{}", Alphanumeric.sample_string(&mut rng, 32))
}

impl SamlService {
    pub async fn create_provider(
        ctx: &ServiceContext<'_>,
        input: CreateSamlProviderInput,
    ) -> Result<SamlProviderView> {
        let slug = validate_provider_slug(&input.slug)?;
        let display_name = input.display_name.trim();
        if display_name.is_empty() {
            bail!(Error::new(
                "SAML provider display_name cannot be empty",
                ErrorType::BadRequest,
            ));
        }
        let entity_id = input.entity_id.trim();
        if entity_id.is_empty() {
            bail!(Error::new(
                "SAML provider entity_id cannot be empty",
                ErrorType::BadRequest,
            ));
        }
        let sso_url = validate_https_url(&input.sso_url, "sso_url")?;
        let slo_url = input
            .slo_url
            .as_deref()
            .map(|u| validate_https_url(u, "slo_url"))
            .transpose()?;
        if normalize_pem_certificate(&input.x509_certificate_pem).is_empty() {
            bail!(Error::new(
                "SAML provider x509_certificate_pem cannot be empty",
                ErrorType::BadRequest,
            ));
        }

        let active = saml_identity_provider::ActiveModel {
            provider_id: sea_orm::ActiveValue::NotSet,
            slug: Set(slug),
            display_name: Set(display_name.to_owned()),
            entity_id: Set(entity_id.to_owned()),
            sso_url: Set(sso_url),
            slo_url: Set(slo_url),
            x509_certificate_pem: Set(input.x509_certificate_pem.trim().to_owned()),
            name_id_format: Set(input
                .name_id_format
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str!(DEFAULT_NAME_ID_FORMAT))),
            attribute_email: Set(input
                .attribute_email
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str!(DEFAULT_ATTRIBUTE_EMAIL))),
            attribute_username: Set(input
                .attribute_username
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str!(DEFAULT_ATTRIBUTE_USERNAME))),
            enabled: Set(input.enabled),
            allow_auto_link_by_email: Set(input.allow_auto_link_by_email),
            created_at: Set(now()),
            updated_at: Set(None),
        };

        let inserted = active.insert(ctx.transaction()).await.or_raise(|| {
            Error::new("failed to create SAML identity provider", ErrorType::Saml)
        })?;
        Ok(SamlProviderView::from(inserted))
    }

    pub async fn list_providers(
        ctx: &ServiceContext<'_>,
        only_enabled: bool,
    ) -> Result<Vec<SamlProviderView>> {
        let mut query = SamlIdentityProvider::find()
            .order_by_asc(saml_identity_provider::Column::DisplayName);
        if only_enabled {
            query = query.filter(saml_identity_provider::Column::Enabled.eq(true));
        }
        let rows = query.all(ctx.transaction()).await.or_raise(|| {
            Error::new("failed to list SAML identity providers", ErrorType::Saml)
        })?;
        Ok(rows.into_iter().map(SamlProviderView::from).collect())
    }

    pub async fn update_provider(
        ctx: &ServiceContext<'_>,
        input: UpdateSamlProviderInput,
    ) -> Result<SamlProviderView> {
        let Some(existing) = SamlIdentityProvider::find_by_id(input.provider_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load SAML identity provider", ErrorType::Saml)
            })?
        else {
            bail!(Error::new(
                "SAML identity provider not found",
                ErrorType::SamlProviderNotFound,
            ));
        };

        let mut active: saml_identity_provider::ActiveModel = existing.into();
        if let Some(display_name) = input.display_name {
            let trimmed = display_name.trim();
            if trimmed.is_empty() {
                bail!(Error::new(
                    "SAML provider display_name cannot be empty",
                    ErrorType::BadRequest,
                ));
            }
            active.display_name = Set(trimmed.to_owned());
        }
        if let Some(sso_url) = input.sso_url {
            active.sso_url = Set(validate_https_url(&sso_url, "sso_url")?);
        }
        if let Some(slo_url) = input.slo_url {
            let validated = slo_url
                .as_deref()
                .map(|u| validate_https_url(u, "slo_url"))
                .transpose()?;
            active.slo_url = Set(validated);
        }
        if let Some(pem) = input.x509_certificate_pem {
            if normalize_pem_certificate(&pem).is_empty() {
                bail!(Error::new(
                    "SAML provider x509_certificate_pem cannot be empty",
                    ErrorType::BadRequest,
                ));
            }
            active.x509_certificate_pem = Set(pem.trim().to_owned());
        }
        if let Some(format) = input.name_id_format {
            active.name_id_format = Set(format);
        }
        if let Some(attr) = input.attribute_email {
            active.attribute_email = Set(attr);
        }
        if let Some(attr) = input.attribute_username {
            active.attribute_username = Set(attr);
        }
        if let Some(enabled) = input.enabled {
            active.enabled = Set(enabled);
        }
        if let Some(auto_link) = input.allow_auto_link_by_email {
            active.allow_auto_link_by_email = Set(auto_link);
        }
        active.updated_at = Set(Some(now()));

        let updated = active.update(ctx.transaction()).await.or_raise(|| {
            Error::new("failed to update SAML identity provider", ErrorType::Saml)
        })?;
        Ok(SamlProviderView::from(updated))
    }

    pub async fn delete_provider(
        ctx: &ServiceContext<'_>,
        provider_id: i64,
    ) -> Result<()> {
        let result = SamlIdentityProvider::delete_by_id(provider_id)
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to delete SAML identity provider", ErrorType::Saml)
            })?;
        if result.rows_affected == 0 {
            bail!(Error::new(
                "SAML identity provider not found",
                ErrorType::SamlProviderNotFound,
            ));
        }
        Ok(())
    }

    pub async fn start_authn_request(
        ctx: &ServiceContext<'_>,
        input: StartSamlAuthnInput,
    ) -> Result<SamlAuthnRequestOutput> {
        let slug = validate_provider_slug(&input.provider_slug)?;
        let acs_url = validate_https_url(&input.acs_url, "acs_url")?;
        let Some(provider) = SamlIdentityProvider::find()
            .filter(saml_identity_provider::Column::Slug.eq(&slug))
            .filter(saml_identity_provider::Column::Enabled.eq(true))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to look up SAML identity provider", ErrorType::Saml)
            })?
        else {
            bail!(Error::new(
                "enabled SAML identity provider not found",
                ErrorType::SamlProviderNotFound,
            ));
        };

        let request_id = generate_request_id();
        let current_time = now();
        let expires_at = current_time + AUTHN_REQUEST_TTL;
        let xml = build_authn_request_xml(
            &request_id,
            current_time,
            &acs_url,
            input.sp_entity_id.trim(),
            &provider.sso_url,
            &provider.name_id_format,
        )?;
        let saml_request_b64 = BASE64.encode(xml.as_bytes());

        let active = saml_authn_request::ActiveModel {
            request_id: Set(request_id.clone()),
            provider_id: Set(provider.provider_id),
            relay_state: Set(input.relay_state.clone()),
            created_at: Set(current_time),
            expires_at: Set(expires_at),
            consumed_at: Set(None),
        };
        active.insert(ctx.transaction()).await.or_raise(|| {
            Error::new("failed to persist SAML AuthnRequest", ErrorType::Saml)
        })?;

        Ok(SamlAuthnRequestOutput {
            request_id,
            provider_id: provider.provider_id,
            provider_slug: provider.slug,
            sso_url: provider.sso_url,
            saml_request_xml: xml,
            saml_request_b64,
            relay_state: input.relay_state,
            expires_at,
        })
    }

    pub async fn consume_assertion(
        ctx: &ServiceContext<'_>,
        input: ConsumeSamlAssertionInput,
    ) -> Result<SamlLoginOutput> {
        let slug = validate_provider_slug(&input.provider_slug)?;
        let acs_url = validate_https_url(&input.acs_url, "acs_url")?;
        let Some(provider) = SamlIdentityProvider::find()
            .filter(saml_identity_provider::Column::Slug.eq(&slug))
            .filter(saml_identity_provider::Column::Enabled.eq(true))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to look up SAML identity provider", ErrorType::Saml)
            })?
        else {
            bail!(Error::new(
                "enabled SAML identity provider not found",
                ErrorType::SamlProviderNotFound,
            ));
        };

        let parsed = parse_saml_response(&input.saml_response_b64)?;
        let current_time = now();

        let mut stored_relay_state = input.relay_state.clone();
        let expected_request_id =
            if let Some(in_response_to) = parsed.in_response_to.as_deref() {
                let Some(req) = SamlAuthnRequest::find_by_id(in_response_to.to_owned())
                    .one(ctx.transaction())
                    .await
                    .or_raise(|| {
                        Error::new("failed to look up SAML AuthnRequest", ErrorType::Saml)
                    })?
                else {
                    bail!(Error::new(
                        "unknown SAML AuthnRequest ID",
                        ErrorType::InvalidAuthentication,
                    ));
                };
                if req.provider_id != provider.provider_id
                    || req.consumed_at.is_some()
                    || req.expires_at <= current_time
                {
                    bail!(Error::new(
                        "SAML AuthnRequest is expired or already consumed",
                        ErrorType::InvalidAuthentication,
                    ));
                }
                if stored_relay_state.is_none() {
                    stored_relay_state = req.relay_state.clone();
                }
                Some(req.request_id)
            } else {
                None
            };

        let external_subject = validate_saml_assertion(
            &parsed,
            &provider,
            input.sp_entity_id.trim(),
            &acs_url,
            expected_request_id.as_deref(),
            current_time,
        )?;

        if let Some(req_id) = expected_request_id {
            let affected = SamlAuthnRequest::update_many()
                .col_expr(
                    saml_authn_request::Column::ConsumedAt,
                    Expr::value(Some(current_time)),
                )
                .filter(saml_authn_request::Column::RequestId.eq(req_id))
                .filter(saml_authn_request::Column::ConsumedAt.is_null())
                .exec(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new("failed to consume SAML AuthnRequest", ErrorType::Saml)
                })?;
            if affected.rows_affected != 1 {
                bail!(Error::new(
                    "SAML AuthnRequest has already been consumed",
                    ErrorType::InvalidAuthentication,
                ));
            }
        }

        let asserted_email = parsed
            .attributes
            .get(&provider.attribute_email)
            .and_then(|vals| vals.first())
            .cloned()
            .or_else(|| {
                external_subject
                    .contains('@')
                    .then(|| external_subject.clone())
            });

        let existing_link = SamlUserLink::find()
            .filter(saml_user_link::Column::ProviderId.eq(provider.provider_id))
            .filter(saml_user_link::Column::ExternalSubject.eq(&external_subject))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to look up SAML user link", ErrorType::Saml)
            })?;

        let (user_id, auto_linked) = if let Some(link) = existing_link {
            let user_id = link.user_id;
            let mut active: saml_user_link::ActiveModel = link.into();
            active.last_login_at = Set(Some(current_time));
            if asserted_email.is_some() {
                active.external_email = Set(asserted_email);
            }
            active.update(ctx.transaction()).await.or_raise(|| {
                Error::new(
                    "failed to update SAML user link login time",
                    ErrorType::Saml,
                )
            })?;
            (user_id, false)
        } else if provider.allow_auto_link_by_email
            && let Some(email) = asserted_email.as_deref()
        {
            let Some(user) = WikijumpUser::find()
                .filter(user::Column::Email.eq(email))
                .filter(user::Column::EmailVerifiedAt.is_not_null())
                .filter(user::Column::DeletedAt.is_null())
                .one(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to look up user for SAML email auto-linking",
                        ErrorType::Saml,
                    )
                })?
            else {
                bail!(Error::new(
                    "no verified Wikijump account matched SAML identity",
                    ErrorType::InvalidAuthentication,
                ));
            };

            let active = saml_user_link::ActiveModel {
                saml_user_link_id: sea_orm::ActiveValue::NotSet,
                provider_id: Set(provider.provider_id),
                user_id: Set(user.user_id),
                external_subject: Set(external_subject.clone()),
                external_email: Set(Some(email.to_owned())),
                created_at: Set(current_time),
                last_login_at: Set(Some(current_time)),
            };
            active.insert(ctx.transaction()).await.or_raise(|| {
                Error::new("failed to auto-link SAML identity to user", ErrorType::Saml)
            })?;
            (user.user_id, true)
        } else {
            bail!(Error::new(
                "SAML identity is not linked to a Wikijump user account",
                ErrorType::InvalidAuthentication,
            ));
        };

        let session_token = SessionService::create(
            ctx,
            CreateSession {
                user_id,
                ip_address: input.ip_address,
                user_agent: input.user_agent,
                restricted: false,
            },
        )
        .await
        .or_raise(|| {
            Error::new("failed to create session for SAML login", ErrorType::Login)
        })?;

        Ok(SamlLoginOutput {
            user_id,
            provider_id: provider.provider_id,
            external_subject,
            session_token,
            auto_linked,
            relay_state: stored_relay_state,
        })
    }

    pub async fn link_user(
        ctx: &ServiceContext<'_>,
        input: LinkSamlUserInput,
    ) -> Result<SamlUserLinkView> {
        let subject = input.external_subject.trim();
        if subject.is_empty() {
            bail!(Error::new(
                "SAML external_subject cannot be empty",
                ErrorType::BadRequest,
            ));
        }
        let active = saml_user_link::ActiveModel {
            saml_user_link_id: sea_orm::ActiveValue::NotSet,
            provider_id: Set(input.provider_id),
            user_id: Set(input.user_id),
            external_subject: Set(subject.to_owned()),
            external_email: Set(input.external_email),
            created_at: Set(now()),
            last_login_at: Set(None),
        };
        let inserted = active
            .insert(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to link SAML identity", ErrorType::Saml))?;
        Ok(SamlUserLinkView::from(inserted))
    }

    pub async fn list_user_links(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Vec<SamlUserLinkView>> {
        let rows = SamlUserLink::find()
            .filter(saml_user_link::Column::UserId.eq(user_id))
            .order_by_asc(saml_user_link::Column::CreatedAt)
            .all(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to list SAML user links", ErrorType::Saml))?;
        Ok(rows.into_iter().map(SamlUserLinkView::from).collect())
    }

    pub async fn unlink_user(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        provider_id: i64,
    ) -> Result<bool> {
        let result = SamlUserLink::delete_many()
            .filter(saml_user_link::Column::UserId.eq(user_id))
            .filter(saml_user_link::Column::ProviderId.eq(provider_id))
            .exec(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to unlink SAML identity", ErrorType::Saml))?;
        Ok(result.rows_affected > 0)
    }
}

#[cfg(test)]
mod tests;
