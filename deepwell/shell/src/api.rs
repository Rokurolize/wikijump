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
use crate::endpoints::routes;
use crate::error::prelude::*;
use crate::locales::Localizations;
use crate::middleware::{DatadogLayer, RequestContextLayer, RpcAuthLayer};
use crate::runtime::{ServerStateInner, ServerStateParts};
use crate::services::TextBlockService;
use crate::services::blob::MimeAnalyzer;
use crate::services::email::EmailMailer;
use crate::services::job::JobWorker;
use crate::services::render::{
    CorpusRenderFinalizerRuntimeAction, RenderAheadPromotion, RenderAheadRuntimeAction,
    promote_render_ahead_output,
};
use crate::{database, info, redis as redis_db};
use futures::future::Either;
use jsonrpsee::server::{RpcModule, Server, ServerConfig, ServerHandle};
use reqwest::Client as ReqwestClient;
use s3::bucket::Bucket;
use std::future::Future;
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

fn select_redis_startup_future<NamespacedFuture, DefaultFuture>(
    job_queue_namespace: Option<&str>,
    namespaced: NamespacedFuture,
    default: DefaultFuture,
) -> Either<NamespacedFuture, DefaultFuture> {
    match job_queue_namespace {
        Some(_) => Either::Left(namespaced),
        None => Either::Right(default),
    }
}

async fn join_startup_dependencies<
    DatabaseFuture,
    RedisFuture,
    LocalizationsFuture,
    Database,
    Redis,
    Localizations,
>(
    database: DatabaseFuture,
    redis: RedisFuture,
    localizations: LocalizationsFuture,
) -> Result<(Database, Redis, Localizations)>
where
    DatabaseFuture: Future<Output = Result<Database>>,
    RedisFuture: Future<Output = Result<Redis>>,
    LocalizationsFuture: Future<Output = Result<Localizations>>,
{
    tokio::try_join!(database, redis, localizations)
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

    info!("Connecting to PostgreSQL database");
    info!("Connecting to Redis");
    info!("Loading localization data");
    let (database, (redis, rsmq), localizations) = join_startup_dependencies(
        database::connect(&database_url, &config),
        select_redis_startup_future(
            job_queue_namespace,
            redis_db::connect_with_namespace(
                &redis_url,
                job_queue_namespace.unwrap_or_default(),
            ),
            redis_db::connect(&redis_url),
        ),
        Localizations::open(&config.localization_path),
    )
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

async fn build_module(app_state: ServerState) -> Result<RpcModule<ServerState>> {
    let mut module = RpcModule::new(app_state);

    routes::system::register(&mut module)?;
    routes::view::register(&mut module)?;
    routes::auth::register(&mut module)?;
    routes::site::register(&mut module)?;
    routes::page::register(&mut module)?;
    routes::file::register(&mut module)?;
    routes::moderation::register(&mut module)?;
    routes::forum::register(&mut module)?;
    routes::user::register(&mut module)?;
    routes::messaging::register(&mut module)?;
    routes::vote::register(&mut module)?;
    routes::import::register(&mut module)?;

    Ok(module)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::sync::Barrier;

    #[tokio::test]
    async fn startup_dependencies_are_joined_concurrently() {
        let barrier = Arc::new(Barrier::new(3));
        let database_barrier = barrier.clone();
        let redis_barrier = barrier.clone();
        let localizations_barrier = barrier.clone();

        let (database, redis, localizations) = join_startup_dependencies(
            async move {
                database_barrier.wait().await;
                Ok("database")
            },
            async move {
                redis_barrier.wait().await;
                Ok("redis")
            },
            async move {
                localizations_barrier.wait().await;
                Ok("localizations")
            },
        )
        .await
        .unwrap();

        assert_eq!(
            (database, redis, localizations),
            ("database", "redis", "localizations")
        );
    }

    #[test]
    fn startup_redis_future_selection_preserves_namespace_choice() {
        assert!(matches!(
            select_redis_startup_future(Some("test"), "namespaced", "default"),
            Either::Left("namespaced")
        ));
        assert!(matches!(
            select_redis_startup_future(None, "namespaced", "default"),
            Either::Right("default")
        ));
    }

    #[tokio::test]
    async fn build_server_state_inner_reports_startup_failure_with_and_without_namespace()
    {
        use crate::middleware::RpcTokenDigest;
        use s3::creds::Credentials;
        use s3::region::Region;

        let mut config = Config::integration_testing();
        config.localization_path = "/nonexistent-wikijump-localization-path".into();
        let secrets = Secrets {
            rpc_token_digest: RpcTokenDigest::parse(&"a".repeat(64)).unwrap(),
            database_url: "invalid-database-url".into(),
            redis_url: "invalid-redis-url".into(),
            s3_files_bucket: "unit-test-files".into(),
            s3_tblocks_bucket: "unit-test-tblocks".into(),
            s3_region: Region::UsEast1,
            s3_path_style: true,
            s3_credentials: Credentials::anonymous().unwrap(),
            mailcheck_api_key: None,
            email_provider: EmailProvider::Local,
        };

        for namespace in [None, Some("unit-test")] {
            let err = build_server_state_inner(
                config.clone(),
                secrets.clone(),
                false,
                namespace,
            )
            .await
            .expect_err("invalid startup dependencies should fail");
            assert_eq!(err.error_type, ErrorType::ServerSetup);
        }
    }
}
