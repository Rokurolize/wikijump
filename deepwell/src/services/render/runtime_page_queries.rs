/*
 * services/render/runtime_page_queries.rs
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

use super::service::{MAX_LISTPAGES_RENDER_LIMIT, MAX_LISTPAGES_RENDER_SCAN_ROWS};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::page_query::{
    FoundPageRow, FoundPages, OrderBySelector, OrderProperty, PageParentSelector,
    PageQuery, PageQueryResultEnvelope, PageQueryResultMetadata,
    PageQueryScoreFilterCache, PageQueryScoreFilterSession,
};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::relation::RelationService;
use crate::services::{
    ContentWarningPreferenceService, PageQueryService, ServiceContext,
};
use crate::types::{Action, Permission, Reference, Resource};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub(in crate::services::render) struct ViewableCountPagesRows {
    pub(in crate::services::render) sample: CountPagesSample,
    pub(in crate::services::render) metadata: PageQueryResultMetadata,
    pub(in crate::services::render) view_permission_filtering_applied: bool,
}

#[derive(Debug, Clone)]
pub(in crate::services::render) enum CountPagesSample {
    Complete(FoundPages),
    Capped(FoundPages),
    RandomSampleCapped(FoundPages),
}

impl CountPagesSample {
    pub(in crate::services::render) fn pages(&self) -> &FoundPages {
        match self {
            Self::Complete(pages)
            | Self::Capped(pages)
            | Self::RandomSampleCapped(pages) => pages,
        }
    }

    pub(in crate::services::render) fn into_pages(self) -> FoundPages {
        match self {
            Self::Complete(pages)
            | Self::Capped(pages)
            | Self::RandomSampleCapped(pages) => pages,
        }
    }

    pub(in crate::services::render) fn is_complete(&self) -> bool {
        matches!(self, Self::Complete(_))
    }

    pub(in crate::services::render) fn exact_unbounded_total(
        &self,
        scanned_total: usize,
    ) -> Option<usize> {
        match self {
            Self::Complete(_) => Some(scanned_total),
            Self::Capped(_) | Self::RandomSampleCapped(_) => None,
        }
    }

    pub(in crate::services::render) fn requires_preservation(
        &self,
        viewable_count: usize,
        target_count: usize,
    ) -> bool {
        match self {
            Self::RandomSampleCapped(_) => true,
            Self::Capped(_) => viewable_count < target_count,
            Self::Complete(_) => false,
        }
    }
}

#[derive(Debug)]
pub(in crate::services::render) struct ViewableListPagesRows {
    pub(in crate::services::render) pages: FoundPages,
    pub(in crate::services::render) metadata: PageQueryResultMetadata,
    pub(in crate::services::render) view_permission_filtering_applied: bool,
    pub(in crate::services::render) scan_complete: bool,
}

#[derive(Debug, Default)]
pub(crate) struct CascadePageQueryCache {
    entries: BTreeMap<String, ViewableCountPagesRows>,
}

impl CascadePageQueryCache {
    fn get(&self, key: &str) -> Option<ViewableCountPagesRows> {
        self.entries.get(key).cloned()
    }

    fn insert(&mut self, key: String, rows: ViewableCountPagesRows) {
        self.entries.insert(key, rows);
    }
}

fn cascade_page_query_cache_key(
    viewer_user_id: Option<i64>,
    query: &PageQuery<'_>,
    target_count: usize,
    batch_floor: u64,
    retain_score_filter_session: bool,
    ignore_order: bool,
) -> Option<String> {
    if render_page_query_uses_single_scan(query.order.clone()) {
        return None;
    }
    if !query.contains_outgoing_links.is_empty() {
        return None;
    }

    let mut query = query.clone();
    if ignore_order {
        query.order = None;
    }
    // The executed query depends on current_page_id only through the parent
    // condition, and only for the relative parent selectors; for the other
    // selectors the same rows are produced for every host page, so the key
    // drops the host identity and lets includers share one execution.
    if matches!(
        query.page_parent,
        PageParentSelector::All
            | PageParentSelector::NoParent
            | PageParentSelector::HasParents(_)
    ) {
        query.current_page_id = 0;
    }

    Some(format!(
        "{viewer_user_id:?}|{target_count}|{batch_floor}|{retain_score_filter_session}|{ignore_order}|{}",
        super::list_pages::list_pages_canonical_query_debug(&query)
    ))
}

const MAX_RENDER_AHEAD_LISTING_ENTRIES: usize = 256;
const MAX_RENDER_AHEAD_LISTING_KEY_BYTES: usize = 8192;
const MAX_RENDER_AHEAD_LISTING_ROWS: usize = 250;

/// Keys the raw query result cache shared across viewers during render-ahead.
/// The cache stores unfiltered rows, so per-viewer access filtering still runs
/// after every lookup.
fn render_ahead_listing_cache_key(
    query: &PageQuery<'_>,
    target_count: usize,
    batch_floor: u64,
    retain_score_filter_session: bool,
    ignore_order: bool,
) -> Option<String> {
    if !query.contains_outgoing_links.is_empty() {
        return None;
    }
    if matches!(
        query.order.as_ref().map(|order| &order.property),
        Some(OrderProperty::Random)
    ) {
        return None;
    }

    let mut query = query.clone();
    if ignore_order {
        query.order = None;
    }
    if matches!(
        query.page_parent,
        PageParentSelector::All
            | PageParentSelector::NoParent
            | PageParentSelector::HasParents(_)
    ) {
        query.current_page_id = 0;
    }
    Some(format!(
        "listings|{target_count}|{batch_floor}|{retain_score_filter_session}|{ignore_order}|{}",
        super::list_pages::list_pages_canonical_query_debug(&query)
    ))
}

fn insert_render_ahead_listing(
    entries: &mut HashMap<String, Arc<PageQueryResultEnvelope>>,
    key: String,
    result: &PageQueryResultEnvelope,
    limit: usize,
) {
    if limit == 0
        || key.len() > MAX_RENDER_AHEAD_LISTING_KEY_BYTES
        || result.pages.total() > MAX_RENDER_AHEAD_LISTING_ROWS
    {
        return;
    }
    if !entries.contains_key(&key)
        && entries.len() >= limit
        && let Some(evicted) = entries.keys().next().cloned()
    {
        entries.remove(&evicted);
    }
    entries.insert(key, Arc::new(result.clone()));
}

pub(in crate::services::render) async fn find_viewable_list_pages_rows(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    query: PageQuery<'_>,
    target_count: usize,
    permission_cache: &mut BTreeMap<(i64, Option<i64>), bool>,
    score_filter_cache: Option<&mut PageQueryScoreFilterCache>,
) -> Result<ViewableListPagesRows> {
    let found = find_viewable_render_page_rows(FindViewableRenderPageRowsArgs {
        ctx,
        viewer_user_id,
        query,
        target_count,
        permission_cache,
        score_filter_cache,
        batch_floor: MAX_LISTPAGES_RENDER_LIMIT,
        retain_score_filter_session: true,
        ignore_order: false,
    })
    .await?;
    let scan_complete = found.sample.is_complete();
    Ok(ViewableListPagesRows {
        pages: found.sample.into_pages(),
        metadata: found.metadata,
        view_permission_filtering_applied: found.view_permission_filtering_applied,
        scan_complete,
    })
}

pub(in crate::services::render) async fn find_viewable_list_pages_rows_with_batch_floor(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    query: PageQuery<'_>,
    target_count: usize,
    permission_cache: &mut BTreeMap<(i64, Option<i64>), bool>,
    score_filter_cache: Option<&mut PageQueryScoreFilterCache>,
    batch_floor: u64,
) -> Result<ViewableListPagesRows> {
    let found = find_viewable_render_page_rows(FindViewableRenderPageRowsArgs {
        ctx,
        viewer_user_id,
        query,
        target_count,
        permission_cache,
        score_filter_cache,
        batch_floor,
        retain_score_filter_session: true,
        ignore_order: false,
    })
    .await?;
    let scan_complete = found.sample.is_complete();
    Ok(ViewableListPagesRows {
        pages: found.sample.into_pages(),
        metadata: found.metadata,
        view_permission_filtering_applied: found.view_permission_filtering_applied,
        scan_complete,
    })
}

pub(in crate::services::render) async fn find_viewable_count_pages_rows(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    query: PageQuery<'_>,
    target_count: usize,
    permission_cache: &mut BTreeMap<(i64, Option<i64>), bool>,
) -> Result<ViewableCountPagesRows> {
    find_viewable_count_pages_rows_with_options(
        ctx,
        viewer_user_id,
        query,
        target_count,
        permission_cache,
        false,
    )
    .await
}

pub(in crate::services::render) async fn find_viewable_count_pages_rows_with_options(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    query: PageQuery<'_>,
    target_count: usize,
    permission_cache: &mut BTreeMap<(i64, Option<i64>), bool>,
    ignore_order: bool,
) -> Result<ViewableCountPagesRows> {
    find_viewable_render_page_rows(FindViewableRenderPageRowsArgs {
        ctx,
        viewer_user_id,
        query,
        target_count,
        permission_cache,
        score_filter_cache: None,
        batch_floor: MAX_LISTPAGES_RENDER_LIMIT,
        retain_score_filter_session: false,
        ignore_order,
    })
    .await
}

struct FindViewableRenderPageRowsArgs<'a, 'b, 'c> {
    ctx: &'a ServiceContext<'b>,
    viewer_user_id: Option<i64>,
    query: PageQuery<'c>,
    target_count: usize,
    permission_cache: &'a mut BTreeMap<(i64, Option<i64>), bool>,
    score_filter_cache: Option<&'a mut PageQueryScoreFilterCache>,
    batch_floor: u64,
    retain_score_filter_session: bool,
    ignore_order: bool,
}

async fn find_viewable_render_page_rows(
    args: FindViewableRenderPageRowsArgs<'_, '_, '_>,
) -> Result<ViewableCountPagesRows> {
    let cache = args.ctx.cascade_page_query_cache().cloned();
    let cache_key = cache.as_ref().and_then(|_| {
        cascade_page_query_cache_key(
            args.viewer_user_id,
            &args.query,
            args.target_count,
            args.batch_floor,
            args.retain_score_filter_session,
            args.ignore_order,
        )
    });
    if let (Some(cache), Some(cache_key)) = (&cache, &cache_key)
        && let Ok(cache) = cache.lock()
        && let Some(rows) = cache.get(cache_key)
    {
        return Ok(rows);
    }

    let rows = find_viewable_render_page_rows_uncached(args).await?;

    if let (Some(cache), Some(cache_key)) = (cache, cache_key)
        && let Ok(mut cache) = cache.lock()
    {
        cache.insert(cache_key, rows.clone());
    }

    Ok(rows)
}

async fn find_viewable_render_page_rows_uncached(
    args: FindViewableRenderPageRowsArgs<'_, '_, '_>,
) -> Result<ViewableCountPagesRows> {
    let FindViewableRenderPageRowsArgs {
        ctx,
        viewer_user_id,
        query,
        target_count,
        permission_cache,
        mut score_filter_cache,
        batch_floor,
        retain_score_filter_session,
        ignore_order,
    } = args;
    let mut score_filter_session = PageQueryScoreFilterSession::default();
    if target_count > 0
        && !ignore_order
        && render_page_query_uses_single_scan(query.order.clone())
    {
        let mut query = query;
        query.offset = 0;
        let cap = random_page_query_scan_limit(target_count);
        let mut limit =
            seeded_listing_prefix(&query, target_count, retain_score_filter_session)
                .unwrap_or(cap);
        loop {
            query.pagination.limit = Some(limit);
            let listings = ctx.render_ahead_cache().map(|cache| &cache.listings);
            let key = listings.and_then(|_| {
                render_ahead_listing_cache_key(
                    &query,
                    target_count,
                    batch_floor,
                    retain_score_filter_session,
                    ignore_order,
                )
            });
            let cached = listings
                .zip(key.as_ref())
                .and_then(|(listings, key)| listings.lock().ok()?.get(key).cloned());
            let mut found = if let Some(cached) = cached {
                (*cached).clone()
            } else {
                let result =
                    Box::pin(PageQueryService::find_with_metadata_cached_for_render(
                        ctx,
                        query.clone(),
                        score_filter_cache.as_deref_mut(),
                        retain_score_filter_session.then_some(&mut score_filter_session),
                    ))
                    .await?;
                if let Some((listings, key)) = listings.zip(key)
                    && let Ok(mut entries) = listings.lock()
                {
                    insert_render_ahead_listing(
                        &mut entries,
                        key,
                        &result,
                        MAX_RENDER_AHEAD_LISTING_ENTRIES,
                    );
                }
                result
            };
            if found.metadata.cap_exceeded {
                found.metadata.cap_exceeded = false;
            }
            let raw_count = found.pages.pages.len();
            let mut pages = filter_viewable_rows(
                ctx,
                viewer_user_id,
                found.pages.pages,
                permission_cache,
            )
            .await?;
            if limit < cap && raw_count == limit as usize && pages.len() < target_count {
                limit = cap;
                continue;
            }
            let view_permission_filtering_applied = pages.len() != raw_count;
            pages.truncate(target_count);
            return Ok(ViewableCountPagesRows {
                sample: count_pages_sample_from_raw_scan(FoundPages { pages }, raw_count),
                metadata: found.metadata,
                view_permission_filtering_applied,
            });
        }
    }

    let mut pages = Vec::new();
    let mut raw_offset = 0;
    let mut metadata = None;
    let mut view_permission_filtering_applied = false;
    let mut scan_capped = false;

    while pages.len() < target_count && raw_offset < MAX_LISTPAGES_RENDER_SCAN_ROWS {
        let mut query = query.clone();
        query.offset = raw_offset;
        let batch_limit = if batch_floor == MAX_LISTPAGES_RENDER_LIMIT {
            render_page_query_batch_limit(target_count, pages.len(), raw_offset)
        } else {
            render_page_query_batch_limit_with_floor(
                target_count,
                pages.len(),
                raw_offset,
                batch_floor,
            )
        };
        query.pagination.limit = Some(batch_limit);

        let listings = ctx.render_ahead_cache().map(|cache| &cache.listings);
        let key = listings.and_then(|_| {
            render_ahead_listing_cache_key(
                &query,
                target_count,
                batch_floor,
                retain_score_filter_session,
                ignore_order,
            )
        });
        let cached = listings
            .zip(key.as_ref())
            .and_then(|(listings, key)| listings.lock().ok()?.get(key).cloned());
        let found = if let Some(cached) = cached {
            (*cached).clone()
        } else {
            let result = if ignore_order {
                Box::pin(
                    PageQueryService::find_with_metadata_unordered_cached_for_render(
                        ctx,
                        query,
                        score_filter_cache.as_deref_mut(),
                        retain_score_filter_session.then_some(&mut score_filter_session),
                    ),
                )
                .await?
            } else {
                Box::pin(PageQueryService::find_with_metadata_cached_for_render(
                    ctx,
                    query,
                    score_filter_cache.as_deref_mut(),
                    retain_score_filter_session.then_some(&mut score_filter_session),
                ))
                .await?
            };
            if let Some((listings, key)) = listings.zip(key)
                && let Ok(mut entries) = listings.lock()
            {
                insert_render_ahead_listing(
                    &mut entries,
                    key,
                    &result,
                    MAX_RENDER_AHEAD_LISTING_ENTRIES,
                );
            }
            result
        };
        let cap_exceeded = found.metadata.cap_exceeded;
        merge_render_page_query_metadata(&mut metadata, found.metadata);
        if cap_exceeded {
            return Ok(ViewableCountPagesRows {
                sample: CountPagesSample::Capped(FoundPages { pages: Vec::new() }),
                metadata: metadata.unwrap_or_default(),
                view_permission_filtering_applied: false,
            });
        }
        let raw_count = found.pages.pages.len();
        if raw_count == 0 {
            break;
        }
        let viewable = filter_viewable_rows(
            ctx,
            viewer_user_id,
            found.pages.pages,
            permission_cache,
        )
        .await?;
        view_permission_filtering_applied |= viewable.len() != raw_count;
        pages.extend(viewable);
        if raw_count < batch_limit as usize {
            break;
        }
        raw_offset = raw_offset.saturating_add(raw_count as u32);
        if raw_offset >= MAX_LISTPAGES_RENDER_SCAN_ROWS {
            scan_capped = true;
        }
    }

    pages.truncate(target_count);
    let pages = FoundPages { pages };
    let sample = if scan_capped {
        CountPagesSample::Capped(pages)
    } else {
        CountPagesSample::Complete(pages)
    };
    Ok(ViewableCountPagesRows {
        sample,
        metadata: metadata.unwrap_or_default(),
        view_permission_filtering_applied,
    })
}

#[derive(Debug, Clone)]
pub struct ViewablePageRef {
    pub page_id: i64,
    pub site_id: i64,
    pub page_category_id: Option<i64>,
    /// The page's full slug, when the caller has it. The reserved-page
    /// gate is slug-keyed, so a missing slug means the caller could not
    /// identify the page and the reserved decision cannot apply.
    pub slug: Option<String>,
}

/// The view decision for each page from permissions alone, in input order.
///
/// Pages the viewer is attributed to are checked one at a time, because
/// `PageAuthor` applies only to the attributed page.
pub(in crate::services::render) async fn view_permissions_for_pages(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    pages: &[ViewablePageRef],
    category_permissions: &mut BTreeMap<(i64, Option<i64>), bool>,
) -> Result<Vec<bool>> {
    let make_error =
        || Error::new("failed to filter viewable pages", ErrorType::Permission);

    if pages.is_empty() {
        return Ok(Vec::new());
    }

    let page_ids = pages.iter().map(|page| page.page_id).collect::<Vec<_>>();

    let attributed_page_ids = match viewer_user_id {
        Some(user_id) => {
            RelationService::filter_attributed_page_ids(ctx, user_id, &page_ids)
                .await
                .or_raise(make_error)?
        }
        None => BTreeSet::new(),
    };

    let mut unattributed_by_site: BTreeMap<i64, Vec<(usize, Option<i64>)>> =
        BTreeMap::new();
    let mut viewable = vec![false; pages.len()];

    // The reserved `_admin` page is gated on Site/Edit for direct view,
    // so no listing decision may expose it to a non-admin: neither the
    // category batch decision nor a page attribution applies to it.
    let mut admin_decisions: BTreeMap<i64, bool> = BTreeMap::new();
    let mut reserved = vec![false; pages.len()];
    for (index, page) in pages.iter().enumerate() {
        if !page
            .slug
            .as_deref()
            .is_some_and(PermissionService::slug_targets_reserved_admin_page)
        {
            continue;
        }
        reserved[index] = true;
        let can_access_admin = match admin_decisions.get(&page.site_id) {
            Some(decision) => *decision,
            None => {
                let decision = PermissionService::check_user_can_access_admin(
                    ctx,
                    viewer_user_id,
                    page.site_id,
                )
                .await
                .or_raise(make_error)?;
                admin_decisions.insert(page.site_id, decision);
                decision
            }
        };
        viewable[index] = can_access_admin;
    }

    for (index, page) in pages.iter().enumerate() {
        if reserved[index] {
            continue;
        }
        if attributed_page_ids.contains(&page.page_id) {
            let can_view = PermissionService::check_user_can(
                ctx,
                &CheckPermissionContext {
                    user_id: viewer_user_id,
                    site_id: page.site_id,
                    page_reference: Some(Reference::Id(page.page_id)),
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: page.page_category_id.map(Reference::Id),
                    action: Action::View,
                },
            )
            .await
            .or_raise(make_error)?;
            viewable[index] = can_view;
        } else {
            unattributed_by_site
                .entry(page.site_id)
                .or_default()
                .push((index, page.page_category_id));
        }
    }

    for (site_id, entries) in unattributed_by_site {
        let category_ids = entries
            .iter()
            .map(|(_, category_id)| *category_id)
            .collect::<Vec<_>>();

        let decisions = PermissionService::batch_check_page_view_without_page_roles(
            ctx,
            viewer_user_id,
            site_id,
            &category_ids,
            category_permissions,
        )
        .await
        .or_raise(make_error)?;

        for ((index, _), can_view) in entries.into_iter().zip(decisions) {
            viewable[index] = can_view;
        }
    }

    Ok(viewable)
}

/// [`view_permissions_for_pages`], less the pages the viewer's content warning
/// preferences hide.
pub async fn view_decisions_for_scanned_pages(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    pages: &[ViewablePageRef],
    category_permissions: &mut BTreeMap<(i64, Option<i64>), bool>,
) -> Result<Vec<bool>> {
    let make_error =
        || Error::new("failed to filter viewable pages", ErrorType::Permission);

    let mut viewable =
        view_permissions_for_pages(ctx, viewer_user_id, pages, category_permissions)
            .await?;

    if viewer_user_id.is_some() && !pages.is_empty() {
        let page_ids = pages.iter().map(|page| page.page_id).collect::<Vec<_>>();
        let hidden_page_ids = ContentWarningPreferenceService::hidden_page_ids(
            ctx,
            viewer_user_id,
            &page_ids,
        )
        .await
        .or_raise(make_error)?;
        for (index, page) in pages.iter().enumerate() {
            if hidden_page_ids.contains(&page.page_id) {
                viewable[index] = false;
            }
        }
    }

    Ok(viewable)
}

async fn filter_viewable_rows(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    pages: Vec<FoundPageRow>,
    category_permissions: &mut BTreeMap<(i64, Option<i64>), bool>,
) -> Result<Vec<FoundPageRow>> {
    let make_error =
        || Error::new("failed to filter viewable pages", ErrorType::Permission);

    let scanned = pages
        .iter()
        .map(|page| ViewablePageRef {
            page_id: page.page_id,
            site_id: page.site_id,
            page_category_id: page.page_category_id,
            slug: page.slug.clone(),
        })
        .collect::<Vec<_>>();

    let viewable = view_decisions_for_scanned_pages(
        ctx,
        viewer_user_id,
        &scanned,
        category_permissions,
    )
    .await
    .or_raise(make_error)?;

    Ok(retain_viewable_rows(pages, &viewable))
}

fn retain_viewable_rows(
    pages: Vec<FoundPageRow>,
    viewable: &[bool],
) -> Vec<FoundPageRow> {
    pages
        .into_iter()
        .zip(viewable.iter().copied())
        .filter_map(|(page, can_view)| if can_view { Some(page) } else { None })
        .collect()
}

pub(in crate::services::render) fn count_pages_sample_from_raw_scan(
    pages: FoundPages,
    raw_count: usize,
) -> CountPagesSample {
    if raw_count >= MAX_LISTPAGES_RENDER_SCAN_ROWS as usize {
        CountPagesSample::RandomSampleCapped(pages)
    } else {
        CountPagesSample::Complete(pages)
    }
}

pub(in crate::services::render) fn render_page_query_batch_limit(
    target_count: usize,
    viewable_count: usize,
    raw_offset: u32,
) -> u64 {
    render_page_query_batch_limit_with_floor(
        target_count,
        viewable_count,
        raw_offset,
        MAX_LISTPAGES_RENDER_LIMIT,
    )
}

pub(in crate::services::render) fn render_page_query_batch_limit_with_floor(
    target_count: usize,
    viewable_count: usize,
    raw_offset: u32,
    batch_floor: u64,
) -> u64 {
    let needed = target_count.saturating_sub(viewable_count);
    let remaining = (MAX_LISTPAGES_RENDER_SCAN_ROWS - raw_offset) as usize;
    needed.max(batch_floor.max(1) as usize).min(remaining) as u64
}

pub(in crate::services::render) fn render_page_query_uses_single_scan(
    order: Option<OrderBySelector>,
) -> bool {
    order.is_some_and(|order| {
        matches!(
            order.property,
            OrderProperty::Random | OrderProperty::SeededRandom(_)
        )
    })
}

fn seeded_listing_prefix(
    query: &PageQuery<'_>,
    target_count: usize,
    is_listing: bool,
) -> Option<u64> {
    (is_listing
        && query.data_form_fields.is_empty()
        && matches!(
            query.order.as_ref()?.property,
            OrderProperty::SeededRandom(_)
        )
        && (1..MAX_LISTPAGES_RENDER_SCAN_ROWS as usize).contains(&target_count))
    .then_some(target_count as u64)
}

pub(in crate::services::render) fn random_page_query_scan_limit(
    _target_count: usize,
) -> u64 {
    u64::from(MAX_LISTPAGES_RENDER_SCAN_ROWS)
}

pub(super) fn merge_render_page_query_metadata(
    metadata: &mut Option<PageQueryResultMetadata>,
    next: PageQueryResultMetadata,
) {
    let Some(current) = metadata.as_mut() else {
        *metadata = Some(next);
        return;
    };

    current.candidate_count = match (current.candidate_count, next.candidate_count) {
        (Some(left), Some(right)) => Some(left.saturating_add(right)),
        _ => None,
    };
    current.cap_exceeded |= next.cap_exceeded;
    current.sql_limit_offset_applied |= next.sql_limit_offset_applied;
    current.filtering_deferred_to_rust |= next.filtering_deferred_to_rust;
    current.ordering_deferred_to_rust |= next.ordering_deferred_to_rust;
    current.exact_count_safe &= next.exact_count_safe;
    if current.unsupported_reason.is_none() {
        current.unsupported_reason = next.unsupported_reason;
    }
}

#[cfg(test)]
mod tests {
    use super::super::runtime::RenderRuntime;
    use super::{
        CascadePageQueryCache, CountPagesSample, PageQueryResultEnvelope,
        PageQueryResultMetadata, ViewableCountPagesRows, cascade_page_query_cache_key,
        count_pages_sample_from_raw_scan, find_viewable_count_pages_rows,
        find_viewable_list_pages_rows, find_viewable_list_pages_rows_with_batch_floor,
        insert_render_ahead_listing, merge_render_page_query_metadata,
        render_ahead_listing_cache_key, render_page_query_batch_limit_with_floor,
        retain_viewable_rows, seeded_listing_prefix, view_decisions_for_scanned_pages,
        view_permissions_for_pages,
    };
    use crate::models::{page, relation};
    use crate::services::context::RenderAheadCache;
    use crate::services::context::test_database::TestDatabase;
    use crate::services::context::test_state::{sample_page, sample_site};
    use crate::services::page_query::{
        AuthorSelector, CategoriesSelector, DateSelector, FoundPageFields, FoundPageRow,
        FoundPages, IncludedCategories, OrderBySelector, OrderProperty,
        PageParentSelector, PageQuery, PageTypeSelector, PaginationSelector,
        TagCondition,
    };
    use crate::types::{Action, Reference, RelationObjectType, RelationType, Resource};
    use std::borrow::Cow;
    use std::collections::{BTreeMap, HashMap};
    use std::sync::{Arc, Mutex};
    use time::OffsetDateTime;

    #[tokio::test]
    async fn content_warnings_hide_pages_only_from_listing_decisions() {
        use super::{ServiceContext, ViewablePageRef};
        use crate::models::user_content_warning_tag;
        use crate::services::context::test_state::state_with_database;
        use crate::types::{Permission, UserContentWarningMode};
        use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait, Value};
        use std::collections::HashSet;

        let tagged = |page_id: i64, tag: &str| {
            BTreeMap::from([
                ("page_id", Value::from(page_id)),
                ("tags", Value::from(vec![tag.to_owned()])),
            ])
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([
                Vec::<relation::Model>::new(),
                Vec::<relation::Model>::new(),
            ])
            .append_query_results([[user_content_warning_tag::Model {
                user_id: 20,
                tag: "gore".to_owned(),
                mode: UserContentWarningMode::Hide,
                created_at: OffsetDateTime::UNIX_EPOCH,
                updated_at: OffsetDateTime::UNIX_EPOCH,
            }]])
            .append_query_results([[tagged(10, "gore"), tagged(11, "essay")]])
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_errors([DbErr::Custom("preferences unavailable".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_allows_view(Some(20), 1, true);
        ctx.cache_user_permissions_without_page_roles(
            Some(20),
            1,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }]),
        );
        let pages = [10, 11].map(|page_id| ViewablePageRef {
            page_id,
            site_id: 1,
            page_category_id: None,
            slug: None,
        });
        let categories = &mut BTreeMap::new();

        let permitted = view_permissions_for_pages(&ctx, Some(20), &pages, categories)
            .await
            .unwrap();
        assert_eq!(permitted, [true, true]);
        let listed = view_decisions_for_scanned_pages(&ctx, Some(20), &pages, categories)
            .await
            .unwrap();
        assert_eq!(listed, [false, true]);
        view_decisions_for_scanned_pages(&ctx, Some(20), &pages, categories)
            .await
            .expect_err("a failed preference lookup must not show the pages");
    }

    #[test]
    fn bounded_modules_can_keep_query_batches_at_their_effective_limit() {
        assert_eq!(
            render_page_query_batch_limit_with_floor(1, 0, 0, 1),
            1,
            "a RatedPages limit of one must not fetch the shared 250-row floor"
        );
        assert_eq!(
            render_page_query_batch_limit_with_floor(10, 0, 0, 10),
            10,
            "a bounded runtime module should request no more than its effective limit"
        );
    }

    fn cascade_test_query<'a>(
        current_page_id: i64,
        page_parent: PageParentSelector<'a>,
    ) -> PageQuery<'a> {
        PageQuery {
            current_page_id,
            current_site_id: 1,
            queried_site_id: None,
            page_type: PageTypeSelector::Normal,
            categories: CategoriesSelector {
                included_categories: IncludedCategories::All,
                excluded_categories: &[],
            },
            tags: TagCondition {
                any_present: &[],
                all_present: &[],
                none_present: &[],
                untagged: false,
            },
            page_parent,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::All,
            score: &[],
            votes: &[],
            offset: 0,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: None,
            candidate_limit: None,
            pagination: PaginationSelector::default(),
            fields: FoundPageFields::default(),
        }
    }

    fn cascade_key(
        current_page_id: i64,
        page_parent: PageParentSelector<'_>,
    ) -> Option<String> {
        cascade_page_query_cache_key(
            None,
            &cascade_test_query(current_page_id, page_parent),
            1,
            0,
            true,
            false,
        )
    }

    #[test]
    fn cascade_key_ignores_host_page_for_host_independent_parent_selectors() {
        let parents = [Reference::Slug(Cow::Borrowed("parent-page"))];
        for page_parent in [
            PageParentSelector::All,
            PageParentSelector::NoParent,
            PageParentSelector::HasParents(parents.to_vec()),
        ] {
            assert_eq!(
                cascade_key(111, page_parent.clone()),
                cascade_key(222, page_parent.clone()),
                "queries with parent selector {page_parent:?} must share rows across host pages",
            );
        }
    }

    #[test]
    fn cascade_key_keeps_host_page_for_relative_parent_selectors() {
        for page_parent in [
            PageParentSelector::SameParents,
            PageParentSelector::DifferentParents,
            PageParentSelector::ChildOf,
        ] {
            assert_ne!(
                cascade_key(111, page_parent.clone()),
                cascade_key(222, page_parent.clone()),
                "queries with parent selector {page_parent:?} resolve against the host page and must not share rows",
            );
        }
    }

    #[test]
    fn cascade_key_rejects_random_order_and_distinguishes_execution_inputs() {
        let mut random_query = cascade_test_query(111, PageParentSelector::All);
        random_query.order = Some(OrderBySelector {
            property: OrderProperty::Random,
            ascending: true,
        });
        assert_eq!(
            cascade_page_query_cache_key(None, &random_query, 1, 0, true, false),
            None,
            "random-order queries must re-randomize on every render",
        );

        let links = [Reference::Slug(Cow::Borrowed("link-target"))];
        let mut link_query = cascade_test_query(111, PageParentSelector::All);
        link_query.contains_outgoing_links = &links;
        assert_eq!(
            cascade_page_query_cache_key(None, &link_query, 1, 0, true, false),
            None,
            "queries over outgoing links read link rows that sibling rerenders rewrite",
        );

        let query = cascade_test_query(111, PageParentSelector::All);
        let base = cascade_page_query_cache_key(None, &query, 1, 0, true, false);
        assert_ne!(
            base,
            cascade_page_query_cache_key(Some(7), &query, 1, 0, true, false),
            "rows are permission-filtered per viewer and must not cross viewers",
        );
        assert_ne!(
            base,
            cascade_page_query_cache_key(None, &query, 2, 0, true, false),
            "a different target count fetches a different row window",
        );
        assert_ne!(
            base,
            cascade_page_query_cache_key(None, &query, 1, 0, true, true),
            "ordered and unordered executions must not share rows",
        );
    }

    #[test]
    fn render_ahead_queries_separate_sites_projections_and_offsets() {
        let query = cascade_test_query(111, PageParentSelector::All);
        let key = |q: &PageQuery<'_>| {
            cascade_page_query_cache_key(None, q, 250, 250, true, false)
        };
        let base = key(&query);
        assert!(base.is_some());
        let mut variant = query.clone();
        variant.queried_site_id = Some(27);
        assert_ne!(base, key(&variant));
        variant = query.clone();
        variant.offset = 250;
        assert_ne!(base, key(&variant));
        variant = query.clone();
        variant.fields.tags = !query.fields.tags;
        assert_ne!(base, key(&variant));
    }

    #[test]
    fn cascade_key_ignores_order_for_unordered_count_scans() {
        let mut base = cascade_test_query(111, PageParentSelector::All);
        base.order = Some(OrderBySelector {
            property: OrderProperty::CreatedAt,
            ascending: false,
        });
        let unordered_base = cascade_page_query_cache_key(None, &base, 1, 0, false, true);

        for property in [
            OrderProperty::Title,
            OrderProperty::FullSlug,
            OrderProperty::UpdatedAt,
        ] {
            let mut variant = base.clone();
            variant.order = Some(OrderBySelector {
                property: property.clone(),
                ascending: true,
            });
            assert_eq!(
                cascade_page_query_cache_key(None, &variant, 1, 0, false, true),
                unordered_base,
                "an unordered count scan does not depend on {property:?}",
            );
            assert_ne!(
                cascade_page_query_cache_key(None, &variant, 1, 0, false, false),
                cascade_page_query_cache_key(None, &base, 1, 0, false, false),
                "ordered row scans must stay order-specific",
            );
        }
    }

    #[test]
    fn only_seeded_bounded_listings_can_check_a_prefix_before_the_full_scan() {
        let mut query = cascade_test_query(111, PageParentSelector::All);
        query.order = Some(OrderBySelector {
            property: OrderProperty::Random,
            ascending: true,
        });
        assert_eq!(seeded_listing_prefix(&query, 250, true), None);
        query.order.as_mut().unwrap().property =
            OrderProperty::SeededRandom(Cow::Borrowed("stable"));
        assert_eq!(seeded_listing_prefix(&query, 250, true), Some(250));
        assert_eq!(seeded_listing_prefix(&query, 250, false), None);
        assert_eq!(seeded_listing_prefix(&query, usize::MAX, true), None);
        query.pagination.limit = Some(250);
        let prefix = render_ahead_listing_cache_key(&query, 250, 250, true, false);
        query.pagination.limit = Some(50_000);
        assert_ne!(
            prefix,
            render_ahead_listing_cache_key(&query, 250, 250, true, false)
        );
    }

    #[test]
    fn render_ahead_listing_key_reuses_seeded_random_but_not_unseeded_random() {
        let mut query = cascade_test_query(111, PageParentSelector::All);
        query.order = Some(OrderBySelector {
            property: OrderProperty::Random,
            ascending: true,
        });
        assert_eq!(
            render_ahead_listing_cache_key(&query, 250, 250, true, false),
            None,
            "unseeded random order must re-run for every render",
        );

        query.order = Some(OrderBySelector {
            property: OrderProperty::SeededRandom(Cow::Borrowed("fixed-seed")),
            ascending: true,
        });
        let key = render_ahead_listing_cache_key(&query, 250, 250, true, false)
            .expect("seeded random order is stable within a render-ahead batch");
        assert_eq!(
            key,
            render_ahead_listing_cache_key(&query, 250, 250, true, false)
                .expect("same seeded query should produce the same key"),
        );

        let mut other_host = query.clone();
        other_host.current_page_id = 999;
        assert_eq!(
            key,
            render_ahead_listing_cache_key(&other_host, 250, 250, true, false)
                .expect("host-independent selectors share the raw query result"),
        );
    }

    #[test]
    fn render_ahead_listing_insertion_is_bounded() {
        let result = crate::services::page_query::PageQueryResultEnvelope {
            pages: FoundPages { pages: Vec::new() },
            metadata: Default::default(),
        };
        let mut entries = HashMap::new();
        for index in 0..3 {
            insert_render_ahead_listing(&mut entries, format!("key-{index}"), &result, 2);
        }
        assert_eq!(entries.len(), 2);
    }

    fn test_found_row(page_id: i64) -> FoundPageRow {
        FoundPageRow {
            page_id,
            site_id: 1,
            title: None,
            alt_title: None,
            slug: Some(format!("page-{page_id}")),
            page_category_id: Some(1),
            page_revision_id: None,
            tags: None,
            preview: None,
            override_title: None,
            override_description: None,
            created_at: None,
            created_by: None,
            updated_at: None,
            updated_by: None,
            score: None,
            revision_count: None,
        }
    }

    #[test]
    fn cached_rows_are_filtered_per_viewer_after_lookup() {
        let cached = crate::services::page_query::PageQueryResultEnvelope {
            pages: FoundPages {
                pages: vec![test_found_row(1), test_found_row(2)],
            },
            metadata: Default::default(),
        };
        let anonymous = retain_viewable_rows(cached.pages.pages.clone(), &[true, false]);
        let member = retain_viewable_rows(cached.pages.pages.clone(), &[true, true]);
        assert_eq!(
            anonymous.iter().map(|row| row.page_id).collect::<Vec<_>>(),
            [1],
        );
        assert_eq!(
            member.iter().map(|row| row.page_id).collect::<Vec<_>>(),
            [1, 2],
        );
        assert_eq!(cached.pages.pages.len(), 2);
    }

    #[test]
    fn cascade_cache_round_trips_rows_by_key() {
        let mut cache = CascadePageQueryCache::default();
        assert!(cache.get("missing").is_none());

        let rows = ViewableCountPagesRows {
            sample: CountPagesSample::Capped(FoundPages { pages: Vec::new() }),
            metadata: Default::default(),
            view_permission_filtering_applied: true,
        };
        cache.insert("key".to_owned(), rows);
        let stored = cache.get("key").expect("inserted rows should be stored");
        assert!(stored.view_permission_filtering_applied);
        assert_eq!(stored.sample.pages().pages.len(), 0);
    }

    const PAGES: &str = "FROM \"page\"";
    const VIEWER: Option<i64> = Some(20);

    fn stored(page_id: i64, slug: &str) -> page::Model {
        page::Model {
            page_id,
            slug: slug.to_owned(),
            ..sample_page()
        }
    }

    /// An open site whose visitors may view every page but not manage the site,
    /// so its `_admin` page is hidden from them.
    fn readable_site() -> TestDatabase {
        TestDatabase::new()
            .grants([(Resource::Page, Action::View)])
            .rows("FROM \"site\"", [sample_site()])
    }

    fn listing_query(order: Option<OrderProperty>) -> PageQuery<'static> {
        let mut query = cascade_test_query(10, PageParentSelector::All);
        query.fields.slug = true;
        query.fields.page_category_id = true;
        query.order = order.map(|property| OrderBySelector {
            property,
            ascending: true,
        });
        query
    }

    fn seeded() -> OrderProperty {
        OrderProperty::SeededRandom(Cow::Borrowed("seed"))
    }

    fn ids(pages: &FoundPages) -> Vec<i64> {
        pages.pages.iter().map(|page| page.page_id).collect()
    }

    #[test]
    fn only_a_complete_scan_gives_an_exact_total() {
        let pages = || FoundPages {
            pages: vec![test_found_row(1)],
        };
        for (sample, total, preserved_when_full, preserved_when_short) in [
            (CountPagesSample::Complete(pages()), Some(9), false, false),
            (CountPagesSample::Capped(pages()), None, false, true),
            (
                CountPagesSample::RandomSampleCapped(pages()),
                None,
                true,
                true,
            ),
        ] {
            assert_eq!(sample.exact_unbounded_total(9), total);
            assert_eq!(sample.is_complete(), total.is_some());
            assert_eq!(sample.requires_preservation(5, 5), preserved_when_full);
            assert_eq!(sample.requires_preservation(4, 5), preserved_when_short);
            assert_eq!(ids(sample.pages()), [1]);
            assert_eq!(ids(&sample.into_pages()), [1]);
        }
        assert!(
            count_pages_sample_from_raw_scan(pages(), 49_999).is_complete(),
            "a scan below the row limit saw every page"
        );
        assert!(!count_pages_sample_from_raw_scan(pages(), 50_000).is_complete());
    }

    #[test]
    fn metadata_of_several_batches_keeps_the_weakest_guarantee() {
        let exact = PageQueryResultMetadata {
            candidate_count: Some(2),
            exact_count_safe: true,
            ..Default::default()
        };
        let mut merged = None;
        merge_render_page_query_metadata(&mut merged, exact.clone());
        merge_render_page_query_metadata(&mut merged, exact.clone());
        assert_eq!(
            merged,
            Some(PageQueryResultMetadata {
                candidate_count: Some(4),
                ..exact.clone()
            })
        );

        let deferred = PageQueryResultMetadata {
            candidate_count: None,
            cap_exceeded: true,
            sql_limit_offset_applied: true,
            filtering_deferred_to_rust: true,
            ordering_deferred_to_rust: true,
            exact_count_safe: false,
            unsupported_reason: Some("first".to_owned()),
        };
        merge_render_page_query_metadata(&mut merged, deferred.clone());
        merge_render_page_query_metadata(
            &mut merged,
            PageQueryResultMetadata {
                unsupported_reason: Some("second".to_owned()),
                ..exact
            },
        );
        assert_eq!(merged, Some(deferred));
    }

    #[test]
    fn listings_that_differ_per_host_page_are_not_shared() {
        let links = [Reference::Slug(Cow::Borrowed("target"))];
        let mut linking = listing_query(None);
        linking.contains_outgoing_links = &links;
        assert_eq!(
            render_ahead_listing_cache_key(&linking, 1, 1, false, false),
            None
        );

        let key = |property| {
            let query = listing_query(Some(property));
            render_ahead_listing_cache_key(&query, 1, 1, false, true).unwrap()
        };
        assert_eq!(key(OrderProperty::Title), key(OrderProperty::FullSlug));

        let child_of = |page_id| {
            let query = cascade_test_query(page_id, PageParentSelector::ChildOf);
            render_ahead_listing_cache_key(&query, 1, 1, false, false).unwrap()
        };
        assert_ne!(child_of(1), child_of(2));
    }

    #[test]
    fn oversized_listings_are_not_kept() {
        let listing = |rows: i64| PageQueryResultEnvelope {
            pages: FoundPages {
                pages: (0..rows).map(test_found_row).collect(),
            },
            metadata: Default::default(),
        };
        let mut entries = HashMap::new();
        insert_render_ahead_listing(&mut entries, "k".to_owned(), &listing(1), 0);
        insert_render_ahead_listing(&mut entries, "k".repeat(8193), &listing(1), 2);
        insert_render_ahead_listing(&mut entries, "k".to_owned(), &listing(251), 2);
        assert_eq!(entries.len(), 0);

        insert_render_ahead_listing(&mut entries, "k".repeat(8192), &listing(250), 2);
        assert_eq!(entries["k".repeat(8192).as_str()].pages.total(), 250);
    }

    #[tokio::test]
    async fn a_listing_reads_on_until_enough_visible_pages_are_found() {
        let runtime = readable_site()
            .rows(
                [PAGES, "OFFSET 2"],
                [stored(3, "three"), stored(4, "_admin")],
            )
            .rows(PAGES, [stored(1, "_admin"), stored(2, "two")])
            .start()
            .await;
        for (target, expected, batches) in [(1, vec![2], 1), (2, vec![2, 3], 2)] {
            let before = runtime.count(PAGES);
            let found = find_viewable_list_pages_rows_with_batch_floor(
                &runtime.ctx(),
                None,
                listing_query(Some(OrderProperty::FullSlug)),
                target,
                &mut BTreeMap::new(),
                None,
                2,
            )
            .await
            .unwrap();
            assert_eq!(ids(&found.pages), expected);
            assert!(found.view_permission_filtering_applied);
            assert!(found.scan_complete);
            assert_eq!(runtime.count(PAGES) - before, batches);
        }
        assert_eq!(runtime.count([PAGES, "LIMIT 2"]), 3);
    }

    #[tokio::test]
    async fn a_listing_with_no_pages_is_complete_and_empty() {
        let runtime = readable_site().start().await;
        let found = find_viewable_list_pages_rows(
            &runtime.ctx(),
            None,
            listing_query(None),
            3,
            &mut BTreeMap::new(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(ids(&found.pages), Vec::<i64>::new());
        assert!(found.scan_complete);
        assert!(!found.view_permission_filtering_applied);
        assert_eq!(runtime.count([PAGES, "LIMIT 250"]), 1);
    }

    #[tokio::test]
    async fn the_runtime_filters_every_kind_of_scan_for_its_viewer() {
        let runtime = readable_site()
            .rows(PAGES, [stored(1, "one"), stored(2, "_admin")])
            .start()
            .await;
        let ctx = runtime.ctx();
        let render = RenderRuntime::for_viewer(&ctx, VIEWER);
        let query = || listing_query(Some(OrderProperty::FullSlug));

        let listed = render
            .find_viewable_list_pages_rows(query(), 5, &mut BTreeMap::new(), None)
            .await
            .unwrap();
        assert_eq!(ids(&listed.pages), [1]);
        let counted = render
            .find_viewable_count_pages_rows(query(), 5, &mut BTreeMap::new())
            .await
            .unwrap();
        assert_eq!(ids(counted.sample.pages()), [1]);
        assert_eq!(runtime.count([PAGES, "ORDER BY"]), 2);
        let unordered = render
            .find_viewable_count_pages_rows_unordered(query(), 5, &mut BTreeMap::new())
            .await
            .unwrap();
        assert_eq!(ids(unordered.sample.pages()), [1]);
        assert_eq!(runtime.count([PAGES, "ORDER BY"]), 2);
        assert_eq!(runtime.count(PAGES), 3);
        assert_eq!(
            runtime.count(["FROM \"relation\"", "\"from_id\" = 20", "IN (1, 2)"]),
            3
        );
    }

    #[tokio::test]
    async fn an_attributed_page_is_checked_on_its_own() {
        let attribution = relation::Model {
            relation_id: 1,
            relation_type: RelationType::PageAttribution,
            dest_type: RelationObjectType::Page,
            dest_id: 2,
            from_type: RelationObjectType::User,
            from_id: 20,
            metadata: serde_json::json!({}),
            created_by: 20,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        };
        let runtime = readable_site()
            .rows(
                ["FROM \"relation\"", "\"dest_id\" IN (1, 2, 3, 4)"],
                [attribution],
            )
            .rows(
                PAGES,
                [
                    stored(1, "_admin"),
                    stored(2, "written"),
                    stored(3, "other"),
                    stored(4, "_ADMIN"),
                ],
            )
            .start()
            .await;
        let found = async |ctx: &super::ServiceContext<'_>| {
            find_viewable_count_pages_rows(
                ctx,
                VIEWER,
                listing_query(None),
                5,
                &mut BTreeMap::new(),
            )
            .await
        };
        let rows = found(&runtime.ctx()).await.unwrap();
        assert_eq!(ids(rows.sample.pages()), [2, 3]);
        assert!(rows.view_permission_filtering_applied);

        let failed = runtime.assert_every_failure_is_reported(found).await;
        assert!(failed > 5, "{failed}");
    }

    #[tokio::test]
    async fn a_cascade_runs_each_query_once_per_viewer() {
        let runtime = readable_site()
            .rows(PAGES, [stored(1, "one")])
            .start()
            .await;
        let ctx = runtime
            .ctx()
            .with_cascade_page_query_cache(Arc::new(Mutex::default()));
        for (viewer, page_queries) in [(None, 1), (None, 1), (VIEWER, 2), (VIEWER, 2)] {
            let rows = find_viewable_count_pages_rows(
                &ctx,
                viewer,
                listing_query(None),
                5,
                &mut BTreeMap::new(),
            )
            .await
            .unwrap();
            assert_eq!(ids(rows.sample.pages()), [1]);
            assert_eq!(runtime.count(PAGES), page_queries, "{viewer:?}");
        }
    }

    #[tokio::test]
    async fn render_ahead_shares_listings_but_filters_them_for_each_page() {
        for order in [None, Some(seeded())] {
            let runtime = readable_site()
                .rows(PAGES, [stored(1, "one"), stored(2, "_admin")])
                .start()
                .await;
            let ctx = runtime
                .ctx()
                .with_render_ahead_cache(Arc::new(RenderAheadCache::default()));
            for _ in 0..2 {
                let found = find_viewable_list_pages_rows(
                    &ctx,
                    None,
                    listing_query(order.clone()),
                    5,
                    &mut BTreeMap::new(),
                    None,
                )
                .await
                .unwrap();
                assert_eq!(ids(&found.pages), [1]);
                assert!(found.view_permission_filtering_applied);
                assert_eq!(runtime.count(PAGES), 1, "{order:?}");
            }
            let listings = ctx.render_ahead_cache().unwrap().listings.lock().unwrap();
            assert_eq!(
                listings
                    .values()
                    .map(|kept| ids(&kept.pages))
                    .collect::<Vec<_>>(),
                [[1, 2]]
            );
        }
    }

    #[tokio::test]
    async fn a_seeded_listing_scans_everything_when_its_prefix_hides_pages() {
        let runtime = readable_site()
            .rows(
                [PAGES, "LIMIT 50000"],
                [stored(1, "_admin"), stored(2, "two"), stored(3, "three")],
            )
            .rows([PAGES, "LIMIT 2"], [stored(1, "_admin"), stored(2, "two")])
            .start()
            .await;
        let found = async |ctx: &super::ServiceContext<'_>| {
            find_viewable_list_pages_rows(
                ctx,
                None,
                listing_query(Some(seeded())),
                2,
                &mut BTreeMap::new(),
                None,
            )
            .await
        };
        let rows = found(&runtime.ctx()).await.unwrap();
        assert_eq!(ids(&rows.pages), [2, 3]);
        assert!(rows.view_permission_filtering_applied);
        assert!(rows.scan_complete);
        assert_eq!(runtime.count(PAGES), 2);
        runtime.assert_every_failure_is_reported(found).await;
    }

    /// Answers `query` from a listing that an earlier page of the batch stored.
    async fn found_in_batch(
        query: PageQuery<'static>,
        target_count: usize,
        row_limit: u64,
        listing: PageQueryResultEnvelope,
    ) -> ViewableCountPagesRows {
        let mut key_query = query.clone();
        key_query.pagination.limit = Some(row_limit);
        let key =
            render_ahead_listing_cache_key(&key_query, target_count, 250, false, false)
                .unwrap();
        let batch = Arc::new(RenderAheadCache::default());
        batch
            .listings
            .lock()
            .unwrap()
            .insert(key, Arc::new(listing));
        let runtime = readable_site().start().await;
        let ctx = runtime.ctx().with_render_ahead_cache(batch);
        let rows = find_viewable_count_pages_rows(
            &ctx,
            None,
            query,
            target_count,
            &mut BTreeMap::new(),
        )
        .await
        .unwrap();
        assert_eq!(runtime.count(PAGES), 0);
        rows
    }

    #[tokio::test]
    async fn a_scan_that_reaches_a_limit_reports_a_capped_sample() {
        let full_scan = || PageQueryResultEnvelope {
            pages: FoundPages {
                pages: (0..50_000).map(test_found_row).collect(),
            },
            metadata: Default::default(),
        };
        let ordered =
            found_in_batch(listing_query(None), 50_000, 50_000, full_scan()).await;
        assert!(matches!(&ordered.sample, CountPagesSample::Capped(_)));
        assert_eq!(ordered.sample.pages().total(), 50_000);

        let random =
            found_in_batch(listing_query(Some(seeded())), 3, 50_000, full_scan()).await;
        assert!(matches!(
            &random.sample,
            CountPagesSample::RandomSampleCapped(_)
        ));
        assert_eq!(ids(random.sample.pages()), [0, 1, 2]);
        assert!(!random.view_permission_filtering_applied);
    }

    #[tokio::test]
    async fn too_many_candidates_empty_an_ordered_listing_but_not_a_random_one() {
        let over_cap = || PageQueryResultEnvelope {
            pages: FoundPages {
                pages: vec![test_found_row(1)],
            },
            metadata: PageQueryResultMetadata {
                cap_exceeded: true,
                ..Default::default()
            },
        };
        let ordered = found_in_batch(listing_query(None), 5, 250, over_cap()).await;
        assert!(matches!(&ordered.sample, CountPagesSample::Capped(_)));
        assert_eq!(ids(ordered.sample.pages()), Vec::<i64>::new());
        assert!(ordered.metadata.cap_exceeded);

        let random =
            found_in_batch(listing_query(Some(seeded())), 5, 50_000, over_cap()).await;
        assert!(random.sample.is_complete());
        assert_eq!(ids(random.sample.pages()), [1]);
        assert!(!random.metadata.cap_exceeded);
    }
}
