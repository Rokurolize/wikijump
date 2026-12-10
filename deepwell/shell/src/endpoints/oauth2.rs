use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::oauth2::{
    AuthorizeOAuth2Input, AuthorizeOAuth2Output, ExchangeOAuth2CodeInput,
    OAuth2ClientSummary, OAuth2Service, OAuth2TokenIntrospection, OAuth2TokenResponse,
    OAuth2UserInfo, RefreshOAuth2TokenInput, RegisterOAuth2ClientInput,
    RegisteredOAuth2Client, RevokeOAuth2TokenInput,
};

#[derive(Debug, Deserialize)]
struct ClientIdParam {
    client_id: String,
}

#[derive(Debug, Deserialize)]
struct AccessTokenParam {
    access_token: String,
}

pub async fn oauth2_client_register(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<RegisteredOAuth2Client> {
    let input: RegisterOAuth2ClientInput = parse!(params, OAuth2);
    let owner_user_id =
        MutationAuthorization::require_authenticated(ctx, "register an OAuth2 client")?;
    OAuth2Service::register_client(ctx, owner_user_id, input).await
}

pub async fn oauth2_client_list(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<Vec<OAuth2ClientSummary>> {
    let owner_user_id =
        MutationAuthorization::require_authenticated(ctx, "list OAuth2 clients")?;
    OAuth2Service::list_clients_for_owner(ctx, owner_user_id).await
}

pub async fn oauth2_client_revoke(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<OAuth2ClientSummary> {
    let ClientIdParam { client_id } = parse!(params, OAuth2);
    let owner_user_id =
        MutationAuthorization::require_authenticated(ctx, "revoke an OAuth2 client")?;
    OAuth2Service::revoke_client(ctx, owner_user_id, &client_id).await
}

pub async fn oauth2_authorize(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<AuthorizeOAuth2Output> {
    let input: AuthorizeOAuth2Input = parse!(params, OAuth2);
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "authorize an OAuth2 client")?;
    OAuth2Service::authorize(ctx, user_id, input).await
}

pub async fn oauth2_token_exchange(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<OAuth2TokenResponse> {
    let input: ExchangeOAuth2CodeInput = parse!(params, OAuth2);
    OAuth2Service::exchange_code(ctx, input).await
}

pub async fn oauth2_token_refresh(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<OAuth2TokenResponse> {
    let input: RefreshOAuth2TokenInput = parse!(params, OAuth2);
    OAuth2Service::refresh_token(ctx, input).await
}

pub async fn oauth2_token_introspect(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<OAuth2TokenIntrospection> {
    let AccessTokenParam { access_token } = parse!(params, OAuth2);
    OAuth2Service::introspect_token(ctx, &access_token).await
}

pub async fn oauth2_token_revoke(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: RevokeOAuth2TokenInput = parse!(params, OAuth2);
    OAuth2Service::revoke_token(ctx, input).await
}

pub async fn oauth2_userinfo(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<OAuth2UserInfo> {
    let AccessTokenParam { access_token } = parse!(params, OAuth2);
    OAuth2Service::userinfo(ctx, &access_token).await
}
