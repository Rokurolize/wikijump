/*
 * services/context/test_state.rs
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

use crate::config::Config;
use crate::locales::Localizations;
use crate::middleware::RpcTokenDigest;
use crate::runtime::{ServerState, ServerStateInner, ServerStateParts};
use crate::services::blob::MimeAnalyzer;
use crate::services::email::EmailMailer;
use redis::aio::MultiplexedConnection;
use redis::{AsyncConnectionConfig, RedisConnectionInfo};
use rsmq_async::Rsmq;
use s3::bucket::Bucket;
use s3::creds::Credentials;
use s3::region::Region;
use sea_orm::DatabaseConnection;
use std::sync::Arc;
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::sync::Semaphore;

async fn answer_redis_commands(mut stream: DuplexStream, reply: &[u8]) {
    let mut decoder = Default::default();
    while redis::parse_redis_value_async(&mut decoder, &mut stream)
        .await
        .is_ok()
    {
        stream.write_all(reply).await.unwrap();
    }
}

pub(crate) async fn state_with_database(database: DatabaseConnection) -> ServerState {
    state_with_redis_reply(database, b"+OK\r\n").await
}

pub(crate) async fn state_with_redis_reply(
    database: DatabaseConnection,
    reply: &'static [u8],
) -> ServerState {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let (client, server) = tokio::io::duplex(1024);
    tokio::spawn(answer_redis_commands(server, reply));
    let (redis, driver) = MultiplexedConnection::new_with_config(
        &RedisConnectionInfo::default(),
        client,
        AsyncConnectionConfig::default(),
    )
    .await
    .unwrap();
    tokio::spawn(driver);
    let bucket = Bucket::new(
        "unit-test",
        Region::UsEast1,
        Credentials::anonymous().unwrap(),
    )
    .unwrap();
    let config = Config::integration_testing();

    Arc::new(ServerStateInner::new(ServerStateParts {
        rpc_token_digest: RpcTokenDigest::parse(&"a".repeat(64)).unwrap(),
        database,
        rsmq: Rsmq::new_with_connection(redis.clone(), false, None)
            .await
            .unwrap(),
        redis,
        localizations: Localizations::open(&config.localization_path)
            .await
            .unwrap(),
        mime_analyzer: MimeAnalyzer::spawn(),
        s3_files_bucket: bucket.clone(),
        s3_tblocks_bucket: bucket,
        mailcheck_api_client: reqwest::Client::new(),
        email_mailer: EmailMailer::local(),
        render_permits: Arc::new(Semaphore::new(1)),
        config,
    }))
}
