/*
 * services/text.rs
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

use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::hash::{TEXT_HASH_LENGTH, TextHash, k12_hash};
use crate::models::forum_post::{self, Entity as ForumPost};
use crate::models::forum_post_revision::{self, Entity as ForumPostRevision};
use crate::models::forum_thread::{self, Entity as ForumThread};
use crate::models::message::{self, Entity as Message};
use crate::models::message_draft::{self, Entity as MessageDraft};
use crate::models::message_record::{self, Entity as MessageRecord};
use crate::models::page::{self, Entity as Page};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::text::{self, Entity as Text};
use crate::services::ServiceContext;
use crate::services::permission::PermissionService;
use pastey::paste;
use sea_orm::sea_query::{DynIden, Expr, ExprTrait, IntoIden, OnConflict, TableRef};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseBackend, EntityName, EntityTrait,
    Identity, Iterable, JoinType, QueryFilter, QueryOrder, QuerySelect, RelationTrait,
    Select, Set, Statement, TransactionTrait, Value,
};
use sea_query::{Alias, LockType, Query};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Instant;

#[derive(Debug)]
pub struct TextService;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum TextPruneOutcome {
    Completed {
        scanned_rows: u64,
        deleted_rows: u64,
        batches: u64,
        scan_completed: bool,
    },
    LockHeld,
}

const TEXT_PRUNE_STATE_ID: i16 = 0;

fn distinct_hashes(hashes: &[Option<&[u8]>]) -> Vec<Vec<u8>> {
    let distinct: BTreeSet<&[u8]> = hashes.iter().copied().flatten().collect();
    distinct.into_iter().map(<[u8]>::to_vec).collect()
}

fn arrange_texts(
    hashes: &[Option<&[u8]>],
    mut stored: HashMap<Vec<u8>, String>,
) -> Result<Vec<Option<String>>> {
    let mut texts = Vec::with_capacity(hashes.len());
    for (index, hash) in hashes.iter().enumerate() {
        let Some(hash) = hash else {
            texts.push(None);
            continue;
        };
        let text = if hashes[index + 1..].contains(&Some(hash)) {
            stored.get(*hash).cloned()
        } else {
            stored.remove(*hash)
        };
        if text.is_none() {
            bail!(Error::new(
                "text entry does not exist",
                ErrorType::TextNotFound,
            ));
        }
        texts.push(text);
    }
    Ok(texts)
}

fn forum_page_for_revision(
    revision: &forum_post_revision::Model,
    live_post_ids: &HashSet<i64>,
    live_threads: &HashMap<i64, (i64, Option<i64>)>,
) -> Option<i64> {
    if !live_post_ids.contains(&revision.forum_post_id) {
        return None;
    }
    let Some((thread_site_id, Some(page_id))) =
        live_threads.get(&revision.forum_thread_id)
    else {
        return None;
    };
    if *thread_site_id != revision.site_id {
        return None;
    }
    Some(*page_id)
}

impl TextService {
    fn check_hash_length(hash: &[u8]) -> Result<()> {
        if hash.len() != TEXT_HASH_LENGTH {
            let message = format!(
                "failed to get text entry, hash should be {} bytes, but is {} bytes",
                TEXT_HASH_LENGTH,
                hash.len(),
            );
            error!("{message}");
            bail!(Error::new(message, ErrorType::BadRequest));
        }
        Ok(())
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        hash: &[u8],
    ) -> Result<Option<String>> {
        Self::check_hash_length(hash)?;

        if let Some(cache) = ctx.render_ahead_cache()
            && let Some(value) = cache
                .texts
                .lock()
                .ok()
                .and_then(|mut texts| texts.get(hash))
        {
            return Ok(Some(value.to_string()));
        }
        let txn = ctx.transaction();
        let contents = Text::find()
            .filter(text::Column::Hash.eq(hash))
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to get optional text entry", ErrorType::Text)
            })?
            .map(|model| model.contents);

        if let Some(text) = &contents
            && let Ok(key) = TextHash::try_from(hash)
        {
            ctx.remember_render_text(key, text);
        }
        Ok(contents)
    }

    /// Loads every text in `hashes` with one query, in the order given. A
    /// `None` hash has no text; a hash without a stored text is an error.
    ///
    /// Does not consult the render-ahead cache.
    pub async fn get_many<const N: usize>(
        ctx: &ServiceContext<'_>,
        hashes: [Option<&[u8]>; N],
    ) -> Result<[Option<String>; N]> {
        let texts = Self::load_texts(ctx, &hashes).await?;
        Ok(texts.try_into().expect("one entry per requested hash"))
    }

    /// [`Self::get_many`] for a run-time number of hashes. Sends no query when
    /// there are none.
    pub async fn get_all<'a>(
        ctx: &ServiceContext<'_>,
        hashes: impl IntoIterator<Item = &'a [u8]>,
    ) -> Result<Vec<String>> {
        let hashes = hashes.into_iter().map(Some).collect::<Vec<_>>();
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        let texts = Self::load_texts(ctx, &hashes).await?;
        Ok(texts.into_iter().flatten().collect())
    }

    /// The stored texts among `hashes`, by hash, loaded with one query.
    pub async fn get_stored<'a>(
        ctx: &ServiceContext<'_>,
        hashes: impl IntoIterator<Item = &'a [u8]>,
    ) -> Result<HashMap<Vec<u8>, String>> {
        let hashes = hashes.into_iter().map(Some).collect::<Vec<_>>();
        Self::find_texts(ctx, &hashes).await
    }

    async fn load_texts(
        ctx: &ServiceContext<'_>,
        hashes: &[Option<&[u8]>],
    ) -> Result<Vec<Option<String>>> {
        let stored = Self::find_texts(ctx, hashes).await?;
        arrange_texts(hashes, stored)
    }

    async fn find_texts(
        ctx: &ServiceContext<'_>,
        hashes: &[Option<&[u8]>],
    ) -> Result<HashMap<Vec<u8>, String>> {
        for hash in hashes.iter().flatten() {
            Self::check_hash_length(hash)?;
        }

        Ok(Text::find()
            .filter(Expr::cust_with_values(
                r#""text"."hash" = ANY($1)"#,
                [distinct_hashes(hashes)],
            ))
            .all(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to get text entries", ErrorType::Text))?
            .into_iter()
            .map(|model| (model.hash, model.contents))
            .collect())
    }

    #[inline]
    pub async fn get(ctx: &ServiceContext<'_>, hash: &[u8]) -> Result<String> {
        find_or_error!(Self::get_optional(ctx, hash), "text entry", Text)
    }

    pub async fn exists(ctx: &ServiceContext<'_>, hash: &[u8]) -> Result<bool> {
        Self::check_hash_length(hash)?;

        if let Some(cache) = ctx.render_ahead_cache()
            && let Ok(mut texts) = cache.texts.lock()
            && texts.contains(hash)
        {
            return Ok(true);
        }
        let stored = Text::find()
            .select_only()
            .column(text::Column::Hash)
            .filter(text::Column::Hash.eq(hash))
            .into_tuple::<Vec<u8>>()
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to check for text entry", ErrorType::Text))?;
        Ok(stored.is_some())
    }

    pub async fn get_option<B: AsRef<[u8]>>(
        ctx: &ServiceContext<'_>,
        hash: &Option<B>,
    ) -> Result<Option<String>> {
        match hash {
            None => Ok(None),
            Some(hash) => {
                let hash = hash.as_ref();
                let text = Self::get(ctx, hash).await.or_raise(|| {
                    Error::new("failed to get optional text entry", ErrorType::Text)
                })?;

                Ok(Some(text))
            }
        }
    }

    pub async fn can_read(ctx: &ServiceContext<'_>, hash: &[u8]) -> Result<bool> {
        let make_error =
            || Error::new("failed to check text read access", ErrorType::Text);

        if ctx.request().user_id == Some(ADMIN_USER_ID) {
            return Ok(true);
        }

        let txn = ctx.transaction();

        let page_owners: Vec<(i64, i64)> = PageRevision::find()
            .select_only()
            .column(page_revision::Column::SiteId)
            .column(page_revision::Column::PageId)
            .join(JoinType::InnerJoin, page_revision::Relation::Page.def())
            .filter(page::Column::DeletedAt.is_null())
            .filter(
                Condition::any()
                    .add(page_revision::Column::WikitextHash.eq(hash))
                    .add(page_revision::Column::CompiledBodyHtmlHash.eq(hash))
                    .add(page_revision::Column::CompiledBodyStylesHash.eq(hash))
                    .add(page_revision::Column::CompiledTopBarHtmlHash.eq(hash))
                    .add(page_revision::Column::CompiledSideBarHtmlHash.eq(hash)),
            )
            .into_tuple()
            .all(txn)
            .await
            .or_raise(make_error)?;

        let mut checked_pages = HashSet::new();
        for (site_id, page_id) in page_owners {
            if !checked_pages.insert((site_id, page_id)) {
                continue;
            }
            if Self::can_view_page(ctx, site_id, page_id)
                .await
                .or_raise(make_error)?
            {
                return Ok(true);
            }
        }

        if let Some(user_id) = ctx.request().user_id {
            let own_draft = MessageDraft::find()
                .filter(message_draft::Column::UserId.eq(user_id))
                .filter(
                    Condition::any()
                        .add(message_draft::Column::WikitextHash.eq(hash))
                        .add(message_draft::Column::CompiledHash.eq(hash)),
                )
                .one(txn)
                .await
                .or_raise(make_error)?;
            if own_draft.is_some() {
                return Ok(true);
            }

            let records = MessageRecord::find()
                .filter(
                    Condition::any()
                        .add(message_record::Column::WikitextHash.eq(hash))
                        .add(message_record::Column::CompiledHash.eq(hash)),
                )
                .all(txn)
                .await
                .or_raise(make_error)?;

            if records.iter().any(|record| record.sender_id == user_id) {
                return Ok(true);
            }

            let held_record_ids = records
                .iter()
                .filter(|record| record.retracted_at.is_none())
                .map(|record| record.external_id.clone())
                .collect::<HashSet<_>>();
            let held_record_ids = if held_record_ids.is_empty() {
                HashSet::new()
            } else {
                Message::find()
                    .select_only()
                    .column(message::Column::RecordId)
                    .filter(message::Column::UserId.eq(user_id))
                    .filter(message::Column::RecordId.is_in(held_record_ids))
                    .into_tuple::<String>()
                    .all(txn)
                    .await
                    .or_raise(make_error)?
                    .into_iter()
                    .collect()
            };

            if records.iter().any(|record| {
                record.retracted_at.is_none()
                    && held_record_ids.contains(&record.external_id)
            }) {
                return Ok(true);
            }
        }

        let forum_revisions = ForumPostRevision::find()
            .filter(
                Condition::any()
                    .add(forum_post_revision::Column::WikitextHash.eq(hash))
                    .add(forum_post_revision::Column::CompiledHtmlHash.eq(hash)),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let post_ids = forum_revisions
            .iter()
            .map(|revision| revision.forum_post_id)
            .collect::<HashSet<_>>();
        let live_post_ids = if post_ids.is_empty() {
            HashSet::new()
        } else {
            ForumPost::find()
                .select_only()
                .column(forum_post::Column::ForumPostId)
                .filter(forum_post::Column::ForumPostId.is_in(post_ids))
                .filter(forum_post::Column::DeletedAt.is_null())
                .into_tuple::<i64>()
                .all(txn)
                .await
                .or_raise(make_error)?
                .into_iter()
                .collect()
        };
        let thread_ids = forum_revisions
            .iter()
            .filter(|revision| live_post_ids.contains(&revision.forum_post_id))
            .map(|revision| revision.forum_thread_id)
            .collect::<HashSet<_>>();
        let live_threads = if thread_ids.is_empty() {
            HashMap::new()
        } else {
            ForumThread::find()
                .select_only()
                .column(forum_thread::Column::ForumThreadId)
                .column(forum_thread::Column::SiteId)
                .column(forum_thread::Column::PageId)
                .filter(forum_thread::Column::ForumThreadId.is_in(thread_ids))
                .filter(forum_thread::Column::DeletedAt.is_null())
                .into_tuple::<(i64, i64, Option<i64>)>()
                .all(txn)
                .await
                .or_raise(make_error)?
                .into_iter()
                .map(|(thread_id, site_id, page_id)| (thread_id, (site_id, page_id)))
                .collect::<HashMap<_, _>>()
        };

        for revision in &forum_revisions {
            let Some(page_id) =
                forum_page_for_revision(revision, &live_post_ids, &live_threads)
            else {
                continue;
            };
            if Self::can_view_page(ctx, revision.site_id, page_id)
                .await
                .or_raise(make_error)?
            {
                return Ok(true);
            }
        }

        Ok(false)
    }

    async fn can_view_page(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
    ) -> Result<bool> {
        let make_error =
            || Error::new("failed to check text read access", ErrorType::Text);

        let page = Page::find_by_id(page_id)
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;

        match page {
            None => Ok(false),
            Some(page) => PermissionService::check_user_can_view_page(
                ctx,
                ctx.request().user_id,
                &page,
            )
            .await
            .or_raise(make_error),
        }
    }

    pub(crate) fn create_deferred(
        ctx: &ServiceContext<'_>,
        contents: String,
    ) -> Result<TextHash> {
        let hash = k12_hash(contents.as_bytes());
        ctx.defer_text_write(hash, contents)?;
        Ok(hash)
    }

    pub(crate) async fn flush_deferred(ctx: &ServiceContext<'_>) -> Result<()> {
        let make_error =
            || Error::new("failed to flush compiled text entries", ErrorType::Text);
        let mut pending = ctx.take_pending_text_writes()?;
        if pending.is_empty() {
            return Ok(());
        }
        pending.sort_unstable_by_key(|(hash, _)| *hash);
        let models = pending
            .into_iter()
            .map(|(hash, contents)| text::ActiveModel {
                hash: Set(hash.to_vec()),
                contents: Set(contents),
            })
            .collect::<Vec<_>>();
        Text::insert_many(models)
            .on_conflict(
                OnConflict::column(text::Column::Hash)
                    .do_nothing()
                    .to_owned(),
            )
            .exec_without_returning(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(())
    }

    pub async fn create(ctx: &ServiceContext<'_>, contents: String) -> Result<TextHash> {
        let make_error =
            || Error::new("failed to create new text entry", ErrorType::Text);

        let txn = ctx.transaction();
        let hash = k12_hash(contents.as_bytes());
        let exists = Self::exists(ctx, &hash).await.or_raise(make_error)?;

        if !exists {
            let model = text::ActiveModel {
                hash: Set(hash.to_vec()),
                contents: Set(contents),
            };

            Text::insert(model)
                .on_conflict(
                    OnConflict::column(text::Column::Hash)
                        .do_nothing()
                        .to_owned(),
                )
                .exec_without_returning(txn)
                .await
                .or_raise(make_error)?;
        }

        Ok(hash)
    }

    fn text_references() -> Vec<(TableRef, DynIden)> {
        fn collect<E>(references: &mut Vec<(TableRef, DynIden)>)
        where
            E: EntityTrait,
            E::Relation: RelationTrait,
        {
            let text_table = Text.table_ref();
            let text_hash = Identity::Unary(text::Column::Hash.into_iden());
            for relation in E::Relation::iter() {
                let definition = relation.def();
                if definition.to_tbl == text_table
                    && definition.to_col == text_hash
                    && let Identity::Unary(column) = definition.from_col
                {
                    references.push((definition.from_tbl, column));
                }
            }
        }

        let mut references = Vec::new();
        collect::<PageRevision>(&mut references);
        collect::<MessageDraft>(&mut references);
        collect::<MessageRecord>(&mut references);
        collect::<ForumPostRevision>(&mut references);
        // This staging table is written through SQL and has no SeaORM entity.
        // Its source hash belongs to the revision. Only the four outputs
        // reference text directly, including before promotion.
        for column in [
            page_revision::Column::CompiledBodyHtmlHash,
            page_revision::Column::CompiledBodyStylesHash,
            page_revision::Column::CompiledSideBarHtmlHash,
            page_revision::Column::CompiledTopBarHtmlHash,
        ] {
            references.push((
                Alias::new("page_revision_render_ahead").into(),
                column.into_iden(),
            ));
        }
        references
    }

    fn orphan_condition() -> Condition {
        let text_table_name = Text.table_ref().sea_orm_table().clone();
        let text_hash = text::Column::Hash.into_iden();
        Self::text_references().into_iter().fold(
            Condition::all(),
            |condition, (table, column)| {
                let table_name = table.sea_orm_table().clone();
                let mut subquery = Query::select();
                subquery.column(column.clone()).from(table).and_where(
                    Expr::col((table_name, column))
                        .equals((text_table_name.clone(), text_hash.clone())),
                );
                condition.add(Expr::not_exists(subquery))
            },
        )
    }

    fn prune_candidates(resume_after: Option<&[u8]>, limit: u64) -> Select<Text> {
        let query = Text::find()
            .select_only()
            .column(text::Column::Hash)
            .order_by_asc(text::Column::Hash)
            .limit(limit)
            .lock(LockType::Update);
        match resume_after {
            Some(hash) => query.filter(text::Column::Hash.gt(hash.to_vec())),
            None => query,
        }
    }

    async fn read_prune_resume_after(
        database: &impl ConnectionTrait,
    ) -> Result<Option<Vec<u8>>> {
        let make_error = || {
            Error::new(
                "failed to read unused-text prune scan state",
                ErrorType::Text,
            )
        };
        let row = database
            .query_one_raw(Statement::from_string(
                DatabaseBackend::Postgres,
                "SELECT resume_after FROM text_prune_state WHERE id = 0",
            ))
            .await
            .or_raise(make_error)?
            .ok_or_else(make_error)?;
        row.try_get::<Option<Vec<u8>>>("", "resume_after")
            .or_raise(make_error)
    }

    async fn write_prune_resume_after(
        database: &impl ConnectionTrait,
        resume_after: Option<Vec<u8>>,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                "failed to write unused-text prune scan state",
                ErrorType::Text,
            )
        };
        database
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "INSERT INTO text_prune_state (id, resume_after) VALUES ($1, $2) \
                 ON CONFLICT (id) DO UPDATE SET resume_after = EXCLUDED.resume_after",
                [
                    Value::SmallInt(Some(TEXT_PRUNE_STATE_ID)),
                    Value::Bytes(resume_after),
                ],
            ))
            .await
            .or_raise(make_error)?;
        Ok(())
    }

    async fn try_acquire_prune_lock(ctx: &ServiceContext<'_>) -> Result<bool> {
        let make_error = || {
            Error::new(
                "failed to acquire unused-text prune advisory lock",
                ErrorType::Text,
            )
        };
        let row = ctx
            .transaction()
            .query_one_raw(Statement::from_string(
                DatabaseBackend::Postgres,
                "SELECT pg_try_advisory_xact_lock(hashtextextended('wikijump-text-prune', 0)) AS acquired",
            ))
            .await
            .or_raise(make_error)?
            .ok_or_else(make_error)?;
        row.try_get::<bool>("", "acquired").or_raise(make_error)
    }

    pub async fn prune(ctx: &ServiceContext<'_>) -> Result<TextPruneOutcome> {
        let make_error =
            || Error::new("failed to prune unused text entries", ErrorType::Text);

        if !Self::try_acquire_prune_lock(ctx).await? {
            debug!("Unused text prune lock is held by another execution");
            return Ok(TextPruneOutcome::LockHeld);
        }

        let state = ctx.state();
        let batch_rows = u64::from(ctx.config().job_prune_text_batch_rows.get());
        let scan_budget = ctx.config().job_prune_text_scan_rows.get();
        let time_budget = ctx.config().job_prune_text_run_time;
        let started_at = Instant::now();
        let mut cursor = Self::read_prune_resume_after(&state.database).await?;
        let mut scanned_rows = 0_u64;
        let mut deleted_rows = 0_u64;
        let mut batches = 0_u64;
        let mut scan_completed = false;

        loop {
            if scanned_rows >= scan_budget
                || (batches > 0 && started_at.elapsed() >= time_budget)
            {
                break;
            }

            let limit = std::cmp::min(batch_rows, scan_budget - scanned_rows);
            let batch_txn = state.database.begin().await.or_raise(make_error)?;
            let candidates: Vec<Vec<u8>> =
                Self::prune_candidates(cursor.as_deref(), limit)
                    .into_tuple()
                    .all(&batch_txn)
                    .await
                    .or_raise(make_error)?;
            let batch_len = candidates.len() as u64;
            scanned_rows += batch_len;

            if let Some(last) = candidates.last() {
                cursor = Some(last.clone());
            }

            if !candidates.is_empty() {
                let hashes: Vec<Vec<u8>> = Text::find()
                    .select_only()
                    .column(text::Column::Hash)
                    .filter(text::Column::Hash.is_in(candidates.clone()))
                    .filter(Self::orphan_condition())
                    .into_tuple()
                    .all(&batch_txn)
                    .await
                    .or_raise(make_error)?;

                if !hashes.is_empty() {
                    let result = Text::delete_many()
                        .filter(text::Column::Hash.is_in(hashes))
                        .filter(Self::orphan_condition())
                        .exec(&batch_txn)
                        .await
                        .or_raise(make_error)?;
                    deleted_rows += result.rows_affected;
                }
            }

            if batch_len < limit {
                cursor = None;
                scan_completed = true;
            }
            Self::write_prune_resume_after(&batch_txn, cursor.clone()).await?;
            batch_txn.commit().await.or_raise(make_error)?;
            batches += 1;

            if scan_completed {
                break;
            }
        }

        debug!(
            "Pruned {deleted_rows} unused text rows after scanning {scanned_rows} rows in {batches} batches (scan completed: {scan_completed})",
        );
        Ok(TextPruneOutcome::Completed {
            scanned_rows,
            deleted_rows,
            batches,
            scan_completed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::RequestContext;
    use crate::services::context::test_state::state_with_database;
    use crate::services::context::{RenderAheadCache, RenderTextCache};
    use sea_orm::{DbBackend, DbErr, MockDatabase, QueryTrait};
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};
    use time::OffsetDateTime;

    fn empty<M>() -> Vec<M> {
        Vec::new()
    }

    /// Runs one existence check and returns its result with the SQL it sent.
    async fn check_exists(
        database: MockDatabase,
        cache: RenderAheadCache,
        hash: &[u8],
    ) -> (Result<bool>, Vec<String>) {
        let database = database.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction)
            .with_render_ahead_cache(Arc::new(cache));
        let exists = TextService::exists(&ctx, hash).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql.starts_with("SELECT"))
            .collect();
        (exists, queries)
    }

    /// Runs one read check and returns its result with the number of queries it sent.
    async fn check_can_read(
        database: MockDatabase,
        user_id: Option<i64>,
    ) -> (bool, usize) {
        let database = database.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx =
            ServiceContext::new(&state, &transaction).with_request(RequestContext {
                user_id,
                ..RequestContext::default()
            });
        let readable = TextService::can_read(&ctx, &k12_hash(b"candidate"))
            .await
            .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .filter(|statement| statement.sql.starts_with("SELECT"))
            .count();
        (readable, queries)
    }

    // MockDatabase reads tuple columns by sorted key order, so the keys are positions.
    fn thread_row(site_id: i64, page_id: i64) -> BTreeMap<&'static str, Value> {
        BTreeMap::from([
            ("0", Value::from(3_i64)),
            ("1", Value::from(site_id)),
            ("2", Value::from(page_id)),
        ])
    }

    fn message_record(
        external_id: &str,
        sender_id: i64,
        retracted_at: Option<OffsetDateTime>,
    ) -> message_record::Model {
        message_record::Model {
            external_id: external_id.to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            drafted_at: OffsetDateTime::UNIX_EPOCH,
            retracted_at,
            sender_id,
            subject: String::new(),
            wikitext_hash: vec![0; TEXT_HASH_LENGTH],
            compiled_hash: vec![0; TEXT_HASH_LENGTH],
            compiled_at: OffsetDateTime::UNIX_EPOCH,
            compiled_generator: String::new(),
            reply_to: None,
            forwarded_from: None,
            compose_key: None,
            sender_site_id: None,
            delivered_by_user_id: None,
            is_official_staff_notice: false,
        }
    }

    fn forum_revision() -> forum_post_revision::Model {
        forum_post_revision::Model {
            forum_post_revision_id: 1,
            forum_post_id: 2,
            forum_thread_id: 3,
            forum_category_id: 4,
            forum_group_id: 5,
            site_id: 6,
            user_id: 7,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            revision_number: 1,
            from_wikidot: false,
            title: String::new(),
            wikitext_hash: vec![0; TEXT_HASH_LENGTH],
            compiled_html_hash: vec![0; TEXT_HASH_LENGTH],
            compiled_at: OffsetDateTime::UNIX_EPOCH,
            compiled_generator: String::new(),
            comments: String::new(),
        }
    }

    #[test]
    fn forum_page_for_revision_preserves_metadata_filters() {
        let revision = forum_revision();
        let mut live_posts = HashSet::new();
        let mut live_threads = HashMap::new();
        assert_eq!(
            forum_page_for_revision(&revision, &live_posts, &live_threads),
            None
        );

        live_posts.insert(revision.forum_post_id);
        assert_eq!(
            forum_page_for_revision(&revision, &live_posts, &live_threads),
            None
        );
        live_threads.insert(revision.forum_thread_id, (revision.site_id, None));
        assert_eq!(
            forum_page_for_revision(&revision, &live_posts, &live_threads),
            None
        );
        live_threads.insert(revision.forum_thread_id, (revision.site_id + 1, Some(999)));
        assert_eq!(
            forum_page_for_revision(&revision, &live_posts, &live_threads),
            None
        );
        live_threads.insert(revision.forum_thread_id, (revision.site_id, Some(999)));
        assert_eq!(
            forum_page_for_revision(&revision, &live_posts, &live_threads),
            Some(999)
        );
    }

    #[tokio::test]
    async fn can_read_batches_message_holds_by_record_id() {
        let held = message_record("held", 10, None);
        let retracted = message_record("retracted", 11, Some(OffsetDateTime::UNIX_EPOCH));
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<page_revision::Model>()])
            .append_query_results([empty::<message_draft::Model>()])
            .append_query_results([[retracted, held]])
            .append_query_results([[BTreeMap::from([(
                "record_id",
                Value::from("held"),
            )])]])
            .append_query_results([empty::<forum_post_revision::Model>()]);
        assert_eq!(check_can_read(database, Some(20)).await, (true, 4));
    }

    #[tokio::test]
    async fn can_read_sender_record_short_circuits_before_hold_query() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<page_revision::Model>()])
            .append_query_results([empty::<message_draft::Model>()])
            .append_query_results([[message_record("sent", 20, None)]]);
        assert_eq!(check_can_read(database, Some(20)).await, (true, 3));
    }

    #[tokio::test]
    async fn can_read_own_draft_short_circuits_before_record_queries() {
        let draft = message_draft::Model {
            external_id: "draft".to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            user_id: 20,
            recipients: serde_json::json!([]),
            subject: String::new(),
            wikitext_hash: vec![0; TEXT_HASH_LENGTH],
            compiled_hash: vec![0; TEXT_HASH_LENGTH],
            compiled_at: OffsetDateTime::UNIX_EPOCH,
            compiled_generator: String::new(),
            reply_to: None,
            forwarded_from: None,
            compose_key: None,
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<page_revision::Model>()])
            .append_query_results([[draft]]);
        assert_eq!(check_can_read(database, Some(20)).await, (true, 2));
    }

    #[tokio::test]
    async fn can_read_checks_the_page_of_a_live_forum_thread() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<page_revision::Model>()])
            .append_query_results([empty::<message_draft::Model>()])
            .append_query_results([empty::<message_record::Model>()])
            .append_query_results([[forum_revision()]])
            .append_query_results([[BTreeMap::from([(
                "forum_post_id",
                Value::from(2_i64),
            )])]])
            .append_query_results([[thread_row(6, 999)]])
            .append_query_results([empty::<page::Model>()]);
        assert_eq!(check_can_read(database, Some(20)).await, (false, 7));
    }

    #[tokio::test]
    async fn can_read_handles_empty_forum_batches_without_metadata_queries() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<page_revision::Model>()])
            .append_query_results([empty::<message_draft::Model>()])
            .append_query_results([empty::<message_record::Model>()])
            .append_query_results([empty::<forum_post_revision::Model>()]);
        assert_eq!(check_can_read(database, Some(20)).await, (false, 4));
    }

    #[tokio::test]
    async fn can_read_skips_forum_revisions_without_live_posts_or_threads() {
        let mut missing_post = forum_revision();
        missing_post.forum_post_id = 20;
        let mut missing_thread = forum_revision();
        missing_thread.forum_post_id = 2;
        missing_thread.forum_thread_id = 30;
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<page_revision::Model>()])
            .append_query_results([empty::<message_draft::Model>()])
            .append_query_results([empty::<message_record::Model>()])
            .append_query_results([[missing_post, missing_thread]])
            .append_query_results([[BTreeMap::from([(
                "forum_post_id",
                Value::from(2_i64),
            )])]])
            .append_query_results([empty::<forum_thread::Model>()]);
        assert_eq!(check_can_read(database, Some(20)).await, (false, 6));
    }

    #[tokio::test]
    async fn can_read_skips_forum_threads_from_another_site() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<page_revision::Model>()])
            .append_query_results([empty::<message_draft::Model>()])
            .append_query_results([empty::<message_record::Model>()])
            .append_query_results([[forum_revision()]])
            .append_query_results([[BTreeMap::from([(
                "forum_post_id",
                Value::from(2_i64),
            )])]])
            .append_query_results([[thread_row(7, 999)]]);
        assert_eq!(check_can_read(database, Some(20)).await, (false, 6));
    }

    #[tokio::test]
    async fn exists_selects_only_the_hash() {
        let hash = k12_hash(b"stored");
        let row = BTreeMap::from([("hash", Value::from(hash.to_vec()))]);
        for (rows, expected) in [(vec![row], true), (vec![], false)] {
            let database =
                MockDatabase::new(DbBackend::Postgres).append_query_results([rows]);
            let (exists, queries) =
                check_exists(database, RenderAheadCache::default(), &hash).await;
            assert_eq!(exists.unwrap(), expected);
            assert_eq!(queries.len(), 1, "{queries:?}");
            assert!(queries[0].contains(r#""text"."hash""#), "{queries:?}");
            assert!(!queries[0].contains("contents"), "{queries:?}");
        }
    }

    #[tokio::test]
    async fn exists_answers_from_the_render_ahead_cache_without_a_query() {
        let hash = k12_hash(b"cached");
        let mut texts = RenderTextCache::default();
        texts.insert(hash, "cached".into());
        let (exists, queries) = check_exists(
            MockDatabase::new(DbBackend::Postgres),
            RenderAheadCache::new(Arc::new(Mutex::new(texts))),
            &hash,
        )
        .await;
        assert!(exists.unwrap());
        assert!(queries.is_empty(), "{queries:?}");
    }

    #[tokio::test]
    async fn a_text_loaded_for_one_render_is_reused_by_the_next() {
        let hash = k12_hash(b"shared");
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[text::Model {
                hash: hash.to_vec(),
                contents: "shared".to_owned(),
            }]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let cache = Arc::new(RenderAheadCache::default());
        let render = || {
            ServiceContext::new(&state, &transaction)
                .with_render_ahead_cache(Arc::clone(&cache))
        };

        let first = render();
        let loaded = TextService::get_optional(&first, &hash).await.unwrap();
        assert_eq!(loaded.as_deref(), Some("shared"));
        for (hash, text) in first.take_rendered_texts() {
            cache.texts.lock().unwrap().insert(hash, text);
        }

        let cached = TextService::get_optional(&render(), &hash).await.unwrap();
        assert_eq!(cached.as_deref(), Some("shared"));
    }

    #[tokio::test]
    async fn get_optional_rejects_a_bad_hash_without_a_query() {
        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(TextService::get_optional(&ctx, b"short").await.is_err());
    }

    #[tokio::test]
    async fn exists_reports_bad_hashes_and_database_failures() {
        let (exists, queries) = check_exists(
            MockDatabase::new(DbBackend::Postgres),
            RenderAheadCache::default(),
            b"short",
        )
        .await;
        assert!(exists.is_err());
        assert!(queries.is_empty(), "{queries:?}");

        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (exists, _) =
            check_exists(database, RenderAheadCache::default(), &k12_hash(b"x")).await;
        assert!(exists.is_err());
    }

    #[test]
    fn batched_texts_keep_order_and_repeats() {
        let (a, b): (&[u8], &[u8]) = (b"a", b"b");
        let hashes = [Some(b), None, Some(a), Some(b)];
        assert_eq!(distinct_hashes(&hashes), [a.to_vec(), b.to_vec()]);
        let stored = HashMap::from([
            (a.to_vec(), "text a".to_owned()),
            (b.to_vec(), "text b".to_owned()),
        ]);
        assert_eq!(
            arrange_texts(&hashes, stored).unwrap(),
            [Some("text b"), None, Some("text a"), Some("text b")]
                .map(|text| text.map(str::to_owned)),
        );
        let error = arrange_texts(&[None, Some(a)], HashMap::new()).unwrap_err();
        assert!(matches!(error.error_type, ErrorType::TextNotFound));
    }

    #[tokio::test]
    async fn no_hashes_need_no_query() {
        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let texts = TextService::get_all(&ctx, []).await.unwrap();
        assert!(texts.is_empty());
    }

    #[tokio::test]
    async fn batched_texts_reject_bad_hashes_and_report_database_failures() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let error = TextService::get_many(&ctx, [Some(b"short")]).await;
        assert!(matches!(
            error.unwrap_err().error_type,
            ErrorType::BadRequest
        ));
        let error = TextService::get_many(&ctx, [Some(&k12_hash(b"x"))]).await;
        assert!(matches!(error.unwrap_err().error_type, ErrorType::Text));
    }

    #[test]
    fn text_references_cover_model_and_staged_render_foreign_keys() {
        let mut references: Vec<(String, String)> = TextService::text_references()
            .into_iter()
            .map(|(table, column)| {
                (table.sea_orm_table().to_string(), column.to_string())
            })
            .collect();
        references.sort();
        assert_eq!(
            references,
            vec![
                (
                    "forum_post_revision".to_string(),
                    "compiled_html_hash".to_string()
                ),
                (
                    "forum_post_revision".to_string(),
                    "wikitext_hash".to_string()
                ),
                ("message_draft".to_string(), "compiled_hash".to_string()),
                ("message_draft".to_string(), "wikitext_hash".to_string()),
                ("message_record".to_string(), "compiled_hash".to_string()),
                ("message_record".to_string(), "wikitext_hash".to_string()),
                (
                    "page_revision".to_string(),
                    "compiled_body_html_hash".to_string()
                ),
                (
                    "page_revision".to_string(),
                    "compiled_body_styles_hash".to_string()
                ),
                (
                    "page_revision".to_string(),
                    "compiled_side_bar_html_hash".to_string()
                ),
                (
                    "page_revision".to_string(),
                    "compiled_top_bar_html_hash".to_string()
                ),
                ("page_revision".to_string(), "wikitext_hash".to_string()),
                (
                    "page_revision_render_ahead".to_string(),
                    "compiled_body_html_hash".to_string()
                ),
                (
                    "page_revision_render_ahead".to_string(),
                    "compiled_body_styles_hash".to_string()
                ),
                (
                    "page_revision_render_ahead".to_string(),
                    "compiled_side_bar_html_hash".to_string()
                ),
                (
                    "page_revision_render_ahead".to_string(),
                    "compiled_top_bar_html_hash".to_string()
                ),
            ],
        );
    }

    #[test]
    fn orphan_condition_excludes_every_text_reference() {
        let statement = Text::delete_many()
            .filter(TextService::orphan_condition())
            .build(DbBackend::Postgres)
            .to_string();
        for column in [
            "wikitext_hash",
            "compiled_body_html_hash",
            "compiled_body_styles_hash",
            "compiled_top_bar_html_hash",
            "compiled_side_bar_html_hash",
            "compiled_hash",
            "compiled_html_hash",
        ] {
            assert!(statement.contains(column), "missing {column}: {statement}");
        }
        assert_eq!(statement.matches("NOT EXISTS").count(), 15);
        assert_eq!(statement.matches("\"text\".\"hash\"").count(), 15);
        assert!(!statement.contains("NOT IN"), "{statement}");
    }

    #[test]
    fn prune_candidates_select_text_primary_keys_in_order() {
        let statement =
            TextService::prune_candidates(Some(&[0xaa; TEXT_HASH_LENGTH]), 500)
                .build(DbBackend::Postgres)
                .to_string();
        assert!(statement.contains("FOR UPDATE"), "{statement}");
        assert!(statement.contains("ORDER BY"), "{statement}");
        assert!(statement.contains("LIMIT"), "{statement}");
        assert!(statement.contains("hash"), "{statement}");
    }
}
