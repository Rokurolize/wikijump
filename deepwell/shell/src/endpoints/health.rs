/*
 * endpoints/health.rs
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

use super::prelude::*;
use sea_orm::{ConnectionTrait, raw_sql};

pub const S3_HEALTH_PROBE_OBJECT_KEY: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PostgresStatus {
    pub ok: bool,
    pub version: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct RedisStatus {
    pub ok: bool,
    pub server_name: Option<String>,
    pub redis_version: Option<String>,
    pub valkey_version: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct S3Status {
    pub ok: bool,
    pub probe_key: &'static str,
    pub status_code: Option<u16>,
    pub error: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct InstanceStatusOutput {
    pub ok: bool,
    pub postgres: PostgresStatus,
    pub redis: RedisStatus,
    pub s3: S3Status,
}

/// Ensures the all-zero empty probe object exists in the S3 files bucket on
/// Deepwell startup so `status` can verify S3 accessibility via `HEAD`.
pub async fn ensure_s3_health_probe_object(bucket: &s3::Bucket) {
    match bucket.head_object(S3_HEALTH_PROBE_OBJECT_KEY).await {
        Ok((_, 200)) => {
            debug!("S3 health probe object already exists");
            return;
        }
        Ok((_, code)) => {
            debug!(
                "S3 health probe HEAD returned status {code}; uploading empty probe object"
            );
        }
        Err(err) => {
            debug!(
                "S3 health probe HEAD failed ({err}); attempting to upload empty probe object"
            );
        }
    }

    match bucket.put_object(S3_HEALTH_PROBE_OBJECT_KEY, b"").await {
        Ok(resp) if (200..300).contains(&resp.status_code()) => {
            info!("Ensured all-zero S3 health probe object exists");
        }
        Ok(resp) => {
            warn!(
                "Failed to ensure S3 health probe object: status {}",
                resp.status_code()
            );
        }
        Err(err) => {
            warn!("Failed to ensure S3 health probe object on startup: {err}");
        }
    }
}

fn parse_redis_server_info(
    raw: &str,
) -> (Option<String>, Option<String>, Option<String>) {
    let mut server_name = None;
    let mut redis_version = None;
    let mut valkey_version = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match key {
            "server_name" => server_name = Some(value.to_owned()),
            "redis_version" => redis_version = Some(value.to_owned()),
            "valkey_version" => valkey_version = Some(value.to_owned()),
            _ => {}
        }
    }
    (server_name, redis_version, valkey_version)
}

async fn postgres_status(ctx: &ServiceContext<'_>) -> PostgresStatus {
    match ctx
        .transaction()
        .query_one_raw(raw_sql!(Postgres, "SELECT version()"))
        .await
    {
        Ok(Some(row)) => {
            let version = row.try_get_by_index::<String>(0).ok();
            PostgresStatus {
                ok: true,
                version,
                error: None,
            }
        }
        Ok(None) => PostgresStatus {
            ok: false,
            version: None,
            error: Some("SELECT version() returned no rows".to_owned()),
        },
        Err(err) => PostgresStatus {
            ok: false,
            version: None,
            error: Some(err.to_string()),
        },
    }
}

async fn redis_status(ctx: &ServiceContext<'_>) -> RedisStatus {
    let mut redis = ctx.redis();
    match redis::cmd("INFO")
        .arg("server")
        .query_async::<String>(&mut redis)
        .await
    {
        Ok(raw) => {
            let (server_name, redis_version, valkey_version) =
                parse_redis_server_info(&raw);
            RedisStatus {
                ok: true,
                server_name,
                redis_version,
                valkey_version,
                error: None,
            }
        }
        Err(err) => RedisStatus {
            ok: false,
            error: Some(err.to_string()),
            ..RedisStatus::default()
        },
    }
}

async fn s3_status(ctx: &ServiceContext<'_>) -> S3Status {
    let bucket = ctx.s3_files_bucket();
    match bucket.head_object(S3_HEALTH_PROBE_OBJECT_KEY).await {
        Ok((_, code)) if code == 200 => S3Status {
            ok: true,
            probe_key: S3_HEALTH_PROBE_OBJECT_KEY,
            status_code: Some(code),
            error: None,
        },
        Ok((_, code)) => S3Status {
            ok: false,
            probe_key: S3_HEALTH_PROBE_OBJECT_KEY,
            status_code: Some(code),
            error: Some(format!("unexpected HEAD status {code}")),
        },
        Err(err) => S3Status {
            ok: false,
            probe_key: S3_HEALTH_PROBE_OBJECT_KEY,
            status_code: None,
            error: Some(err.to_string()),
        },
    }
}

async fn postgres_check(ctx: &ServiceContext<'_>) -> Result<()> {
    ctx.transaction()
        .query_one_raw(raw_sql!(Postgres, "SELECT 1"))
        .await
        .or_raise(|| Error::new("failed to ping PostgreSQL", ErrorType::DatabaseQuery))?;

    debug!("Successfully pinged Postgres");
    Ok(())
}

async fn redis_check(ctx: &ServiceContext<'_>) -> Result<()> {
    let mut redis = ctx.redis();

    redis
        .send_packed_command(redis::Cmd::new().arg("PING"))
        .await
        .or_raise(|| Error::new("failed to ping Redis", ErrorType::RedisQuery))?;

    debug!("Successfully pinged Redis");
    Ok(())
}

pub async fn ping(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<&'static str> {
    info!("Ping request");

    try_join!(postgres_check(ctx), redis_check(ctx))
        .or_raise(|| Error::new("ping failed", ErrorType::HealthCheck))?;

    Ok("Pong!")
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ApiInfoResponse {
    pub version: &'static str,
    pub protocol: &'static str,
    pub capabilities: &'static [&'static str],
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct TeapotResponse {
    pub status: u16,
    pub message: &'static str,
}

pub async fn api_info(
    _ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<ApiInfoResponse> {
    Ok(ApiInfoResponse {
        version: "1.0.0",
        protocol: "jsonrpc-2.0",
        capabilities: &[
            "pages",
            "users",
            "sites",
            "forums",
            "forum_post_source",
            "themes",
            "custom_domains_tls",
            "teapot",
        ],
    })
}

pub async fn teapot(
    _ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<TeapotResponse> {
    Ok(TeapotResponse {
        status: 418,
        message: "I'm a teapot",
    })
}

pub async fn status(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<InstanceStatusOutput> {
    info!("Status request");

    let (postgres, redis, s3) =
        join!(postgres_status(ctx), redis_status(ctx), s3_status(ctx));
    let ok = postgres.ok && redis.ok && s3.ok;

    Ok(InstanceStatusOutput {
        ok,
        postgres,
        redis,
        s3,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_redis_and_valkey_server_info() {
        let valkey_info = "# Server\r\nredis_version:7.2.4\r\nvalkey_version:8.0.1\r\nserver_name:valkey\r\nos:Linux\r\n";
        let (name, redis_ver, valkey_ver) = parse_redis_server_info(valkey_info);
        assert_eq!(name.as_deref(), Some("valkey"));
        assert_eq!(redis_ver.as_deref(), Some("7.2.4"));
        assert_eq!(valkey_ver.as_deref(), Some("8.0.1"));
        assert_eq!(S3_HEALTH_PROBE_OBJECT_KEY.len(), 64);
        assert!(S3_HEALTH_PROBE_OBJECT_KEY.chars().all(|c| c == '0'));
    }
}
