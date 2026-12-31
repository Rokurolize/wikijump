/*
 * services/render/list_pages/batch_cache.rs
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

use super::substitution::{
    CurrentPageAuthorSource, ListPagesAuthorCacheKey, ListPagesRuntimeDisplay,
    ListPagesSnapshotDisplay, ResolvedListPagesAuthors, WikidotUserDisplay,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_category::{self, Model as PageCategoryModel};
use crate::services::CategoryService;
use crate::services::ServiceContext;
use crate::services::data_form::DataFormDefinition;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

const BATCH_CACHE_SCOPE_LIMIT: usize = 8;
const BATCH_CACHE_ENTRY_LIMIT: usize = 1024;
pub(super) const MAX_CACHED_VECTOR_ROWS: usize = 512;
const BATCH_CACHE_SCOPE_KEY: i64 = i64::MIN;
const BATCH_CACHE_SCOPE_SLUG: &str = "\0listpages-render-batch-cache-scope";

static NEXT_SCOPE_ID: AtomicU64 = AtomicU64::new(1);
static REGISTRY: LazyLock<Mutex<BatchCacheRegistry>> = LazyLock::new(|| {
    Mutex::new(BatchCacheRegistry::new(
        BATCH_CACHE_SCOPE_LIMIT,
        BATCH_CACHE_ENTRY_LIMIT,
    ))
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ParentCacheRow {
    pub parent_page_id: i64,
    pub parent_site_id: i64,
    pub parent_category_id: i64,
    pub parent_slug: String,
    pub parent_title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChildCacheRow {
    pub child_page_id: Option<i64>,
    pub child_site_id: Option<i64>,
    pub child_category_id: Option<i64>,
    pub child_slug: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ListPagesCacheKey {
    ParentRows(i64),
    ChildRows(i64),
    FirstImage(i64, i64),
    DataForm(i64),
    SnapshotDisplay(i64),
    RuntimeDisplay(i64),
    UserDisplay(i64),
    WikidotAuthorIds(Vec<String>),
    LocalAuthorIds(Vec<String>),
    CurrentPageAuthorSource(i64, i64),
    ResolvedAuthors {
        site_id: i64,
        current_page_id: i64,
        author_key: ListPagesAuthorCacheKey,
    },
    SiteCategories(i64),
    CategoryModel(i64),
}

#[derive(Debug, Clone)]
pub(super) enum ListPagesCacheValue {
    ParentRows(Vec<ParentCacheRow>),
    ChildRows(Vec<ChildCacheRow>),
    FirstImage(Option<String>),
    DataForm(Option<DataFormDefinition>),
    SnapshotDisplay(Option<ListPagesSnapshotDisplay>),
    RuntimeDisplay(Option<ListPagesRuntimeDisplay>),
    UserDisplay(Option<WikidotUserDisplay>),
    WikidotAuthorIds(Vec<i64>),
    LocalAuthorIds(Vec<i64>),
    CurrentPageAuthorSource(Option<CurrentPageAuthorSource>),
    ResolvedAuthors(ResolvedListPagesAuthors),
    SiteCategories(Vec<PageCategoryModel>),
    CategoryModel(Box<Option<PageCategoryModel>>),
}

#[derive(Debug)]
struct BoundedCache<K, V> {
    capacity: usize,
    tick: u64,
    entries: BTreeMap<K, (u64, V)>,
}

impl<K: Ord + Clone, V: Clone> BoundedCache<K, V> {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            tick: 0,
            entries: BTreeMap::new(),
        }
    }

    fn get(&mut self, key: &K) -> Option<V> {
        let entry = self.entries.get_mut(key)?;
        self.tick = self.tick.wrapping_add(1);
        entry.0 = self.tick;
        Some(entry.1.clone())
    }

    fn insert(&mut self, key: K, value: V) {
        if self.capacity == 0 {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.0 = self.tick;
            entry.1 = value;
            return;
        }
        if self.entries.len() >= self.capacity
            && let Some(evicted) = self
                .entries
                .iter()
                .min_by_key(|(_, (last_used, _))| *last_used)
                .map(|(key, _)| key.clone())
        {
            self.entries.remove(&evicted);
        }
        self.entries.insert(key, (self.tick, value));
    }
}

#[derive(Debug)]
pub(super) struct BatchCache {
    entries: BoundedCache<ListPagesCacheKey, ListPagesCacheValue>,
}

impl BatchCache {
    fn new(capacity: usize) -> Self {
        Self {
            entries: BoundedCache::new(capacity),
        }
    }

    fn get(&mut self, key: &ListPagesCacheKey) -> Option<ListPagesCacheValue> {
        self.entries.get(key)
    }

    fn insert(&mut self, key: ListPagesCacheKey, value: ListPagesCacheValue) {
        self.entries.insert(key, value);
    }
}

#[derive(Debug)]
struct BatchCacheRegistry {
    clock: u64,
    scope_limit: usize,
    cache_capacity: usize,
    scopes: BTreeMap<u64, (u64, Arc<Mutex<BatchCache>>)>,
}

impl BatchCacheRegistry {
    fn new(scope_limit: usize, cache_capacity: usize) -> Self {
        Self {
            clock: 0,
            scope_limit: scope_limit.max(1),
            cache_capacity,
            scopes: BTreeMap::new(),
        }
    }

    fn get_or_create(&mut self, scope_id: u64) -> Arc<Mutex<BatchCache>> {
        self.clock = self.clock.wrapping_add(1);
        if let Some((last_used, cache)) = self.scopes.get_mut(&scope_id) {
            *last_used = self.clock;
            return Arc::clone(cache);
        }
        while self.scopes.len() >= self.scope_limit {
            let Some(evicted) = self
                .scopes
                .iter()
                .min_by_key(|(_, (last_used, _))| *last_used)
                .map(|(scope_id, _)| *scope_id)
            else {
                break;
            };
            self.scopes.remove(&evicted);
        }
        let cache = Arc::new(Mutex::new(BatchCache::new(self.cache_capacity)));
        self.scopes
            .insert(scope_id, (self.clock, Arc::clone(&cache)));
        cache
    }
}

fn scope_id_for_context(ctx: &ServiceContext<'_>) -> Option<u64> {
    let ahead = ctx.render_ahead_cache()?;
    let mut templates = ahead.templates.lock().ok()?;
    let key = (BATCH_CACHE_SCOPE_KEY, BATCH_CACHE_SCOPE_SLUG.to_owned());
    if let Some(Some(value)) = templates.get(&key)
        && let Ok(scope_id) = value.parse::<u64>()
    {
        return Some(scope_id);
    }
    let scope_id = NEXT_SCOPE_ID.fetch_add(1, Ordering::Relaxed);
    templates.insert(key, Some(scope_id.to_string().into()));
    Some(scope_id)
}

pub(super) fn batch_cache(ctx: &ServiceContext<'_>) -> Option<Arc<Mutex<BatchCache>>> {
    let scope_id = scope_id_for_context(ctx)?;
    let mut registry = REGISTRY.lock().ok()?;
    Some(registry.get_or_create(scope_id))
}

pub(super) fn get_cached(
    cache: &Option<Arc<Mutex<BatchCache>>>,
    key: &ListPagesCacheKey,
) -> Option<ListPagesCacheValue> {
    cache.as_ref()?.lock().ok()?.get(key)
}

pub(super) fn insert_cached(
    cache: &Option<Arc<Mutex<BatchCache>>>,
    key: ListPagesCacheKey,
    value: ListPagesCacheValue,
) {
    if let Some(cache) = cache
        && let Ok(mut cache) = cache.lock()
    {
        cache.insert(key, value);
    }
}

pub(super) async fn load_list_pages_site_categories(
    ctx: &ServiceContext<'_>,
    site_id: i64,
) -> Result<Vec<PageCategoryModel>> {
    let cache = batch_cache(ctx);
    if let Some(ListPagesCacheValue::SiteCategories(categories)) =
        get_cached(&cache, &ListPagesCacheKey::SiteCategories(site_id))
    {
        return Ok(categories);
    }
    let categories = CategoryService::get_all(ctx, site_id).await?;
    insert_cached(
        &cache,
        ListPagesCacheKey::SiteCategories(site_id),
        ListPagesCacheValue::SiteCategories(categories.clone()),
    );
    Ok(categories)
}

pub(super) async fn load_list_pages_categories_by_id(
    ctx: &ServiceContext<'_>,
    category_ids: &std::collections::BTreeSet<i64>,
) -> Result<Vec<PageCategoryModel>> {
    if category_ids.is_empty() {
        return Ok(Vec::new());
    }
    let cache = batch_cache(ctx);
    let mut categories = Vec::new();
    let mut missing = Vec::new();
    for category_id in category_ids {
        match get_cached(&cache, &ListPagesCacheKey::CategoryModel(*category_id)) {
            Some(ListPagesCacheValue::CategoryModel(category)) => {
                if let Some(category) = *category {
                    categories.push(category);
                }
            }
            _ => missing.push(*category_id),
        }
    }
    if !missing.is_empty() {
        let loaded = page_category::Entity::find()
            .filter(page_category::Column::CategoryId.is_in(missing.iter().copied()))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load ListPages page categories",
                    ErrorType::Render,
                )
            })?;
        let mut by_id = loaded
            .into_iter()
            .map(|category| (category.category_id, category))
            .collect::<BTreeMap<_, _>>();
        for category_id in missing {
            let category = by_id.remove(&category_id);
            insert_cached(
                &cache,
                ListPagesCacheKey::CategoryModel(category_id),
                ListPagesCacheValue::CategoryModel(Box::new(category.clone())),
            );
            if let Some(category) = category {
                categories.push(category);
            }
        }
    }
    Ok(categories)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parent_row(parent_page_id: i64, slug: &str) -> ParentCacheRow {
        ParentCacheRow {
            parent_page_id,
            parent_site_id: 1,
            parent_category_id: 1,
            parent_slug: slug.to_owned(),
            parent_title: format!("Title {slug}"),
        }
    }

    #[test]
    fn bounded_cache_reports_hits_misses_and_evicts_least_recently_used() {
        let mut cache = BoundedCache::<i64, String>::new(2);
        assert_eq!(cache.get(&1), None);
        cache.insert(1, "one".to_owned());
        cache.insert(2, "two".to_owned());
        assert_eq!(cache.get(&1).as_deref(), Some("one"));
        cache.insert(3, "three".to_owned());
        assert_eq!(cache.get(&2), None, "least recently used entry is evicted");
        assert_eq!(cache.get(&1).as_deref(), Some("one"));
        assert_eq!(cache.get(&3).as_deref(), Some("three"));
        assert_eq!(cache.entries.len(), 2);
    }

    #[test]
    fn registry_bounds_scopes_and_isolates_entries() {
        let mut registry = BatchCacheRegistry::new(2, 4);
        let first = registry.get_or_create(1);
        let second = registry.get_or_create(2);
        first.lock().unwrap().insert(
            ListPagesCacheKey::FirstImage(1, 10),
            ListPagesCacheValue::FirstImage(Some("first.png".to_owned())),
        );
        second.lock().unwrap().insert(
            ListPagesCacheKey::FirstImage(1, 10),
            ListPagesCacheValue::FirstImage(Some("second.png".to_owned())),
        );
        assert!(matches!(
            first
                .lock()
                .unwrap()
                .get(&ListPagesCacheKey::FirstImage(1, 10)),
            Some(ListPagesCacheValue::FirstImage(Some(ref name))) if name == "first.png"
        ));
        let _third = registry.get_or_create(3);
        assert_eq!(registry.scopes.len(), 2);
        assert!(!registry.scopes.contains_key(&1));
    }

    #[test]
    fn cached_raw_rows_are_filtered_per_viewer_after_each_lookup() {
        let mut cache = BatchCache::new(4);
        cache.insert(
            ListPagesCacheKey::ParentRows(1),
            ListPagesCacheValue::ParentRows(vec![
                parent_row(10, "public:parent"),
                parent_row(11, "secret:parent"),
            ]),
        );
        let visible_for = |cache: &mut BatchCache, allow_secret: bool| {
            let Some(ListPagesCacheValue::ParentRows(rows)) =
                cache.get(&ListPagesCacheKey::ParentRows(1))
            else {
                panic!("cached parent rows should be present");
            };
            rows.into_iter()
                .filter(|row| allow_secret || row.parent_slug != "secret:parent")
                .count()
        };
        assert_eq!(visible_for(&mut cache, false), 1);
        assert_eq!(visible_for(&mut cache, true), 2);
        let Some(ListPagesCacheValue::ParentRows(rows)) =
            cache.get(&ListPagesCacheKey::ParentRows(1))
        else {
            panic!("cached parent rows should remain present");
        };
        assert_eq!(rows.len(), 2, "the cache keeps the raw unfiltered rows");
    }

    #[tokio::test]
    async fn renders_in_one_batch_share_a_listing_cache() {
        use crate::services::context::RenderAheadCache;
        use crate::services::context::test_state::state_with_database;
        use sea_orm::{DbBackend, MockDatabase, TransactionTrait};

        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let cache_for = |ahead: &Arc<RenderAheadCache>| {
            let ctx = ServiceContext::new(&state, &transaction)
                .with_render_ahead_cache(Arc::clone(ahead));
            batch_cache(&ctx).unwrap()
        };
        let batch = Arc::new(RenderAheadCache::default());
        let first = cache_for(&batch);
        assert!(Arc::ptr_eq(&first, &cache_for(&batch)));
        assert!(!Arc::ptr_eq(&first, &cache_for(&Arc::default())));
    }
}
