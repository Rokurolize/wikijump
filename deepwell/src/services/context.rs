/*
 * services/context.rs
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

#[cfg(test)]
pub(crate) mod test_database;
#[cfg(test)]
pub(crate) mod test_state;

use crate::config::Config;
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::hash::TextHash;
use crate::locales::Localizations;
use crate::models::page_category::Model as PageCategoryModel;
use crate::models::session::Model as SessionModel;
use crate::models::site::Model as SiteModel;
use crate::runtime::ServerState;
use crate::services::blob::MimeAnalyzer;
use crate::services::email::EmailMailer;
use crate::services::job::{Job, JobService};
use crate::services::page_query::PageQueryResultEnvelope;
use crate::services::page_revision::{PageRevisionService, RerenderType};
use crate::services::permission::{PermissionCache, PermissionService};
use crate::services::public_cache::PublicContentCache;
use crate::services::render::CascadePageQueryCache;
use crate::services::render::transaction::begin_render_transaction;
use crate::services::text_block::cleanup_uploaded_text_blocks;
use crate::types::{Action, PageId, Permission, Reference, RerenderDepth, Resource};
use exn::ErrorExt;
use redis::aio::MultiplexedConnection as RedisMultiplexedConnection;
use rsmq_async::Rsmq;
use s3::bucket::Bucket;
use sea_orm::DatabaseTransaction;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::OnceCell;

#[derive(Debug, Clone, Default)]
pub struct RequestContext {
    pub session: Option<SessionModel>,
    pub user_id: Option<i64>,
    pub site_id: Option<i64>,
    pub page_reference: Option<Reference<'static>>,
}

impl RequestContext {
    #[inline]
    pub fn user_session(&self) -> Result<&SessionModel> {
        self.session.as_ref().ok_or_raise(|| {
            Error::new(
                "User session not present in request context",
                ErrorType::Request,
            )
        })
    }

    #[inline]
    pub fn user_id(&self) -> Result<i64> {
        self.user_id.ok_or_raise(|| {
            Error::new("user ID not present in request context", ErrorType::Request)
        })
    }

    #[inline]
    pub fn site_id(&self) -> Result<i64> {
        self.site_id.ok_or_raise(|| {
            Error::new("site ID not present in request context", ErrorType::Request)
        })
    }

    #[inline]
    pub fn page_reference(&self) -> Result<&Reference<'_>> {
        self.page_reference.as_ref().ok_or_raise(|| {
            Error::new(
                "Page reference not present in request context",
                ErrorType::Request,
            )
        })
    }
}

#[derive(Debug, Default)]
struct TransactionReadCache {
    sites_by_id: HashMap<i64, SiteModel>,
    categories_by_id: HashMap<(i64, i64), PageCategoryModel>,
    user_permissions_without_page_roles:
        HashMap<(Option<i64>, i64), HashSet<Permission<'static>>>,
    category_scoped_permissions: HashMap<(i64, Resource, i64, Action), bool>,
    site_allows_view: HashMap<(Option<i64>, i64), bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NavRenderScope {
    TopNav,
    SideNav,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct NavRenderCacheKey {
    pub(crate) site_id: i64,
    pub(crate) scope: NavRenderScope,
    pub(crate) wikitext_hash: TextHash,
    pub(crate) settings_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CachedNavRender {
    pub(crate) compiled_hash: TextHash,
    pub(crate) styles: Vec<String>,
}

type TemplateSources = HashMap<(i64, String), Option<Arc<str>>>;
type NavSourceSlot = Arc<tokio::sync::Mutex<Option<Option<Arc<str>>>>>;

#[derive(Debug, Default)]
pub(crate) struct RenderAheadCache {
    pub(crate) nav_syntax: Arc<crate::services::render::NavSyntaxCache>,
    pub(crate) linked_titles: Mutex<HashMap<i64, String>>,
    pub(crate) input_ids: Vec<i64>,
    pub(crate) inputs:
        OnceCell<Option<crate::services::page_revision::RenderAheadInputs>>,
    nav_sources: Mutex<HashMap<(i64, String), NavSourceSlot>>,
    include_sources: Mutex<HashMap<(i64, i64, i64), Arc<str>>>,
    pub(crate) identities: OnceCell<Option<crate::services::render::IdentityIndex>>,
    pub(crate) listings: Mutex<HashMap<String, Arc<PageQueryResultEnvelope>>>,
    pub(crate) templates: Mutex<TemplateSources>,
    nav_renders: Mutex<HashMap<NavRenderCacheKey, CachedNavRender>>,
    nav_page_independence: Mutex<HashMap<NavRenderCacheKey, bool>>,
    sites: Mutex<HashMap<i64, SiteModel>>,
    categories: Mutex<HashMap<(i64, i64), PageCategoryModel>>,
    pub(crate) texts: Arc<Mutex<RenderTextCache>>,
}

#[derive(Debug, Default)]
pub(crate) struct RenderTextCache {
    entries: hashlink::LinkedHashMap<TextHash, Arc<str>>,
    bytes: usize,
}

impl RenderAheadCache {
    pub(crate) fn new(texts: Arc<Mutex<RenderTextCache>>) -> Self {
        Self {
            texts,
            ..Default::default()
        }
    }

    pub(crate) fn with_input_ids(mut self, ids: impl Iterator<Item = i64>) -> Self {
        self.input_ids = ids.take(256).collect();
        self
    }

    pub(crate) fn inputs(
        &self,
    ) -> Option<&crate::services::page_revision::RenderAheadInputs> {
        self.inputs.get()?.as_ref()
    }

    pub(crate) fn include_source(
        &self,
        site: i64,
        page: i64,
        revision: Option<i64>,
    ) -> Option<Arc<str>> {
        self.include_sources
            .lock()
            .ok()?
            .get(&(site, page, revision?))
            .cloned()
    }

    pub(crate) fn remember_include_source(
        &self,
        site: i64,
        page: i64,
        revision: i64,
        source: &Arc<str>,
    ) {
        if source.len() <= 64 * 1024
            && let Ok(mut sources) = self.include_sources.lock()
            && sources.len() < 256
        {
            sources
                .entry((site, page, revision))
                .or_insert_with(|| Arc::clone(source));
        }
    }

    fn nav_source_slot(&self, site_id: i64, slug: &str) -> Option<NavSourceSlot> {
        let mut sources = self.nav_sources.lock().ok()?;
        let key = (site_id, slug.to_owned());
        if sources.len() >= 64 {
            return sources.get(&key).cloned();
        }
        Some(sources.entry(key).or_default().clone())
    }

    pub(crate) async fn nav_source(
        &self,
        site_id: i64,
        slug: &str,
        load: impl Future<Output = Result<Option<Arc<str>>>>,
    ) -> Result<Option<Arc<str>>> {
        let Some(slot) = self.nav_source_slot(site_id, slug) else {
            return load.await;
        };
        let mut entry = slot.lock().await;
        if let Some(source) = entry.as_ref() {
            return Ok(source.clone());
        }
        let source = load.await?;
        if source.as_ref().is_none_or(|s| s.len() <= 128 * 1024) {
            *entry = Some(source.clone());
        }
        Ok(source)
    }

    pub(crate) fn cached_nav_render(
        &self,
        key: &NavRenderCacheKey,
    ) -> Option<CachedNavRender> {
        self.nav_renders.lock().ok()?.get(key).cloned()
    }

    pub(crate) fn publish_nav_renders(
        &self,
        renders: HashMap<NavRenderCacheKey, CachedNavRender>,
    ) {
        if renders.is_empty() {
            return;
        }
        if let Ok(mut entries) = self.nav_renders.lock() {
            entries.extend(renders);
        }
    }

    pub(crate) fn nav_page_independence(&self, key: &NavRenderCacheKey) -> Option<bool> {
        self.nav_page_independence.lock().ok()?.get(key).copied()
    }

    pub(crate) fn cache_nav_page_independence(
        &self,
        key: NavRenderCacheKey,
        independent: bool,
    ) {
        if let Ok(mut entries) = self.nav_page_independence.lock() {
            entries.insert(key, independent);
        }
    }
}

impl RenderTextCache {
    const LIMIT: usize = 256 * 1024 * 1024;

    pub(crate) fn get(&mut self, hash: &[u8]) -> Option<Arc<str>> {
        self.entries.to_back(hash).cloned()
    }

    pub(crate) fn contains(&mut self, hash: &[u8]) -> bool {
        self.entries.to_back(hash).is_some()
    }

    pub(crate) fn insert(&mut self, hash: TextHash, text: Arc<str>) {
        self.insert_bounded(hash, text, Self::LIMIT);
    }

    fn insert_bounded(&mut self, hash: TextHash, text: Arc<str>, limit: usize) {
        if self.entries.to_back(&hash).is_some() {
            return;
        }
        self.bytes += text.len() + 128;
        self.entries.insert(hash, text);
        while self.bytes > limit {
            let Some((_, evicted)) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= evicted.len() + 128;
        }
    }
}

#[derive(Debug)]
pub struct ServiceContext<'txn> {
    ahead: Option<Arc<RenderAheadCache>>,
    nav_group_renders: Option<Arc<Mutex<HashMap<NavRenderCacheKey, CachedNavRender>>>>,
    rendered_texts: Mutex<Vec<(TextHash, Arc<str>)>>,
    state: ServerState,
    transaction: &'txn DatabaseTransaction,
    request_ctx: RequestContext,
    user_permissions: OnceCell<HashSet<Permission<'static>>>,
    post_commit_actions: Mutex<Vec<PostCommitAction>>,
    pending_texts: Mutex<HashMap<TextHash, String>>,
    uncommitted_text_blocks: Mutex<Vec<String>>,
    commit_authentication_rejection: AtomicBool,
    link_graph_read: AtomicBool,
    cascade_page_query_cache: Option<Arc<Mutex<CascadePageQueryCache>>>,
    read_cache: Mutex<TransactionReadCache>,
}

#[derive(Debug)]
pub(crate) enum PostCommitAction {
    PermissionUser {
        site_id: i64,
        user_id: i64,
    },
    PermissionSite {
        site_id: i64,
    },
    PublicContentSite {
        site_id: i64,
    },
    RerenderPage {
        id: PageId,
        depth: RerenderDepth,
        r#type: RerenderType,
    },
    RerenderPageImmediate {
        id: PageId,
        depth: RerenderDepth,
        r#type: RerenderType,
    },
    DeleteTextBlockObjects {
        filenames: Vec<String>,
    },
}

#[derive(Debug)]
pub struct PostCommitActions(pub(crate) Vec<PostCommitAction>);

impl PostCommitActions {
    pub fn invalidates_public_content(&self, site_id: i64) -> bool {
        self.0.iter().any(|action| matches!(action, PostCommitAction::PublicContentSite { site_id: queued } if *queued == site_id))
    }

    pub(crate) fn into_vec(self) -> Vec<PostCommitAction> {
        self.0
    }
}

impl PostCommitAction {
    pub(crate) fn delete_text_block_objects(filenames: Vec<String>) -> Option<Self> {
        if filenames.is_empty() {
            None
        } else {
            Some(Self::DeleteTextBlockObjects { filenames })
        }
    }

    pub(crate) fn is_page_rerender(&self) -> bool {
        matches!(
            self,
            Self::RerenderPage { .. } | Self::RerenderPageImmediate { .. },
        )
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum PostCommitRerenderTrust {
    Public,

    CorpusFinalizer,
}

impl<'txn> ServiceContext<'txn> {
    pub fn new(state: &ServerState, transaction: &'txn DatabaseTransaction) -> Self {
        ServiceContext {
            ahead: None,
            nav_group_renders: None,
            rendered_texts: Mutex::default(),
            state: Arc::clone(state),
            transaction,
            request_ctx: RequestContext::default(),
            user_permissions: OnceCell::new(),
            post_commit_actions: Mutex::new(Vec::new()),
            pending_texts: Mutex::new(HashMap::new()),
            uncommitted_text_blocks: Mutex::new(Vec::new()),
            commit_authentication_rejection: AtomicBool::new(false),
            link_graph_read: AtomicBool::new(false),
            cascade_page_query_cache: None,
            read_cache: Mutex::new(TransactionReadCache::default()),
        }
    }

    #[inline]
    pub(crate) fn with_render_ahead_cache(
        mut self,
        cache: Arc<RenderAheadCache>,
    ) -> Self {
        self.ahead = Some(cache);
        self
    }

    #[inline]
    pub(crate) fn with_render_ahead_nav_group(
        mut self,
        renders: Arc<Mutex<HashMap<NavRenderCacheKey, CachedNavRender>>>,
    ) -> Self {
        self.nav_group_renders = Some(renders);
        self
    }

    pub(crate) fn render_ahead_cache(&self) -> Option<&RenderAheadCache> {
        self.ahead.as_deref()
    }

    pub(crate) fn cached_nav_render(
        &self,
        key: &NavRenderCacheKey,
    ) -> Option<CachedNavRender> {
        if let Some(group) = &self.nav_group_renders
            && let Ok(entries) = group.lock()
            && let Some(render) = entries.get(key)
        {
            return Some(render.clone());
        }
        self.ahead.as_ref()?.cached_nav_render(key)
    }

    pub(crate) fn remember_nav_render(
        &self,
        key: NavRenderCacheKey,
        render: CachedNavRender,
    ) {
        if let Some(group) = &self.nav_group_renders
            && let Ok(mut entries) = group.lock()
        {
            entries.entry(key).or_insert(render);
        }
    }

    pub(crate) fn remember_render_text(&self, hash: TextHash, text: &str) {
        if self.ahead.is_some()
            && let Ok(mut texts) = self.rendered_texts.lock()
        {
            texts.push((hash, Arc::from(text)));
        }
    }

    pub(crate) fn take_rendered_texts(&self) -> Vec<(TextHash, Arc<str>)> {
        self.rendered_texts
            .lock()
            .map(|mut texts| std::mem::take(&mut *texts))
            .unwrap_or_default()
    }

    pub fn with_request(mut self, request_ctx: RequestContext) -> Self {
        self.request_ctx = request_ctx;
        self.user_permissions = OnceCell::new();
        self
    }

    #[inline]
    pub(crate) fn with_cascade_page_query_cache(
        mut self,
        cache: Arc<Mutex<CascadePageQueryCache>>,
    ) -> Self {
        self.cascade_page_query_cache = Some(cache);
        self
    }

    #[inline]
    pub(crate) fn cascade_page_query_cache(
        &self,
    ) -> Option<&Arc<Mutex<CascadePageQueryCache>>> {
        self.cascade_page_query_cache.as_ref()
    }

    #[inline]
    pub fn state(&self) -> ServerState {
        Arc::clone(&self.state)
    }

    #[inline]
    pub fn config(&self) -> &Config {
        &self.state.config
    }

    #[inline]
    pub fn redis(&self) -> RedisMultiplexedConnection {
        RedisMultiplexedConnection::clone(&self.state.redis)
    }

    #[inline]
    pub fn rsmq(&self) -> Rsmq {
        Rsmq::clone(&self.state.rsmq)
    }

    #[inline]
    pub fn localization(&self) -> &Localizations {
        &self.state.localizations
    }

    #[inline]
    pub fn mime(&self) -> &MimeAnalyzer {
        &self.state.mime_analyzer
    }

    #[inline]
    pub fn s3_files_bucket(&self) -> &Bucket {
        &self.state.s3_files_bucket
    }

    #[inline]
    pub fn s3_tblocks_bucket(&self) -> &Bucket {
        &self.state.s3_tblocks_bucket
    }

    #[inline]
    pub fn email_mailer(&self) -> &EmailMailer {
        &self.state.email_mailer
    }

    #[inline]
    pub fn transaction(&self) -> &'txn DatabaseTransaction {
        self.transaction
    }

    pub fn commit_expected_authentication_rejection(&self) {
        self.commit_authentication_rejection
            .store(true, Ordering::Relaxed);
    }

    pub fn should_commit_authentication_rejection(&self) -> bool {
        self.commit_authentication_rejection.load(Ordering::Relaxed)
    }

    pub(crate) fn note_link_graph_read(&self) {
        self.link_graph_read.store(true, Ordering::Relaxed);
    }

    pub(crate) fn link_graph_was_read(&self) -> bool {
        self.link_graph_read.load(Ordering::Relaxed)
    }

    pub(crate) fn cached_site_by_id(&self, site_id: i64) -> Option<SiteModel> {
        if let Some(cache) = &self.ahead {
            return cache.sites.lock().ok()?.get(&site_id).cloned();
        }
        self.read_cache
            .lock()
            .ok()
            .and_then(|cache| cache.sites_by_id.get(&site_id).cloned())
    }

    pub(crate) fn cache_site_by_id(&self, site_id: i64, site: &SiteModel) {
        if let Some(cache) = &self.ahead
            && let Ok(mut sites) = cache.sites.lock()
        {
            sites.insert(site_id, site.clone());
            return;
        }
        if let Ok(mut cache) = self.read_cache.lock() {
            cache.sites_by_id.insert(site_id, site.clone());
        }
    }

    pub(crate) fn invalidate_site_read_cache(&self, site_id: i64) {
        if let Ok(mut cache) = self.read_cache.lock() {
            cache.sites_by_id.remove(&site_id);
            cache.site_allows_view.retain(|(_, s), _| *s != site_id);
        }
    }

    pub(crate) fn cached_render_category_by_slug(
        &self,
        site_id: i64,
        slug: &str,
    ) -> Option<PageCategoryModel> {
        self.ahead
            .as_ref()?
            .categories
            .lock()
            .ok()?
            .values()
            .find(|category| category.site_id == site_id && category.slug == slug)
            .cloned()
    }

    pub(crate) fn cached_category_by_id(
        &self,
        site_id: i64,
        category_id: i64,
    ) -> Option<PageCategoryModel> {
        if let Some(cache) = &self.ahead {
            return cache
                .categories
                .lock()
                .ok()?
                .get(&(site_id, category_id))
                .cloned();
        }
        self.read_cache.lock().ok().and_then(|cache| {
            cache.categories_by_id.get(&(site_id, category_id)).cloned()
        })
    }

    pub(crate) fn cache_category_by_id(
        &self,
        site_id: i64,
        category_id: i64,
        category: &PageCategoryModel,
    ) {
        if let Some(cache) = &self.ahead
            && let Ok(mut categories) = cache.categories.lock()
        {
            categories.insert((site_id, category_id), category.clone());
            return;
        }
        if let Ok(mut cache) = self.read_cache.lock() {
            cache
                .categories_by_id
                .insert((site_id, category_id), category.clone());
        }
    }

    pub(crate) fn invalidate_category_read_cache(&self, site_id: i64) {
        if let Ok(mut cache) = self.read_cache.lock() {
            cache.categories_by_id.retain(|(s, _), _| *s != site_id);
        }
    }

    pub(crate) fn cached_user_permissions_without_page_roles(
        &self,
        user_id: Option<i64>,
        site_id: i64,
    ) -> Option<HashSet<Permission<'static>>> {
        self.read_cache.lock().ok().and_then(|cache| {
            cache
                .user_permissions_without_page_roles
                .get(&(user_id, site_id))
                .cloned()
        })
    }

    pub(crate) fn cache_user_permissions_without_page_roles(
        &self,
        user_id: Option<i64>,
        site_id: i64,
        permissions: &HashSet<Permission<'static>>,
    ) {
        if let Ok(mut cache) = self.read_cache.lock() {
            cache
                .user_permissions_without_page_roles
                .insert((user_id, site_id), permissions.clone());
        }
    }

    pub(crate) fn cached_category_scoped_permission(
        &self,
        site_id: i64,
        resource: Resource,
        category_id: i64,
        action: Action,
    ) -> Option<bool> {
        self.read_cache.lock().ok().and_then(|cache| {
            cache
                .category_scoped_permissions
                .get(&(site_id, resource, category_id, action))
                .copied()
        })
    }

    pub(crate) fn cache_category_scoped_permission(
        &self,
        site_id: i64,
        resource: Resource,
        category_id: i64,
        action: Action,
        has_scoped: bool,
    ) {
        if let Ok(mut cache) = self.read_cache.lock() {
            cache
                .category_scoped_permissions
                .insert((site_id, resource, category_id, action), has_scoped);
        }
    }

    pub(crate) fn cached_site_allows_view(
        &self,
        user_id: Option<i64>,
        site_id: i64,
    ) -> Option<bool> {
        self.read_cache
            .lock()
            .ok()
            .and_then(|cache| cache.site_allows_view.get(&(user_id, site_id)).copied())
    }

    pub(crate) fn cache_site_allows_view(
        &self,
        user_id: Option<i64>,
        site_id: i64,
        allows: bool,
    ) {
        if let Ok(mut cache) = self.read_cache.lock() {
            cache.site_allows_view.insert((user_id, site_id), allows);
        }
    }

    pub(crate) fn invalidate_permission_read_cache(&self, site_id: i64) {
        if let Ok(mut cache) = self.read_cache.lock() {
            cache
                .user_permissions_without_page_roles
                .retain(|(_, s), _| *s != site_id);
            cache
                .category_scoped_permissions
                .retain(|(s, _, _, _), _| *s != site_id);
            cache.site_allows_view.retain(|(_, s), _| *s != site_id);
        }
    }

    pub fn defer_permission_cache_invalidate_user(
        &self,
        site_id: i64,
        user_id: i64,
    ) -> Result<()> {
        self.invalidate_permission_read_cache(site_id);
        let mut actions = self.post_commit_actions.lock().map_err(|_| {
            Error::new(
                "failed to queue permission cache invalidation",
                ErrorType::Permission,
            )
            .raise()
        })?;
        actions.push(PostCommitAction::PermissionUser { site_id, user_id });
        Ok(())
    }

    pub fn defer_permission_cache_invalidate_site(&self, site_id: i64) -> Result<()> {
        self.invalidate_permission_read_cache(site_id);
        let mut actions = self.post_commit_actions.lock().map_err(|_| {
            Error::new(
                "failed to queue permission cache invalidation",
                ErrorType::Permission,
            )
            .raise()
        })?;
        actions.push(PostCommitAction::PermissionSite { site_id });
        Ok(())
    }

    pub fn defer_public_content_cache_invalidate_site(&self, site_id: i64) -> Result<()> {
        let mut actions = self.post_commit_actions.lock().map_err(|_| {
            Error::new(
                "failed to queue public content cache invalidation",
                ErrorType::Page,
            )
            .raise()
        })?;
        if actions.iter().any(|action| {
            matches!(
                action,
                PostCommitAction::PublicContentSite {
                    site_id: queued_site_id,
                } if *queued_site_id == site_id
            )
        }) {
            return Ok(());
        }
        let insert_at = actions
            .iter()
            .position(|action| {
                matches!(
                    action,
                    PostCommitAction::RerenderPage { .. }
                        | PostCommitAction::RerenderPageImmediate { .. }
                )
            })
            .unwrap_or(actions.len());
        actions.insert(insert_at, PostCommitAction::PublicContentSite { site_id });
        Ok(())
    }

    pub(crate) fn defer_rerender_page(
        &self,
        id: PageId,
        depth: RerenderDepth,
    ) -> Result<()> {
        self.defer_rerender(id, depth, RerenderType::Full)
    }

    pub(crate) fn defer_rerender_page_immediate(
        &self,
        id: PageId,
        depth: RerenderDepth,
    ) -> Result<()> {
        let mut actions = self.post_commit_actions.lock().map_err(|_| {
            Error::new("failed to queue immediate page rerender", ErrorType::Page).raise()
        })?;
        if actions.iter().any(|action| {
            matches!(
                action,
                PostCommitAction::RerenderPageImmediate {
                    id: queued_id,
                    depth: queued_depth,
                    r#type: RerenderType::Full,
                } if queued_id.site_id == id.site_id
                    && queued_id.category_id == id.category_id
                    && queued_id.page_id == id.page_id
                    && *queued_depth == depth
            )
        }) {
            return Ok(());
        }
        actions.push(PostCommitAction::RerenderPageImmediate {
            id,
            depth,
            r#type: RerenderType::Full,
        });
        Ok(())
    }

    pub(crate) fn defer_rerender_navigation_page(
        &self,
        id: PageId,
        depth: RerenderDepth,
    ) -> Result<()> {
        self.defer_rerender(id, depth, RerenderType::NavigationOnly)
    }

    fn defer_rerender(
        &self,
        id: PageId,
        depth: RerenderDepth,
        r#type: RerenderType,
    ) -> Result<()> {
        let mut actions = self.post_commit_actions.lock().map_err(|_| {
            Error::new("failed to queue page rerender", ErrorType::Page).raise()
        })?;
        if actions.iter().any(|action| {
            matches!(
                action,
                PostCommitAction::RerenderPage {
                    id: queued_id,
                    depth: queued_depth,
                    r#type: queued_type,
                } if queued_id.site_id == id.site_id
                    && queued_id.category_id == id.category_id
                    && queued_id.page_id == id.page_id
                    && *queued_depth == depth
                    && *queued_type == r#type
            )
        }) {
            return Ok(());
        }
        actions.push(PostCommitAction::RerenderPage { id, depth, r#type });
        Ok(())
    }

    pub(crate) fn defer_text_write(
        &self,
        hash: TextHash,
        contents: String,
    ) -> Result<()> {
        if let Some(cache) = &self.ahead {
            if cache
                .texts
                .lock()
                .is_ok_and(|mut texts| texts.entries.to_back(&hash).is_some())
            {
                return Ok(());
            }
            self.remember_render_text(hash, &contents);
        }
        let mut pending = self.pending_texts.lock().map_err(|_| {
            Error::new("failed to queue compiled text write", ErrorType::Text).raise()
        })?;
        pending.entry(hash).or_insert(contents);
        Ok(())
    }

    pub(crate) fn take_pending_text_writes(&self) -> Result<Vec<(TextHash, String)>> {
        let mut pending = self.pending_texts.lock().map_err(|_| {
            Error::new("failed to drain compiled text writes", ErrorType::Text).raise()
        })?;
        Ok(std::mem::take(&mut *pending).into_iter().collect())
    }

    pub(crate) fn defer_text_block_cleanup(&self, filenames: Vec<String>) -> Result<()> {
        let Some(action) = PostCommitAction::delete_text_block_objects(filenames) else {
            return Ok(());
        };
        let mut actions = self.post_commit_actions.lock().map_err(|_| {
            Error::new("failed to queue text block cleanup", ErrorType::TextBlock).raise()
        })?;
        actions.push(action);
        Ok(())
    }

    pub(crate) fn track_uncommitted_text_blocks(
        &self,
        filenames: &[String],
    ) -> Result<()> {
        let mut uploads = self.uncommitted_text_blocks.lock().map_err(|_| {
            Error::new("failed to track text block uploads", ErrorType::TextBlock).raise()
        })?;
        uploads.extend(filenames.iter().cloned());
        Ok(())
    }

    pub async fn discard_uncommitted_text_blocks(&self) {
        let filenames = {
            let Ok(mut uploads) = self.uncommitted_text_blocks.lock() else {
                return;
            };
            std::mem::take(&mut *uploads)
        };
        cleanup_uploaded_text_blocks(&self.state.s3_tblocks_bucket, &filenames).await;
    }

    pub fn drain_post_commit_actions(&self) -> Result<PostCommitActions> {
        Ok(PostCommitActions(self.drain_post_commit_actions_vec()?))
    }

    pub(crate) fn drain_post_commit_actions_vec(&self) -> Result<Vec<PostCommitAction>> {
        let mut actions = self.post_commit_actions.lock().map_err(|_| {
            Error::new(
                "failed to drain queued post-commit actions",
                ErrorType::Permission,
            )
            .raise()
        })?;
        Ok(std::mem::take(&mut *actions))
    }

    pub(crate) fn absorb_post_commit_actions(
        &self,
        actions: Vec<PostCommitAction>,
    ) -> Result<()> {
        let mut queued = self.post_commit_actions.lock().map_err(|_| {
            Error::new("failed to queue post-commit actions", ErrorType::Permission)
                .raise()
        })?;
        queued.extend(actions);
        Ok(())
    }

    pub fn with_transaction<'a>(
        &self,
        transaction: &'a DatabaseTransaction,
    ) -> ServiceContext<'a> {
        ServiceContext {
            ahead: None,
            nav_group_renders: None,
            rendered_texts: Mutex::default(),
            state: Arc::clone(&self.state),
            transaction,
            request_ctx: self.request_ctx.clone(),
            user_permissions: OnceCell::new(),
            post_commit_actions: Mutex::new(Vec::new()),
            pending_texts: Mutex::new(HashMap::new()),
            uncommitted_text_blocks: Mutex::new(Vec::new()),
            commit_authentication_rejection: AtomicBool::new(false),
            link_graph_read: AtomicBool::new(false),
            cascade_page_query_cache: self.cascade_page_query_cache.clone(),
            read_cache: Mutex::new(TransactionReadCache::default()),
        }
    }

    pub async fn run_post_commit_actions_for_state(
        state: &ServerState,
        actions: PostCommitActions,
    ) -> Result<()> {
        Self::run_post_commit_actions_with_rerender_trust(
            state,
            actions.into_vec(),
            PostCommitRerenderTrust::Public,
        )
        .await
    }

    pub(crate) async fn run_post_commit_actions_for_corpus_finalizer(
        state: &ServerState,
        actions: PostCommitActions,
    ) -> Result<()> {
        Self::run_post_commit_actions_with_rerender_trust(
            state,
            actions.into_vec(),
            PostCommitRerenderTrust::CorpusFinalizer,
        )
        .await
    }

    async fn run_post_commit_actions_with_rerender_trust(
        state: &ServerState,
        actions: Vec<PostCommitAction>,
        rerender_trust: PostCommitRerenderTrust,
    ) -> Result<()> {
        let mut rsmq = Rsmq::clone(&state.rsmq);
        let mut actions = VecDeque::from(actions);
        let mut first_error = None;
        let cascade_page_query_cache = match rerender_trust {
            PostCommitRerenderTrust::Public => {
                Some(Arc::new(Mutex::new(CascadePageQueryCache::default())))
            }
            PostCommitRerenderTrust::CorpusFinalizer => None,
        };

        while let Some(action) = actions.pop_front() {
            let action_result = match action {
                PostCommitAction::PermissionUser { site_id, user_id } => {
                    PermissionCache::invalidate_user_for_state(state, site_id, user_id)
                        .await
                }
                PostCommitAction::PermissionSite { site_id } => {
                    PermissionCache::invalidate_site_for_state(state, site_id).await
                }
                PostCommitAction::PublicContentSite { site_id } => {
                    PublicContentCache::invalidate_site_for_state(state, site_id).await
                }
                PostCommitAction::RerenderPage { id, depth, r#type } => {
                    JobService::queue_job_inner(
                        &mut rsmq,
                        &Job::RerenderPage { id, depth, r#type },
                        None,
                    )
                    .await
                }
                PostCommitAction::RerenderPageImmediate { id, depth, r#type } => {
                    let make_error = || {
                        Error::new(
                            format!(
                                "failed to run immediate rerender for page ID {}",
                                id.page_id
                            ),
                            ErrorType::Page,
                        )
                    };

                    async {
                        let transaction =
                            begin_render_transaction(state).await.or_raise(make_error)?;
                        let ctx = ServiceContext::new(state, &transaction);
                        let ctx = match &cascade_page_query_cache {
                            Some(cache) => ctx.with_cascade_page_query_cache(Arc::clone(cache)),
                            None => ctx,
                        };
                        match rerender_trust {
                            PostCommitRerenderTrust::Public => {
                                PageRevisionService::rerender(&ctx, id, depth, r#type).await
                            }
                            PostCommitRerenderTrust::CorpusFinalizer => {
                                PageRevisionService::rerender_dependent_for_corpus_finalizer(
                                    &ctx, id, depth, r#type,
                                )
                                .await
                            }
                        }
                        .or_raise(make_error)?;
                        let followups =
                            ctx.drain_post_commit_actions_vec().or_raise(make_error)?;
                        transaction.commit().await.or_raise(make_error)?;
                        actions.extend(followups);
                        Ok(())
                    }
                    .await
                }
                PostCommitAction::DeleteTextBlockObjects { filenames } => {
                    async {
                        for filename in filenames {
                            state
                                .s3_tblocks_bucket
                                .delete_object(&filename)
                                .await
                                .or_raise(|| {
                                    Error::new(
                                        format!(
                                            "failed to delete replaced S3 text block '{filename}'"
                                        ),
                                        ErrorType::TextBlock,
                                    )
                                })?;
                        }

                        Ok(())
                    }
                    .await
                }
            };

            // One failed action must not discard the rest: the transaction
            // is already committed, so the remaining cache invalidations
            // and rerender jobs have no other chance to run.
            if let Err(error) = action_result {
                error!("Post-commit action failed: {error}");

                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }

        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub async fn run_post_commit_actions(&self) -> Result<()> {
        let actions = self.drain_post_commit_actions()?;
        Self::run_post_commit_actions_for_state(&self.state, actions).await
    }

    #[inline]
    pub fn request(&self) -> &RequestContext {
        &self.request_ctx
    }

    pub async fn user_permissions(&self) -> Result<&HashSet<Permission<'static>>> {
        self.user_permissions
            .get_or_try_init(|| async {
                let user_id = self.request_ctx.user_id;
                let site_id = self.request_ctx.site_id()?;
                let page_reference = self.request_ctx.page_reference.clone();

                PermissionService::get_permissions_for_user(
                    self,
                    user_id,
                    site_id,
                    page_reference,
                )
                .await
                .or_raise(|| {
                    Error::new("failed to fetch user permissions", ErrorType::Permission)
                })
            })
            .await
    }

    pub async fn user_has_permission(&self, permission: Permission<'_>) -> Result<bool> {
        let user_id = self.request_ctx.user_id;
        let site_id = self.request_ctx.site_id()?;
        let make_error =
            || Error::new("failed to check user permissions", ErrorType::Permission);

        let perms = self.user_permissions().await.or_raise(make_error)?;
        PermissionService::permission_in_set_helper(
            self,
            user_id,
            perms,
            site_id,
            self.request_ctx.page_reference.is_some(),
            permission,
        )
        .await
        .or_raise(make_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Reference;
    use std::borrow::Cow;
    use time::OffsetDateTime;

    #[test]
    fn include_sources_are_revision_scoped_and_bounded_by_batch() {
        let batch = RenderAheadCache::default();
        batch.remember_include_source(1, 2, 3, &Arc::from("{$variable}"));
        assert_eq!(
            batch.include_source(1, 2, Some(3)).as_deref(),
            Some("{$variable}")
        );
        assert_eq!(batch.include_source(1, 2, None), None);
        assert_eq!(batch.include_source(1, 2, Some(4)), None);
        assert_eq!(batch.include_source(1, 3, Some(3)), None);
        assert_eq!(batch.include_source(2, 2, Some(3)), None);
        batch.remember_include_source(1, 2, 4, &Arc::from("x".repeat(64 * 1024 + 1)));
        assert_eq!(batch.include_source(1, 2, Some(4)), None);
        for revision in 5..305 {
            batch.remember_include_source(1, 2, revision, &Arc::from("source"));
        }
        assert_eq!(batch.include_sources.lock().unwrap().len(), 256);
        let next = RenderAheadCache::new(batch.texts.clone());
        assert_eq!(next.include_source(1, 2, Some(3)), None);
    }

    #[tokio::test]
    async fn nav_sources_are_bounded_and_scoped_to_the_resolved_page_and_batch() {
        let batch = RenderAheadCache::default();
        let source = || async { Ok(Some(Arc::from("source"))) };
        let absent = || async { Ok(None) };
        assert!(
            batch
                .nav_source(1, "nav:a", absent())
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            batch
                .nav_source(1, "nav:a", source())
                .await
                .unwrap()
                .is_none()
        );
        for (site, slug) in [(2, "nav:a"), (1, "nav:b")] {
            let (first, second) = tokio::join!(
                batch.nav_source(site, slug, source()),
                batch.nav_source(site, slug, source())
            );
            assert_eq!(first.unwrap().as_deref(), Some("source"));
            assert_eq!(second.unwrap().as_deref(), Some("source"));
            assert_eq!(
                batch
                    .nav_source(site, slug, absent())
                    .await
                    .unwrap()
                    .as_deref(),
                Some("source")
            );
        }
        let large = async { Ok(Some(Arc::from("a".repeat(128 * 1024 + 1)))) };
        batch.nav_source(3, "big", large).await.unwrap();
        assert!(
            batch
                .nav_source(3, "big", absent())
                .await
                .unwrap()
                .is_none()
        );
        for i in 0..100 {
            batch.nav_source(i, "other", source()).await.unwrap();
        }
        assert_eq!(batch.nav_sources.lock().unwrap().len(), 64);
        let next = RenderAheadCache::new(batch.texts.clone());
        assert!(
            next.nav_source(1, "nav:a", source())
                .await
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn render_text_cache_bounds_entries_and_refreshes_reads() {
        let mut cache = RenderTextCache::default();
        for key in [1, 2, 1] {
            cache.insert_bounded([key; 16], Arc::from("x"), 258);
        }
        assert_eq!(cache.bytes, 258);
        assert_eq!(cache.get(&[2; 16]).as_deref(), Some("x"));
        cache.insert_bounded([3; 16], Arc::from("z"), 258);
        assert_eq!(cache.get(&[1; 16]), None);
        assert_eq!(cache.get(&[2; 16]).as_deref(), Some("x"));
        assert_eq!(cache.get(&[3; 16]).as_deref(), Some("z"));
    }

    #[test]
    fn render_batches_share_text_but_refresh_template_misses() {
        let first = RenderAheadCache::default();
        let key = (1, String::from("news:_template"));
        first.templates.lock().unwrap().insert(key.clone(), None);
        first
            .texts
            .lock()
            .unwrap()
            .insert([1; 16], Arc::from("body"));
        let next = RenderAheadCache::new(Arc::clone(&first.texts));
        assert_eq!(next.templates.lock().unwrap().get(&key), None);
        assert_eq!(
            next.texts.lock().unwrap().get(&[1; 16]).as_deref(),
            Some("body")
        );
    }

    fn nav_cache_key(
        site_id: i64,
        scope: NavRenderScope,
        wikitext: &[u8],
        settings_key: &str,
    ) -> NavRenderCacheKey {
        NavRenderCacheKey {
            site_id,
            scope,
            wikitext_hash: crate::hash::k12_hash(wikitext),
            settings_key: settings_key.to_owned(),
        }
    }

    #[test]
    fn static_nav_render_cache_reuses_hash_and_styles_for_matching_key() {
        let cache = RenderAheadCache::default();
        let key = nav_cache_key(7, NavRenderScope::TopNav, b"static nav", "settings");
        let entry = CachedNavRender {
            compiled_hash: crate::hash::k12_hash(b"<nav>static</nav>"),
            styles: vec![".top-bar { color: red; }".to_owned()],
        };
        cache.publish_nav_renders(HashMap::from([(key.clone(), entry.clone())]));

        for _page in ["first", "second"] {
            let cached = cache
                .cached_nav_render(&key)
                .expect("static nav should hit cache across pages");
            assert_eq!(cached, entry);
            assert_eq!(cached.compiled_hash, entry.compiled_hash);
            assert_eq!(cached.styles, entry.styles);
        }

        for miss in [
            nav_cache_key(8, NavRenderScope::TopNav, b"static nav", "settings"),
            nav_cache_key(7, NavRenderScope::SideNav, b"static nav", "settings"),
            nav_cache_key(7, NavRenderScope::TopNav, b"other nav", "settings"),
            nav_cache_key(7, NavRenderScope::TopNav, b"static nav", "other"),
        ] {
            assert_eq!(cache.cached_nav_render(&miss), None);
        }
    }

    #[test]
    fn nav_page_independence_is_cached_per_key() {
        let cache = RenderAheadCache::default();
        let key = nav_cache_key(7, NavRenderScope::SideNav, b"nav", "settings");
        assert_eq!(cache.nav_page_independence(&key), None);
        cache.cache_nav_page_independence(key.clone(), false);
        assert_eq!(cache.nav_page_independence(&key), Some(false));
        let other = nav_cache_key(7, NavRenderScope::TopNav, b"nav", "settings");
        assert_eq!(cache.nav_page_independence(&other), None);
    }

    fn session_model() -> SessionModel {
        SessionModel {
            session_token: str!("token"),
            user_id: 42,
            created_at: OffsetDateTime::UNIX_EPOCH,
            expires_at: OffsetDateTime::UNIX_EPOCH,
            ip_address: "127.0.0.1".parse().expect("test IP"),
            user_agent: str!("test"),
            restricted: false,
            mfa_failed_attempts: 0,
        }
    }

    #[test]
    fn request_context_accessors_return_present_values() {
        let context = RequestContext {
            session: Some(session_model()),
            user_id: Some(42),
            site_id: Some(7),
            page_reference: Some(Reference::Slug(Cow::Borrowed("page"))),
        };

        assert_eq!(context.user_session().unwrap().session_token, "token");
        assert_eq!(context.user_id().unwrap(), 42);
        assert_eq!(context.site_id().unwrap(), 7);
        assert_eq!(
            context.page_reference().unwrap(),
            &Reference::Slug(Cow::Borrowed("page")),
        );
    }

    #[test]
    fn request_context_accessors_reject_absent_values() {
        let context = RequestContext::default();

        assert!(context.user_session().is_err());
        assert!(context.user_id().is_err());
        assert!(context.site_id().is_err());
        assert!(context.page_reference().is_err());
    }

    #[test]
    fn text_block_cleanup_action_carries_exact_filenames() {
        let action = PostCommitAction::delete_text_block_objects(vec![
            str!("page-42_code_1.blk"),
            str!("page-42_html_1.blk"),
        ]);

        match action {
            Some(PostCommitAction::DeleteTextBlockObjects { filenames }) => {
                assert_eq!(filenames, ["page-42_code_1.blk", "page-42_html_1.blk"]);
            }
            other => panic!("expected a DeleteTextBlockObjects action, got {other:?}"),
        }
    }

    #[test]
    fn text_block_cleanup_action_empty_filenames_queue_nothing() {
        let action = PostCommitAction::delete_text_block_objects(Vec::new());

        assert!(action.is_none());
    }
}
