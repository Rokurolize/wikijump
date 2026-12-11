/*
 * endpoints/routes/auth.rs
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

use crate::endpoints::all::*;
use crate::error::prelude::*;
use crate::runtime::ServerState;
use jsonrpsee::server::RpcModule;

pub(crate) fn register(module: &mut RpcModule<ServerState>) -> Result<()> {
    // Authentication
    register_rpc!(module, "login", auth_login);
    register_rpc!(module, "logout", auth_logout);
    register_rpc!(module, "login_history", auth_login_history);
    register_rpc!(module, "session_get", auth_session_get);
    register_rpc!(module, "session_get_others", auth_session_get_others);
    register_rpc!(
        module,
        "session_invalidate_others",
        auth_session_invalidate_others
    );
    register_rpc!(module, "session_renew", auth_session_renew);
    register_rpc!(module, "mfa_verify", auth_mfa_verify);
    register_rpc!(module, "mfa_setup", auth_mfa_setup);
    register_rpc!(module, "mfa_disable", auth_mfa_disable);
    register_rpc!(module, "mfa_reset_recovery", auth_mfa_reset_recovery);
    register_rpc!(module, "mfa_compliance_get", auth_mfa_compliance);
    register_rpc!(module, "authorization_token_issue", auth_token_issue);
    register_rpc!(module, "authorization_token_list", auth_token_list);
    register_rpc!(module, "authorization_token_revoke", auth_token_revoke);
    register_rpc!(
        module,
        "authorization_token_purge_expired",
        auth_token_purge_expired
    );
    register_rpc!(module, "authorization_token_verify", auth_token_verify);

    // OAuth2
    register_rpc!(module, "oauth2_client_register", oauth2_client_register);
    register_rpc!(module, "oauth2_client_list", oauth2_client_list);
    register_rpc!(module, "oauth2_client_revoke", oauth2_client_revoke);
    register_rpc!(module, "oauth2_authorize", oauth2_authorize);
    register_rpc!(module, "oauth2_token_exchange", oauth2_token_exchange);
    register_rpc!(module, "oauth2_token_refresh", oauth2_token_refresh);
    register_rpc!(module, "oauth2_token_introspect", oauth2_token_introspect);
    register_rpc!(module, "oauth2_token_revoke", oauth2_token_revoke);
    register_rpc!(module, "oauth2_userinfo", oauth2_userinfo);

    // SAML SSO
    register_rpc!(module, "saml_provider_create", saml_provider_create);
    register_rpc!(module, "saml_provider_list", saml_provider_list);
    register_rpc!(module, "saml_provider_update", saml_provider_update);
    register_rpc!(module, "saml_provider_delete", saml_provider_delete);
    register_rpc!(module, "saml_authn_start", saml_authn_start);
    register_rpc!(module, "saml_assertion_consume", saml_assertion_consume);
    register_rpc!(module, "saml_user_link", saml_user_link);
    register_rpc!(module, "saml_user_link_list", saml_user_link_list);
    register_rpc!(module, "saml_user_unlink", saml_user_unlink);

    // Email
    register_rpc!(module, "email_validate", validate_email);
    register_rpc!(module, "email_verify_issue", email_verify_issue);
    register_rpc!(module, "email_verify_redeem", email_verify_redeem);
    register_rpc!(module, "email_verify_recover", email_verify_recover);
    register_rpc!(
        module,
        "email_one_time_code_issue",
        email_one_time_code_issue
    );
    register_rpc!(
        module,
        "email_one_time_code_redeem",
        email_one_time_code_redeem
    );
    register_rpc!(module, "password_reset_issue", password_reset_issue);
    register_rpc!(module, "password_reset_redeem", password_reset_redeem);
    register_rpc!(module, "password_reset_complete", password_reset_complete);
    register_rpc!(module, "account_delete_issue", account_delete_issue);
    register_rpc!(module, "account_delete_redeem", account_delete_redeem);
    register_rpc!(module, "account_delete_complete", account_delete_complete);

    Ok(())
}
