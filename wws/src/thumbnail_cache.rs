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
use tokio::sync::Notify;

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

#[derive(Debug)]
pub struct ThumbnailInFlight {
    entries: Arc<Mutex<HashMap<String, Arc<Notify>>>>,
}

#[derive(Debug)]
pub enum ThumbnailFlight {
    Leader(ThumbnailFlightGuard),
    Waiter(Arc<Notify>),
}

#[derive(Debug)]
pub struct ThumbnailFlightGuard {
    key: String,
    notify: Arc<Notify>,
    flights: Arc<Mutex<HashMap<String, Arc<Notify>>>>,
}

impl ThumbnailInFlight {
    pub fn new() -> Self {
        Self {
            entries: Arc::new(Mutex::default()),
        }
    }

    pub fn begin(&self, key: &str) -> ThumbnailFlight {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(notify) = entries.get(key) {
            return ThumbnailFlight::Waiter(Arc::clone(notify));
        }
        let notify = Arc::new(Notify::new());
        entries.insert(key.to_owned(), Arc::clone(&notify));
        ThumbnailFlight::Leader(ThumbnailFlightGuard {
            key: key.to_owned(),
            notify,
            flights: Arc::clone(&self.entries),
        })
    }
}

impl Drop for ThumbnailFlightGuard {
    fn drop(&mut self) {
        let mut entries = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
        if entries
            .get(&self.key)
            .is_some_and(|notify| Arc::ptr_eq(notify, &self.notify))
        {
            entries.remove(&self.key);
            self.notify.notify_waiters();
        }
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
        let tick = entries.tick();
        let entry = entries
            .by_etag
            .get_mut(etag)
            .filter(|entry| now < entry.expires_at)?;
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
        let first = flights.begin("etag");
        assert!(matches!(first, ThumbnailFlight::Leader(_)));
        assert!(matches!(flights.begin("etag"), ThumbnailFlight::Waiter(_)));
        if let ThumbnailFlight::Leader(guard) = first {
            drop(guard);
        }
        assert!(matches!(flights.begin("etag"), ThumbnailFlight::Leader(_)));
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
