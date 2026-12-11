/*
 * endpoints/routes/mod.rs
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

//! Domain-scoped JSON-RPC route registration modules.
//!
//! Each submodule registers its domain's RPC methods onto the shared
//! `jsonrpsee::server::RpcModule<ServerState>` via `register_rpc!`.

use crate::error::prelude::*;
use crate::middleware::RequestContextHeaders;
use crate::services::{
    RequestContext, ServiceContext, SessionService, SiteService, UserService,
};
use jsonrpsee::types::params::Params;
use sea_orm::IsolationLevel;
use std::borrow::Cow;

macro_rules! register_rpc {
    (@with_isolation $module:expr, $name:expr, $method:ident, $isolation:expr) => {{
        // Register async method.
        //
        // Contains a wrapper around each to set up state, convert error types,
        // and produce a transaction used in ServiceContext, passed in.
        $module
            .register_async_method($name, |params, state, extensions| async move {
                use crate::error::exn_error_to_rpc_error;
                use crate::middleware::RequestContextHeaders;
                use crate::services::{PasswordService, RequestContext, ServiceContext};
                use sea_orm::TransactionTrait;
                use std::sync::Arc;

                // NOTE: We have our own Arc because we need to share it in some places
                //       before setting up, but RpcModule insists on adding its own.
                //       So we need to "unwrap it" before each method invocation.
                //       Oh well.
                let state = Arc::clone(&*state);

                // Extract raw headers inserted by the tower middleware layer.
                let headers = extensions.get::<RequestContextHeaders>().cloned();

                // Wrap each call in a transaction, normally committing only
                // after the endpoint succeeds and running queued side effects
                // only after commit. Password/MFA rejection paths may explicitly
                // commit durable attempt counters before returning an error.
                let db_state = Arc::clone(&state);
                async move {
                    if crate::endpoints::routes::params_contain_nul(&params) {
                        return Err(Error::new(
                            "request parameters must not contain NUL characters",
                            ErrorType::BadRequest,
                        )
                        .into());
                    }

                    let txn_result = match $isolation {
                        Some(isolation_level) => {
                            db_state
                                .database
                                .begin_with_config(Some(isolation_level), None)
                                .await
                        }
                        None => db_state.database.begin().await,
                    };
                    let txn = txn_result.or_raise(|| {
                        Error::new(
                            format!("method '{}' failed to begin transaction", $name),
                            ErrorType::Request,
                        )
                    })?;

                    let make_error = || {
                        Error::new(format!("method '{}' failed", $name), ErrorType::Request)
                    };

                    let mut commit_authentication_rejection = false;
                    let endpoint_result = async {
                        let ctx = ServiceContext::new(&state, &txn);

                        // Build request context from headers and store it in the context
                        let req_ctx = match headers {
                            Some(ref h) => crate::endpoints::routes::build_request(&ctx, h, $name)
                                .await
                                .or_raise(make_error)?,
                            None => RequestContext::default(),
                        };
                        let ctx = ctx.with_request(req_ctx);

                        // Run the endpoint's implementation, and convert from
                        // the crate's error type to an RPC error.
                        let endpoint_output = $method(&ctx, params).await;
                        commit_authentication_rejection =
                            ctx.should_commit_authentication_rejection();
                        let output = endpoint_output.or_raise(make_error)?;
                        let post_commit_actions =
                            ctx.drain_post_commit_actions().or_raise(make_error)?;

                        Ok((output, post_commit_actions))
                    }
                    .await;

                    let (output, post_commit_actions) = match endpoint_result {
                        Ok(result) => result,
                        Err(error) => {
                            if commit_authentication_rejection {
                                txn.commit().await.or_raise(make_error)?;
                                PasswordService::failure_sleep(&state.config).await;
                            } else {
                                txn.rollback().await.or_raise(make_error)?;
                            }
                            return Err(error);
                        }
                    };

                    txn.commit().await.or_raise(make_error)?;
                    if let Err(error) = ServiceContext::run_post_commit_actions_for_state(
                        &state,
                        post_commit_actions,
                    )
                    .await
                    {
                        error!(
                            "JSONRPC method {} committed but post-commit actions failed: {}",
                            $name, error,
                        );
                    }

                    Ok(output)
                }
                .await
                .inspect_err(|error| error!("JSONRPC method {} failed: {}", $name, error))
                .map_err(exn_error_to_rpc_error)
            })
            .or_raise(|| {
                Error::new(
                    format!("failed to register JSONRPC method '{}'", $name),
                    ErrorType::ServerSetup,
                )
            })?;
    }};
    ($module:expr, $name:expr, $method:ident $(,)?) => {{
        register_rpc!(
            @with_isolation
            $module,
            $name,
            $method,
            crate::endpoints::routes::rpc_transaction_isolation($name)
        );
    }};
}

pub(crate) mod auth;
pub(crate) mod file;
pub(crate) mod forum;
pub(crate) mod import;
pub(crate) mod messaging;
pub(crate) mod moderation;
pub(crate) mod page;
pub(crate) mod site;
pub(crate) mod system;
pub(crate) mod user;
pub(crate) mod view;
pub(crate) mod vote;

pub(crate) fn params_contain_nul(params: &Params) -> bool {
    match params.parse::<serde_json::Value>() {
        Ok(value) => json_value_contains_nul(&value),
        Err(_) => false,
    }
}

fn json_value_contains_nul(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(text) => text.contains('\0'),
        serde_json::Value::Array(items) => items.iter().any(json_value_contains_nul),
        serde_json::Value::Object(entries) => entries
            .iter()
            .any(|(key, item)| key.contains('\0') || json_value_contains_nul(item)),
        _ => false,
    }
}

pub(crate) fn rpc_transaction_isolation(method_name: &str) -> Option<IsolationLevel> {
    match method_name {
        "parent_get_direct_metadata" => Some(IsolationLevel::RepeatableRead),
        _ => None,
    }
}

pub(crate) async fn build_request(
    ctx: &ServiceContext<'_>,
    headers: &RequestContextHeaders,
    method_name: &str,
) -> Result<RequestContext> {
    let make_error =
        || Error::new("failed to resolve request context", ErrorType::Request);

    let (mut session, mut user_id) = match headers.session_token.as_deref() {
        Some("") | None => (None, None),
        Some(token) => {
            match SessionService::get_optional(ctx, token)
                .await
                .or_raise(make_error)?
            {
                Some(session) => {
                    let user_id = session.user_id;
                    (Some(session), Some(user_id))
                }
                None => (None, None),
            }
        }
    };

    if let Some(active_session) = &session {
        let session_user_id = active_session.user_id;
        let user = UserService::get_real_optional(
            ctx,
            crate::types::Reference::Id(session_user_id),
        )
        .await
        .or_raise(make_error)?;
        if !matches!(user, Some(user) if user.deleted_at.is_none()) {
            SessionService::invalidate_all(ctx, session_user_id)
                .await
                .or_raise(make_error)?;
            session = None;
            user_id = None;
        }
    }

    if may_bind_local_authoring_actor(
        ctx.config().main_domain_no_dot.as_str(),
        headers.session_token.as_deref(),
        user_id,
        headers.local_page_mutation_actor,
        method_name,
    ) {
        let local_site = SiteService::get_optional(
            ctx,
            crate::types::Reference::Slug(Cow::Borrowed(LOCAL_AUTHORING_SITE_SLUG)),
        )
        .await
        .or_raise(make_error)?;
        if let Some(site) = local_site
            && local_authoring_binding_matches(
                Some(&site.slug),
                Some(site.site_id),
                headers.site_id,
            )
        {
            user_id = Some(LOCAL_AUTHORING_USER_ID);
        }
    }

    Ok(RequestContext {
        session,
        user_id,
        site_id: headers.site_id,
        page_reference: headers.page_ref.clone(),
    })
}

/// Whether the configured platform domain is a loopback-only `.localhost`
/// name (RFC 6761), such as `wikijump.localhost` (standing) or
/// `wikijump.dev.localhost` (the local development stack).
fn is_local_authoring_domain(configured_domain: &str) -> bool {
    configured_domain.ends_with(".localhost")
        && configured_domain
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}
const LOCAL_AUTHORING_SITE_SLUG: &str = "scpaiueouiuiuiui";
const LOCAL_AUTHORING_USER_ID: i64 = -1;

fn is_local_page_mutation_method(method_name: &str) -> bool {
    matches!(
        method_name,
        // Mutations themselves.
        "page_create"
            | "page_edit"
            | "page_delete"
            | "page_move"
            | "page_set_theme"
            | "file_restore"
            | "file_rollback"
            // Read-only permission preflights for the same mutations. These
            // only report booleans for the bound actor; the mutations above
            // still enforce. (Issue #2131.)
            | "page_create_permission"
            | "page_edit_permission"
            | "page_move_permission"
            | "page_delete_permission"
    )
}

fn may_bind_local_authoring_actor(
    configured_domain: &str,
    session_token: Option<&str>,
    request_user_id: Option<i64>,
    actor_marker_present: bool,
    method_name: &str,
) -> bool {
    is_local_authoring_domain(configured_domain)
        && session_token.is_none_or(str::is_empty)
        && request_user_id.is_none()
        && actor_marker_present
        && is_local_page_mutation_method(method_name)
}

fn local_authoring_binding_matches(
    site_slug: Option<&str>,
    editable_site_id: Option<i64>,
    request_site_id: Option<i64>,
) -> bool {
    site_slug == Some(LOCAL_AUTHORING_SITE_SLUG)
        && editable_site_id.is_some()
        && editable_site_id == request_site_id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_authoring_actor_is_limited_to_the_existing_mutation_paths() {
        for method in [
            "page_create",
            "page_edit",
            "page_delete",
            "page_move",
            "page_set_theme",
            "file_restore",
            "file_rollback",
            "page_create_permission",
            "page_edit_permission",
            "page_move_permission",
            "page_delete_permission",
        ] {
            assert!(is_local_page_mutation_method(method), "{method}");
        }
        for method in [
            "page_set_layout",
            "page_set_license",
            "page_set_rating_disabled",
            "page_revision_create",
            "page_revision_edit",
            "parent_set",
            "file_set_description",
            "file_set_license",
        ] {
            assert!(!is_local_page_mutation_method(method), "{method}");
        }
    }

    #[test]
    fn local_authoring_binding_requires_the_exact_database_site_and_request_id() {
        assert!(local_authoring_binding_matches(
            Some(LOCAL_AUTHORING_SITE_SLUG),
            Some(7),
            Some(7),
        ));
        for (slug, database_id, request_id) in [
            (Some("scp-wiki"), Some(7), Some(7)),
            (Some("scp-jp"), Some(7), Some(7)),
            (Some(LOCAL_AUTHORING_SITE_SLUG), Some(7), Some(8)),
            (Some(LOCAL_AUTHORING_SITE_SLUG), None, Some(7)),
            (None, Some(7), Some(7)),
        ] {
            assert!(
                !local_authoring_binding_matches(slug, database_id, request_id),
                "unexpected local authoring binding for {slug:?}, {database_id:?}, {request_id:?}",
            );
        }
    }

    #[test]
    fn local_authoring_actor_requires_local_domain_anonymous_request_marker_and_allowed_method()
     {
        const LOCAL_AUTHORING_DOMAIN: &str = "wikijump.localhost";

        for domain in [LOCAL_AUTHORING_DOMAIN, "wikijump.dev.localhost"] {
            assert!(
                may_bind_local_authoring_actor(domain, None, None, true, "page_create"),
                "expected actor binding for {domain}",
            );
        }
        for (domain, session, user, marker, method) in [
            ("wikijump.com", None, None, true, "page_create"),
            ("wikijump.dev", None, None, true, "page_create"),
            ("localhost.wikijump.com", None, None, true, "page_create"),
            ("wikijump.localhost:18443", None, None, true, "page_create"),
            (
                LOCAL_AUTHORING_DOMAIN,
                Some("invalid-token"),
                None,
                true,
                "page_create",
            ),
            (LOCAL_AUTHORING_DOMAIN, None, Some(42), true, "page_create"),
            (LOCAL_AUTHORING_DOMAIN, None, None, false, "page_create"),
            (LOCAL_AUTHORING_DOMAIN, None, None, true, "page_set_layout"),
            (LOCAL_AUTHORING_DOMAIN, None, None, true, "page_set_license"),
            (
                LOCAL_AUTHORING_DOMAIN,
                None,
                None,
                true,
                "page_set_rating_disabled",
            ),
        ] {
            assert!(
                !may_bind_local_authoring_actor(domain, session, user, marker, method),
                "unexpected actor binding for {domain}, {method}",
            );
        }
    }

    #[test]
    fn params_contain_nul_detection() {
        for raw in [
            r#"{"user": "plain"}"#,
            r#"{"user": "literal\\u0000 text"}"#,
            r#"["token", 42, null]"#,
            r#"{"nested": {"list": [1, 2, 3]}}"#,
        ] {
            let params = Params::new(Some(raw));
            assert!(!params_contain_nul(&params), "false positive: {raw}");
        }

        for raw in [
            r#"{"user": "a\u0000b"}"#,
            r#"{"outer": [{"inner": "\u0000"}]}"#,
            r#"["\u0000"]"#,
            r#"{"\u0000": 1}"#,
        ] {
            let params = Params::new(Some(raw));
            assert!(params_contain_nul(&params), "missed NUL: {raw}");
        }

        assert!(!params_contain_nul(&Params::new(None)));
    }

    #[test]
    fn registered_rpc_methods_select_transaction_isolation() {
        assert_eq!(
            rpc_transaction_isolation("parent_get_direct_metadata"),
            Some(IsolationLevel::RepeatableRead),
        );

        for method in ["echo", "page_get", "parent_set"] {
            assert_eq!(
                rpc_transaction_isolation(method),
                None,
                "ordinary method {method} must retain the default transaction",
            );
        }
    }
}
