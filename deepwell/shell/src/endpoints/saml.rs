use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::saml::{
    ConsumeSamlAssertionInput, CreateSamlProviderInput, LinkSamlUserInput,
    SamlAuthnRequestOutput, SamlLoginOutput, SamlProviderView, SamlService,
    SamlUserLinkView, StartSamlAuthnInput, UpdateSamlProviderInput,
};

#[derive(Debug, Default, Deserialize)]
struct ListSamlProvidersParam {
    #[serde(default)]
    only_enabled: bool,
}

#[derive(Debug, Deserialize)]
struct ProviderIdParam {
    provider_id: i64,
}

pub async fn saml_provider_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SamlProviderView> {
    let input: CreateSamlProviderInput = parse!(params, Saml);
    MutationAuthorization::require_platform_staff(
        ctx,
        "create a SAML identity provider",
    )?;
    SamlService::create_provider(ctx, input).await
}

pub async fn saml_provider_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<SamlProviderView>> {
    let input: ListSamlProvidersParam = params.parse().unwrap_or_default();
    SamlService::list_providers(ctx, input.only_enabled).await
}

pub async fn saml_provider_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SamlProviderView> {
    let input: UpdateSamlProviderInput = parse!(params, Saml);
    MutationAuthorization::require_platform_staff(
        ctx,
        "update a SAML identity provider",
    )?;
    SamlService::update_provider(ctx, input).await
}

pub async fn saml_provider_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let ProviderIdParam { provider_id } = parse!(params, Saml);
    MutationAuthorization::require_platform_staff(
        ctx,
        "delete a SAML identity provider",
    )?;
    SamlService::delete_provider(ctx, provider_id).await
}

pub async fn saml_authn_start(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SamlAuthnRequestOutput> {
    let input: StartSamlAuthnInput = parse!(params, Saml);
    SamlService::start_authn_request(ctx, input).await
}

pub async fn saml_assertion_consume(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SamlLoginOutput> {
    let input: ConsumeSamlAssertionInput = parse!(params, Saml);
    SamlService::consume_assertion(ctx, input).await
}

pub async fn saml_user_link(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SamlUserLinkView> {
    let input: LinkSamlUserInput = parse!(params, Saml);
    MutationAuthorization::require_platform_staff(ctx, "link a SAML identity")?;
    SamlService::link_user(ctx, input).await
}

pub async fn saml_user_link_list(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<Vec<SamlUserLinkView>> {
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "list linked SAML identities")?;
    SamlService::list_user_links(ctx, user_id).await
}

pub async fn saml_user_unlink(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let ProviderIdParam { provider_id } = parse!(params, Saml);
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "unlink a SAML identity")?;
    SamlService::unlink_user(ctx, user_id, provider_id).await
}
