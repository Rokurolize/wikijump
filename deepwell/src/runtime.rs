//! Shared application state used by transport, services, and background work.

use crate::config::Config;
use crate::locales::Localizations;
use crate::middleware::RpcTokenDigest;
use crate::services::blob::MimeAnalyzer;
use crate::services::email::EmailMailer;
use crate::utils::debug_pointer;
use redis::aio::MultiplexedConnection as RedisMultiplexedConnection;
use reqwest::Client as ReqwestClient;
use rsmq_async::Rsmq;
use s3::bucket::Bucket;
use sea_orm::DatabaseConnection;
use std::fmt::{self, Debug};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use tokio::sync::Semaphore;

pub type ServerState = Arc<ServerStateInner>;

pub struct ServerStateParts {
    pub config: Config,
    pub rpc_token_digest: RpcTokenDigest,
    pub database: DatabaseConnection,
    pub redis: RedisMultiplexedConnection,
    pub rsmq: Rsmq,
    pub localizations: Localizations,
    pub mime_analyzer: MimeAnalyzer,
    pub s3_files_bucket: Box<Bucket>,
    pub s3_tblocks_bucket: Box<Bucket>,
    pub mailcheck_api_client: ReqwestClient,
    pub email_mailer: EmailMailer,
    pub render_permits: Arc<Semaphore>,
}

pub struct ServerStateInner {
    pub config: Config,
    pub(crate) rpc_token_digest: RpcTokenDigest,
    pub database: DatabaseConnection,
    pub redis: RedisMultiplexedConnection,
    pub rsmq: Rsmq,
    pub localizations: Localizations,
    pub mime_analyzer: MimeAnalyzer,
    pub s3_files_bucket: Box<Bucket>,
    pub s3_tblocks_bucket: Box<Bucket>,
    pub mailcheck_api_client: ReqwestClient,
    pub email_mailer: EmailMailer,
    /// Bounds the number of blocking renders in flight.
    ///
    /// A render takes a permit before it starts and moves it into the blocking
    /// closure, so an abandoned (timed-out) render keeps its slot until the
    /// thread actually finishes. The permit count comes from
    /// `[ftml] render-concurrency`.
    pub render_permits: Arc<Semaphore>,
    pub(crate) wikidot_page_snapshot_table_exists: AtomicBool,
}

impl Debug for ServerStateParts {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("ServerStateParts")
            .field("config", &self.config)
            .field("rpc_token_digest", &self.rpc_token_digest)
            .field("database", &self.database)
            .field("redis", &self.redis)
            .field("rsmq", &debug_pointer(&self.rsmq))
            .field("localizations", &self.localizations)
            .field("mime_analyzer", &self.mime_analyzer)
            .field("s3_files_bucket", &self.s3_files_bucket)
            .field("s3_tblocks_bucket", &self.s3_tblocks_bucket)
            .field("mailcheck_api_client", &self.mailcheck_api_client)
            .field("email_mailer", &self.email_mailer)
            .field("render_permits", &self.render_permits.available_permits())
            .finish()
    }
}

impl ServerStateInner {
    pub fn new(parts: ServerStateParts) -> Self {
        let ServerStateParts {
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
            email_mailer,
            render_permits,
        } = parts;

        Self {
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
            email_mailer,
            render_permits,
            wikidot_page_snapshot_table_exists: AtomicBool::new(false),
        }
    }

    pub fn rpc_token_digest(&self) -> RpcTokenDigest {
        self.rpc_token_digest.clone()
    }
}

impl Debug for ServerStateInner {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("ServerStateInner")
            .field("config", &self.config)
            .field("rpc_token_digest", &self.rpc_token_digest)
            .field("database", &self.database)
            .field("redis", &self.redis)
            .field("rsmq", &debug_pointer(&self.rsmq))
            .field("localizations", &self.localizations)
            .field("mime_analyzer", &self.mime_analyzer)
            .field("s3_files_bucket", &self.s3_files_bucket)
            .field("s3_tblocks_bucket", &self.s3_tblocks_bucket)
            .field("mailcheck_api_client", &self.mailcheck_api_client)
            .field("email_mailer", &self.email_mailer)
            .field("render_permits", &self.render_permits.available_permits())
            .finish()
    }
}
