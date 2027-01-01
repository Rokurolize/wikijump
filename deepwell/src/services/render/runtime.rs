/*
 * services/render/runtime.rs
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

use super::include_attachment_owners::AttachmentProvenanceRegistry;
use super::include_resolution::IncludeTarget;
use super::runtime_page_queries::{
    ViewableCountPagesRows, ViewableListPagesRows, find_viewable_count_pages_rows,
    find_viewable_count_pages_rows_with_options, find_viewable_list_pages_rows,
};
use super::service::site_matches_wikidot_slug;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::hash::TextHash;
use crate::models::page::{self, Entity as Page};
use crate::models::site::Model as SiteModel;
use crate::services::page::exclude_foreign_snapshots;
use crate::services::page_query::{PageQuery, PageQueryScoreFilterCache};
use crate::services::page_revision::GetPageRevision;
use crate::services::permission::PermissionService;
use crate::services::{
    PageRevisionService, PageService, ServiceContext, SiteService, TextService,
};
use crate::types::{PageRevisionType, Reference};
use crate::utils::trim_default;
use ftml::data::PageRef;
use ftml::includes::IncludeRef;
use ftml::{self};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseBackend, EntityTrait, QueryFilter,
    Statement,
};
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex};

#[derive(Debug)]
pub(super) struct RenderRuntime<'context, Context> {
    ctx: &'context Context,
    viewer_user_id: Option<i64>,
}

impl<'context, Context> RenderRuntime<'context, Context> {
    pub(super) fn new(ctx: &'context Context) -> Self {
        Self {
            ctx,
            viewer_user_id: None,
        }
    }
}

impl<'context, 'transaction> RenderRuntime<'context, ServiceContext<'transaction>> {
    pub(super) fn for_viewer(
        ctx: &'context ServiceContext<'transaction>,
        viewer_user_id: Option<i64>,
    ) -> Self {
        Self {
            ctx,
            viewer_user_id,
        }
    }

    pub(super) async fn find_viewable_list_pages_rows(
        &self,
        query: PageQuery<'_>,
        target_count: usize,
        permission_cache: &mut BTreeMap<(i64, Option<i64>), bool>,
        score_filter_cache: Option<&mut PageQueryScoreFilterCache>,
    ) -> Result<ViewableListPagesRows> {
        find_viewable_list_pages_rows(
            self.ctx,
            self.viewer_user_id,
            query,
            target_count,
            permission_cache,
            score_filter_cache,
        )
        .await
    }

    pub(super) async fn find_viewable_count_pages_rows(
        &self,
        query: PageQuery<'_>,
        target_count: usize,
        permission_cache: &mut BTreeMap<(i64, Option<i64>), bool>,
    ) -> Result<ViewableCountPagesRows> {
        find_viewable_count_pages_rows(
            self.ctx,
            self.viewer_user_id,
            query,
            target_count,
            permission_cache,
        )
        .await
    }

    pub(super) async fn find_viewable_count_pages_rows_unordered(
        &self,
        query: PageQuery<'_>,
        target_count: usize,
        permission_cache: &mut BTreeMap<(i64, Option<i64>), bool>,
    ) -> Result<ViewableCountPagesRows> {
        find_viewable_count_pages_rows_with_options(
            self.ctx,
            self.viewer_user_id,
            query,
            target_count,
            permission_cache,
            true,
        )
        .await
    }
}

pub(super) trait IncludeLookup: Sync {
    fn prefetch_include_sources(
        self,
        current_site_id: i64,
        includes: &[IncludeRef<'_>],
        targets: &[IncludeTarget],
        imported_source_site: Option<&str>,
        cache: &mut IncludeSourceCache,
    ) -> impl Future<Output = Result<()>> + Send;

    fn fetch_include_source(
        self,
        current_site_id: i64,
        current_site_slug: &str,
        page_ref: &PageRef,
        revision: Option<i32>,
        imported_source_site: Option<&str>,
        cache: &mut IncludeSourceCache,
    ) -> impl Future<Output = Result<IncludeFetchOutcome>> + Send;
}

impl<'context, 'transaction: 'context, Runtime> IncludeLookup for Runtime
where
    Runtime: std::ops::Deref<Target = RenderRuntime<'context, ServiceContext<'transaction>>>
        + Send
        + Sync,
{
    async fn prefetch_include_sources(
        self,
        current_site_id: i64,
        includes: &[IncludeRef<'_>],
        targets: &[IncludeTarget],
        imported_source_site: Option<&str>,
        cache: &mut IncludeSourceCache,
    ) -> Result<()> {
        if imported_source_site.is_some() {
            return Ok(());
        }
        let mut page_slugs = Vec::new();
        let mut seen = BTreeMap::new();
        let local_site = self
            .ctx
            .render_ahead_cache()
            .and_then(|_| self.ctx.cached_site_by_id(current_site_id));
        for (index, include) in includes.iter().enumerate() {
            if targets
                .get(index)
                .is_some_and(|target| target.revision.is_some())
                || include.revision().is_some()
            {
                continue;
            }
            if let Some(site_slug) = include.page_ref().site()
                && !local_site
                    .as_ref()
                    .is_some_and(|site| site_matches_wikidot_slug(site, site_slug))
            {
                continue;
            }
            let page_slug = trim_default(include.page_ref().page()).to_owned();
            if cache.get(current_site_id, &page_slug, None).is_none()
                && seen.insert(page_slug.clone(), ()).is_none()
            {
                page_slugs.push(page_slug);
            }
        }
        if page_slugs.is_empty() {
            return Ok(());
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to prefetch {} include sources in site ID {}",
                    page_slugs.len(),
                    current_site_id,
                ),
                ErrorType::Page,
            )
        };
        let pages = Page::find()
            .filter(
                Condition::all()
                    .add(page::Column::SiteId.eq(current_site_id))
                    .add(sea_query::Expr::cust_with_values(
                        "page.slug = ANY($1::text[])",
                        [page_slugs.clone()],
                    ))
                    .add(page::Column::DeletedAt.is_null())
                    .add(exclude_foreign_snapshots(current_site_id)),
            )
            .all(self.ctx.transaction())
            .await
            .or_raise(make_error)?;
        let pages_by_slug = pages
            .into_iter()
            .map(|page| (page.slug.clone(), page))
            .collect::<HashMap<_, _>>();
        let mut viewable = Vec::new();
        for page_slug in &page_slugs {
            let Some(page) = pages_by_slug.get(page_slug) else {
                cache.insert_source(current_site_id, page_slug, None);
                continue;
            };
            let can_view =
                PermissionService::check_user_can_view_page(self.ctx, None, page).await?
                    && !page.source_restricted;
            if !can_view {
                cache.insert_source(current_site_id, page_slug, None);
                continue;
            }
            if let Some(inflight) = cache.inflight_include_source.as_ref()
                && inflight.site_id == current_site_id
                && inflight.page_id == page.page_id
            {
                cache.insert_source(
                    current_site_id,
                    page_slug,
                    Some(Arc::clone(&inflight.wikitext)),
                );
                continue;
            }
            if let Some(source) = self.ctx.render_ahead_cache().and_then(|batch| {
                batch.include_source(
                    current_site_id,
                    page.page_id,
                    page.latest_revision_id,
                )
            }) {
                cache.insert_source(current_site_id, page_slug, Some(source));
                continue;
            }
            viewable.push((page_slug.clone(), page.page_id));
        }
        let page_ids = viewable
            .iter()
            .map(|(_, page_id)| *page_id)
            .collect::<Vec<_>>();
        let wikitext = PageRevisionService::get_wikitext_optional_batch(
            self.ctx,
            current_site_id,
            &page_ids,
        )
        .await?;
        for (page_slug, page_id) in viewable {
            cache.insert_source(
                current_site_id,
                &page_slug,
                wikitext.get(&page_id).cloned().flatten(),
            );
        }
        Ok(())
    }

    async fn fetch_include_source(
        self,
        current_site_id: i64,
        current_site_slug: &str,
        page_ref: &PageRef,
        revision: Option<i32>,
        imported_source_site: Option<&str>,
        cache: &mut IncludeSourceCache,
    ) -> Result<IncludeFetchOutcome> {
        match page_ref.site() {
            Some(site_slug) if site_slug != current_site_slug => {
                let current_site = cache
                    .get_site_by_id_or_try_insert_with(current_site_id, || async {
                        SiteService::get_optional(
                            self.ctx,
                            Reference::Id(current_site_id),
                        )
                        .await
                        .or_raise(|| {
                            Error::new(
                                format!(
                                    "failed to get current include site ID {current_site_id}"
                                ),
                                ErrorType::Site,
                            )
                        })
                    })
                    .await?;
                let current_site_matches = current_site
                    .as_ref()
                    .is_some_and(|site| site_matches_wikidot_slug(site, site_slug));

                if current_site_matches {
                    let source = self
                        .fetch_include_source_from_site(
                            current_site_id,
                            current_site_slug,
                            page_ref.page(),
                            revision,
                            cache,
                        )
                        .await?;
                    if revision.is_some() || source.is_some() {
                        return Ok(match source {
                            Some(source) => IncludeFetchOutcome::Found(source),
                            None => IncludeFetchOutcome::PageMissing,
                        });
                    }
                }

                let Some(site) = cache
                    .get_site_by_slug_or_try_insert_with(site_slug, || async {
                        SiteService::get_optional(self.ctx, Reference::from(site_slug))
                            .await
                            .or_raise(|| {
                                Error::new(
                                    format!("failed to get include site '{site_slug}'"),
                                    ErrorType::Site,
                                )
                            })
                    })
                    .await?
                else {
                    if revision.is_some() {
                        return Ok(IncludeFetchOutcome::PageMissing);
                    }
                    return Ok(
                        match self
                            .fetch_imported_cross_site_source(
                                current_site_id,
                                current_site_slug,
                                site_slug,
                                page_ref.page(),
                                cache,
                            )
                            .await?
                        {
                            Some(source) => IncludeFetchOutcome::Found(source),
                            None => IncludeFetchOutcome::SiteMissing,
                        },
                    );
                };

                if site.block_cross_site_includes {
                    return Ok(IncludeFetchOutcome::PageMissing);
                }

                Ok(
                    match self
                        .fetch_include_source_from_site(
                            site.site_id,
                            &site.slug,
                            page_ref.page(),
                            revision,
                            cache,
                        )
                        .await?
                    {
                        Some(source) => IncludeFetchOutcome::Found(source),
                        None => IncludeFetchOutcome::PageMissing,
                    },
                )
            }
            _ => {
                if revision.is_some()
                    && page_ref.site().is_none()
                    && imported_source_site.is_some()
                {
                    return Ok(IncludeFetchOutcome::PageMissing);
                }
                if page_ref.site().is_none()
                    && let Some(source_site) = imported_source_site
                    && let Some(source) = self
                        .fetch_imported_cross_site_source(
                            current_site_id,
                            current_site_slug,
                            source_site,
                            page_ref.page(),
                            cache,
                        )
                        .await?
                {
                    return Ok(IncludeFetchOutcome::Found(source));
                }

                Ok(
                    match self
                        .fetch_include_source_from_site(
                            current_site_id,
                            current_site_slug,
                            page_ref.page(),
                            revision,
                            cache,
                        )
                        .await?
                    {
                        Some(source) => IncludeFetchOutcome::Found(source),
                        None => IncludeFetchOutcome::PageMissing,
                    },
                )
            }
        }
    }
}

impl RenderRuntime<'_, ServiceContext<'_>> {
    async fn find_imported_snapshot_match(
        &self,
        current_site_id: i64,
        source_site_slug: &str,
        source_fullname: &str,
    ) -> Result<Option<SnapshotMatchedPageId>> {
        let statement = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r#"
                SELECT page.page_id
                FROM wikidot_page_snapshot AS snapshot
                JOIN page ON page.page_id = snapshot.page_id
                WHERE page.site_id = $1
                  AND snapshot.source_site = $2
                  AND snapshot.source_fullname = $3
                  AND page.deleted_at IS NULL
            "#,
            [
                current_site_id.into(),
                source_site_slug.to_owned().into(),
                source_fullname.to_owned().into(),
            ],
        );
        self.ctx
            .transaction()
            .query_one_raw(statement)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to resolve imported include {source_site_slug}:{source_fullname}"
                    ),
                    ErrorType::DatabaseQuery,
                )
            })?
            .map(|row| row.try_get::<i64>("", "page_id"))
            .transpose()
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to read imported include {source_site_slug}:{source_fullname}"
                    ),
                    ErrorType::DatabaseQuery,
                )
            })
            .map(|page_id| page_id.map(SnapshotMatchedPageId))
    }

    async fn fetch_imported_cross_site_source(
        &self,
        current_site_id: i64,
        current_site_slug: &str,
        source_site_slug: &str,
        source_page_slug: &str,
        cache: &mut IncludeSourceCache,
    ) -> Result<Option<AuthorizedIncludeSource>> {
        let source_page_slug = trim_default(source_page_slug);
        let cache_key = (
            current_site_id,
            source_site_slug.to_owned(),
            source_page_slug.to_owned(),
        );
        if let Some(cached) = cache.imported_cross_site_sources.get(&cache_key) {
            return Ok(cached.as_ref().map(|wikitext| {
                AuthorizedIncludeSource::snapshot_matched(
                    current_site_slug.to_owned(),
                    source_page_slug.to_owned(),
                    wikitext.clone(),
                    source_site_slug.to_owned(),
                )
            }));
        }

        let mut snapshot_match = self
            .find_imported_snapshot_match(
                current_site_id,
                source_site_slug,
                source_page_slug,
            )
            .await?;
        if snapshot_match.is_none() {
            for alternate in alternate_source_fullnames(source_page_slug) {
                snapshot_match = self
                    .find_imported_snapshot_match(
                        current_site_id,
                        source_site_slug,
                        &alternate,
                    )
                    .await?;
                if snapshot_match.is_some() {
                    break;
                }
            }
        }

        let Some(snapshot_match) = snapshot_match else {
            cache.imported_cross_site_sources.insert(cache_key, None);
            return Ok(None);
        };
        let page_id = snapshot_match.page_id();
        let Some(page) = PageService::get_optional_including_foreign_snapshots(
            self.ctx,
            current_site_id,
            Reference::Id(page_id),
        )
        .await?
        else {
            cache.imported_cross_site_sources.insert(cache_key, None);
            return Ok(None);
        };

        let can_view = PermissionService::check_user_can_view_page(self.ctx, None, &page)
            .await?
            && !page.source_restricted;
        if !can_view {
            cache.imported_cross_site_sources.insert(cache_key, None);
            return Ok(None);
        }

        let wikitext = if let Some(inflight) = cache.inflight_include_source.as_ref()
            && inflight.site_id == current_site_id
            && inflight.page_id == page_id
        {
            Some(Arc::clone(&inflight.wikitext))
        } else {
            self.load_include_source(&page).await?
        };
        let Some(wikitext) = wikitext else {
            cache.imported_cross_site_sources.insert(cache_key, None);
            return Ok(None);
        };

        cache
            .imported_cross_site_sources
            .insert(cache_key, Some(wikitext.clone()));
        Ok(Some(AuthorizedIncludeSource::snapshot_matched(
            current_site_slug.to_owned(),
            source_page_slug.to_owned(),
            wikitext,
            source_site_slug.to_owned(),
        )))
    }

    async fn load_include_source(&self, page: &page::Model) -> Result<Option<Arc<str>>> {
        if let Some(batch) = self.ctx.render_ahead_cache() {
            if let Some(source) =
                batch.include_source(page.site_id, page.page_id, page.latest_revision_id)
            {
                return Ok(Some(source));
            }
            return PageRevisionService::load_ahead_include_source(
                self.ctx,
                page.site_id,
                page.page_id,
                batch,
            )
            .await;
        }
        PageRevisionService::get_wikitext_optional(
            self.ctx,
            page.site_id,
            Reference::Id(page.page_id),
        )
        .await
        .map(|wikitext| wikitext.map(Arc::from))
    }

    async fn fetch_include_source_from_site(
        &self,
        site_id: i64,
        site_slug: &str,
        page_slug: &str,
        revision: Option<i32>,
        cache: &mut IncludeSourceCache,
    ) -> Result<Option<AuthorizedIncludeSource>> {
        let inflight_include_source = cache.inflight_include_source.clone();
        let wikitext = cache
            .get_or_try_insert_with(site_id, page_slug, revision, || async {
                let page_ref = Reference::from(page_slug);
                let Some(page) =
                    PageService::get_optional(self.ctx, site_id, page_ref.clone())
                        .await?
                else {
                    return Ok(None);
                };

                let can_view =
                    PermissionService::check_user_can_view_page(self.ctx, None, &page)
                        .await?
                        && !page.source_restricted;
                if !can_view {
                    return Ok(None);
                }

                if let Some(revision_number) = revision {
                    if page.history_restricted {
                        return Ok(None);
                    }
                    let Some(target) = PageRevisionService::get_optional(
                        self.ctx,
                        GetPageRevision {
                            site_id,
                            page_id: page.page_id,
                            revision_number,
                        },
                    )
                    .await?
                    else {
                        return Ok(None);
                    };
                    let hidden =
                        PageRevisionService::parse_hidden_fields(&target.hidden)?;
                    if target.revision_type == PageRevisionType::Delete
                        || hidden.wikitext
                        || hidden.compiled
                    {
                        return Ok(None);
                    }
                    return TextService::get_optional(self.ctx, &target.wikitext_hash)
                        .await
                        .map(|wikitext| wikitext.map(Arc::from));
                }

                if let Some(inflight) = inflight_include_source.as_ref()
                    && inflight.site_id == site_id
                    && inflight.page_id == page.page_id
                {
                    return Ok(Some(Arc::clone(&inflight.wikitext)));
                }

                self.load_include_source(&page).await
            })
            .await?;

        Ok(wikitext.map(|wikitext| {
            AuthorizedIncludeSource::view_checked(
                site_slug.to_owned(),
                trim_default(page_slug).to_owned(),
                wikitext,
            )
        }))
    }
}

#[derive(Debug, Clone, Copy)]
struct SnapshotMatchedPageId(i64);

impl SnapshotMatchedPageId {
    fn page_id(self) -> i64 {
        self.0
    }
}

#[derive(Debug, Clone)]
pub(super) struct InFlightIncludeSource {
    pub(super) site_id: i64,
    pub(super) page_id: i64,
    pub(super) wikitext: Arc<str>,
}

/// How an include fetch ended: the source was found, the page is missing
/// on a site that exists, or the named site itself does not exist.
pub(super) enum IncludeFetchOutcome {
    Found(AuthorizedIncludeSource),
    PageMissing,
    SiteMissing,
}

#[derive(Debug)]
pub(super) struct AuthorizedIncludeSource {
    pub(super) site_slug: String,
    pub(super) page_slug: String,
    pub(super) wikitext: Arc<str>,
    pub(super) source_site: Option<String>,
}

impl AuthorizedIncludeSource {
    fn view_checked(site_slug: String, page_slug: String, wikitext: Arc<str>) -> Self {
        Self {
            site_slug,
            page_slug,
            wikitext,
            source_site: None,
        }
    }

    fn snapshot_matched(
        site_slug: String,
        page_slug: String,
        wikitext: Arc<str>,
        source_site: String,
    ) -> Self {
        Self {
            site_slug,
            page_slug,
            wikitext,
            source_site: Some(source_site),
        }
    }

    #[cfg(test)]
    pub(super) fn for_test(
        site_slug: String,
        page_slug: String,
        wikitext: impl Into<Arc<str>>,
        source_site: Option<String>,
    ) -> Self {
        Self {
            site_slug,
            page_slug,
            wikitext: wikitext.into(),
            source_site,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum IncludeSourceCacheEntry {
    Available(Arc<str>),
    Unavailable,
}

#[derive(Debug, Clone)]
pub(super) struct CachedIncludeExpansion {
    pub(super) wikitext: String,
    pub(super) included_pages: Vec<PageRef>,
    pub(super) expanded_include_count: usize,
}

#[derive(Debug, Clone, Default)]
pub(super) struct SharedExpandedIncludeCache {
    entries: Arc<Mutex<HashMap<TextHash, CachedIncludeExpansion>>>,
}

impl SharedExpandedIncludeCache {
    fn get(&self, key: &TextHash) -> Option<CachedIncludeExpansion> {
        self.entries
            .lock()
            .expect("expanded include cache mutex poisoned")
            .get(key)
            .cloned()
    }

    fn insert(&self, key: TextHash, value: CachedIncludeExpansion) {
        self.entries
            .lock()
            .expect("expanded include cache mutex poisoned")
            .insert(key, value);
    }
}

#[derive(Debug, Default)]
pub(super) struct IncludeSourceCache {
    pub(super) inflight_include_source: Option<InFlightIncludeSource>,
    sources_by_site:
        HashMap<(i64, Option<i32>), HashMap<String, IncludeSourceCacheEntry>>,
    imported_cross_site_sources: HashMap<(i64, String, String), Option<Arc<str>>>,
    sites_by_id: HashMap<i64, Option<SiteModel>>,
    sites_by_slug: HashMap<String, Option<SiteModel>>,
    pub(super) expanded_includes: SharedExpandedIncludeCache,
    pub(super) attachment_provenance: AttachmentProvenanceRegistry,
}

impl IncludeSourceCache {
    pub(super) fn expanded_include(
        &self,
        key: &TextHash,
    ) -> Option<CachedIncludeExpansion> {
        self.expanded_includes.get(key)
    }

    pub(super) fn cache_expanded_include(
        &mut self,
        key: TextHash,
        value: CachedIncludeExpansion,
    ) {
        self.expanded_includes.insert(key, value);
    }

    fn insert_source(
        &mut self,
        site_id: i64,
        page_slug: &str,
        wikitext: Option<Arc<str>>,
    ) {
        let entry = match wikitext {
            Some(wikitext) => IncludeSourceCacheEntry::Available(wikitext),
            None => IncludeSourceCacheEntry::Unavailable,
        };
        self.sources_by_site
            .entry((site_id, None))
            .or_default()
            .insert(trim_default(page_slug).to_owned(), entry);
    }

    fn get(
        &self,
        site_id: i64,
        page_slug: &str,
        revision: Option<i32>,
    ) -> Option<&IncludeSourceCacheEntry> {
        self.sources_by_site
            .get(&(site_id, revision))
            .and_then(|sources| sources.get(page_slug))
    }

    pub(super) async fn get_or_try_insert_with<F, Fut>(
        &mut self,
        site_id: i64,
        page_slug: &str,
        revision: Option<i32>,
        load: F,
    ) -> Result<Option<Arc<str>>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Option<Arc<str>>>>,
    {
        let page_slug = trim_default(page_slug);
        if let Some(entry) = self.get(site_id, page_slug, revision) {
            return Ok(match entry {
                IncludeSourceCacheEntry::Available(wikitext) => {
                    Some(Arc::clone(wikitext))
                }
                IncludeSourceCacheEntry::Unavailable => None,
            });
        }

        let wikitext = load().await?;
        let entry = match &wikitext {
            Some(wikitext) => IncludeSourceCacheEntry::Available(Arc::clone(wikitext)),
            None => IncludeSourceCacheEntry::Unavailable,
        };
        self.sources_by_site
            .entry((site_id, revision))
            .or_default()
            .insert(page_slug.to_owned(), entry);
        Ok(wikitext)
    }

    pub(super) async fn get_site_by_id_or_try_insert_with<F, Fut>(
        &mut self,
        site_id: i64,
        load: F,
    ) -> Result<Option<SiteModel>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Option<SiteModel>>>,
    {
        if let Some(site) = self.sites_by_id.get(&site_id) {
            return Ok(site.clone());
        }

        let site = load().await?;
        self.sites_by_id.insert(site_id, site.clone());
        Ok(site)
    }

    pub(super) async fn get_site_by_slug_or_try_insert_with<F, Fut>(
        &mut self,
        site_slug: &str,
        load: F,
    ) -> Result<Option<SiteModel>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Option<SiteModel>>>,
    {
        if let Some(site) = self.sites_by_slug.get(site_slug) {
            return Ok(site.clone());
        }

        let site = load().await?;
        self.sites_by_slug
            .insert(site_slug.to_owned(), site.clone());
        Ok(site)
    }
}

pub(super) fn alternate_source_fullnames(page_slug: &str) -> Vec<String> {
    let Some(last_colon) = page_slug.rfind(':') else {
        return Vec::new();
    };
    let (head, tail) = page_slug.split_at(last_colon);
    let dash_count = head.bytes().filter(|byte| *byte == b'-').count();
    if dash_count == 0 || dash_count > 7 {
        return Vec::new();
    }

    let mut masks: Vec<u32> = (1..(1u32 << dash_count)).collect();
    masks.sort_by_key(|mask| (mask.count_ones(), *mask));
    masks
        .into_iter()
        .map(|mask| {
            let mut alternate = String::with_capacity(page_slug.len());
            let mut dash_ordinal = 0;
            for ch in head.chars() {
                if ch == '-' {
                    let flip = mask & (1u32 << dash_ordinal) != 0;
                    dash_ordinal += 1;
                    alternate.push(if flip { ':' } else { '-' });
                } else {
                    alternate.push(ch);
                }
            }
            alternate.push_str(tail);
            alternate
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::text;
    use crate::services::context::RenderAheadCache;
    use crate::services::context::test_state::{
        sample_page, sample_revision, state_with_redis_reply,
    };
    use crate::services::render::wikidot_site;
    use crate::types::{Action, Permission, Resource};
    use sea_orm::{DbBackend, MockDatabase, TransactionTrait, Value};
    use std::collections::HashSet;

    fn deferred_runtime()
    -> std::sync::LazyLock<RenderRuntime<'static, ServiceContext<'static>>> {
        std::sync::LazyLock::new(|| {
            panic!("include lookup requested the service context")
        })
    }

    #[tokio::test]
    #[should_panic(expected = "include lookup requested the service context")]
    async fn uncached_foreign_revision_requires_a_site_lookup() {
        let page = PageRef::parse_include(":other:part:group:cell").unwrap();
        let mut cache = IncludeSourceCache::default();
        cache.sites_by_id.insert(1, None);
        let _ = deferred_runtime()
            .fetch_include_source(1, "home", &page, Some(3), Some("origin"), &mut cache)
            .await;
    }

    #[tokio::test]
    async fn cached_missing_site_skips_foreign_revision_lookup() {
        let mut cache = IncludeSourceCache::default();
        cache.sites_by_id.insert(1, None);
        cache.sites_by_slug.insert("other".to_owned(), None);
        let page = PageRef::parse_include(":other:part:group:cell").unwrap();
        let includes = [IncludeRef::page_only(page.clone())];
        deferred_runtime()
            .prefetch_include_sources(1, &includes, &[], Some("origin"), &mut cache)
            .await
            .unwrap();
        let outcome = deferred_runtime()
            .fetch_include_source(1, "home", &page, Some(3), Some("origin"), &mut cache)
            .await
            .unwrap();
        assert!(matches!(outcome, IncludeFetchOutcome::PageMissing));
        assert!(cache.sources_by_site.is_empty());
        assert!(cache.imported_cross_site_sources.is_empty());
    }

    #[test]
    fn multi_colon_include_page_ref_normalizes_away_from_the_stored_fullname() {
        let page_ref =
            PageRef::parse_include(":smlt:component:aers:classification-stuff")
                .expect("include target parses");
        assert_eq!(page_ref.site(), Some("smlt"));
        assert_eq!(page_ref.page(), "component-aers:classification-stuff");
        assert_eq!(
            alternate_source_fullnames(page_ref.page()),
            ["component:aers:classification-stuff"],
        );

        let page_ref =
            PageRef::parse_include(":scp.avn.sh:component:aers:classification-stuff")
                .expect("include target parses");
        assert_eq!(page_ref.site(), Some("scp.avn.sh"));
        assert_eq!(
            alternate_source_fullnames(page_ref.page()),
            ["component:aers:classification-stuff"],
        );
    }

    #[test]
    fn alternate_source_fullnames_only_rebuilds_pre_colon_segments() {
        assert!(alternate_source_fullnames("metodologia").is_empty());
        assert!(alternate_source_fullnames("component:license-box").is_empty());
        assert_eq!(
            alternate_source_fullnames("alpha-beta-gamma:delta"),
            [
                "alpha:beta-gamma:delta",
                "alpha-beta:gamma:delta",
                "alpha:beta:gamma:delta",
            ],
        );
        assert_eq!(
            alternate_source_fullnames("art-scp-5125:the-gourmand"),
            [
                "art:scp-5125:the-gourmand",
                "art-scp:5125:the-gourmand",
                "art:scp:5125:the-gourmand",
            ],
        );
    }

    fn stored_page(page_id: i64, slug: &str) -> page::Model {
        page::Model {
            page_id,
            slug: slug.to_owned(),
            latest_revision_id: Some(page_id * 2),
            ..sample_page()
        }
    }

    fn row<const N: usize>(columns: [Value; N]) -> BTreeMap<String, Value> {
        columns
            .into_iter()
            .enumerate()
            .map(|(index, value)| (index.to_string(), value))
            .collect()
    }

    fn inflight(page_id: i64) -> InFlightIncludeSource {
        InFlightIncludeSource {
            site_id: 1,
            page_id,
            wikitext: "draft".into(),
        }
    }

    /// Runs `load` for an anonymous viewer whom the permission cache allows to
    /// view every page.
    async fn with_sources<T>(
        database: MockDatabase,
        batch: Option<&Arc<RenderAheadCache>>,
        load: impl AsyncFnOnce(&RenderRuntime<'_, ServiceContext<'_>>) -> T,
    ) -> T {
        let database = database.into_connection();
        let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let mut ctx = ServiceContext::new(&state, &transaction);
        if let Some(batch) = batch {
            ctx = ctx.with_render_ahead_cache(Arc::clone(batch));
        }
        ctx.cache_user_permissions_without_page_roles(
            None,
            1,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }]),
        );
        load(&RenderRuntime::new(&ctx)).await
    }

    #[tokio::test]
    async fn prefetched_includes_share_the_draft_and_the_batch_source() {
        let policy = || [row([Value::from("open")])];
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[stored_page(10, "draft"), stored_page(11, "other")]])
            .append_query_results([policy()])
            .append_query_results([policy()])
            .append_query_results([[row([
                Value::from(11_i64),
                Value::from(22_i64),
                Value::from("other text"),
            ])]]);
        let batch = Arc::new(RenderAheadCache::default());
        let mut cache = IncludeSourceCache {
            inflight_include_source: Some(inflight(10)),
            ..Default::default()
        };
        let includes = ["draft", "other"]
            .map(|slug| IncludeRef::page_only(PageRef::page_only(slug)));
        with_sources(database, Some(&batch), async |runtime| {
            runtime
                .prefetch_include_sources(1, &includes, &[], None, &mut cache)
                .await
                .unwrap();
        })
        .await;

        let mut prefetched = Vec::new();
        for slug in ["draft", "other"] {
            let source = cache
                .get_or_try_insert_with(1, slug, None, || async { Ok(None) })
                .await
                .unwrap();
            prefetched.push(source.unwrap());
        }
        let draft = &cache.inflight_include_source.as_ref().unwrap().wikitext;
        assert!(Arc::ptr_eq(&prefetched[0], draft));
        assert_eq!(&*prefetched[1], "other text");
        let shared = batch.include_source(1, 11, Some(22)).unwrap();
        assert!(Arc::ptr_eq(&prefetched[1], &shared));
    }

    #[tokio::test]
    async fn a_batch_loads_each_include_source_once() {
        let policy = || [row([Value::from("open")])];
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[stored_page(11, "other")]])
            .append_query_results([policy()])
            .append_query_results([[row([
                Value::from(22_i64),
                Value::from("other text"),
            ])]])
            .append_query_results([[stored_page(11, "other")]])
            .append_query_results([policy()]);
        let batch = Arc::new(RenderAheadCache::default());
        with_sources(database, Some(&batch), async |runtime| {
            let mut sources = Vec::new();
            for _ in 0..2 {
                let mut cache = IncludeSourceCache::default();
                let source = runtime
                    .fetch_include_source_from_site(
                        1, "scp-wiki", "other", None, &mut cache,
                    )
                    .await
                    .unwrap();
                sources.push(source.unwrap().wikitext);
            }
            assert_eq!(&*sources[0], "other text");
            assert!(Arc::ptr_eq(&sources[0], &sources[1]));
        })
        .await;
    }

    #[tokio::test]
    async fn includes_outside_a_batch_load_the_latest_or_the_pinned_text() {
        let site = || [wikidot_site("scp-wiki", None)];
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[stored_page(10, "sample")]])
            .append_query_results([site()])
            .append_query_results([[row([Value::from("latest")])]])
            .append_query_results([[stored_page(10, "sample")]])
            .append_query_results([site()])
            .append_query_results([[sample_revision()]])
            .append_query_results([[text::Model {
                hash: sample_revision().wikitext_hash,
                contents: "pinned".to_owned(),
            }]]);
        with_sources(database, None, async |runtime| {
            let mut cache = IncludeSourceCache::default();
            for (revision, expected) in [(None, "latest"), (Some(0), "pinned")] {
                let source = runtime
                    .fetch_include_source_from_site(
                        1, "scp-wiki", "sample", revision, &mut cache,
                    )
                    .await
                    .unwrap();
                assert_eq!(&*source.unwrap().wikitext, expected);
            }
        })
        .await;
    }

    #[tokio::test]
    async fn local_and_imported_self_includes_share_the_draft() {
        let site = || [wikidot_site("scp-wiki", None)];
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[stored_page(10, "sample")]])
            .append_query_results([site()])
            .append_query_results([[BTreeMap::from([("page_id", Value::from(10_i64))])]])
            .append_query_results([[stored_page(10, "sample")]])
            .append_query_results([site()]);
        let mut cache = IncludeSourceCache {
            inflight_include_source: Some(inflight(10)),
            ..Default::default()
        };
        let (local, imported) = with_sources(database, None, async |runtime| {
            let local = runtime
                .fetch_include_source_from_site(1, "scp-wiki", "sample", None, &mut cache)
                .await
                .unwrap()
                .unwrap();
            let imported = runtime
                .fetch_imported_cross_site_source(
                    1, "scp-wiki", "source", "sample", &mut cache,
                )
                .await
                .unwrap()
                .unwrap();
            (local, imported)
        })
        .await;
        let draft = &cache.inflight_include_source.as_ref().unwrap().wikitext;
        assert!(Arc::ptr_eq(&local.wikitext, draft));
        assert!(Arc::ptr_eq(&imported.wikitext, draft));
        assert_eq!(imported.source_site.as_deref(), Some("source"));
    }
}
