/*
 * api.rs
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

//! All routes for the API.
//!
//! This API is to be used internally only, and is subject to change in coordination with
//! Framerail (the API consumer). No guarantees are made as to backwards compatibility.
//!
//! This module should only contain definitions for the web server and its routes, and
//! not any of the implementations themselves. Those belong in the `endpoints` module.

use crate::config::{Config, EmailProvider, Secrets};
use crate::endpoints::all::*;
use crate::error::prelude::*;
use crate::locales::Localizations;
use crate::middleware::{
    DatadogLayer, RequestContextHeaders, RequestContextLayer, RpcAuthLayer,
};
use crate::runtime::{ServerStateInner, ServerStateParts};
use crate::services::blob::MimeAnalyzer;
use crate::services::email::EmailMailer;
use crate::services::job::JobWorker;
use crate::services::render::{
    CorpusRenderFinalizerRuntimeAction, RenderAheadPromotion, RenderAheadRuntimeAction,
    promote_render_ahead_output,
};
use crate::services::{
    PasswordService, RequestContext, ServiceContext, SessionService, SiteService,
    TextBlockService, UserService,
};
use crate::{database, info, redis as redis_db};
use jsonrpsee::server::{RpcModule, Server, ServerConfig, ServerHandle};
use jsonrpsee::types::params::Params;
use reqwest::Client as ReqwestClient;
use s3::bucket::Bucket;
use sea_orm::{IsolationLevel, TransactionTrait};
use std::borrow::Cow;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

const BUCKET_REQUEST_TIMEOUT: Duration = Duration::from_millis(500);
#[cfg(feature = "mailjet")]
const EMAIL_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

pub use crate::runtime::ServerState;

pub async fn build_server_state(config: Config, secrets: Secrets) -> Result<ServerState> {
    build_server_state_inner(config, secrets, true, None).await
}

/// Build state for a bounded runtime action that must not consume background jobs.
///
/// Runtime actions such as render replay use the production services and databases,
/// but are read-only diagnostics. Starting the normal queue workers here would make
/// their behavior depend on unrelated jobs and could mutate the corpus while a replay
/// is collecting evidence.
pub async fn build_server_state_without_workers(
    config: Config,
    secrets: Secrets,
) -> Result<ServerState> {
    build_server_state_inner(config, secrets, false, None).await
}

/// Build workerless state with a task-owned Redis job queue.
///
/// This is an integration-test boundary for transaction and worker behavior.
/// Production state always uses the fixed runtime namespace.
#[doc(hidden)]
pub async fn build_server_state_without_workers_with_job_queue_namespace(
    config: Config,
    secrets: Secrets,
    job_queue_namespace: &str,
) -> Result<ServerState> {
    build_server_state_inner(config, secrets, false, Some(job_queue_namespace)).await
}

/// Run one render-ahead invocation from runtime-action settings.
///
/// This is an integration-test boundary for the `render-ahead` runtime
/// action, which reads the same settings from its environment.
#[doc(hidden)]
pub async fn run_render_ahead(
    state: &ServerState,
    get_setting: impl FnMut(&str) -> Option<String>,
) -> Result<serde_json::Value> {
    RenderAheadRuntimeAction::from_getter(get_setting)?
        .run(state)
        .await
        .map(|output| output.body)
}

/// Promote render-ahead output as Deepwell startup does, optionally limited
/// to the given pages.
#[doc(hidden)]
pub async fn promote_render_ahead(
    state: &ServerState,
    page_ids: Option<&[i64]>,
) -> Result<RenderAheadPromotion> {
    promote_render_ahead_output(state, page_ids).await
}

/// Run one corpus render-finalizer invocation from runtime-action settings.
///
/// This is an integration-test boundary for the `render-finalize` runtime
/// action, which reads the same settings from its environment.
#[doc(hidden)]
pub async fn run_corpus_render_finalizer(
    state: &ServerState,
    get_setting: impl FnMut(&str) -> Option<String>,
) -> Result<serde_json::Value> {
    CorpusRenderFinalizerRuntimeAction::from_getter(get_setting)?
        .run(state)
        .await
        .map(|output| output.body)
}

async fn build_server_state_inner(
    config: Config,
    Secrets {
        database_url,
        redis_url,
        rpc_token_digest,
        s3_files_bucket,
        s3_tblocks_bucket,
        s3_region,
        s3_path_style,
        s3_credentials,
        mailcheck_api_key,
        email_provider,
    }: Secrets,
    start_workers: bool,
    job_queue_namespace: Option<&str>,
) -> Result<ServerState> {
    crate::tls::install_crypto_provider()?;

    let make_error =
        || Error::new("failed to build server state", ErrorType::ServerSetup);

    // Connect to databases
    info!("Connecting to PostgreSQL database");
    let database = database::connect(&database_url, &config)
        .await
        .or_raise(make_error)?;

    info!("Connecting to Redis");
    let (redis, rsmq) = match job_queue_namespace {
        Some(namespace) => redis_db::connect_with_namespace(&redis_url, namespace).await,
        None => redis_db::connect(&redis_url).await,
    }
    .or_raise(make_error)?;

    // Load localization data
    info!("Loading localization data");
    let localizations = Localizations::open(&config.localization_path)
        .await
        .or_raise(make_error)?;

    // Load magic data and start MIME thread
    let mime_analyzer = MimeAnalyzer::spawn();

    // Open S3 buckets
    info!("Opening S3 bucket");

    let (s3_files_bucket, s3_tblocks_bucket) = {
        let mut files_bucket =
            Bucket::new(&s3_files_bucket, s3_region.clone(), s3_credentials.clone())
                .or_raise(make_error)?;

        let mut tblocks_bucket = Bucket::new(
            &s3_tblocks_bucket,
            s3_region.clone(),
            s3_credentials.clone(),
        )
        .or_raise(make_error)?;

        if s3_path_style {
            files_bucket = files_bucket.with_path_style();
            tblocks_bucket = tblocks_bucket.with_path_style();
        }

        files_bucket.request_timeout = Some(BUCKET_REQUEST_TIMEOUT);
        tblocks_bucket.request_timeout = Some(BUCKET_REQUEST_TIMEOUT);
        (files_bucket, tblocks_bucket)
    };

    crate::endpoints::health::ensure_s3_health_probe_object(&s3_files_bucket).await;

    // Set up reqwest client for the MailCheck API
    let mailcheck_api_client = {
        use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
        use reqwest::redirect::Policy as RedirectPolicy;

        let mut builder = ReqwestClient::builder();

        if let Some(mut api_token) = mailcheck_api_key {
            // Authorization: Bearer {token}
            api_token.insert_str(0, "Bearer ");
            let value = HeaderValue::from_str(&api_token).or_raise(make_error)?;

            let mut headers = HeaderMap::default();
            headers.insert(AUTHORIZATION, value);
            builder = builder.default_headers(headers);
        }

        builder
            .user_agent(&*info::VERSION)
            .redirect(RedirectPolicy::none())
            .timeout(Duration::from_secs(2))
            .build()
            .or_raise(make_error)?
    };

    // Set up the mailer used to send emails
    let email_mailer = match email_provider {
        EmailProvider::Local => {
            // Don't silently discard emails in environments which need to send them
            if !config.allow_local_email {
                bail!(Error::new(
                    "local email provider is not allowed, set EMAIL_PROVIDER or email.allow-local",
                    ErrorType::ServerSetup,
                ));
            }

            warn!("Using local email provider, no emails will actually be sent!");
            EmailMailer::local()
        }
        EmailProvider::Mailjet {
            api_key,
            secret_key,
        } => {
            #[cfg(feature = "mailjet")]
            {
                info!("Using Mailjet as the email provider");
                let client = reqwest_missive::Client::builder()
                    .timeout(EMAIL_REQUEST_TIMEOUT)
                    .build()
                    .or_raise(make_error)?;

                EmailMailer::mailjet(api_key, secret_key, client)
            }
            #[cfg(not(feature = "mailjet"))]
            {
                let _ = (api_key, secret_key, make_error);
                bail!(Error::new(
                    "EMAIL_PROVIDER=mailjet requires building deepwell with --features mailjet",
                    ErrorType::ServerSetup,
                ));
            }
        }
    };

    // Build server state
    let render_permits = Arc::new(tokio::sync::Semaphore::new(config.render_concurrency));
    let state = Arc::new(ServerStateInner::new(ServerStateParts {
        config,
        rpc_token_digest,
        database,
        redis,
        rsmq,
        localizations,
        mime_analyzer,
        s3_files_bucket,
        s3_tblocks_bucket,
        mailcheck_api_client,
        render_permits,
        email_mailer,
    }));

    // Start workers listening to the job queue (requires ServerState)
    if start_workers {
        TextBlockService::prepare_wikidot_sha1_storage(&state)
            .await
            .or_raise(make_error)?;
        JobWorker::spawn_all(&state);
    }

    // Return server state
    Ok(state)
}

pub async fn build_server(app_state: ServerState) -> Result<ServerHandle> {
    let socket_address = app_state.config.address;
    let (_, handle) = build_server_at(app_state, socket_address).await?;
    Ok(handle)
}

/// Start the production RPC stack at an explicit address and return the bound address.
///
/// Passing port zero lets integration tests exercise registration, middleware, transaction handling, and RPC error conversion without reserving a fixed host port.
pub async fn build_server_at(
    app_state: ServerState,
    socket_address: SocketAddr,
) -> Result<(SocketAddr, ServerHandle)> {
    let make_error = || Error::new("failed to build server", ErrorType::ServerSetup);
    let rpc_token_digest = app_state.rpc_token_digest();
    let datadog_config = app_state.config.datadog.clone();
    let server = Server::builder()
        .set_config(ServerConfig::builder().http_only().build())
        .set_http_middleware(
            tower::ServiceBuilder::new()
                .layer(DatadogLayer::new(datadog_config))
                .layer(RpcAuthLayer::new(rpc_token_digest))
                .layer(RequestContextLayer),
        )
        .build(socket_address)
        .await
        .or_raise(make_error)?;
    let local_address = server.local_addr().or_raise(make_error)?;

    let module = build_module(app_state).await.or_raise(make_error)?;
    let handle = server.start(module);
    Ok((local_address, handle))
}

fn params_contain_nul(params: &Params) -> bool {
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

fn rpc_transaction_isolation(method_name: &str) -> Option<IsolationLevel> {
    match method_name {
        "parent_get_direct_metadata" => Some(IsolationLevel::RepeatableRead),
        _ => None,
    }
}

async fn build_module(app_state: ServerState) -> Result<RpcModule<ServerState>> {
    use crate::error::exn_error_to_rpc_error;

    let mut module = RpcModule::new(app_state);

    macro_rules! register {
        (@with_isolation $name:expr, $method:ident, $isolation:expr) => {{
            // Register async method.
            //
            // Contains a wrapper around each to set up state, convert error types,
            // and produce a transaction used in ServiceContext, passed in.
            module.register_async_method($name, |params, state, extensions| async move {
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
                    if params_contain_nul(&params) {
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
                    let txn = txn_result.or_raise(|| Error::new(
                        format!("method '{}' failed to begin transaction", $name),
                        ErrorType::Request,
                    ))?;

                    let make_error = || Error::new(
                        format!("method '{}' failed", $name),
                        ErrorType::Request,
                    );

                    let mut commit_authentication_rejection = false;
                    let endpoint_result = async {
                        let ctx = ServiceContext::new(&state, &txn);

                        // Build request context from headers and store it in the context
                        let req_ctx = match headers {
                            Some(ref h) => {
                                build_request(&ctx, h, $name).await.or_raise(make_error)?
                            }
                            None => RequestContext::default(),
                        };
                        let ctx = ctx.with_request(req_ctx);

                        // Run the endpoint's implementation, and convert from
                        // the crate's error type to an RPC error.
                        let endpoint_output = $method(&ctx, params).await;
                        commit_authentication_rejection =
                            ctx.should_commit_authentication_rejection();
                        let output = endpoint_output.or_raise(make_error)?;
                        let post_commit_actions = ctx
                            .drain_post_commit_actions()
                            .or_raise(make_error)?;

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
            .or_raise(|| Error::new(
                format!("failed to register JSONRPC method '{}'", $name),
                ErrorType::ServerSetup,
            ))?;
        }};
        ($name:expr, $method:ident $(,)?) => {{
            register!(@with_isolation $name, $method, rpc_transaction_isolation($name));
        }};
    }

    // Miscellaneous
    register!("ping", ping);
    register!("status", status);
    register!("echo", echo);
    register!("error", yield_error);
    register!("config", config_dump);
    register!("normalize", normalize_method);

    // Server Information
    register!("info", server_info);

    // Audit
    register!("audit_log_list", audit_log_list);
    register!("audit_log_get", audit_log_get);
    register!("audit_monitor_create", audit_monitor_create);
    register!("audit_monitor_list", audit_monitor_list);
    register!("audit_monitor_update", audit_monitor_update);
    register!("audit_monitor_delete", audit_monitor_delete);
    register!("audit_monitor_run", audit_monitor_run);

    // Platform Settings & Registration Passcodes
    register!("platform_settings_get", platform_settings_get);
    register!("platform_setting_update", platform_setting_update);
    register!(
        "registration_spike_config_get",
        registration_spike_config_get
    );
    register!(
        "registration_spike_config_set",
        registration_spike_config_set
    );
    register!("registration_passcode_issue", registration_passcode_issue);
    register!("registration_passcode_revoke", registration_passcode_revoke);
    register!("registration_challenge_issue", registration_challenge_issue);
    register!(
        "registration_challenge_verify",
        registration_challenge_verify
    );

    // Localization
    register!("locale", locale_info);
    register!("translate", translate_strings);

    // Web routing
    register!("domains", platform_domains);
    register!("caddyfile", generate_caddyfile);
    register!("caddyfile_version", caddyfile_version);
    register!("domain_tls_check", domain_tls_check);
    register!("custom_domains_list", custom_domains_list);

    // Wikijump API v1 metadata and teapot
    register!("api_info", api_info);
    register!("teapot", teapot);

    // Base theme pages
    register!("theme_page_get", theme_page_get);
    register!("theme_page_list", theme_page_list);
    register!("theme_page_upsert", theme_page_upsert);
    register!("theme_page_delete", theme_page_delete);
    register!("page_set_base_theme", page_set_base_theme);
    register!("theme_page_export_iftags", theme_page_export_iftags);

    // Web server
    register!("preload_view", preload_view);
    register!("article_view", article_view);
    register!("article_view_cache_metadata", article_view_cache_metadata);
    register!("page_view", page_view);
    register!("page_backlinks_view", page_backlinks_view);
    register!("page_children_tree_view", page_children_tree_view);
    register!("page_preview_view", page_preview_view);
    register!("page_authorship_view", page_authorship_view);
    register!("page_reading_time_get", page_reading_time_get);
    register!("page_draft_save", page_draft_save);
    register!("page_draft_get", page_draft_get);
    register!("page_draft_exists", page_draft_exists);
    register!("page_draft_remove", page_draft_remove);
    register!("page_draft_list_user", page_draft_list_user);
    register!("page_draft_discard", page_draft_discard);
    register!(
        "page_draft_convert_to_pull_request",
        page_draft_convert_to_pull_request
    );
    register!("page_check_empty_policy", page_check_empty_policy);
    register!("user_page_history", user_page_history);
    register!("page_set_visibility_policy", page_set_visibility_policy);
    register!("page_revision_blame", page_revision_blame);
    register!("page_lock_set_allowed_roles", page_lock_set_allowed_roles);
    register!("page_pull_request_create", page_pull_request_create);
    register!("page_pull_request_get", page_pull_request_get);
    register!("page_pull_request_list", page_pull_request_list);
    register!("page_pull_request_merge", page_pull_request_merge);
    register!("page_pull_request_reject", page_pull_request_reject);
    register!("page_pull_request_close", page_pull_request_close);
    register!("page_series_create", page_series_create);
    register!("page_series_get", page_series_get);
    register!("page_series_list", page_series_list);
    register!("page_series_append_page", page_series_append_page);
    register!("page_series_reorder", page_series_reorder);
    register!("page_series_remove_page", page_series_remove_page);
    register!("page_series_navigation", page_series_navigation);
    register!("page_series_delete", page_series_delete);
    register!("site_tools_orphaned_pages", site_tools_orphaned_pages);
    register!("site_tools_wanted_pages", site_tools_wanted_pages);
    register!("site_tools_list_drafts", site_tools_list_drafts);
    register!("user_view", user_view);
    register!("admin_view", admin_view);

    // Basic errors
    register!(
        "basic_error_missing_site_slug",
        basic_error_missing_site_slug,
    );
    register!(
        "basic_error_missing_custom_domain",
        basic_error_missing_custom_domain,
    );
    register!(
        "basic_error_missing_page_slug",
        basic_error_missing_page_slug,
    );
    register!("basic_error_page_fetch", basic_error_page_fetch);
    register!(
        "basic_error_missing_file_name",
        basic_error_missing_file_name,
    );
    register!("basic_error_file_fetch", basic_error_file_fetch);
    register!("basic_error_text_block", basic_error_text_block);
    register!("basic_error_file_root", basic_error_file_root);
    register!("basic_error_blob_fetch", basic_error_blob_fetch);
    register!("basic_error_user_fetch", basic_error_user_fetch);
    register!("basic_error_user_avatar", basic_error_user_avatar);

    // Authentication
    register!("login", auth_login);
    register!("logout", auth_logout);
    register!("login_history", auth_login_history);
    register!("session_get", auth_session_get);
    register!("session_get_others", auth_session_get_others);
    register!("session_invalidate_others", auth_session_invalidate_others);
    register!("session_renew", auth_session_renew);
    register!("mfa_verify", auth_mfa_verify);
    register!("mfa_setup", auth_mfa_setup);
    register!("mfa_disable", auth_mfa_disable);
    register!("mfa_reset_recovery", auth_mfa_reset_recovery);
    register!("mfa_compliance_get", auth_mfa_compliance);
    register!("authorization_token_issue", auth_token_issue);
    register!("authorization_token_list", auth_token_list);
    register!("authorization_token_revoke", auth_token_revoke);
    register!(
        "authorization_token_purge_expired",
        auth_token_purge_expired
    );
    register!("authorization_token_verify", auth_token_verify);

    // Site
    register!("site_clone", site_clone);
    register!("site_cost_estimate", site_cost_estimate);
    register!("site_create", site_create);
    register!("site_get", site_get);
    register!("site_update", site_update);
    register!("site_delete", site_delete);
    register!("site_backup_export", site_backup_export);
    register!("site_backup_import", site_backup_import);
    register!("site_settings_export", site_settings_export);
    register!("site_settings_import", site_settings_import);
    register!("site_icon_set", site_icon_set);
    register!("site_icon_get", site_icon_get);
    register!("site_domain", site_get_domain);

    // Roles and permissions
    register!("list_site_roles", list_site_roles);
    register!("role_create", role_create);
    register!("role_delete", role_delete);
    register!("role_update_info", role_update_info);
    register!("role_update_permissions", role_update_permissions);
    register!("user_role_grant", grant_role_to_user);
    register!("user_role_revoke", revoke_role_from_user);
    register!("site_staff_sync_get", site_staff_sync_get);
    register!("site_staff_sync_set", site_staff_sync_set);
    register!("site_staff_sync_remove", site_staff_sync_remove);
    register!("site_staff_sync_run", site_staff_sync_run);
    register!(
        "get_decorated_role_permissions",
        get_decorated_role_permissions
    );

    // Site bans
    register!("site_ban_set", site_ban_set);
    register!("site_ban_set_batch", site_ban_set_batch);
    register!("site_ban_get", site_ban_get);
    register!("wikidot_ban_search_module", wikidot_ban_search_module);
    register!("site_ban_remove", site_ban_remove);
    register!("site_ban_remove_batch", site_ban_remove_batch);
    register!("site_ban_sync_get", site_ban_sync_get);
    register!("site_ban_sync_set", site_ban_sync_set);
    register!("site_ban_sync_remove", site_ban_sync_remove);
    register!("site_ban_sync_run", site_ban_sync_run);

    // Site messaging blocks
    register!("site_block_create", site_block_create);
    register!("site_block_remove", site_block_remove);
    register!("site_block_list", site_block_list);

    // Site custom domain
    register!("custom_domain_create", site_custom_domain_create);
    register!("custom_domain_remove", site_custom_domain_remove);
    register!("custom_domain_list", site_custom_domain_list);

    // Site membership
    register!("member_list", membership_list);
    register!("member_history", membership_history);
    register!("member_set_staff", membership_set_staff);
    register!("member_promote", membership_promote);
    register!("member_set", membership_set);
    register!("member_get", membership_get);
    register!("member_remove", membership_remove);
    register!("membership_join", membership_join);
    register!("membership_password_submit", membership_password_submit);
    register!(
        "membership_application_submit",
        membership_application_submit
    );
    register!(
        "membership_application_review",
        membership_application_review
    );
    register!("membership_application_list", membership_application_list);
    register!(
        "membership_application_withdraw",
        membership_application_withdraw
    );
    register!(
        "membership_application_get_mine",
        membership_application_get_mine
    );
    register!("membership_age_bans_list", membership_age_bans_list);
    register!(
        "membership_age_bans_reevaluate",
        membership_age_bans_reevaluate
    );
    register!(
        "membership_email_invitation_accept",
        membership_email_invitation_accept
    );
    register!(
        "membership_email_invitation_create",
        membership_email_invitation_create
    );
    register!(
        "membership_email_invitation_cancel",
        membership_email_invitation_cancel
    );
    register!(
        "membership_email_invitation_list",
        membership_email_invitation_list
    );

    // Category
    register!("category_get", category_get);
    register!("category_get_all", category_get_all);
    register!("category_get_all_active", category_get_all_active);
    register!("category_update", category_update);

    // Page
    register!("page_create", page_create);
    register!("page_get", page_get);
    register!("page_redirect_status", page_redirect_status);
    register!("page_view_permission", page_view_permission);
    register!("page_lifecycle_identity", page_lifecycle_identity);
    register!("page_watchers", page_watchers);
    register!("page_watchers_roster", page_watchers_roster);
    register!("page_who_rated", page_who_rated);
    register!("page_meta_tags", page_meta_tags);
    register!("page_meta_tag_set", page_meta_tag_set);
    register!("page_meta_tag_delete", page_meta_tag_delete);
    register!("site_meta_tags", site_meta_tags);
    register!("site_meta_tag_set", site_meta_tag_set);
    register!("site_meta_tag_delete", site_meta_tag_delete);
    register!("site_tag_get", site_tag_get);
    register!("site_tag_list", site_tag_list);
    register!("site_tag_list_applicable", site_tag_list_applicable);
    register!("site_tag_create", site_tag_create);
    register!("site_tag_update", site_tag_update);
    register!("site_tag_delete", site_tag_delete);
    register!("site_tag_relations", site_tag_relations);
    register!("site_tag_relation_add", site_tag_relation_add);
    register!("site_tag_relation_remove", site_tag_relation_remove);
    register!("site_tag_check_application", site_tag_check_application);
    register!("site_tag_rule_list", site_tag_rule_list);
    register!("site_tag_rule_create", site_tag_rule_create);
    register!("site_tag_rule_update", site_tag_rule_update);
    register!("site_tag_rule_delete", site_tag_rule_delete);
    register!("site_tag_migration_preview", site_tag_migration_preview);
    register!("site_tag_migration_execute", site_tag_migration_execute);
    register!("page_get_direct", page_get_direct);
    register!("page_get_deleted", page_get_deleted);
    register!("page_milestones", page_milestones);
    register!("page_get_license", page_get_license);
    register!("page_get_score", page_get_score);
    register!("page_get_files", page_get_files);
    register!("page_tags_select", page_tags_select);
    register!("page_select", page_select);
    register!("page_query_find", page_query_find);
    register!("page_query_count", page_query_count);
    register!("wikidot_list_pages_feed", wikidot_list_pages_feed);
    register!("wikidot_list_pages_module", wikidot_list_pages_module);
    register!("wikidot_search_site", wikidot_search_site);
    register!("wikigrep_search", wikigrep_search);
    register!("collab_edit_join", collab_edit_join);
    register!("collab_edit_submit_op", collab_edit_submit_op);
    register!("collab_edit_update_cursor", collab_edit_update_cursor);
    register!("collab_edit_leave", collab_edit_leave);
    register!("collab_edit_snapshot", collab_edit_snapshot);
    register!("openapi_spec", openapi_spec);
    register!("openapi_verify_request", openapi_verify_request);
    register!("autocomplete_query", autocomplete_query);
    register!("page_component_usage", page_component_usage);
    register!("ftml_standard_css", ftml_standard_css_endpoint);
    register!("ftml_parse_warnings", ftml_parse_warnings);
    register!("ftml_render_whitespace", ftml_render_whitespace);
    register!("ftml_json_schema", ftml_json_schema_endpoint);
    register!("ftml_render_markdown", ftml_render_markdown);
    register!(
        "ftml_render_html_with_source_map",
        ftml_render_html_with_source_map
    );
    register!("ftml_reverse_render_html", ftml_reverse_render_html);
    register!("search_forum_posts", search_forum_posts);
    register!("site_tag_search", site_tag_search);
    register!(
        "wikidot_categories_page_list_module",
        wikidot_categories_page_list_module
    );
    register!("wikidot_site_changes_module", wikidot_site_changes_module);
    register!("wikidot_site_changes_feed", wikidot_site_changes_feed);
    register!("wikidot_sitemap", wikidot_sitemap);
    register!("wikidot_forum_module", wikidot_forum_module);
    register!("wikidot_forum_feed", wikidot_forum_feed);
    register!("wikidot_members_list_module", wikidot_members_list_module);
    register!(
        "wikidot_page_discussion_create",
        wikidot_page_discussion_create
    );
    register!("wikidot_page_preview", wikidot_page_preview);
    register!("mail_form_submit", mail_form_submit);
    register!("wikidot_legacy_set_tags", wikidot_legacy_set_tags);
    register!("page_edit", page_edit);
    register!("page_create_permission", page_create_permission);
    register!("page_edit_permission", page_edit_permission);
    register!("page_move_permission", page_move_permission);
    register!("page_delete_permission", page_delete_permission);
    register!("page_delete", page_delete);
    register!("page_move", page_move);
    register!("page_rollback", page_rollback);
    register!("page_undo", page_undo);
    register!("page_rerender", page_rerender);
    register!("page_restore", page_restore);
    register!("page_set_layout", page_set_layout);
    register!("page_set_license", page_set_license);
    register!("page_get_bot_access", page_get_bot_access);
    register!("page_set_bot_access", page_set_bot_access);
    register!("page_get_length_extension", page_get_length_extension);
    register!("page_set_length_extension", page_set_length_extension);
    register!("page_set_rating_disabled", page_set_rating_disabled);
    register!("page_set_restrictions", page_set_restrictions);
    register!("page_set_theme", page_set_theme);

    // Page edit lock
    register!("page_edit_lock_acquire", page_edit_lock_acquire);
    register!("page_edit_lock_force_acquire", page_edit_lock_force_acquire);
    register!("page_edit_lock_renew", page_edit_lock_renew);
    register!("page_edit_lock_release", page_edit_lock_release);

    // Page lock
    register!("page_lock_create", page_lock_create);
    register!("page_lock_remove", page_lock_remove);
    register!("page_lock_get_history", page_lock_get_history);
    register!("page_lock_whitelist_get", page_lock_whitelist_get);
    register!("page_lock_whitelist_set", page_lock_whitelist_set);
    register!("page_lock_release_get", page_lock_release_get);
    register!("page_lock_release_grant", page_lock_release_grant);
    register!("page_lock_release_revoke", page_lock_release_revoke);

    // Page hold
    register!("page_hold_create", page_hold_create);
    register!("page_hold_lift", page_hold_lift);
    register!("page_hold_get", page_hold_get);
    register!("page_hold_get_history", page_hold_get_history);

    // Multi-part pages
    register!("page_part_list", page_part_list);
    register!("page_part_get", page_part_get);
    register!("page_part_create", page_part_create);
    register!("page_part_update", page_part_update);
    register!("page_part_delete", page_part_delete);
    register!("page_part_reorder", page_part_reorder);

    // Mass page & tag operations
    register!("mass_tag_preview", mass_tag_preview);
    register!("mass_tag_apply", mass_tag_apply);
    register!("page_mass_rename_preview", page_mass_rename_preview);
    register!("page_mass_rename_apply", page_mass_rename_apply);

    // Site families
    register!("site_family_create", site_family_create);
    register!("site_family_get", site_family_get);
    register!("site_family_get_for_site", site_family_get_for_site);
    register!("site_family_update", site_family_update);
    register!("site_family_delete", site_family_delete);
    register!("site_family_add_member", site_family_add_member);
    register!(
        "site_family_update_member_role",
        site_family_update_member_role
    );
    register!("site_family_remove_member", site_family_remove_member);
    register!(
        "site_family_find_site_by_role",
        site_family_find_site_by_role
    );

    // Confusable slug detection & quarantine
    register!("slug_confusable_check", slug_confusable_check);
    register!("slug_quarantine_list", slug_quarantine_list);
    register!("slug_quarantine_approve", slug_quarantine_approve);
    register!("slug_quarantine_reject", slug_quarantine_reject);

    // Page attributions
    register!("page_attribution_get_page", page_attribution_get_page);
    register!("page_attribution_update", page_attribution_update);
    register!("page_attribution_delete", page_attribution_delete);

    // Page revisions
    register!("page_revision_create", page_revision_edit);
    register!("page_revision_edit", page_revision_edit);
    register!("page_revision_get", page_revision_get);
    register!("page_revision_get_by_id", page_revision_get_by_id);
    register!("page_revision_count", page_revision_count);
    register!("page_revision_diff", page_revision_diff);
    register!("page_revision_range", page_revision_range);
    register!("page_revision_undo", page_revision_undo);

    // Page links
    register!("page_get_links_from", page_links_from_get);
    register!("page_get_links_to", page_links_to_get);
    register!("page_get_links_to_missing", page_links_to_missing_get);
    register!("page_get_missing_files_from", page_missing_files_from_get);
    register!("page_get_missing_files_to", page_missing_files_to_get);
    register!("site_get_missing_files", site_missing_files_get);
    register!("page_get_urls_from", page_links_external_from);
    register!("page_get_urls_to", page_links_external_to);
    register!("page_get_usage_warnings", page_usage_warnings_get);
    register!("page_links_broken_get", page_links_broken_get);

    // Sandbox export
    register!("sandbox_export_preview", sandbox_export_preview);
    register!("sandbox_export_execute", sandbox_export_execute);

    // Page parents
    register!("parent_set", parent_set);
    register!("parent_get", parent_get);
    register!("parent_remove", parent_remove);
    register!("parent_relationships_get", parent_relationships_get);
    register!("parent_get_direct_metadata", parent_get_direct_metadata);
    register!("parent_get_all", parent_get_all);
    register!("parent_update", parent_update);
    register!("parent_trace", parent_trace);
    register!("parent_get_graph", parent_graph_get);
    register!("child_get_all", child_get_all);

    // Hosted text blocks
    register!("text_block_get", text_block_get);
    register!("text_block_get_index", text_block_get_index);

    // Blob data
    register!("blob_get", blob_get);
    register!("blob_upload", blob_upload);
    register!("blob_cancel", blob_cancel);

    // Blob hard deletion
    register!("blob_hard_delete_preview", blob_hard_delete_preview);
    register!("blob_hard_delete_confirm", blob_hard_delete_confirm);

    // Blob blacklist
    register!("blob_blacklist_add", blob_blacklist_add);
    register!("blob_blacklist_remove", blob_blacklist_remove);
    register!("blob_blacklist_check", blob_blacklist_check);

    // Files
    register!("file_create", file_create);
    register!("file_create_batch", file_create_batch);
    register!("file_edit", file_edit);
    register!("file_set_description", file_set_description);
    register!("file_set_license", file_set_license);
    register!("file_set_metadata", file_set_metadata);
    register!("file_get_presentation", file_get_presentation);
    register!("file_get", file_get);
    register!("file_delete", file_delete);
    register!("file_hard_delete", file_hard_delete);
    register!("file_move", file_move);
    register!("file_restore", file_restore);
    register!("file_rollback", file_rollback);

    // File revisions
    register!("file_revision_get", file_revision_get);
    register!("file_revision_edit", file_revision_edit);
    register!("file_revision_count", file_revision_count);
    register!("file_revision_range", file_revision_range);
    register!("file_revision_page_history", file_revision_page_history);

    // Text
    register!("text_create", text_create);
    register!("text_get", text_get);

    // Filters
    register!("filter_create", filter_create);
    register!("filter_update", filter_update);
    register!("filter_get", filter_get);
    register!("filter_list", filter_list);
    register!("filter_delete", filter_delete);
    register!("filter_restore", filter_restore);
    register!("filter_import_badwords", filter_import_badwords);

    // Slug rules
    register!("slug_rule_list", slug_rule_list);
    register!("slug_rule_create", slug_rule_create);
    register!("slug_rule_delete", slug_rule_delete);
    register!("content_rule_list", content_rule_list);
    register!("content_rule_create", content_rule_create);
    register!("content_rule_delete", content_rule_delete);
    register!("content_rule_check", content_rule_check);
    register!("page_recommendations_similar", page_recommendations_similar);
    register!(
        "page_recommendations_for_user",
        page_recommendations_for_user
    );

    // Site username rules
    register!("site_username_rule_list", site_username_rule_list);
    register!("site_username_rule_create", site_username_rule_create);
    register!("site_username_rule_delete", site_username_rule_delete);
    // Slot ranges (#2942)
    register!("slot_range_list", slot_range_list);
    register!("slot_range_create", slot_range_create);
    register!("slot_range_update", slot_range_update);
    register!("slot_range_delete", slot_range_delete);
    register!("slot_range_pick_random", slot_range_pick_random);
    register!("slot_range_create_page", slot_range_create_page);

    // Content gating (#2946)
    register!("content_gate_site_list", content_gate_site_list);
    register!("content_gate_site_upsert", content_gate_site_upsert);
    register!("content_gate_site_delete", content_gate_site_delete);
    register!("content_gate_page_list", content_gate_page_list);
    register!("content_gate_page_set", content_gate_page_set);
    register!("content_gate_user_pref_list", content_gate_user_pref_list);
    register!("content_gate_user_pref_set", content_gate_user_pref_set);
    register!(
        "content_gate_user_pref_remove",
        content_gate_user_pref_remove
    );

    // Page duplicate title check (#2950), lint (#2953), and category redirect policy (#2956)
    register!("page_check_duplicate_titles", page_check_duplicate_titles);
    register!("page_lint_wikitext", page_lint_wikitext);
    register!("category_set_redirect_policy", category_set_redirect_policy);

    // Translation links (#2925)
    register!("translation_link", translation_link);
    register!("translation_unlink", translation_unlink);
    register!("translation_list_for_source", translation_list_for_source);
    register!("translation_list_outdated", translation_list_outdated);
    register!("translation_mark_synced", translation_mark_synced);

    // Lifetime statistics (#2928)
    register!("user_lifetime_stats_get", user_lifetime_stats_get);

    // Backend date rendering (#2937)
    register!("render_format_date", render_format_date);

    // Tag declaration files (#2947)
    register!("tag_declarations_parse", tag_declarations_parse);
    register!("tag_declarations_validate", tag_declarations_validate);
    register!(
        "tag_declarations_expand_query",
        tag_declarations_expand_query
    );
    register!(
        "tag_declarations_generate_docs",
        tag_declarations_generate_docs
    );

    // Role preview (#2948)
    register!("role_preview_list_targets", role_preview_list_targets);

    // Site aliases
    register!("site_alias_create", site_alias_create);
    register!("site_alias_delete", site_alias_delete);
    register!("site_alias_list", site_alias_list);
    register!("site_alias_resolve", site_alias_resolve);

    // Category policies and metadata-only templates
    register!("category_policy_get", category_policy_get);
    register!("category_policy_list", category_policy_list);
    register!("category_policy_upsert", category_policy_upsert);
    register!(
        "category_policy_check_creation",
        category_policy_check_creation
    );

    // Collaborative pages
    register!("collaborative_page_configure", collaborative_page_configure);
    register!(
        "collaborative_page_get_config",
        collaborative_page_get_config
    );
    register!("collaborative_entry_add", collaborative_entry_add);
    register!("collaborative_entry_edit", collaborative_entry_edit);
    register!("collaborative_entry_remove", collaborative_entry_remove);
    register!("collaborative_entry_moderate", collaborative_entry_moderate);
    register!("collaborative_entry_list", collaborative_entry_list);

    // Moderation review
    register!("moderation_review_list", moderation_review_list);
    register!("moderation_review_get", moderation_review_get);
    register!("moderation_review_resolve", moderation_review_resolve);
    register!("vandalism_config_get", vandalism_config_get);
    register!("vandalism_config_update", vandalism_config_update);
    register!("vandalism_toggle", vandalism_toggle);
    register!("vandalism_action_list", vandalism_action_list);
    register!("vandalism_action_review", vandalism_action_review);
    register!(
        "vandalism_user_restriction_get",
        vandalism_user_restriction_get
    );
    register!("revert_monitor_config_get", revert_monitor_config_get);
    register!("revert_monitor_config_update", revert_monitor_config_update);
    register!("site_shared_ip_alerts", site_shared_ip_alerts);

    // Reports
    register!("report_create", report_create);
    register!("report_user_flag_get", report_user_flag_get);
    register!("report_user_flag_retract", report_user_flag_retract);
    register!("report_message_flag_get", report_message_flag_get);
    register!("report_message_flag_retract", report_message_flag_retract);
    register!("report_list", report_list);
    register!("report_get", report_get);
    register!("report_resolve", report_resolve);

    // Forum creation
    register!("forum_group_create", forum_group_create);
    register!("forum_category_create", forum_category_create);
    register!("forum_thread_create", forum_thread_create);
    register!("forum_thread_list", forum_thread_list);
    register!("forum_thread_necropost_check", forum_thread_necropost_check);
    register!("forum_thread_soft_delete", forum_thread_soft_delete);
    register!("forum_thread_hard_delete", forum_thread_hard_delete);
    register!("forum_thread_backlinks", forum_thread_backlinks);

    // Forum tier locks
    register!("forum_category_lock_create", forum_category_lock_create);
    register!("forum_category_lock_remove", forum_category_lock_remove);
    register!("forum_group_lock_create", forum_group_lock_create);
    register!("forum_group_lock_remove", forum_group_lock_remove);
    register!("forum_post_lock_create", forum_post_lock_create);
    register!("forum_post_lock_remove", forum_post_lock_remove);
    register!("forum_post_lock_get", forum_post_lock_get);

    // Forum tags
    register!("forum_thread_tags_get", forum_thread_tags_get);
    register!("forum_thread_tags_set", forum_thread_tags_set);
    register!("forum_thread_tag_add", forum_thread_tag_add);
    register!("forum_thread_tag_remove", forum_thread_tag_remove);
    register!("forum_threads_by_tag", forum_threads_by_tag);
    register!("forum_post_tags_get", forum_post_tags_get);
    register!("forum_post_tags_set", forum_post_tags_set);
    register!("forum_post_tag_add", forum_post_tag_add);
    register!("forum_post_tag_remove", forum_post_tag_remove);

    // Forum critique & greenlights
    register!(
        "forum_critique_workflow_upsert",
        forum_critique_workflow_upsert
    );
    register!("forum_critique_workflow_list", forum_critique_workflow_list);
    register!("forum_critique_get", forum_critique_get);
    register!(
        "forum_critique_greenlight_grant",
        forum_critique_greenlight_grant
    );
    register!(
        "forum_critique_greenlight_revoke",
        forum_critique_greenlight_revoke
    );
    register!(
        "forum_critique_advance_to_draft",
        forum_critique_advance_to_draft
    );
    register!("forum_critique_set_stage", forum_critique_set_stage);
    register!("forum_structure_get", forum_structure_get);

    // Forum posts
    register!("forum_post_create", forum_post_create);
    register!("forum_post_delete", forum_post_delete);
    register!("forum_post_set_pinned_author", forum_post_set_pinned_author);
    register!("forum_post_check_collapsible", forum_post_check_collapsible);
    register!("forum_post_set_staff_status", forum_post_set_staff_status);
    register!("forum_post_select", forum_post_select);
    register!("forum_post_get", forum_post_get);
    register!("forum_post_source_get", forum_post_source_get);
    register!("forum_post_page_summary", forum_post_page_summary);
    register!(
        "forum_reply_notification_list",
        forum_reply_notification_list
    );
    register!(
        "forum_reply_notification_mark_read",
        forum_reply_notification_mark_read
    );
    register!(
        "forum_reply_notification_mark_all_read",
        forum_reply_notification_mark_all_read
    );

    // User
    register!("user_create", user_create);
    register!("user_activate_from_wikidot", user_activate_from_wikidot);
    register!("wikidot_claim_issue", wikidot_claim_issue);
    register!(
        "wikidot_claim_challenge_start",
        wikidot_claim_challenge_start
    );
    register!(
        "wikidot_claim_challenge_verify",
        wikidot_claim_challenge_verify
    );
    register!(
        "user_self_activate_from_wikidot",
        user_self_activate_from_wikidot
    );
    register!("user_get", user_get);
    register!("user_edit", user_edit);
    register!("user_password_change", user_password_change);
    register!("user_admin_reset_password", user_admin_reset_password);
    register!("user_delete", user_delete);
    register!("user_anonymize_pages", user_anonymize_pages);
    register!("user_anonymize_account", user_anonymize_account);
    register!("user_convert_memorial", user_convert_memorial);
    register!("user_custodian_add", user_custodian_add);
    register!("user_custodian_remove", user_custodian_remove);
    register!("user_custodian_list", user_custodian_list);
    register!("user_platform_ban_set", user_platform_ban_set);
    register!(
        "user_content_warning_tags_get",
        user_content_warning_tags_get
    );
    register!("user_content_warning_tag_set", user_content_warning_tag_set);
    register!(
        "user_content_warning_tag_delete",
        user_content_warning_tag_delete
    );
    register!("user_add_name_change", user_add_name_change);
    register!("user_merge_accounts", user_merge_accounts);
    register!("user_merge_history", user_merge_history);
    register!("user_resolve_canonical", user_resolve_canonical);
    register!("user_contributions_list", user_contributions_list);

    // Read-later list
    register!("read_later_list", read_later_list);
    register!("read_later_add", read_later_add);
    register!("read_later_remove", read_later_remove);
    register!("read_later_reorder", read_later_reorder);
    register!("read_later_move", read_later_move);

    // Component deprecation notices
    register!("component_deprecation_set", component_deprecation_set);
    register!("component_deprecation_clear", component_deprecation_clear);
    register!("component_deprecation_get", component_deprecation_get);
    register!(
        "component_deprecation_list_for_page",
        component_deprecation_list_for_page
    );

    // Read history
    register!("read_history_mark", read_history_mark);
    register!("read_history_unmark", read_history_unmark);
    register!("read_history_list", read_history_list);
    register!("read_history_check", read_history_check);
    register!("read_history_clear", read_history_clear);

    // GDPR / CCPA compliance
    register!("gdpr_export_user_data", gdpr_export_user_data);
    register!("gdpr_erase_user_data", gdpr_erase_user_data);
    register!(
        "gdpr_privacy_preferences_update",
        gdpr_privacy_preferences_update
    );
    register!("gdpr_requests_list", gdpr_requests_list);
    register!("gdpr_retention_purge", gdpr_retention_purge);
    register!("user_username_history", user_username_history);
    register!("user_resolve_username", user_resolve_username);

    // OAuth2
    register!("oauth2_client_register", oauth2_client_register);
    register!("oauth2_client_list", oauth2_client_list);
    register!("oauth2_client_revoke", oauth2_client_revoke);
    register!("oauth2_authorize", oauth2_authorize);
    register!("oauth2_token_exchange", oauth2_token_exchange);
    register!("oauth2_token_refresh", oauth2_token_refresh);
    register!("oauth2_token_introspect", oauth2_token_introspect);
    register!("oauth2_token_revoke", oauth2_token_revoke);
    register!("oauth2_userinfo", oauth2_userinfo);

    // SAML SSO
    register!("saml_provider_create", saml_provider_create);
    register!("saml_provider_list", saml_provider_list);
    register!("saml_provider_update", saml_provider_update);
    register!("saml_provider_delete", saml_provider_delete);
    register!("saml_authn_start", saml_authn_start);
    register!("saml_assertion_consume", saml_assertion_consume);
    register!("saml_user_link", saml_user_link);
    register!("saml_user_link_list", saml_user_link_list);
    register!("saml_user_unlink", saml_user_unlink);

    // Active Wikidot/Wikijump user bridge
    register!("wikidot_bridge_link", wikidot_bridge_link);
    register!("wikidot_bridge_sync", wikidot_bridge_sync);
    register!("wikidot_bridge_status", wikidot_bridge_status);
    register!("wikidot_bridge_unlink", wikidot_bridge_unlink);
    register!("wikidot_bridge_list", wikidot_bridge_list);

    // User activity timeline & direct user blocking
    register!("user_activity_timeline", user_activity_timeline);
    register!("user_block_set", user_block_set);
    register!("user_block_remove", user_block_remove);
    register!("user_block_status", user_block_status);
    register!("user_block_list", user_block_list);

    // Anonymous / pseudonymous posting with staff reveal audit
    register!("pseudonym_register", pseudonym_register);
    register!("pseudonym_public_get", pseudonym_public_get);
    register!("pseudonym_resolve", pseudonym_resolve);
    register!("pseudonym_reveal_logs_list", pseudonym_reveal_logs_list);

    // CheckUser ("unmask") sockpuppet investigation tool
    register!("checkuser_grant_create", checkuser_grant_create);
    register!("checkuser_grant_revoke", checkuser_grant_revoke);
    register!("checkuser_grants_list", checkuser_grants_list);
    register!("checkuser_unmask_user", checkuser_unmask_user);
    register!("checkuser_unmask_ip", checkuser_unmask_ip);
    register!("checkuser_public_log_list", checkuser_public_log_list);

    // Mass rollback of user changes within a time window
    register!("mass_rollback_preview", mass_rollback_preview);
    register!("mass_rollback_execute", mass_rollback_execute);
    register!("mass_rollback_undo", mass_rollback_undo);

    // Invite-only site creation policy & tokens
    register!("site_creation_policy_get", site_creation_policy_get);
    register!("site_creation_policy_set", site_creation_policy_set);
    register!("site_creation_invite_issue", site_creation_invite_issue);
    register!("site_creation_invite_list", site_creation_invite_list);
    register!("site_creation_invite_revoke", site_creation_invite_revoke);

    // Denied page-edit vandalism-target metrics
    register!("page_edit_denied_metrics_get", page_edit_denied_metrics_get);
    register!(
        "page_edit_denied_attempts_list",
        page_edit_denied_attempts_list
    );

    // Privacy-preserving hashed & CIDR IP bans
    register!("ip_ban_create_hashed", ip_ban_create_hashed);
    register!("ip_ban_create_cidr", ip_ban_create_cidr);
    register!("ip_ban_revoke", ip_ban_revoke);
    register!("ip_ban_list", ip_ban_list);
    register!("ip_ban_check", ip_ban_check);

    // Contacts
    register!("contact_request_send", contact_request_send);
    register!("contact_request_accept", contact_request_accept);
    register!("contact_request_decline", contact_request_decline);
    register!("contact_request_cancel", contact_request_cancel);
    register!("contact_list", contact_list);
    register!("contact_remove", contact_remove);
    register!("user_follow_create", user_follow_create);
    register!("user_follow_remove", user_follow_remove);
    register!("user_follow_list", user_follow_list);

    // Bot user
    register!("bot_user_create", bot_user_create);
    register!("bot_user_get_owners", bot_user_get_owners); // gets all owners of a bot
    register!("bot_user_get_bots", bot_user_get_bots); // gets all bots owned by a user
    register!("bot_user_owner_set", bot_user_owner_set);
    register!("bot_user_owner_remove", bot_user_owner_remove);

    // Direct messages
    register!("message_inbox_list", message_inbox_list);
    register!("message_sent_list", message_sent_list);
    register!("message_get", message_get);
    register!("message_mark_read", message_mark_read);
    register!("message_mark_unread", message_mark_unread);
    register!("message_notification_summary", message_notification_summary);
    register!("message_media_proxy_sign", message_media_proxy_sign);
    register!("message_media_proxy_verify", message_media_proxy_verify);
    register!("message_draft_list", message_draft_list);
    register!("message_draft_get", message_draft_get);
    register!("message_draft_create", message_draft_create);
    register!("message_draft_edit", message_draft_edit);
    register!("message_draft_delete", message_draft_delete);
    register!("message_draft_send", message_draft_send);
    register!("message_warrant_create", message_warrant_create);
    register!("message_warrant_execute", message_warrant_execute);
    register!("message_warrant_revoke", message_warrant_revoke);
    register!("message_warrant_log_list", message_warrant_log_list);
    register!("message_recipient_resolve", message_recipient_resolve);
    register!("message_staff_notice_send", message_staff_notice_send);
    register!("message_staff_notice_list", message_staff_notice_list);
    register!("message_staff_notice_get", message_staff_notice_get);

    // Notifications
    register!("notification_list", notification_list);
    register!("notification_unread_count", notification_unread_count);
    register!("notification_get", notification_get);
    register!("notification_mark_read", notification_mark_read);
    register!("notification_mark_unread", notification_mark_unread);
    register!("notification_mark_all_read", notification_mark_all_read);
    register!("notification_delete", notification_delete);
    register!(
        "notification_pending_applications",
        notification_pending_applications
    );

    // Short links
    register!("short_link_encode", short_link_encode);
    register!("short_link_resolve", short_link_resolve);

    // Email
    register!("email_validate", validate_email);
    register!("email_verify_issue", email_verify_issue);
    register!("email_verify_redeem", email_verify_redeem);
    register!("email_verify_recover", email_verify_recover);
    register!("email_one_time_code_issue", email_one_time_code_issue);
    register!("email_one_time_code_redeem", email_one_time_code_redeem);
    register!("password_reset_issue", password_reset_issue);
    register!("password_reset_redeem", password_reset_redeem);
    register!("password_reset_complete", password_reset_complete);
    register!("account_delete_issue", account_delete_issue);
    register!("account_delete_redeem", account_delete_redeem);
    register!("account_delete_complete", account_delete_complete);

    // Votes
    register!("vote_set", vote_set);
    register!("vote_get", vote_get);
    register!("vote_remove", vote_remove);
    register!("vote_action", vote_action);
    register!("vote_batch_action", vote_batch_action);
    register!("vote_list", vote_list_get);
    register!("vote_list_count", vote_list_count);
    register!("vote_list_user", vote_list_user);
    register!("wikidot_legacy_rate", wikidot_legacy_rate);

    // Wikidot data import
    register!("import_wikidot_user", import_wikidot_user);
    register!(
        "promote_observed_wikidot_identity",
        promote_observed_wikidot_identity
    );
    register!("import_wikidot_site", import_wikidot_site);
    register!("import_wikidot_site_roster", import_wikidot_site_roster);
    register!("import_wikidot_page", import_wikidot_page);
    register!("import_wikidot_page_revision", import_wikidot_page_revision);
    register!("import_wikidot_file", import_wikidot_file);
    register!("import_wikidot_file_delete", import_wikidot_file_delete);
    register!(
        "import_wikidot_page_files_verify",
        import_wikidot_page_files_verify
    );
    register!("import_wikidot_discussion", import_wikidot_discussion);
    register!("import_wikidot_forum", import_wikidot_forum);
    register!(
        "import_wikidot_page_revision_timeline",
        import_wikidot_page_revision_timeline
    );
    register!("import_wikidot_watchers", import_wikidot_watchers);
    register!("import_wikidot_page_votes", import_wikidot_page_votes);
    register!(
        "import_wikidot_page_meta_tags",
        import_wikidot_page_meta_tags
    );
    register!(
        "import_wikidot_page_attributions",
        import_wikidot_page_attributions
    );
    register!(
        "import_wikidot_wikicomma_page",
        import_wikidot_wikicomma_page
    );
    register!("import_wikidot_admin_bridge", import_wikidot_admin_bridge);
    register!("wikidot_bridge_configure", wikidot_bridge_configure);
    register!(
        "wikidot_content_bridge_status",
        wikidot_content_bridge_status
    );
    register!("wikidot_bridge_ingest", wikidot_bridge_ingest);
    register!("wikidot_bridge_events", wikidot_bridge_events);
    register!("page_translation_get", page_translation_get);
    register!("page_translation_set", page_translation_set);
    register!("page_translation_remove", page_translation_remove);
    register!("wiki_operations_status", wiki_operations_status);
    register!("wikidot_username_capture", wikidot_username_capture);
    register!(
        "wikidot_username_capture_release",
        wikidot_username_capture_release
    );
    register!(
        "wikidot_username_capture_list",
        wikidot_username_capture_list
    );
    register!(
        "wikidot_username_capture_check",
        wikidot_username_capture_check
    );
    register!("mirror_scope_get", mirror_scope_get);
    register!("mirror_scope_set", mirror_scope_set);
    register!("mirror_scope_reconcile", mirror_scope_reconcile);
    register!("mirror_scope_reconcile_files", mirror_scope_reconcile_files);

    // Return
    Ok(module)
}

async fn build_request(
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
