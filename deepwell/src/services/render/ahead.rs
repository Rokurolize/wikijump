/*
 * services/render/ahead.rs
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

use super::corpus::{parse_boolish, parse_positive_i64, parse_positive_usize};
use super::generator::COMPILED_GENERATOR;
use super::{CorpusRenderScope, CorpusRenderStage, CorpusRenderTrace, StageGuard};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::runtime::ServerState;
use crate::services::context::{CachedNavRender, NavRenderCacheKey, RenderAheadCache};
use crate::services::public_cache::PublicContentCache;
use crate::services::render::transaction::{
    begin_render_ahead_transaction, classify_render_lock_error, is_render_lock_blocked,
};
use crate::services::{PageRevisionService, ServiceContext};
use crate::types::PageId;
use exn::ErrorExt;
use futures::{StreamExt, stream};
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement, TransactionTrait, Value};
use std::collections::{BTreeMap, HashMap};
use std::env;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const ACTION: &str = "render-ahead";
const DEFAULT_BATCH_SIZE: i64 = 200;
const DEFAULT_CONCURRENCY: usize = 24;
const MAX_COMMIT_PAGES: usize = 50;
const MAX_LINKED_COMMIT_PAGES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommitGroup {
    Single,
    Linked,
    Simple,
}

#[derive(Clone, Copy)]
struct Candidate {
    id: PageId,
    group: CommitGroup,
}

fn prioritize(candidates: &mut [Candidate], priorities: &[i64]) {
    let ranks: BTreeMap<_, _> = priorities
        .iter()
        .copied()
        .enumerate()
        .rev()
        .map(|(rank, id)| (id, rank))
        .collect();
    for candidate in candidates.iter_mut() {
        if ranks.contains_key(&candidate.id.page_id) {
            candidate.group = CommitGroup::Single;
        }
    }
    candidates.sort_by_key(|candidate| {
        let id = candidate.id;
        (
            ranks.get(&id.page_id).copied().unwrap_or(usize::MAX),
            id.site_id,
            id.category_id,
        )
    });
}

fn commit_groups(candidates: &[Candidate]) -> Vec<Vec<PageId>> {
    let mut groups = Vec::new();
    let mut simple = Vec::new();
    let mut linked = Vec::new();
    for candidate in candidates {
        let (group, limit) = match candidate.group {
            CommitGroup::Single => {
                groups.push(vec![candidate.id]);
                continue;
            }
            CommitGroup::Simple => (&mut simple, MAX_COMMIT_PAGES),
            CommitGroup::Linked => (&mut linked, MAX_LINKED_COMMIT_PAGES),
        };
        group.push(candidate.id);
        if group.len() == limit {
            groups.push(std::mem::take(group));
        }
    }
    groups.extend(
        [linked, simple]
            .into_iter()
            .filter(|group| !group.is_empty()),
    );
    groups
}

const MAX_REPORTED_FAILURES: usize = 50;
const MAX_REPORTED_SLOW_RENDERS: usize = 50;
const SLOW_RENDER_MS: u64 = 1_000;

#[derive(Debug)]
struct ValidAheadRowPredicate {
    compiled_generator: String,
    rendered_at_or_after: OffsetDateTime,
}

impl ValidAheadRowPredicate {
    fn new(compiled_generator: String, rendered_at_or_after: OffsetDateTime) -> Self {
        Self {
            compiled_generator,
            rendered_at_or_after,
        }
    }

    fn bind(&self, values: &mut Vec<Value>) {
        values.push(Value::from(self.compiled_generator.clone()));
        values.push(Value::from(self.rendered_at_or_after));
    }
}

impl fmt::Display for ValidAheadRowPredicate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(
            "ahead.revision_id = revision.revision_id \
             AND ahead.compiled_generator = $1 \
             AND ahead.wikitext_hash = revision.wikitext_hash \
             AND ahead.source_updated_at IS NOT DISTINCT FROM revision.updated_at \
             AND ahead.rendered_at >= $2",
        )
    }
}

#[derive(Debug)]
pub struct RenderAheadService;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderAheadSettings {
    pub batch_size: i64,
    pub concurrency: usize,
    pub not_before: Option<OffsetDateTime>,
    pub page_ids: Option<Vec<i64>>,
    pub priority: Vec<i64>,
    pub dry_run: bool,
    pub trace: bool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct RenderAheadSummary {
    action: &'static str,
    compiled_generator: String,
    dry_run: bool,
    batch_size: i64,
    concurrency: usize,
    candidates: usize,
    rendered: usize,
    failed: usize,
    failed_page_ids: Vec<i64>,
    lock_blocked_page_ids: Vec<i64>,
    link_reader_page_ids: Vec<i64>,
    stale_without_valid_ahead: i64,
    elapsed_ms: u128,
    rows_per_sec: f64,
    failures: Vec<RenderAheadFailure>,
    slow_renders: usize,
    slowest_renders: Vec<RenderAheadTiming>,
    trace_timings: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RenderAheadTiming {
    site_id: i64,
    page_id: i64,
    elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RenderAheadFailure {
    site_id: i64,
    page_id: i64,
    lock_blocked: bool,
    error: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RenderAheadPromotion {
    pub compiled_generator: String,
    pub promoted: i64,
    pub discarded: i64,
    pub site_ids: Vec<i64>,
}

impl RenderAheadSettings {
    pub fn from_env() -> Result<Self> {
        Self::from_getter(|name| env::var(name).ok())
    }

    pub(crate) fn from_getter(
        mut get: impl FnMut(&str) -> Option<String>,
    ) -> Result<Self> {
        Ok(Self {
            batch_size: parse_positive_i64(
                "DEEPWELL_RENDER_AHEAD_BATCH_SIZE",
                get("DEEPWELL_RENDER_AHEAD_BATCH_SIZE"),
                DEFAULT_BATCH_SIZE,
            )?,
            concurrency: parse_positive_usize(
                "DEEPWELL_RENDER_AHEAD_CONCURRENCY",
                get("DEEPWELL_RENDER_AHEAD_CONCURRENCY"),
                DEFAULT_CONCURRENCY,
            )?,
            not_before: parse_not_before(get("DEEPWELL_RENDER_AHEAD_NOT_BEFORE"))?,
            page_ids: parse_page_ids(
                "DEEPWELL_RENDER_AHEAD_PAGE_IDS",
                get("DEEPWELL_RENDER_AHEAD_PAGE_IDS"),
            )?,
            priority: parse_page_ids(
                "DEEPWELL_RENDER_AHEAD_PRIORITY",
                get("DEEPWELL_RENDER_AHEAD_PRIORITY"),
            )?
            .unwrap_or_default(),
            dry_run: parse_boolish(
                "DEEPWELL_RENDER_AHEAD_DRY_RUN",
                get("DEEPWELL_RENDER_AHEAD_DRY_RUN"),
            )?
            .unwrap_or(true),
            trace: parse_boolish(
                "DEEPWELL_RENDER_AHEAD_TRACE",
                get("DEEPWELL_RENDER_AHEAD_TRACE"),
            )?
            .unwrap_or(false),
        })
    }
}

impl RenderAheadService {
    pub async fn run(
        state: &ServerState,
        settings: RenderAheadSettings,
    ) -> Result<RenderAheadSummary> {
        let started_at = Instant::now();
        let mut rendered = 0;
        let mut failures = Vec::new();
        let mut failed_page_ids = Vec::new();
        let mut lock_blocked_page_ids = Vec::new();
        let mut link_reader_page_ids = Vec::new();
        let mut timings = Vec::new();
        let mut trace_timings = BTreeMap::<String, u64>::new();

        let mut candidates = Vec::new();
        let mut after_page_id = 0;
        loop {
            let batch = Self::select_candidates(state, &settings, after_page_id).await?;
            let Some(last) = batch.last() else {
                break;
            };
            after_page_id = last.id.page_id;
            candidates.extend(batch);
        }
        let candidate_count = candidates.len();

        if !settings.dry_run {
            prioritize(&mut candidates, &settings.priority);
            let trace_enabled = settings.trace;
            let texts = Arc::default();
            let groups =
                candidates
                    .chunks(settings.batch_size as usize)
                    .flat_map(|batch| {
                        let cache = Arc::new(
                            RenderAheadCache::new(Arc::clone(&texts)).with_input_ids(
                                batch.iter().map(|candidate| candidate.id.page_id),
                            ),
                        );
                        commit_groups(batch)
                            .into_iter()
                            .map(move |ids| (ids, Arc::clone(&cache)))
                    });
            let mut results = stream::iter(groups)
                .map(|(ids, cache)| async move {
                    let task = tokio::spawn({
                        let state = state.clone();
                        let ids = ids.clone();
                        async move {
                            match Self::render_group(&state, &ids, trace_enabled, &cache).await {
                                Ok(results) => results,
                                Err(error) if ids.len() == 1 => vec![Err(error)],
                                Err(error) => {
                                    warn!("retrying {} render-ahead pages individually after batch failure: {error}", ids.len());
                                    let mut results = Vec::with_capacity(ids.len());
                                    for id in ids {
                                        results.push(match Self::render_group(&state, &[id], trace_enabled, &cache).await {
                                            Ok(mut single) => single.remove(0),
                                            Err(error) => Err(error),
                                        });
                                    }
                                    results
                                }
                            }
                        }
                    });
                    let results = task.await.unwrap_or_else(|error| {
                        ids.iter().map(|id| Err(Error::new(
                            format!("render-ahead task for page ID {} failed: {error}", id.page_id),
                            ErrorType::Render,
                        ).raise())).collect()
                    });
                    stream::iter(ids.into_iter().zip(results))
                })
                .buffer_unordered(settings.concurrency)
                .flatten();

            while let Some((id, result)) = results.next().await {
                match result {
                    Ok((
                        RenderedAhead {
                            reads_link_graph,
                            trace_timings: page_trace_timings,
                        },
                        elapsed_ms,
                    )) => {
                        rendered += 1;
                        for (stage, micros) in page_trace_timings {
                            *trace_timings.entry(stage).or_insert(0) += micros;
                        }
                        timings.push(RenderAheadTiming {
                            site_id: id.site_id,
                            page_id: id.page_id,
                            elapsed_ms,
                        });
                        if reads_link_graph {
                            link_reader_page_ids.push(id.page_id);
                        }
                    }
                    Err(error) => {
                        let error = classify_render_lock_error(error);
                        failed_page_ids.push(id.page_id);
                        let lock_blocked = is_render_lock_blocked(&error);
                        if lock_blocked {
                            lock_blocked_page_ids.push(id.page_id);
                        }
                        warn!(
                            "render-ahead failed for page ID {} on site ID {}: {error}",
                            id.page_id, id.site_id,
                        );
                        if failures.len() < MAX_REPORTED_FAILURES {
                            failures.push(RenderAheadFailure {
                                site_id: id.site_id,
                                page_id: id.page_id,
                                lock_blocked,
                                error: format!("{error:?}"),
                            });
                        }
                    }
                }
            }
        }

        let stale_without_valid_ahead =
            Self::count_stale_without_valid_ahead(state, &settings).await?;
        let elapsed = started_at.elapsed();
        let elapsed_secs = elapsed.as_secs_f64();
        failed_page_ids.sort_unstable();
        lock_blocked_page_ids.sort_unstable();
        lock_blocked_page_ids.dedup();
        link_reader_page_ids.sort_unstable();
        let (slow_renders, slowest_renders) = slowest_renders(timings);
        Ok(RenderAheadSummary {
            action: ACTION,
            compiled_generator: COMPILED_GENERATOR.clone(),
            dry_run: settings.dry_run,
            batch_size: settings.batch_size,
            concurrency: settings.concurrency,
            candidates: candidate_count,
            rendered,
            failed: failed_page_ids.len(),
            failed_page_ids,
            lock_blocked_page_ids,
            link_reader_page_ids,
            stale_without_valid_ahead,
            elapsed_ms: elapsed.as_millis(),
            rows_per_sec: if elapsed_secs > 0.0 {
                rendered as f64 / elapsed_secs
            } else {
                0.0
            },
            failures,
            slow_renders,
            slowest_renders,
            trace_timings,
        })
    }

    pub async fn promote(
        state: &ServerState,
        page_ids: Option<&[i64]>,
    ) -> Result<RenderAheadPromotion> {
        let make_error =
            || Error::new("failed to promote render-ahead output", ErrorType::Render);
        let generator = COMPILED_GENERATOR.clone();
        let page_filter = page_ids.map(|ids| ids.to_vec());
        let valid_ahead_row =
            ValidAheadRowPredicate::new(generator.clone(), OffsetDateTime::UNIX_EPOCH);
        let mut values = Vec::new();
        valid_ahead_row.bind(&mut values);
        values.push(Value::from(page_filter));
        let txn = state.database.begin().await.or_raise(make_error)?;
        let row = txn
            .query_one_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                format!(
                    r#"
                    WITH promoted AS (
                        UPDATE page_revision AS revision SET
                            updated_at = NOW(),
                            compiled_body_html_hash = ahead.compiled_body_html_hash,
                            compiled_body_styles_hash = ahead.compiled_body_styles_hash,
                            compiled_top_bar_html_hash = ahead.compiled_top_bar_html_hash,
                            compiled_side_bar_html_hash = ahead.compiled_side_bar_html_hash,
                            compiled_at = ahead.compiled_at,
                            compiled_generator = ahead.compiled_generator
                        FROM page_revision_render_ahead AS ahead
                        JOIN page ON page.latest_revision_id = ahead.revision_id
                        WHERE {valid_ahead_row}
                        AND page.deleted_at IS NULL
                        AND revision.compiled_generator <> $1
                        AND ($3::BIGINT[] IS NULL OR ahead.page_id = ANY($3))
                        RETURNING revision.revision_id, revision.site_id
                    ),
                    discarded AS (
                        DELETE FROM page_revision_render_ahead AS ahead
                        WHERE ahead.compiled_generator = $1
                        AND ($3::BIGINT[] IS NULL OR ahead.page_id = ANY($3))
                        RETURNING ahead.revision_id
                    )
                    SELECT
                        (SELECT COUNT(*) FROM promoted) AS promoted,
                        (SELECT COUNT(*) FROM discarded) AS removed,
                        COALESCE(
                            (SELECT ARRAY_AGG(DISTINCT site_id ORDER BY site_id) FROM promoted),
                            '{{}}'::BIGINT[]
                        ) AS site_ids
                    "#,
                ),
                values,
            ))
            .await
            .or_raise(make_error)?
            .ok_or_else(make_error)?;
        let promoted: i64 = row.try_get("", "promoted").or_raise(make_error)?;
        let removed: i64 = row.try_get("", "removed").or_raise(make_error)?;
        let site_ids: Vec<i64> = row.try_get("", "site_ids").or_raise(make_error)?;
        txn.commit().await.or_raise(make_error)?;

        for &site_id in &site_ids {
            PublicContentCache::invalidate_site_for_state(state, site_id)
                .await
                .or_raise(make_error)?;
        }

        Ok(RenderAheadPromotion {
            compiled_generator: generator,
            promoted,
            discarded: removed - promoted,
            site_ids,
        })
    }

    async fn select_candidates(
        state: &ServerState,
        settings: &RenderAheadSettings,
        after_page_id: i64,
    ) -> Result<Vec<Candidate>> {
        let make_error = || {
            Error::new(
                "failed to select render-ahead candidates",
                ErrorType::Render,
            )
        };
        let valid_ahead_row =
            ValidAheadRowPredicate::new(COMPILED_GENERATOR.clone(), not_before(settings));
        let mut values = Vec::new();
        valid_ahead_row.bind(&mut values);
        values.extend([
            Value::from(after_page_id),
            Value::from(settings.page_ids.clone()),
            Value::from(settings.batch_size),
        ]);
        let rows = state
            .database
            .query_all_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                format!(
                    r#"
                    SELECT page.page_id, page.site_id, page.page_category_id,
                           EXISTS (SELECT 1 FROM text_block b WHERE b.page_id = page.page_id) AS has_blocks,
                           EXISTS (SELECT 1 FROM page_link l WHERE l.page_id = page.page_id)
                           OR EXISTS (SELECT 1 FROM page_connection c WHERE c.from_page_id = page.page_id) AS has_links
                    FROM page
                    JOIN page_revision AS revision
                        ON revision.revision_id = page.latest_revision_id
                    WHERE page.deleted_at IS NULL
                    AND revision.compiled_generator <> $1
                    AND page.page_id > $3
                    AND ($4::BIGINT[] IS NULL OR page.page_id = ANY($4))
                    AND NOT EXISTS (
                        SELECT 1 FROM page_revision_render_ahead AS ahead
                        WHERE {valid_ahead_row}
                    )
                    ORDER BY page.page_id
                    LIMIT $5
                    "#,
                ),
                values,
            ))
            .await
            .or_raise(make_error)?;

        rows.iter()
            .map(|row| {
                Ok(Candidate {
                    group: if row.try_get("", "has_blocks").or_raise(make_error)? {
                        CommitGroup::Single
                    } else if row.try_get("", "has_links").or_raise(make_error)? {
                        CommitGroup::Linked
                    } else {
                        CommitGroup::Simple
                    },
                    id: PageId {
                        page_id: row.try_get("", "page_id").or_raise(make_error)?,
                        site_id: row.try_get("", "site_id").or_raise(make_error)?,
                        category_id: row
                            .try_get("", "page_category_id")
                            .or_raise(make_error)?,
                    },
                })
            })
            .collect()
    }

    async fn count_stale_without_valid_ahead(
        state: &ServerState,
        settings: &RenderAheadSettings,
    ) -> Result<i64> {
        let make_error =
            || Error::new("failed to count render-ahead stragglers", ErrorType::Render);
        let valid_ahead_row =
            ValidAheadRowPredicate::new(COMPILED_GENERATOR.clone(), not_before(settings));
        let mut values = Vec::new();
        valid_ahead_row.bind(&mut values);
        values.push(Value::from(settings.page_ids.clone()));
        let row = state
            .database
            .query_one_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                format!(
                    r#"
                    SELECT COUNT(*) AS stale
                    FROM page
                    JOIN page_revision AS revision
                        ON revision.revision_id = page.latest_revision_id
                    WHERE page.deleted_at IS NULL
                    AND revision.compiled_generator <> $1
                    AND ($3::BIGINT[] IS NULL OR page.page_id = ANY($3))
                    AND NOT EXISTS (
                        SELECT 1 FROM page_revision_render_ahead AS ahead
                        WHERE {valid_ahead_row}
                    )
                    "#,
                ),
                values,
            ))
            .await
            .or_raise(make_error)?
            .ok_or_else(make_error)?;
        row.try_get("", "stale").or_raise(make_error)
    }

    async fn render_group(
        state: &ServerState,
        ids: &[PageId],
        trace_enabled: bool,
        cache: &Arc<RenderAheadCache>,
    ) -> Result<Vec<Result<(RenderedAhead, u64)>>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to render ahead group beginning at page ID {}",
                    ids[0].page_id
                ),
                ErrorType::Render,
            )
        };
        let traces = ids
            .iter()
            .map(|_| trace_enabled.then(CorpusRenderTrace::new))
            .collect::<Vec<_>>();
        let scope = |i: usize| {
            traces[i]
                .as_ref()
                .map(|trace| (trace, CorpusRenderScope::Rerender))
        };
        let txn = {
            let _stage = StageGuard::new(scope(0), CorpusRenderStage::TxBegin);
            begin_render_ahead_transaction(state)
                .await
                .or_raise(make_error)?
        };
        let nav_group_renders = Arc::new(Mutex::new(HashMap::<
            NavRenderCacheKey,
            CachedNavRender,
        >::new()));
        let contexts = ids
            .iter()
            .map(|_| {
                ServiceContext::new(state, &txn)
                    .with_render_ahead_cache(Arc::clone(cache))
                    .with_render_ahead_nav_group(Arc::clone(&nav_group_renders))
            })
            .collect::<Vec<_>>();
        let result: Result<_> = async {
            let mut rows = Vec::with_capacity(ids.len());
            let mut pending = Vec::with_capacity(ids.len());
            for (i, (&id, ctx)) in ids.iter().zip(&contexts).enumerate() {
                let started = Instant::now();
                rows.push(
                    PageRevisionService::prepare_ahead_row(ctx, id, traces[i].as_ref())
                        .await?,
                );
                pending.push((
                    ctx.drain_post_commit_actions()?,
                    ctx.link_graph_was_read(),
                    ctx.take_rendered_texts(),
                    elapsed_ms(started),
                ));
            }
            PageRevisionService::stage_ahead_rows(&txn, rows).await?;
            Ok(pending)
        }
        .await;
        let pending = match result {
            Ok(pending) => pending,
            Err(error) => {
                for ctx in &contexts {
                    ctx.discard_uncommitted_text_blocks().await;
                }
                drop(contexts);
                txn.rollback().await.or_raise(make_error)?;
                return Err(error);
            }
        };
        drop(contexts);
        {
            let _stage = StageGuard::new(scope(0), CorpusRenderStage::Commit);
            txn.commit().await.or_raise(make_error)?;
        }
        let mut results = Vec::with_capacity(ids.len());
        for (i, (actions, reads_link_graph, texts, elapsed)) in
            pending.into_iter().enumerate()
        {
            if let Ok(mut entries) = cache.texts.lock() {
                for (hash, text) in texts {
                    entries.insert(hash, text);
                }
            }
            let action_result = {
                let _stage = StageGuard::new(scope(i), CorpusRenderStage::PostCommit);
                ServiceContext::run_post_commit_actions_for_corpus_finalizer(
                    state, actions,
                )
                .await
                .or_raise(make_error)
            };
            results.push(action_result.map(|_| {
                (
                    RenderedAhead {
                        reads_link_graph,
                        trace_timings: traces[i]
                            .as_ref()
                            .map(|trace| trace.snapshot().timings)
                            .unwrap_or_default(),
                    },
                    elapsed,
                )
            }));
        }
        let group_nav_renders = nav_group_renders
            .lock()
            .map(|entries| entries.clone())
            .unwrap_or_default();
        cache.publish_nav_renders(group_nav_renders);
        Ok(results)
    }
}

#[derive(Debug, Clone)]
struct RenderedAhead {
    reads_link_graph: bool,
    trace_timings: BTreeMap<String, u64>,
}

fn elapsed_ms(started_at: Instant) -> u64 {
    u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn slowest_renders(
    mut timings: Vec<RenderAheadTiming>,
) -> (usize, Vec<RenderAheadTiming>) {
    let slow = timings
        .iter()
        .filter(|timing| timing.elapsed_ms >= SLOW_RENDER_MS)
        .count();
    timings.sort_unstable_by(|a, b| {
        b.elapsed_ms
            .cmp(&a.elapsed_ms)
            .then(a.page_id.cmp(&b.page_id))
    });
    timings.truncate(MAX_REPORTED_SLOW_RENDERS);
    (slow, timings)
}

fn not_before(settings: &RenderAheadSettings) -> OffsetDateTime {
    settings.not_before.unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

fn parse_not_before(value: Option<String>) -> Result<Option<OffsetDateTime>> {
    value
        .map(|value| {
            OffsetDateTime::parse(value.trim(), &Rfc3339).or_raise(|| {
                Error::new(
                    "DEEPWELL_RENDER_AHEAD_NOT_BEFORE must be an RFC 3339 timestamp",
                    ErrorType::ConfigSetup,
                )
            })
        })
        .transpose()
}

fn parse_page_ids(name: &'static str, value: Option<String>) -> Result<Option<Vec<i64>>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let ids = value
        .split(',')
        .map(|id| parse_positive_i64(name, Some(id.to_owned()), 0))
        .collect::<Result<Vec<_>>>()?;
    if ids.is_empty() {
        return Err(Error::new(
            format!("{name} must list at least one page ID"),
            ErrorType::ConfigSetup,
        )
        .into());
    }
    Ok(Some(ids))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn settings(values: &[(&str, &str)]) -> Result<RenderAheadSettings> {
        let values: HashMap<_, _> = values.iter().copied().collect();
        RenderAheadSettings::from_getter(|name| values.get(name).map(|v| (*v).to_owned()))
    }

    #[test]
    fn slow_pages_lead_without_changing_membership() {
        let mut candidates: Vec<_> = (1..=5)
            .map(|page_id| Candidate {
                id: PageId {
                    page_id,
                    site_id: 1,
                    category_id: 1,
                },
                group: CommitGroup::Simple,
            })
            .collect();
        prioritize(&mut candidates, &[4, 99, 2, 4]);
        let groups = commit_groups(&candidates);
        assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 3]);
        assert_eq!(
            groups
                .into_iter()
                .flatten()
                .map(|id| id.page_id)
                .collect::<Vec<_>>(),
            [4, 2, 1, 3, 5]
        );
    }

    #[test]
    fn slow_pages_lead_then_batches_group_sites_and_categories_stably() {
        let mut candidates = [(1, 2), (2, 1), (1, 1), (1, 2), (2, 2)]
            .into_iter()
            .enumerate()
            .map(|(index, (site_id, category_id))| Candidate {
                id: PageId {
                    page_id: index as i64 + 1,
                    site_id,
                    category_id,
                },
                group: CommitGroup::Simple,
            })
            .collect::<Vec<_>>();
        let order = |candidates: &[Candidate]| {
            candidates.iter().map(|c| c.id.page_id).collect::<Vec<_>>()
        };
        prioritize(&mut candidates, &[]);
        assert_eq!(order(&candidates), [3, 1, 4, 2, 5]);
        prioritize(&mut candidates, &[5, 4]);
        assert_eq!(order(&candidates), [5, 4, 3, 1, 2]);
        assert_eq!(candidates[0].group, CommitGroup::Single);
        assert_eq!(candidates[1].group, CommitGroup::Single);
    }

    #[test]
    fn pages_with_text_blocks_keep_single_commits() {
        let candidates = (1..=53)
            .map(|page_id| Candidate {
                id: PageId {
                    page_id,
                    site_id: 1,
                    category_id: 1,
                },
                group: if page_id == 3 {
                    CommitGroup::Single
                } else {
                    CommitGroup::Simple
                },
            })
            .collect::<Vec<_>>();
        let groups = commit_groups(&candidates);
        assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), [1, 50, 2]);
        assert_eq!(groups[0][0].page_id, 3);
        let mut ids = groups
            .into_iter()
            .flatten()
            .map(|id| id.page_id)
            .collect::<Vec<_>>();
        ids.sort_unstable();
        assert_eq!(ids, (1..=53).collect::<Vec<_>>());
    }

    #[test]
    fn linked_pages_share_short_commits_except_for_priority_pages() {
        let mut candidates = (1..=11)
            .map(|page_id| Candidate {
                id: PageId {
                    page_id,
                    site_id: 1,
                    category_id: 2,
                },
                group: CommitGroup::Linked,
            })
            .collect::<Vec<_>>();
        prioritize(&mut candidates, &[7, 8]);
        let groups = commit_groups(&candidates);
        assert_eq!(
            groups.iter().map(Vec::len).collect::<Vec<_>>(),
            [1, 1, 4, 4, 1]
        );
        assert_eq!(
            groups
                .into_iter()
                .flatten()
                .map(|id| id.page_id)
                .collect::<Vec<_>>(),
            [7, 8, 1, 2, 3, 4, 5, 6, 9, 10, 11]
        );
    }

    #[test]
    fn render_ahead_settings_default_to_a_dry_run() {
        let defaults = settings(&[]).expect("defaults should parse");
        assert_eq!(
            defaults,
            RenderAheadSettings {
                batch_size: DEFAULT_BATCH_SIZE,
                concurrency: DEFAULT_CONCURRENCY,
                not_before: None,
                page_ids: None,
                priority: vec![],
                dry_run: true,
                trace: false,
            },
        );
    }

    #[test]
    fn render_ahead_settings_parse_every_option() {
        let configured = settings(&[
            ("DEEPWELL_RENDER_AHEAD_BATCH_SIZE", "50"),
            ("DEEPWELL_RENDER_AHEAD_CONCURRENCY", "4"),
            ("DEEPWELL_RENDER_AHEAD_NOT_BEFORE", "2026-10-14T12:00:00Z"),
            ("DEEPWELL_RENDER_AHEAD_PAGE_IDS", "7, 3"),
            ("DEEPWELL_RENDER_AHEAD_DRY_RUN", "false"),
            ("DEEPWELL_RENDER_AHEAD_TRACE", "true"),
        ])
        .expect("configured settings should parse");
        assert_eq!(configured.batch_size, 50);
        assert_eq!(configured.concurrency, 4);
        assert_eq!(
            configured.not_before,
            Some(OffsetDateTime::parse("2026-10-14T12:00:00Z", &Rfc3339).unwrap()),
        );
        assert_eq!(configured.page_ids, Some(vec![7, 3]));
        assert!(!configured.dry_run);
        assert!(configured.trace);
    }

    #[test]
    fn summary_counts_slow_renders_and_keeps_the_slowest_first() {
        let timing = |page_id, elapsed_ms| RenderAheadTiming {
            site_id: 1,
            page_id,
            elapsed_ms,
        };
        let mut timings: Vec<_> = (0..120).map(|page_id| timing(page_id, 10)).collect();
        timings.extend([timing(500, 999), timing(501, 1_000), timing(502, 4_200)]);

        let (slow, slowest) = slowest_renders(timings);

        assert_eq!(slow, 2);
        assert_eq!(slowest.len(), MAX_REPORTED_SLOW_RENDERS);
        assert_eq!(
            slowest[..4],
            [
                timing(502, 4_200),
                timing(501, 1_000),
                timing(500, 999),
                timing(0, 10)
            ],
        );
    }

    #[test]
    fn render_ahead_settings_reject_invalid_values() {
        for (name, value) in [
            ("DEEPWELL_RENDER_AHEAD_BATCH_SIZE", "0"),
            ("DEEPWELL_RENDER_AHEAD_CONCURRENCY", "-1"),
            ("DEEPWELL_RENDER_AHEAD_NOT_BEFORE", "yesterday"),
            ("DEEPWELL_RENDER_AHEAD_PAGE_IDS", ""),
            ("DEEPWELL_RENDER_AHEAD_PAGE_IDS", "1,x"),
            ("DEEPWELL_RENDER_AHEAD_DRY_RUN", "maybe"),
            ("DEEPWELL_RENDER_AHEAD_TRACE", "maybe"),
        ] {
            assert!(settings(&[(name, value)]).is_err(), "{name}={value:?}");
        }
    }
}
