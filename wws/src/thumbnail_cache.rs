/*
 * thumbnail_cache.rs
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

use axum::body::Bytes;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::watch;

#[derive(Clone, Copy, Debug)]
pub struct ThumbnailCacheLimits {
    pub entries: usize,
    pub bytes: usize,
    pub ttl: Duration,
}

pub const THUMBNAIL_CACHE_LIMITS: ThumbnailCacheLimits = ThumbnailCacheLimits {
    entries: 1024,
    bytes: 32 * 1024 * 1024,
    ttl: Duration::from_secs(10 * 60),
};

#[derive(Debug)]
struct Entry {
    jpeg: Bytes,
    expires_at: Instant,
    last_used: u64,
}

#[derive(Debug, Default)]
struct Entries {
    by_etag: HashMap<String, Entry>,
    bytes: usize,
    clock: u64,
}

impl Entries {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn remove(&mut self, etag: &str) {
        if let Some(entry) = self.by_etag.remove(etag) {
            self.bytes -= entry.jpeg.len();
        }
    }

    fn remove_expired(&mut self, now: Instant) {
        self.by_etag.retain(|_, entry| now < entry.expires_at);
        self.bytes = self.by_etag.values().map(|entry| entry.jpeg.len()).sum();
    }

    fn remove_least_recently_used(&mut self) {
        let oldest = self
            .by_etag
            .iter()
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(etag, _)| etag.clone());
        self.remove(&oldest.unwrap_or_default());
    }
}

/// Encoded thumbnails keyed by their ETag, which names the encoder epoch,
/// file revision, source blob, and variant that determine the bytes.
#[derive(Debug)]
pub struct ThumbnailCache {
    limits: ThumbnailCacheLimits,
    entries: Mutex<Entries>,
}

/// Bounds on the thumbnail single-flight map. The cache beside it is
/// capped, but a flight entry is created per distinct ETag a request
/// misses on, so without its own bound a burst of distinct misses (or a
/// leader stuck in S3 or decode) retains one map entry and every waiter
/// task per key for as long as the leader lives. Overload is answered
/// with 503 instead of unbounded retention.
#[derive(Clone, Copy, Debug)]
pub struct ThumbnailFlightLimits {
    pub flights: usize,
    pub waiters_per_flight: usize,
    pub key_bytes: usize,
    /// How long a waiter queues behind the flight leader before giving
    /// up. The leader fetches at most 16 MiB and decodes one image; a
    /// leader alive past this bound is stuck, and its waiters must not
    /// be pinned with it.
    pub wait: Duration,
}

pub const THUMBNAIL_FLIGHT_LIMITS: ThumbnailFlightLimits = ThumbnailFlightLimits {
    flights: 64,
    waiters_per_flight: 64,
    key_bytes: 256,
    wait: Duration::from_secs(60),
};

#[derive(Debug)]
struct FlightState {
    completed: watch::Sender<bool>,
}

#[derive(Debug)]
pub struct ThumbnailInFlight {
    limits: ThumbnailFlightLimits,
    entries: Arc<Mutex<HashMap<String, Arc<FlightState>>>>,
}

#[derive(Debug)]
pub enum ThumbnailFlight {
    Leader(ThumbnailFlightGuard),
    Waiter(ThumbnailWaiter),
    Overloaded,
}

/// A waiter on an in-flight thumbnail render.
///
/// The waiter subscribes to the flight's `watch` channel inside
/// `ThumbnailInFlight::begin`, while the in-flight map lock is held, and the
/// channel retains the completion state. A leader that finishes before the
/// waiter is ever polled therefore cannot lose the wakeup, unlike a bare
/// `Notify::notify_waiters`, which stores no permit for late waiters.
#[derive(Debug)]
pub struct ThumbnailWaiter {
    receiver: watch::Receiver<bool>,
    wait: Duration,
}

impl ThumbnailWaiter {
    #[cfg(test)]
    pub fn is_completed(&self) -> bool {
        *self.receiver.borrow()
    }

    pub async fn wait(&mut self) {
        while !*self.receiver.borrow() {
            if self.receiver.changed().await.is_err() {
                break;
            }
        }
    }

    /// Waits at most the configured bound for the leader, returning
    /// whether the flight completed.
    pub async fn wait_within(&mut self) -> bool {
        tokio::time::timeout(self.wait, self.wait()).await.is_ok()
    }
}

#[derive(Debug)]
pub struct ThumbnailFlightGuard {
    key: String,
    state: Arc<FlightState>,
    flights: Arc<Mutex<HashMap<String, Arc<FlightState>>>>,
}

impl ThumbnailInFlight {
    pub fn new() -> Self {
        Self::with_limits(THUMBNAIL_FLIGHT_LIMITS)
    }

    pub fn with_limits(limits: ThumbnailFlightLimits) -> Self {
        Self {
            limits,
            entries: Arc::new(Mutex::default()),
        }
    }

    pub fn begin(&self, key: &str) -> ThumbnailFlight {
        if key.len() > self.limits.key_bytes {
            return ThumbnailFlight::Overloaded;
        }
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(state) = entries.get(key) {
            // The waiter count lives behind the same lock as the map;
            // FlightState is shared, so count through a second lock-free
            // check on the watch receiver count instead of mutating it.
            if state.completed.receiver_count() >= self.limits.waiters_per_flight {
                return ThumbnailFlight::Overloaded;
            }
            return ThumbnailFlight::Waiter(ThumbnailWaiter {
                receiver: state.completed.subscribe(),
                wait: self.limits.wait,
            });
        }
        if entries.len() >= self.limits.flights {
            return ThumbnailFlight::Overloaded;
        }
        let (completed, _) = watch::channel(false);
        let state = Arc::new(FlightState { completed });
        entries.insert(key.to_owned(), Arc::clone(&state));
        ThumbnailFlight::Leader(ThumbnailFlightGuard {
            key: key.to_owned(),
            state,
            flights: Arc::clone(&self.entries),
        })
    }
}

impl Drop for ThumbnailFlightGuard {
    fn drop(&mut self) {
        let mut entries = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
        // Remove the flight only if the map still holds this guard's own
        // flight, never a successor registered under the same key.
        let own = entries
            .get(&self.key)
            .is_some_and(|s| Arc::ptr_eq(s, &self.state));
        if own {
            entries.remove(&self.key);
        }
        drop(entries);
        let _ = self.state.completed.send(true);
    }
}

impl ThumbnailCache {
    pub fn new(limits: ThumbnailCacheLimits) -> Self {
        Self {
            limits,
            entries: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self, etag: &str, now: Instant) -> Option<Bytes> {
        let mut entries = self.lock();
        let expired = entries
            .by_etag
            .get(etag)
            .is_some_and(|entry| now >= entry.expires_at);
        if expired {
            entries.remove(etag);
            return None;
        }
        let tick = entries.tick();
        let entry = entries.by_etag.get_mut(etag)?;
        entry.last_used = tick;
        Some(entry.jpeg.clone())
    }

    pub fn insert(&self, etag: String, jpeg: Bytes, now: Instant) {
        if jpeg.len() > self.limits.bytes || self.limits.entries == 0 {
            return;
        }
        let mut entries = self.lock();
        entries.remove_expired(now);
        entries.remove(&etag);
        while entries.by_etag.len() >= self.limits.entries
            || entries.bytes + jpeg.len() > self.limits.bytes
        {
            entries.remove_least_recently_used();
        }
        entries.bytes += jpeg.len();
        let last_used = entries.tick();
        entries.by_etag.insert(
            etag,
            Entry {
                jpeg,
                expires_at: now + self.limits.ttl,
                last_used,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TTL: Duration = Duration::from_secs(10);

    fn cache(entries: usize, bytes: usize) -> ThumbnailCache {
        ThumbnailCache::new(ThumbnailCacheLimits {
            entries,
            bytes,
            ttl: TTL,
        })
    }

    fn jpeg(len: usize) -> Bytes {
        Bytes::from(vec![7; len])
    }

    fn held(cache: &ThumbnailCache) -> (usize, usize) {
        let entries = cache.lock();
        (entries.by_etag.len(), entries.bytes)
    }

    #[test]
    fn production_limits_bound_memory_and_age() {
        assert!((1..=4096).contains(&THUMBNAIL_CACHE_LIMITS.entries));
        assert!((1..=64 * 1024 * 1024).contains(&THUMBNAIL_CACHE_LIMITS.bytes));
        assert!(THUMBNAIL_CACHE_LIMITS.ttl <= Duration::from_secs(3600));
    }

    #[test]
    fn an_in_flight_key_has_one_leader_and_can_be_reclaimed() {
        let flights = ThumbnailInFlight::new();
        {
            let _leader = flights.begin("etag");
            assert!(matches!(flights.begin("etag"), ThumbnailFlight::Waiter(_)));
        }
        assert!(matches!(flights.begin("etag"), ThumbnailFlight::Leader(_)));
    }

    fn begin_waiter(flights: &ThumbnailInFlight) -> ThumbnailWaiter {
        match flights.begin("etag") {
            ThumbnailFlight::Waiter(waiter) => waiter,
            ThumbnailFlight::Leader(_) | ThumbnailFlight::Overloaded => {
                panic!("begin for an in-flight key must be a waiter")
            }
        }
    }

    #[test]
    #[should_panic(expected = "begin for an in-flight key must be a waiter")]
    fn begin_waiter_panics_for_a_leader() {
        let flights = ThumbnailInFlight::new();
        let _waiter = begin_waiter(&flights);
    }

    #[tokio::test]
    async fn a_waiter_stops_waiting_when_the_flight_channel_closes() {
        let (completed, _) = watch::channel(false);
        let state = Arc::new(FlightState { completed });
        let mut waiter = ThumbnailWaiter {
            receiver: state.completed.subscribe(),
            wait: Duration::from_secs(5),
        };
        // The sender is dropped without ever publishing completion; the
        // waiter must observe the closed channel, not hang.
        drop(state);
        waiter.wait().await;
        assert!(!waiter.is_completed());
    }

    #[tokio::test]
    async fn a_waiter_subscribed_before_the_leader_finishes_still_wakes() {
        let flights = ThumbnailInFlight::new();
        let leader = flights.begin("etag");
        assert!(matches!(leader, ThumbnailFlight::Leader(_)));
        let mut waiter = begin_waiter(&flights);
        // The leader completes before the waiter's future is ever polled.
        // A Notify-based flight loses this wakeup, because notify_waiters
        // stores no permit; the watch channel retains the completion state,
        // so the waiter observes it deterministically, with no timing race.
        drop(leader);
        assert!(waiter.is_completed());
        waiter.wait().await;
        assert!(matches!(flights.begin("etag"), ThumbnailFlight::Leader(_)));
    }

    #[tokio::test]
    async fn every_waiter_wakes_when_the_leader_drops() {
        let flights = ThumbnailInFlight::new();
        let leader = flights.begin("etag");
        let mut first = begin_waiter(&flights);
        let mut second = begin_waiter(&flights);
        drop(leader);
        first.wait().await;
        second.wait().await;
        assert!(first.is_completed());
        assert!(second.is_completed());
    }

    fn flights_with_limits(
        flights: usize,
        waiters_per_flight: usize,
        key_bytes: usize,
    ) -> ThumbnailInFlight {
        ThumbnailInFlight::with_limits(ThumbnailFlightLimits {
            flights,
            waiters_per_flight,
            key_bytes,
            wait: Duration::from_millis(10),
        })
    }

    #[test]
    fn distinct_flights_are_capped_and_reclaimed() {
        let flights = flights_with_limits(2, 4, 256);
        let first = flights.begin("a");
        let _second = flights.begin("b");
        assert!(matches!(flights.begin("c"), ThumbnailFlight::Overloaded));
        // Joining an existing flight is still allowed at the cap.
        assert!(matches!(flights.begin("a"), ThumbnailFlight::Waiter(_)));
        drop(first);
        assert!(matches!(flights.begin("c"), ThumbnailFlight::Leader(_)));
    }

    #[test]
    fn waiters_per_flight_are_capped() {
        let flights = flights_with_limits(4, 2, 256);
        let _leader = flights.begin("etag");
        let _first = begin_waiter(&flights);
        let _second = begin_waiter(&flights);
        assert!(matches!(flights.begin("etag"), ThumbnailFlight::Overloaded));
    }

    #[test]
    fn oversized_keys_never_enter_the_flight_map() {
        let flights = flights_with_limits(4, 4, 4);
        assert!(matches!(
            flights.begin("12345"),
            ThumbnailFlight::Overloaded
        ));
        assert!(matches!(flights.begin("1234"), ThumbnailFlight::Leader(_)));
    }

    #[tokio::test]
    async fn a_waiter_gives_up_on_a_stuck_leader() {
        let flights = flights_with_limits(4, 4, 256);
        let _leader = flights.begin("etag");
        let mut waiter = begin_waiter(&flights);
        assert!(!waiter.wait_within().await);
    }

    #[tokio::test]
    async fn a_waiter_within_the_deadline_observes_completion() {
        let flights = ThumbnailInFlight::new();
        let leader = flights.begin("etag");
        let mut waiter = begin_waiter(&flights);
        drop(leader);
        assert!(waiter.wait_within().await);
    }

    #[test]
    fn dropping_a_replaced_thumbnail_flight_guard_preserves_the_successor() {
        let flights = ThumbnailInFlight::new();
        let ThumbnailFlight::Leader(stale) = flights.begin("etag") else {
            panic!("first begin should lead");
        };
        let (completed, _) = watch::channel(false);
        let successor = Arc::new(FlightState { completed });
        flights
            .entries
            .lock()
            .unwrap()
            .insert(str!("etag"), Arc::clone(&successor));
        drop(stale);
        let entries = flights.entries.lock().unwrap();
        let current = entries.get("etag").expect("successor flight should remain");
        assert!(Arc::ptr_eq(current, &successor));
    }

    #[test]
    fn only_the_exact_etag_hits() {
        let cache = cache(4, 100);
        let now = Instant::now();
        cache.insert(str!("a"), jpeg(3), now);
        assert_eq!(cache.get("a", now), Some(jpeg(3)));
        assert_eq!(cache.get("b", now), None);
    }

    #[test]
    fn a_hit_does_not_extend_the_ttl() {
        let cache = cache(4, 100);
        let now = Instant::now();
        cache.insert(str!("a"), jpeg(3), now);
        assert!(
            cache
                .get("a", now + TTL - Duration::from_nanos(1))
                .is_some()
        );
        assert!(cache.get("a", now + TTL).is_none());
    }

    #[test]
    fn reads_alone_drain_expired_entries_and_their_bytes() {
        let cache = cache(4, 100);
        let now = Instant::now();
        cache.insert(str!("a"), jpeg(3), now);
        cache.insert(str!("b"), jpeg(5), now);
        assert_eq!(held(&cache), (2, 8));
        assert!(cache.get("a", now + TTL).is_none());
        assert!(cache.get("b", now + TTL).is_none());
        assert_eq!(held(&cache), (0, 0));
    }

    #[test]
    fn removing_an_expired_entry_leaves_live_entries_alone() {
        let cache = cache(4, 100);
        let now = Instant::now();
        cache.insert(str!("a"), jpeg(3), now);
        cache.insert(str!("b"), jpeg(5), now + TTL / 2);
        assert!(cache.get("a", now + TTL).is_none());
        assert_eq!(held(&cache), (1, 5));
        assert_eq!(cache.get("b", now + TTL), Some(jpeg(5)));
    }

    #[test]
    fn inserting_drops_expired_entries() {
        let cache = cache(4, 100);
        let now = Instant::now();
        cache.insert(str!("a"), jpeg(3), now);
        cache.insert(str!("b"), jpeg(5), now + TTL);
        assert_eq!(held(&cache), (1, 5));
    }

    #[test]
    fn the_entry_limit_evicts_the_least_recently_used() {
        let cache = cache(2, 100);
        let now = Instant::now();
        cache.insert(str!("a"), jpeg(1), now);
        cache.insert(str!("b"), jpeg(1), now);
        assert!(cache.get("a", now).is_some());
        cache.insert(str!("c"), jpeg(1), now);
        assert!(cache.get("a", now).is_some());
        assert!(cache.get("b", now).is_none());
        assert!(cache.get("c", now).is_some());
        assert_eq!(held(&cache), (2, 2));
    }

    #[test]
    fn the_byte_limit_evicts_until_the_new_entry_fits() {
        let cache = cache(10, 10);
        let now = Instant::now();
        for etag in ["a", "b", "c"] {
            cache.insert(etag.to_owned(), jpeg(3), now);
        }
        cache.insert(str!("d"), jpeg(7), now);
        assert!(cache.get("b", now).is_none());
        assert!(cache.get("c", now).is_some());
        assert_eq!(held(&cache), (2, 10));
    }

    #[test]
    fn replacing_an_entry_counts_its_bytes_once() {
        let cache = cache(2, 10);
        let now = Instant::now();
        cache.insert(str!("a"), jpeg(4), now);
        cache.insert(str!("a"), jpeg(6), now);
        assert_eq!(held(&cache), (1, 6));
    }

    #[test]
    fn unstorable_entries_leave_the_cache_alone() {
        let now = Instant::now();
        let small = cache(2, 10);
        small.insert(str!("a"), jpeg(4), now);
        small.insert(str!("b"), jpeg(11), now);
        assert_eq!(held(&small), (1, 4));

        let disabled = cache(0, 10);
        disabled.insert(str!("a"), jpeg(1), now);
        assert_eq!(held(&disabled), (0, 0));
    }
}
