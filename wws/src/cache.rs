/*
 * cache.rs
 *
 * Wilson's Web Server - Serves a zoo of user-generated content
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

use crate::error::{Error, Result};
use redis::aio::{ConnectionLike, ConnectionManager, ConnectionManagerConfig};
use redis::{AsyncCommands, Cmd, Pipeline, RedisFuture, RedisResult, Value};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const REDIS_TIMEOUT: Duration = Duration::from_secs(5);

pub const AVATAR_CACHE_TTL: Duration = Duration::from_secs(60);

pub const SITE_DOMAIN_CACHE_TTL: Duration = Duration::from_secs(60);

fn connection_manager(client: redis::Client) -> RedisResult<ConnectionManager> {
    let config = ConnectionManagerConfig::new()
        .set_connection_timeout(Some(REDIS_TIMEOUT))
        .set_response_timeout(Some(REDIS_TIMEOUT))
        .set_number_of_retries(0);
    ConnectionManager::new_lazy_with_config(client, config)
}

/// The current connection manager and the generation it was installed at.
/// A failed command may replace the manager only if the generation it read
/// alongside its manager is still current; otherwise another command has
/// already installed a replacement, and discarding that newer manager for
/// a second fresh one would throw away a healthy connection.
#[derive(Debug)]
struct ManagerSlot {
    manager: ConnectionManager,
    generation: u64,
}

/// How much of the request timeout remains for a retry, or `None` when the
/// first attempt already used the whole budget.
fn retry_budget(started: Instant) -> Option<Duration> {
    REDIS_TIMEOUT.checked_sub(started.elapsed())
}

/// One multiplexed connection shared by every request.
///
/// `ConnectionManager` reports a lost connection to the command that notices
/// it, and never replaces a connection whose handshake the server refused
/// (for example at `maxclients`). Each command therefore gets one more attempt
/// on a fresh connection, bounded by whatever of the request timeout the
/// first attempt did not already use.
#[derive(Clone, Debug)]
struct SharedConnection {
    client: redis::Client,
    manager: Arc<Mutex<ManagerSlot>>,
}

impl SharedConnection {
    fn new(client: redis::Client) -> RedisResult<Self> {
        let manager = connection_manager(client.clone())?;
        let slot = ManagerSlot {
            manager,
            generation: 0,
        };
        Ok(Self {
            client,
            manager: Arc::new(Mutex::new(slot)),
        })
    }

    fn manager(&self) -> (ConnectionManager, u64) {
        let slot = self.manager.lock().unwrap_or_else(PoisonError::into_inner);
        (slot.manager.clone(), slot.generation)
    }

    fn replace_manager(&self, generation: u64) -> RedisResult<()> {
        let mut slot = self.manager.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.generation != generation {
            return Ok(());
        }
        slot.manager = connection_manager(self.client.clone())?;
        slot.generation += 1;
        Ok(())
    }
}

impl ConnectionLike for SharedConnection {
    fn req_packed_command<'a>(&'a mut self, cmd: &'a Cmd) -> RedisFuture<'a, Value> {
        Box::pin(async move {
            let started = Instant::now();
            let (mut manager, generation) = self.manager();
            let error = match manager.send_packed_command(cmd).await {
                Ok(value) => return Ok(value),
                Err(error) => error,
            };
            let Some(remaining) = retry_budget(started) else {
                return Err(error);
            };
            if !error.is_io_error() {
                self.replace_manager(generation)?;
            }
            match tokio::time::timeout(
                remaining,
                self.manager().0.send_packed_command(cmd),
            )
            .await
            {
                Ok(result) => result,
                Err(_elapsed) => Err(error),
            }
        })
    }

    fn req_packed_commands<'a>(
        &'a mut self,
        pipeline: &'a Pipeline,
        offset: usize,
        count: usize,
    ) -> RedisFuture<'a, Vec<Value>> {
        Box::pin(async move {
            let started = Instant::now();
            let (mut manager, generation) = self.manager();
            let error = match manager.send_packed_commands(pipeline, offset, count).await
            {
                Ok(values) => return Ok(values),
                Err(error) => error,
            };
            let Some(remaining) = retry_budget(started) else {
                return Err(error);
            };
            if !error.is_io_error() {
                self.replace_manager(generation)?;
            }
            match tokio::time::timeout(
                remaining,
                self.manager()
                    .0
                    .send_packed_commands(pipeline, offset, count),
            )
            .await
            {
                Ok(result) => result,
                Err(_elapsed) => Err(error),
            }
        })
    }

    fn get_db(&self) -> i64 {
        self.client.get_connection_info().redis_settings().db()
    }
}

fn site_domain_key(site_id: i64) -> String {
    format!("site_domain:{site_id}")
}

fn user_avatar_key(user_id: i64) -> String {
    format!("user_avatar:{user_id}")
}

#[derive(Debug)]
pub struct Cache {
    connection: SharedConnection,
    site_domain_flights: SiteDomainFlights,
}

impl Cache {
    pub fn connect(redis_url: &str) -> Result<Self> {
        let client = redis::Client::open(redis_url)?;
        let connection = SharedConnection::new(client)?;
        Ok(Cache {
            connection,
            site_domain_flights: SiteDomainFlights::default(),
        })
    }

    pub async fn get_or_fetch_site_domain<F, Fut>(
        &self,
        site_id: i64,
        fetch: F,
    ) -> Result<String>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<String>>,
    {
        let mut conn = self.connection.clone();
        read_through_site_domain_singleflight(
            &self.site_domain_flights,
            &mut conn,
            site_id,
            fetch,
        )
        .await
    }

    pub async fn get_avatar(&self, user_id: i64) -> Result<Option<String>> {
        let mut conn = self.connection.clone();
        let key = user_avatar_key(user_id);
        Ok(conn.get(key).await?)
    }

    pub async fn set_avatar(&self, user_id: i64, avatar_s3_hash: &str) -> Result<()> {
        let mut conn = self.connection.clone();
        let key = user_avatar_key(user_id);
        conn.set_ex::<_, _, ()>(key, avatar_s3_hash, AVATAR_CACHE_TTL.as_secs())
            .await?;
        Ok(())
    }
}

async fn read_site_domain<C: AsyncCommands>(
    conn: &mut C,
    site_id: i64,
) -> Result<Option<String>> {
    let key = site_domain_key(site_id);
    Ok(conn.get(key).await?)
}

async fn write_site_domain<C: AsyncCommands>(
    conn: &mut C,
    site_id: i64,
    preferred_domain: &str,
) -> Result<()> {
    let key = site_domain_key(site_id);
    conn.set_ex::<_, _, ()>(key, preferred_domain, SITE_DOMAIN_CACHE_TTL.as_secs())
        .await?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SiteDomainFlightState {
    Fetching,
    /// Holds the leader's domain, or `None` if its lookup failed.
    Done(Option<String>),
}

#[derive(Debug, Default)]
struct SiteDomainFlights {
    inner: Arc<Mutex<HashMap<i64, watch::Sender<SiteDomainFlightState>>>>,
}

impl SiteDomainFlights {
    fn begin(&self, site_id: i64) -> SiteDomainFlight {
        let mut flights = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(sender) = flights.get(&site_id) {
            SiteDomainFlight::Waiter(sender.subscribe())
        } else {
            let (sender, _receiver) = watch::channel(SiteDomainFlightState::Fetching);
            flights.insert(site_id, sender.clone());
            SiteDomainFlight::Leader(SiteDomainFlightGuard {
                flights: Arc::clone(&self.inner),
                site_id,
                sender,
                domain: None,
            })
        }
    }
}

enum SiteDomainFlight {
    Leader(SiteDomainFlightGuard),
    Waiter(watch::Receiver<SiteDomainFlightState>),
}

struct SiteDomainFlightGuard {
    flights: Arc<Mutex<HashMap<i64, watch::Sender<SiteDomainFlightState>>>>,
    site_id: i64,
    sender: watch::Sender<SiteDomainFlightState>,
    domain: Option<String>,
}

impl Drop for SiteDomainFlightGuard {
    fn drop(&mut self) {
        {
            let mut flights = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
            let ours = flights
                .get(&self.site_id)
                .is_some_and(|current| current.same_channel(&self.sender));
            if ours {
                flights.remove(&self.site_id);
            }
        }
        // Waiters take the domain from here instead of the cache, so they
        // still share one fetch while the cache cannot be read.
        self.sender
            .send_replace(SiteDomainFlightState::Done(self.domain.take()));
    }
}

async fn read_through_site_domain_singleflight<C, F, Fut>(
    flights: &SiteDomainFlights,
    conn: &mut C,
    site_id: i64,
    fetch: F,
) -> Result<String>
where
    C: AsyncCommands,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<String>>,
{
    let cache_readable = match read_site_domain(conn, site_id).await {
        Ok(Some(preferred_domain)) => return Ok(preferred_domain),
        Ok(None) => true,
        Err(error) => {
            warn_unreadable_site_domain(site_id, &error);
            false
        }
    };
    let mut guard = match flights.begin(site_id) {
        SiteDomainFlight::Leader(guard) => Some(guard),
        SiteDomainFlight::Waiter(mut receiver) => {
            let shared = receiver
                .wait_for(|state| *state != SiteDomainFlightState::Fetching)
                .await
                .map(|state| state.clone());
            if let Ok(SiteDomainFlightState::Done(Some(preferred_domain))) = shared {
                return Ok(preferred_domain);
            }
            None
        }
    };
    let preferred_domain = if cache_readable {
        read_through_site_domain(conn, site_id, fetch).await?
    } else {
        fetch_and_cache_site_domain(conn, site_id, fetch).await?
    };
    if let Some(guard) = &mut guard {
        guard.domain = Some(preferred_domain.clone());
    }
    Ok(preferred_domain)
}

async fn read_through_site_domain<C, F, Fut>(
    conn: &mut C,
    site_id: i64,
    fetch: F,
) -> Result<String>
where
    C: AsyncCommands,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<String>>,
{
    match read_site_domain(conn, site_id).await {
        Ok(Some(preferred_domain)) => return Ok(preferred_domain),
        Ok(None) => {}
        Err(error) => warn_unreadable_site_domain(site_id, &error),
    }
    fetch_and_cache_site_domain(conn, site_id, fetch).await
}

fn warn_unreadable_site_domain(site_id: i64, error: &Error) {
    tracing::warn!("failed to read the cached domain for site {site_id}: {error}");
}

async fn fetch_and_cache_site_domain<C, F, Fut>(
    conn: &mut C,
    site_id: i64,
    fetch: F,
) -> Result<String>
where
    C: AsyncCommands,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<String>>,
{
    let preferred_domain = fetch().await?;
    if let Err(error) = write_site_domain(conn, site_id, &preferred_domain).await {
        tracing::warn!("failed to cache the domain for site {site_id}: {error}");
    }
    Ok(preferred_domain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use redis::{Arg, ErrorKind, RedisError};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};

    const SITE_ID: i64 = 42;

    #[derive(Clone, Debug, Default)]
    struct FakeValkey {
        state: Arc<Mutex<FakeState>>,
    }

    #[derive(Debug, Default)]
    struct FakeState {
        now: Duration,
        keys: HashMap<Vec<u8>, (Vec<u8>, Option<Duration>)>,
        commands: Vec<Vec<u8>>,
        fail_reads: bool,
        fail_writes: bool,
    }

    impl FakeValkey {
        fn fail_reads(&self) {
            self.state.lock().unwrap().fail_reads = true;
        }

        fn fail_writes(&self) {
            self.state.lock().unwrap().fail_writes = true;
        }

        fn advance(&self, by: Duration) {
            self.state.lock().unwrap().now += by;
        }

        fn commands(&self) -> Vec<String> {
            self.state
                .lock()
                .unwrap()
                .commands
                .iter()
                .map(|command| String::from_utf8_lossy(command).into_owned())
                .collect()
        }

        fn execute(&self, args: Vec<Vec<u8>>) -> RedisResult<Value> {
            let mut state = self.state.lock().unwrap();
            state.commands.push(args.join(&b' '));
            let now = state.now;
            let name = args[0].to_ascii_uppercase();
            match (name.as_slice(), args.len()) {
                (b"SETEX", 4) if state.fail_writes => Err(RedisError::from((
                    ErrorKind::Io,
                    "FakeValkey write failure",
                ))),
                (b"GET", 2) if state.fail_reads => {
                    Err(RedisError::from((ErrorKind::Io, "FakeValkey read failure")))
                }
                (b"GET", 2) => {
                    let live = state
                        .keys
                        .get(&args[1])
                        .filter(|(_, expires_at)| expires_at.is_none_or(|at| now < at));
                    Ok(live.map_or(Value::Nil, |(value, _)| {
                        Value::BulkString(value.clone())
                    }))
                }
                (b"SETEX", 4) => {
                    // redis-rs `set_ex` sends `SETEX key seconds value`.
                    let seconds: u64 =
                        std::str::from_utf8(&args[2]).unwrap().parse().unwrap();
                    let expires_at = now + Duration::from_secs(seconds);
                    state
                        .keys
                        .insert(args[1].clone(), (args[3].clone(), Some(expires_at)));
                    Ok(Value::Okay)
                }
                _ => Err(RedisError::from((
                    ErrorKind::Client,
                    "FakeValkey implements only GET and SETEX",
                ))),
            }
        }
    }

    impl ConnectionLike for FakeValkey {
        fn req_packed_command<'a>(&'a mut self, cmd: &'a Cmd) -> RedisFuture<'a, Value> {
            let args = cmd
                .args_iter()
                .map(|arg| match arg {
                    Arg::Simple(bytes) => bytes.to_vec(),
                    _ => unreachable!("the cache issues only simple arguments"),
                })
                .collect();
            Box::pin(std::future::ready(self.execute(args)))
        }

        fn req_packed_commands<'a>(
            &'a mut self,
            _pipeline: &'a Pipeline,
            _offset: usize,
            _count: usize,
        ) -> RedisFuture<'a, Vec<Value>> {
            Box::pin(std::future::ready(Err(RedisError::from((
                ErrorKind::Client,
                "FakeValkey has no pipelines",
            )))))
        }

        fn get_db(&self) -> i64 {
            0
        }
    }

    #[derive(Clone, Debug)]
    struct FakeDeepwell {
        domain: Arc<Mutex<String>>,
        lookups: Arc<Mutex<usize>>,
    }

    impl FakeDeepwell {
        fn new(domain: &str) -> Self {
            Self {
                domain: Arc::new(Mutex::new(domain.to_owned())),
                lookups: Arc::default(),
            }
        }

        fn change_domain(&self, domain: &str) {
            *self.domain.lock().unwrap() = domain.to_owned();
        }

        fn lookups(&self) -> usize {
            *self.lookups.lock().unwrap()
        }

        async fn site_domain(&self) -> Result<String> {
            *self.lookups.lock().unwrap() += 1;
            Ok(self.domain.lock().unwrap().clone())
        }
    }

    async fn lookup(valkey: &FakeValkey, deepwell: &FakeDeepwell) -> String {
        let mut conn = valkey.clone();
        read_through_site_domain(&mut conn, SITE_ID, || deepwell.site_domain())
            .await
            .unwrap()
    }

    #[test]
    fn redis_keys_include_all_identifying_parts() {
        assert_eq!(site_domain_key(42), "site_domain:42");
        assert_eq!(user_avatar_key(7), "user_avatar:7");
    }

    #[test]
    fn cached_avatars_expire() {
        assert!(AVATAR_CACHE_TTL.as_secs() > 0);
        assert!(AVATAR_CACHE_TTL <= Duration::from_secs(300));
    }

    #[tokio::test]
    async fn cache_connect_validates_redis_url() {
        assert!(Cache::connect("redis://127.0.0.1/").is_ok());
        assert!(Cache::connect("not a redis url").is_err());
    }

    #[test]
    fn cached_site_domains_expire() {
        assert!(SITE_DOMAIN_CACHE_TTL.as_secs() > 0);
        assert!(SITE_DOMAIN_CACHE_TTL <= Duration::from_secs(300));
    }

    #[tokio::test]
    async fn site_domain_entries_are_written_with_the_ttl() {
        let valkey = FakeValkey::default();
        let deepwell = FakeDeepwell::new("first.example");

        assert_eq!(lookup(&valkey, &deepwell).await, "first.example");

        assert_eq!(
            valkey.commands(),
            [
                "GET site_domain:42",
                "SETEX site_domain:42 60 first.example",
            ],
        );
    }

    #[tokio::test]
    async fn cached_site_domain_is_served_without_deepwell_within_the_ttl() {
        let valkey = FakeValkey::default();
        let deepwell = FakeDeepwell::new("first.example");
        assert_eq!(lookup(&valkey, &deepwell).await, "first.example");

        deepwell.change_domain("changed.example");
        valkey.advance(SITE_DOMAIN_CACHE_TTL - Duration::from_secs(1));

        assert_eq!(lookup(&valkey, &deepwell).await, "first.example");
        assert_eq!(deepwell.lookups(), 1);
    }

    #[tokio::test]
    async fn expired_site_domain_is_refetched_and_recached_with_a_fresh_ttl() {
        let valkey = FakeValkey::default();
        let deepwell = FakeDeepwell::new("first.example");
        assert_eq!(lookup(&valkey, &deepwell).await, "first.example");
        deepwell.change_domain("changed.example");

        valkey.advance(SITE_DOMAIN_CACHE_TTL - Duration::from_secs(1));
        assert_eq!(lookup(&valkey, &deepwell).await, "first.example");
        valkey.advance(Duration::from_secs(1));
        assert_eq!(lookup(&valkey, &deepwell).await, "changed.example");
        assert_eq!(deepwell.lookups(), 2);

        valkey.advance(SITE_DOMAIN_CACHE_TTL - Duration::from_secs(1));
        assert_eq!(lookup(&valkey, &deepwell).await, "changed.example");
        assert_eq!(deepwell.lookups(), 2);
        valkey.advance(Duration::from_secs(1));
        assert_eq!(lookup(&valkey, &deepwell).await, "changed.example");
        assert_eq!(deepwell.lookups(), 3);

        let writes: Vec<String> = valkey
            .commands()
            .into_iter()
            .filter(|command| command.starts_with("SETEX "))
            .collect();
        assert_eq!(
            writes,
            [
                "SETEX site_domain:42 60 first.example",
                "SETEX site_domain:42 60 changed.example",
                "SETEX site_domain:42 60 changed.example",
            ],
        );
    }

    #[tokio::test]
    async fn failed_site_domain_lookup_is_not_cached() {
        let valkey = FakeValkey::default();
        let mut conn = valkey.clone();
        let failed = read_through_site_domain(&mut conn, SITE_ID, || async {
            Err::<String, Error>(Error::DeepwellBusy)
        })
        .await;
        assert!(matches!(failed, Err(Error::DeepwellBusy)));
        assert_eq!(valkey.commands(), ["GET site_domain:42"]);

        let deepwell = FakeDeepwell::new("recovered.example");
        assert_eq!(lookup(&valkey, &deepwell).await, "recovered.example");
        assert_eq!(deepwell.lookups(), 1);
    }

    /// Runs eight overlapping lookups and returns how many of them fetched.
    async fn fetches_of_concurrent_lookups(valkey: &FakeValkey) -> usize {
        let flights = SiteDomainFlights::default();
        let fetches = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(tokio::sync::Barrier::new(8));
        let mut callers = Vec::new();
        for _ in 0..8 {
            let flights = &flights;
            let mut conn = valkey.clone();
            let fetches = Arc::clone(&fetches);
            let barrier = Arc::clone(&barrier);
            callers.push(async move {
                barrier.wait().await;
                read_through_site_domain_singleflight(
                    flights,
                    &mut conn,
                    SITE_ID,
                    || async {
                        fetches.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        Ok::<String, Error>("shared.example".to_owned())
                    },
                )
                .await
            });
        }
        let results = futures_util::future::join_all(callers).await;
        for result in &results {
            assert_eq!(result.as_deref().ok(), Some("shared.example"));
        }
        assert!(flights.inner.lock().unwrap().is_empty());
        fetches.load(Ordering::SeqCst)
    }

    #[tokio::test]
    async fn concurrent_site_domain_misses_share_one_fetch() {
        let valkey = FakeValkey::default();
        assert_eq!(fetches_of_concurrent_lookups(&valkey).await, 1);
    }

    #[tokio::test]
    async fn concurrent_failed_cache_reads_share_one_fetch() {
        let valkey = FakeValkey::default();
        valkey.fail_reads();
        valkey.fail_writes();
        assert_eq!(fetches_of_concurrent_lookups(&valkey).await, 1);
    }

    #[tokio::test]
    async fn a_failed_cache_read_falls_through_to_deepwell() {
        let valkey = FakeValkey::default();
        valkey.fail_reads();
        let mut conn = valkey.clone();
        let deepwell = FakeDeepwell::new("fetched.example");
        let fetched = read_through_site_domain_singleflight(
            &SiteDomainFlights::default(),
            &mut conn,
            SITE_ID,
            || deepwell.site_domain(),
        )
        .await;
        assert_eq!(fetched.as_deref().ok(), Some("fetched.example"));
        assert_eq!(
            valkey.commands(),
            [
                "GET site_domain:42",
                "SETEX site_domain:42 60 fetched.example",
            ],
        );
        assert_eq!(lookup(&valkey, &deepwell).await, "fetched.example");
        assert_eq!(deepwell.lookups(), 2);
    }

    #[tokio::test]
    async fn a_failed_cache_read_reports_the_deepwell_error() {
        let valkey = FakeValkey::default();
        valkey.fail_reads();
        let mut conn = valkey.clone();
        let failed = read_through_site_domain_singleflight(
            &SiteDomainFlights::default(),
            &mut conn,
            SITE_ID,
            || async { Err::<String, Error>(Error::DeepwellBusy) },
        )
        .await;
        assert!(matches!(failed, Err(Error::DeepwellBusy)));
        assert_eq!(valkey.commands(), ["GET site_domain:42"]);
    }

    #[tokio::test]
    async fn a_failed_leader_lets_a_waiter_fetch_for_itself() {
        let valkey = FakeValkey::default();
        let flights = SiteDomainFlights::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch = |calls: Arc<AtomicUsize>| {
            move || async move {
                if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    Err::<String, Error>(Error::DeepwellBusy)
                } else {
                    Ok::<String, Error>("waiter.example".to_owned())
                }
            }
        };
        let leader = {
            let flights = &flights;
            let mut conn = valkey.clone();
            let fetch = fetch(Arc::clone(&calls));
            async move {
                read_through_site_domain_singleflight(flights, &mut conn, SITE_ID, fetch)
                    .await
            }
        };
        let waiter = {
            let flights = &flights;
            let mut conn = valkey.clone();
            let fetch = fetch(Arc::clone(&calls));
            async move {
                // Start just after the leader so this caller queues behind it.
                tokio::time::sleep(Duration::from_millis(10)).await;
                read_through_site_domain_singleflight(flights, &mut conn, SITE_ID, fetch)
                    .await
            }
        };
        let (leader_result, waiter_result) = tokio::join!(leader, waiter);
        assert!(matches!(leader_result, Err(Error::DeepwellBusy)));
        assert_eq!(waiter_result.as_deref().ok(), Some("waiter.example"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_failed_cache_write_still_returns_the_fetched_domain() {
        let valkey = FakeValkey::default();
        valkey.fail_writes();
        let mut conn = valkey.clone();
        let deepwell = FakeDeepwell::new("uncached.example");
        let fetched =
            read_through_site_domain(&mut conn, SITE_ID, || deepwell.site_domain()).await;
        assert_eq!(fetched.as_deref().ok(), Some("uncached.example"));
        assert_eq!(
            valkey.commands(),
            [
                "GET site_domain:42",
                "SETEX site_domain:42 60 uncached.example",
            ],
        );
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Session {
        Serve,
        CloseOnGet,
        RefuseAuth,
        IgnoreGet,
    }

    #[derive(Debug)]
    struct ValkeyServer {
        cache: Cache,
        connections: Arc<AtomicUsize>,
    }

    impl ValkeyServer {
        async fn spawn(script: &'static [Session]) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let connections = Arc::new(AtomicUsize::new(0));
            let accepted = Arc::clone(&connections);
            tokio::spawn(async move {
                loop {
                    let (stream, _) = listener.accept().await.unwrap();
                    let index = accepted.fetch_add(1, Ordering::SeqCst);
                    let session = script.get(index).copied().unwrap_or(Session::Serve);
                    tokio::spawn(serve(stream, session));
                }
            });
            Self {
                cache: Cache::connect(&format!("redis://:secret@{address}/")).unwrap(),
                connections,
            }
        }

        fn connections(&self) -> usize {
            self.connections.load(Ordering::SeqCst)
        }
    }

    async fn read_command(stream: &mut BufReader<TcpStream>) -> Option<Vec<String>> {
        let mut line = String::new();
        stream.read_line(&mut line).await.ok()?;
        let count: usize = line.trim_end().strip_prefix('*')?.parse().unwrap();
        let mut args = Vec::new();
        for _ in 0..count {
            line.clear();
            stream.read_line(&mut line).await.ok()?;
            let length: usize = line.trim_end().strip_prefix('$')?.parse().unwrap();
            let mut arg = vec![0; length + 2];
            stream.read_exact(&mut arg).await.ok()?;
            arg.truncate(length);
            args.push(String::from_utf8(arg).unwrap());
        }
        Some(args)
    }

    async fn serve(stream: TcpStream, session: Session) {
        let mut stream = BufReader::new(stream);
        while let Some(args) = read_command(&mut stream).await {
            let reply = match (args[0].to_uppercase().as_str(), session) {
                ("AUTH", Session::RefuseAuth) => "-ERR max number of clients reached\r\n",
                ("GET", Session::CloseOnGet) => return,
                ("GET", Session::IgnoreGet) => continue,
                ("GET", _) => "$4\r\nabcd\r\n",
                _ => "+OK\r\n",
            };
            let _ = stream.write_all(reply.as_bytes()).await;
        }
    }

    #[tokio::test]
    async fn commands_share_one_connection() {
        let server = ValkeyServer::spawn(&[]).await;
        let (first, second) =
            tokio::join!(server.cache.get_avatar(1), server.cache.get_avatar(2));
        assert_eq!(first.unwrap().as_deref(), Some("abcd"));
        assert_eq!(second.unwrap().as_deref(), Some("abcd"));
        server.cache.set_avatar(1, "abcd").await.unwrap();
        let domain = server
            .cache
            .get_or_fetch_site_domain(SITE_ID, || async { Err(Error::DeepwellBusy) })
            .await;
        assert_eq!(domain.unwrap(), "abcd");
        assert_eq!(server.connections(), 1);
    }

    #[tokio::test]
    async fn a_dropped_connection_is_replaced_within_the_same_command() {
        let server = ValkeyServer::spawn(&[Session::CloseOnGet]).await;
        assert_eq!(
            server.cache.get_avatar(1).await.unwrap().as_deref(),
            Some("abcd"),
        );
        assert_eq!(server.connections(), 2);
    }

    #[tokio::test]
    async fn a_refused_handshake_does_not_disable_the_cache() {
        let server = ValkeyServer::spawn(&[Session::RefuseAuth]).await;
        assert_eq!(
            server.cache.get_avatar(1).await.unwrap().as_deref(),
            Some("abcd"),
        );
        assert_eq!(server.connections(), 2);
    }

    #[tokio::test]
    async fn an_unavailable_server_fails_without_backoff() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let started = Instant::now();
        let cache = Cache::connect(&format!("redis://{address}/")).unwrap();
        assert!(cache.get_avatar(1).await.is_err());
        assert!(started.elapsed() < REDIS_TIMEOUT);
    }

    #[tokio::test]
    async fn a_response_timeout_is_not_retried() {
        let server = ValkeyServer::spawn(&[Session::IgnoreGet]).await;
        let started = Instant::now();
        assert!(server.cache.get_avatar(1).await.is_err());
        assert!(started.elapsed() >= REDIS_TIMEOUT);
        assert!(started.elapsed() < REDIS_TIMEOUT * 2);
        assert_eq!(server.connections(), 1);
    }

    #[tokio::test]
    async fn a_dropped_connection_is_retried_within_the_same_pipeline() {
        let server = ValkeyServer::spawn(&[Session::CloseOnGet]).await;
        let mut connection = server.cache.connection.clone();
        let values: Vec<String> = redis::pipe()
            .get("a")
            .get("b")
            .query_async(&mut connection)
            .await
            .unwrap();
        assert_eq!(values, ["abcd", "abcd"]);
        assert_eq!(server.connections(), 2);
    }

    #[tokio::test]
    async fn a_retry_that_hangs_is_cut_off_by_the_remaining_budget() {
        let server =
            ValkeyServer::spawn(&[Session::CloseOnGet, Session::IgnoreGet]).await;
        let started = Instant::now();
        assert!(server.cache.get_avatar(1).await.is_err());
        assert!(started.elapsed() < REDIS_TIMEOUT * 2);
        assert_eq!(server.connections(), 2);
    }

    #[tokio::test]
    async fn a_pipeline_response_timeout_is_not_retried() {
        let server = ValkeyServer::spawn(&[Session::IgnoreGet]).await;
        let mut connection = server.cache.connection.clone();
        let started = Instant::now();
        let values = redis::pipe()
            .get("a")
            .get("b")
            .query_async::<Vec<String>>(&mut connection)
            .await;
        assert!(values.is_err());
        assert!(started.elapsed() >= REDIS_TIMEOUT);
        assert!(started.elapsed() < REDIS_TIMEOUT * 2);
        assert_eq!(server.connections(), 1);
    }

    #[tokio::test]
    async fn a_pipeline_retry_that_hangs_is_cut_off_by_the_remaining_budget() {
        let server =
            ValkeyServer::spawn(&[Session::CloseOnGet, Session::IgnoreGet]).await;
        let mut connection = server.cache.connection.clone();
        let started = Instant::now();
        let values = redis::pipe()
            .get("a")
            .get("b")
            .query_async::<Vec<String>>(&mut connection)
            .await;
        assert!(values.is_err());
        assert!(started.elapsed() < REDIS_TIMEOUT * 2);
        assert_eq!(server.connections(), 2);
    }

    #[tokio::test]
    async fn a_refused_handshake_is_replaced_within_the_same_pipeline() {
        let server = ValkeyServer::spawn(&[Session::RefuseAuth]).await;
        let mut connection = server.cache.connection.clone();
        let values: Vec<String> = redis::pipe()
            .get("a")
            .get("b")
            .query_async(&mut connection)
            .await
            .unwrap();
        assert_eq!(values, ["abcd", "abcd"]);
        assert_eq!(server.connections(), 2);
    }

    #[tokio::test]
    async fn a_stale_generation_cannot_replace_a_newer_manager() {
        let client = redis::Client::open("redis://127.0.0.1:6399/").unwrap();
        let connection = SharedConnection::new(client).unwrap();
        let (_, generation) = connection.manager();
        connection.replace_manager(generation).unwrap();
        let (_, installed) = connection.manager();
        assert_eq!(installed, generation + 1);
        connection.replace_manager(generation).unwrap();
        let (_, current) = connection.manager();
        assert_eq!(current, installed);
    }

    #[test]
    fn the_retry_budget_is_what_the_first_attempt_did_not_use() {
        let remaining = retry_budget(Instant::now()).unwrap();
        assert!(remaining <= REDIS_TIMEOUT);
        assert!(remaining > REDIS_TIMEOUT - Duration::from_secs(1));
        let spent = Instant::now() - (REDIS_TIMEOUT + Duration::from_secs(1));
        assert_eq!(retry_budget(spent), None);
    }

    #[tokio::test]
    async fn pipelines_use_the_shared_connection() {
        let server = ValkeyServer::spawn(&[]).await;
        let mut connection = server.cache.connection.clone();
        assert_eq!(connection.get_db(), 0);
        let values: Vec<String> = redis::pipe()
            .get("a")
            .get("b")
            .query_async(&mut connection)
            .await
            .unwrap();
        assert_eq!(values, ["abcd", "abcd"]);
        assert_eq!(server.connections(), 1);
    }

    #[test]
    fn dropping_a_replaced_flight_guard_preserves_the_successor() {
        let flights = SiteDomainFlights::default();
        let SiteDomainFlight::Leader(stale) = flights.begin(42) else {
            panic!("first join should lead");
        };
        let (successor, _rx) = watch::channel(SiteDomainFlightState::Fetching);
        flights.inner.lock().unwrap().insert(42, successor.clone());
        drop(stale);
        let guard = flights.inner.lock().unwrap();
        let current = guard.get(&42).expect("successor flight should remain");
        assert!(current.same_channel(&successor));
    }
}
