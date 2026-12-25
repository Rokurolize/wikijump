/*
 * services/import/bridge.rs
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

use super::{
    ImportDiscussion, ImportFile, ImportPage, ImportPageRevision, ImportService,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::{wikidot_bridge_cursor, wikidot_bridge_event};
use crate::services::relation::{PageTranslationMetadata, SetPageTranslation};
use crate::services::translation::LinkTranslationInput;
use crate::services::{
    PlatformSettingsService, RelationService, ServiceContext, TranslationService,
};
use crate::types::Reference;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, DbBackend, EntityTrait,
    FromQueryResult, QueryFilter, QueryOrder, QuerySelect, Set, Statement, Value,
};
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct WikidotCorpusDeltaRow {
    pub event_id: i64,
    pub site_id: i64,
    pub site_slug: String,
    pub entity_kind: String,
    pub external_id: String,
    pub content_hash: String,
    pub page_id: Option<i64>,
    pub slug: Option<String>,
    pub latest_revision_id: Option<i64>,
    pub revision_number: Option<i64>,
    pub title: Option<String>,
    pub wikitext: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct WikidotMissingWorkRow {
    pub site_id: i64,
    pub fullname: String,
    pub page_id: Option<i64>,
    pub wikidot_page_id: Option<i64>,
    pub completeness_mask: i32,
    pub remote_revision_count: Option<i32>,
    pub remote_comment_count: Option<i32>,
    pub forum_thread_id: Option<i64>,
}

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

const DEFAULT_BRIDGE_EVENTS_LIMIT: u64 = 50;
const MAX_BRIDGE_EVENTS_LIMIT: u64 = 500;

fn corpus_delta_sql() -> &'static str {
    r#"
            SELECT
                e.event_id,
                e.site_id,
                s.slug AS site_slug,
                e.entity_kind,
                e.external_id,
                e.content_hash,
                p.page_id,
                p.slug,
                p.latest_revision_id,
                pr.revision_number::bigint AS revision_number,
                pr.title,
                t.contents AS wikitext
            FROM wikidot_bridge_event e
            JOIN site s ON s.site_id = e.site_id
            LEFT JOIN page_revision changed
                ON e.entity_kind = 'page_revision'
               AND changed.site_id = e.site_id
               AND changed.revision_id = substring(e.external_id FROM '^rev:([0-9]+)$')::bigint
            LEFT JOIN page p
                ON p.site_id = e.site_id
               AND p.page_id = CASE e.entity_kind
                   WHEN 'page' THEN substring(e.external_id FROM '^page:([0-9]+)$')::bigint
                   WHEN 'page_revision' THEN changed.page_id
               END
            LEFT JOIN page_revision pr
                ON pr.revision_id = p.latest_revision_id
               AND pr.page_id = p.page_id
            LEFT JOIN text t
                ON t.hash = pr.wikitext_hash
            WHERE e.event_id > $1
              AND e.status = 'applied'
              AND ($2::BIGINT IS NULL OR e.site_id = $2)
            ORDER BY e.event_id ASC
            LIMIT $3
        "#
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum BridgeEntityKind {
    Page,
    PageRevision,
    ForumThread,
    ForumPost,
    File,
    Translation,
}

impl BridgeEntityKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BridgeEntityKind::Page => "page",
            BridgeEntityKind::PageRevision => "page_revision",
            BridgeEntityKind::ForumThread => "forum_thread",
            BridgeEntityKind::ForumPost => "forum_post",
            BridgeEntityKind::File => "file",
            BridgeEntityKind::Translation => "translation",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BridgeEventStatus {
    Applied,
    SkippedDuplicate,
    Failed,
}

impl BridgeEventStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            BridgeEventStatus::Applied => "applied",
            BridgeEventStatus::SkippedDuplicate => "skipped_duplicate",
            BridgeEventStatus::Failed => "failed",
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct ConfigureWikidotBridge {
    pub site_id: i64,
    pub wikidot_site_id: Option<i64>,
    pub wikidot_unix_name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub sync_pages: bool,
    #[serde(default = "default_true")]
    pub sync_revisions: bool,
    #[serde(default = "default_true")]
    pub sync_forums: bool,
    #[serde(default = "default_true")]
    pub sync_files: bool,
    #[serde(default = "default_true")]
    pub sync_translations: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikidotBridgeCursorView {
    pub site_id: i64,
    pub wikidot_site_id: Option<i64>,
    pub wikidot_unix_name: String,
    pub enabled: bool,
    pub sync_pages: bool,
    pub sync_revisions: bool,
    pub sync_forums: bool,
    pub sync_files: bool,
    pub sync_translations: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_page_revision_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_forum_post_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_synced_at: Option<OffsetDateTime>,
    pub last_error: Option<String>,
    pub total_pages_synced: i64,
    pub total_revisions_synced: i64,
    pub total_threads_synced: i64,
    pub total_posts_synced: i64,
    pub total_files_synced: i64,
    pub total_translations_synced: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

impl From<wikidot_bridge_cursor::Model> for WikidotBridgeCursorView {
    fn from(model: wikidot_bridge_cursor::Model) -> Self {
        Self {
            site_id: model.site_id,
            wikidot_site_id: model.wikidot_site_id,
            wikidot_unix_name: model.wikidot_unix_name,
            enabled: model.enabled,
            sync_pages: model.sync_pages,
            sync_revisions: model.sync_revisions,
            sync_forums: model.sync_forums,
            sync_files: model.sync_files,
            sync_translations: model.sync_translations,
            last_page_revision_at: model.last_page_revision_at,
            last_forum_post_at: model.last_forum_post_at,
            last_synced_at: model.last_synced_at,
            last_error: model.last_error,
            total_pages_synced: model.total_pages_synced,
            total_revisions_synced: model.total_revisions_synced,
            total_threads_synced: model.total_threads_synced,
            total_posts_synced: model.total_posts_synced,
            total_files_synced: model.total_files_synced,
            total_translations_synced: model.total_translations_synced,
            created_at: model.created_at,
            updated_at: model.updated_at,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikidotBridgeEventView {
    pub event_id: i64,
    pub site_id: i64,
    pub entity_kind: String,
    pub external_id: String,
    pub content_hash: String,
    pub status: String,
    pub error_message: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub processed_at: OffsetDateTime,
}

impl From<wikidot_bridge_event::Model> for WikidotBridgeEventView {
    fn from(model: wikidot_bridge_event::Model) -> Self {
        Self {
            event_id: model.event_id,
            site_id: model.site_id,
            entity_kind: model.entity_kind,
            external_id: model.external_id,
            content_hash: model.content_hash,
            status: model.status,
            error_message: model.error_message,
            processed_at: model.processed_at,
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct BridgeTranslationLink {
    pub page_id: i64,
    pub original_site_id: i64,
    pub original_page_id: i64,
    #[serde(default)]
    pub metadata: PageTranslationMetadata,
}

#[derive(Deserialize, Debug)]
pub struct WikidotBridgeBatch {
    pub site_id: i64,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub pages: Vec<ImportPage>,
    #[serde(default)]
    pub revisions: Vec<ImportPageRevision>,
    #[serde(default)]
    pub discussions: Vec<ImportDiscussion>,
    #[serde(default)]
    pub files: Vec<ImportFile>,
    #[serde(default)]
    pub translations: Vec<BridgeTranslationLink>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct BridgeItemOutcome {
    pub entity_kind: BridgeEntityKind,
    pub external_id: String,
    pub content_hash: String,
    pub status: BridgeEventStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikidotBridgeIngestReport {
    pub site_id: i64,
    pub dry_run: bool,
    pub applied_count: usize,
    pub skipped_duplicate_count: usize,
    pub skipped_disabled_count: usize,
    pub failed_count: usize,
    pub outcomes: Vec<BridgeItemOutcome>,
}

/// Computes a deterministic length-framed SHA-256 hex digest for bridge deduplication.
pub fn compute_bridge_content_hash(kind: BridgeEntityKind, parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(kind.as_str().as_bytes());
    hasher.update(b"\0");
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    hex::encode(hasher.finalize())
}

pub fn bridge_entity_enabled(
    cursor: &WikidotBridgeCursorView,
    kind: BridgeEntityKind,
) -> bool {
    if !cursor.enabled {
        return false;
    }
    match kind {
        BridgeEntityKind::Page => cursor.sync_pages,
        BridgeEntityKind::PageRevision => cursor.sync_revisions,
        BridgeEntityKind::ForumThread | BridgeEntityKind::ForumPost => cursor.sync_forums,
        BridgeEntityKind::File => cursor.sync_files,
        BridgeEntityKind::Translation => cursor.sync_translations,
    }
}

pub fn summarize_bridge_outcomes(
    site_id: i64,
    dry_run: bool,
    skipped_disabled_count: usize,
    outcomes: Vec<BridgeItemOutcome>,
) -> WikidotBridgeIngestReport {
    let mut applied_count = 0;
    let mut skipped_duplicate_count = 0;
    let mut failed_count = 0;
    for outcome in &outcomes {
        match outcome.status {
            BridgeEventStatus::Applied => applied_count += 1,
            BridgeEventStatus::SkippedDuplicate => skipped_duplicate_count += 1,
            BridgeEventStatus::Failed => failed_count += 1,
        }
    }
    WikidotBridgeIngestReport {
        site_id,
        dry_run,
        applied_count,
        skipped_duplicate_count,
        skipped_disabled_count,
        failed_count,
        outcomes,
    }
}

#[derive(Debug)]
pub struct WikidotBridgeService;

impl WikidotBridgeService {
    pub async fn configure(
        ctx: &ServiceContext<'_>,
        input: ConfigureWikidotBridge,
    ) -> Result<WikidotBridgeCursorView> {
        let unix_name = input.wikidot_unix_name.trim();
        if unix_name.is_empty() {
            bail!(Error::new(
                "wikidot_unix_name cannot be empty",
                ErrorType::BadRequest,
            ));
        }

        let txn = ctx.transaction();
        let timestamp = now();
        let existing = wikidot_bridge_cursor::Entity::find_by_id(input.site_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query Wikidot bridge cursor",
                    ErrorType::DatabaseImport,
                )
            })?;

        let saved = match existing {
            Some(model) => {
                let mut active: wikidot_bridge_cursor::ActiveModel = model.into();
                active.wikidot_site_id = Set(input.wikidot_site_id);
                active.wikidot_unix_name = Set(unix_name.to_owned());
                active.enabled = Set(input.enabled);
                active.sync_pages = Set(input.sync_pages);
                active.sync_revisions = Set(input.sync_revisions);
                active.sync_forums = Set(input.sync_forums);
                active.sync_files = Set(input.sync_files);
                active.sync_translations = Set(input.sync_translations);
                active.updated_at = Set(timestamp);
                active.update(txn).await.or_raise(|| {
                    Error::new(
                        "failed to update Wikidot bridge cursor",
                        ErrorType::DatabaseImport,
                    )
                })?
            }
            None => {
                let active = wikidot_bridge_cursor::ActiveModel {
                    site_id: Set(input.site_id),
                    wikidot_site_id: Set(input.wikidot_site_id),
                    wikidot_unix_name: Set(unix_name.to_owned()),
                    enabled: Set(input.enabled),
                    sync_pages: Set(input.sync_pages),
                    sync_revisions: Set(input.sync_revisions),
                    sync_forums: Set(input.sync_forums),
                    sync_files: Set(input.sync_files),
                    sync_translations: Set(input.sync_translations),
                    last_page_revision_at: Set(None),
                    last_forum_post_at: Set(None),
                    last_synced_at: Set(None),
                    last_error: Set(None),
                    total_pages_synced: Set(0),
                    total_revisions_synced: Set(0),
                    total_threads_synced: Set(0),
                    total_posts_synced: Set(0),
                    total_files_synced: Set(0),
                    total_translations_synced: Set(0),
                    created_at: Set(timestamp),
                    updated_at: Set(timestamp),
                };
                active.insert(txn).await.or_raise(|| {
                    Error::new(
                        "failed to create Wikidot bridge cursor",
                        ErrorType::DatabaseImport,
                    )
                })?
            }
        };

        Ok(saved.into())
    }

    pub async fn get_status(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Option<WikidotBridgeCursorView>> {
        let model = wikidot_bridge_cursor::Entity::find_by_id(site_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to read Wikidot bridge cursor",
                    ErrorType::DatabaseImport,
                )
            })?;
        Ok(model.map(Into::into))
    }

    pub async fn list_events(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        limit: Option<u64>,
    ) -> Result<Vec<WikidotBridgeEventView>> {
        let capped = limit
            .unwrap_or(DEFAULT_BRIDGE_EVENTS_LIMIT)
            .clamp(1, MAX_BRIDGE_EVENTS_LIMIT);
        let rows = wikidot_bridge_event::Entity::find()
            .filter(wikidot_bridge_event::Column::SiteId.eq(site_id))
            .order_by_desc(wikidot_bridge_event::Column::ProcessedAt)
            .order_by_desc(wikidot_bridge_event::Column::EventId)
            .limit(capped)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list Wikidot bridge events",
                    ErrorType::DatabaseImport,
                )
            })?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn is_already_applied(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        kind: BridgeEntityKind,
        external_id: &str,
        content_hash: &str,
    ) -> Result<bool> {
        let found = wikidot_bridge_event::Entity::find()
            .filter(wikidot_bridge_event::Column::SiteId.eq(site_id))
            .filter(wikidot_bridge_event::Column::EntityKind.eq(kind.as_str()))
            .filter(wikidot_bridge_event::Column::ExternalId.eq(external_id))
            .filter(wikidot_bridge_event::Column::ContentHash.eq(content_hash))
            .filter(
                wikidot_bridge_event::Column::Status
                    .eq(BridgeEventStatus::Applied.as_str()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check Wikidot bridge idempotency log",
                    ErrorType::DatabaseImport,
                )
            })?;
        Ok(found.is_some())
    }

    async fn record_event(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        kind: BridgeEntityKind,
        external_id: &str,
        content_hash: &str,
        status: BridgeEventStatus,
        error_message: Option<String>,
    ) -> Result<()> {
        let event = wikidot_bridge_event::ActiveModel {
            site_id: Set(site_id),
            entity_kind: Set(kind.as_str().to_owned()),
            external_id: Set(external_id.to_owned()),
            content_hash: Set(content_hash.to_owned()),
            status: Set(status.as_str().to_owned()),
            error_message: Set(error_message),
            processed_at: Set(now()),
            ..Default::default()
        };
        event.insert(ctx.transaction()).await.or_raise(|| {
            Error::new(
                "failed to record Wikidot bridge event",
                ErrorType::DatabaseImport,
            )
        })?;
        Ok(())
    }

    pub async fn ingest_batch(
        ctx: &ServiceContext<'_>,
        batch: WikidotBridgeBatch,
        actor_user_id: i64,
    ) -> Result<WikidotBridgeIngestReport> {
        if !PlatformSettingsService::effective_allow_wikidot_db_import(ctx).await? {
            bail!(Error::new(
                "Wikidot content bridge is disabled by platform settings",
                ErrorType::PermissionDenied,
            ));
        }

        let cursor_model = wikidot_bridge_cursor::Entity::find_by_id(batch.site_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load Wikidot bridge cursor",
                    ErrorType::DatabaseImport,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "no Wikidot bridge cursor is configured for site ID {}",
                        batch.site_id
                    ),
                    ErrorType::BadRequest,
                )
            })?;

        let cursor_view: WikidotBridgeCursorView = cursor_model.clone().into();
        if !cursor_view.enabled {
            bail!(Error::new(
                format!(
                    "Wikidot content bridge is paused for site ID {}",
                    batch.site_id
                ),
                ErrorType::BadRequest,
            ));
        }

        let mut outcomes = Vec::new();
        let mut skipped_disabled_count = 0usize;
        let mut pages_delta = 0i64;
        let mut revisions_delta = 0i64;
        let mut threads_delta = 0i64;
        let mut posts_delta = 0i64;
        let mut files_delta = 0i64;
        let mut translations_delta = 0i64;
        let mut latest_revision_at = cursor_model.last_page_revision_at;
        let mut latest_forum_post_at = cursor_model.last_forum_post_at;

        if bridge_entity_enabled(&cursor_view, BridgeEntityKind::Page) {
            for page_item in batch.pages {
                let external_id = format!("page:{}", page_item.page_id);
                let locked_str = if page_item.locked { "1" } else { "0" };
                let content_hash = compute_bridge_content_hash(
                    BridgeEntityKind::Page,
                    &[&page_item.page_id.to_string(), &page_item.slug, locked_str],
                );
                if Self::is_already_applied(
                    ctx,
                    batch.site_id,
                    BridgeEntityKind::Page,
                    &external_id,
                    &content_hash,
                )
                .await?
                {
                    outcomes.push(BridgeItemOutcome {
                        entity_kind: BridgeEntityKind::Page,
                        external_id,
                        content_hash,
                        status: BridgeEventStatus::SkippedDuplicate,
                        message: None,
                    });
                    continue;
                }
                if !batch.dry_run {
                    ImportService::add_page(ctx, page_item).await?;
                    Self::record_event(
                        ctx,
                        batch.site_id,
                        BridgeEntityKind::Page,
                        &external_id,
                        &content_hash,
                        BridgeEventStatus::Applied,
                        None,
                    )
                    .await?;
                    pages_delta += 1;
                }
                outcomes.push(BridgeItemOutcome {
                    entity_kind: BridgeEntityKind::Page,
                    external_id,
                    content_hash,
                    status: BridgeEventStatus::Applied,
                    message: None,
                });
            }
        } else {
            skipped_disabled_count += batch.pages.len();
        }

        if bridge_entity_enabled(&cursor_view, BridgeEntityKind::PageRevision) {
            for rev_item in batch.revisions {
                let external_id = format!("rev:{}", rev_item.revision_id);
                let rev_created_at = rev_item.created_at;
                let content_hash = compute_bridge_content_hash(
                    BridgeEntityKind::PageRevision,
                    &[
                        &rev_item.revision_id.to_string(),
                        &rev_item.page_id.to_string(),
                        &rev_item.revision_number.to_string(),
                        &rev_item.title,
                        &rev_item.slug,
                        &rev_item.wikitext,
                    ],
                );
                if Self::is_already_applied(
                    ctx,
                    batch.site_id,
                    BridgeEntityKind::PageRevision,
                    &external_id,
                    &content_hash,
                )
                .await?
                {
                    outcomes.push(BridgeItemOutcome {
                        entity_kind: BridgeEntityKind::PageRevision,
                        external_id,
                        content_hash,
                        status: BridgeEventStatus::SkippedDuplicate,
                        message: None,
                    });
                    continue;
                }
                if !batch.dry_run {
                    ImportService::add_page_revision(ctx, rev_item).await?;
                    Self::record_event(
                        ctx,
                        batch.site_id,
                        BridgeEntityKind::PageRevision,
                        &external_id,
                        &content_hash,
                        BridgeEventStatus::Applied,
                        None,
                    )
                    .await?;
                    revisions_delta += 1;
                    latest_revision_at = Some(
                        latest_revision_at
                            .map_or(rev_created_at, |prev| prev.max(rev_created_at)),
                    );
                }
                outcomes.push(BridgeItemOutcome {
                    entity_kind: BridgeEntityKind::PageRevision,
                    external_id,
                    content_hash,
                    status: BridgeEventStatus::Applied,
                    message: None,
                });
            }
        } else {
            skipped_disabled_count += batch.revisions.len();
        }

        if bridge_entity_enabled(&cursor_view, BridgeEntityKind::ForumThread) {
            for discussion in batch.discussions {
                let thread_id = discussion.source.thread.id;
                let post_count = discussion.source.posts.len() as i64;
                let latest_post_ts = discussion
                    .source
                    .posts
                    .iter()
                    .map(|post| post.created_at)
                    .max();
                let external_id = format!("thread:{thread_id}");
                let content_hash = compute_bridge_content_hash(
                    BridgeEntityKind::ForumThread,
                    &[
                        &thread_id.to_string(),
                        &discussion.source.thread.title,
                        &post_count.to_string(),
                    ],
                );
                if Self::is_already_applied(
                    ctx,
                    batch.site_id,
                    BridgeEntityKind::ForumThread,
                    &external_id,
                    &content_hash,
                )
                .await?
                {
                    outcomes.push(BridgeItemOutcome {
                        entity_kind: BridgeEntityKind::ForumThread,
                        external_id,
                        content_hash,
                        status: BridgeEventStatus::SkippedDuplicate,
                        message: None,
                    });
                    continue;
                }
                if !batch.dry_run {
                    ImportService::add_discussion(ctx, discussion, actor_user_id).await?;
                    Self::record_event(
                        ctx,
                        batch.site_id,
                        BridgeEntityKind::ForumThread,
                        &external_id,
                        &content_hash,
                        BridgeEventStatus::Applied,
                        None,
                    )
                    .await?;
                    threads_delta += 1;
                    posts_delta += post_count;
                    if let Some(ts) = latest_post_ts {
                        latest_forum_post_at =
                            Some(latest_forum_post_at.map_or(ts, |prev| prev.max(ts)));
                    }
                }
                outcomes.push(BridgeItemOutcome {
                    entity_kind: BridgeEntityKind::ForumThread,
                    external_id,
                    content_hash,
                    status: BridgeEventStatus::Applied,
                    message: None,
                });
            }
        } else {
            skipped_disabled_count += batch.discussions.len();
        }

        if bridge_entity_enabled(&cursor_view, BridgeEntityKind::File) {
            for file_item in batch.files {
                let external_id =
                    format!("file:{}:{}", file_item.page_id, file_item.name);
                let content_hash = compute_bridge_content_hash(
                    BridgeEntityKind::File,
                    &[
                        &file_item.page_id.to_string(),
                        &file_item.name,
                        &file_item.s3_hash,
                        &file_item.size.to_string(),
                    ],
                );
                if Self::is_already_applied(
                    ctx,
                    batch.site_id,
                    BridgeEntityKind::File,
                    &external_id,
                    &content_hash,
                )
                .await?
                {
                    outcomes.push(BridgeItemOutcome {
                        entity_kind: BridgeEntityKind::File,
                        external_id,
                        content_hash,
                        status: BridgeEventStatus::SkippedDuplicate,
                        message: None,
                    });
                    continue;
                }
                if !batch.dry_run {
                    ImportService::add_file(ctx, file_item).await?;
                    Self::record_event(
                        ctx,
                        batch.site_id,
                        BridgeEntityKind::File,
                        &external_id,
                        &content_hash,
                        BridgeEventStatus::Applied,
                        None,
                    )
                    .await?;
                    files_delta += 1;
                }
                outcomes.push(BridgeItemOutcome {
                    entity_kind: BridgeEntityKind::File,
                    external_id,
                    content_hash,
                    status: BridgeEventStatus::Applied,
                    message: None,
                });
            }
        } else {
            skipped_disabled_count += batch.files.len();
        }

        if bridge_entity_enabled(&cursor_view, BridgeEntityKind::Translation) {
            for link in batch.translations {
                let external_id =
                    format!("translation:{}:{}", link.page_id, link.original_page_id);
                let lang_part = link.metadata.language.as_deref().unwrap_or("");
                let content_hash = compute_bridge_content_hash(
                    BridgeEntityKind::Translation,
                    &[
                        &link.page_id.to_string(),
                        &link.original_site_id.to_string(),
                        &link.original_page_id.to_string(),
                        lang_part,
                    ],
                );
                if Self::is_already_applied(
                    ctx,
                    batch.site_id,
                    BridgeEntityKind::Translation,
                    &external_id,
                    &content_hash,
                )
                .await?
                {
                    outcomes.push(BridgeItemOutcome {
                        entity_kind: BridgeEntityKind::Translation,
                        external_id,
                        content_hash,
                        status: BridgeEventStatus::SkippedDuplicate,
                        message: None,
                    });
                    continue;
                }
                if !batch.dry_run {
                    RelationService::set_page_translation(
                        ctx,
                        SetPageTranslation {
                            site_id: batch.site_id,
                            page: Reference::Id(link.page_id),
                            original_site_id: link.original_site_id,
                            original_page: Reference::Id(link.original_page_id),
                            updated_by: actor_user_id,
                            metadata: link.metadata,
                        },
                    )
                    .await?;
                    let _ = TranslationService::link_translation(
                        ctx,
                        LinkTranslationInput {
                            source_site_id: link.original_site_id,
                            source_page_id: link.original_page_id,
                            target_site_id: batch.site_id,
                            target_page_id: link.page_id,
                            synced_source_revision_id: None,
                        },
                    )
                    .await;
                    Self::record_event(
                        ctx,
                        batch.site_id,
                        BridgeEntityKind::Translation,
                        &external_id,
                        &content_hash,
                        BridgeEventStatus::Applied,
                        None,
                    )
                    .await?;
                    translations_delta += 1;
                }
                outcomes.push(BridgeItemOutcome {
                    entity_kind: BridgeEntityKind::Translation,
                    external_id,
                    content_hash,
                    status: BridgeEventStatus::Applied,
                    message: None,
                });
            }
        } else {
            skipped_disabled_count += batch.translations.len();
        }

        if !batch.dry_run {
            let timestamp = now();
            let mut active: wikidot_bridge_cursor::ActiveModel = cursor_model.into();
            active.last_page_revision_at = Set(latest_revision_at);
            active.last_forum_post_at = Set(latest_forum_post_at);
            active.last_synced_at = Set(Some(timestamp));
            active.last_error = Set(None);
            active.total_pages_synced = Set(cursor_view.total_pages_synced + pages_delta);
            active.total_revisions_synced =
                Set(cursor_view.total_revisions_synced + revisions_delta);
            active.total_threads_synced =
                Set(cursor_view.total_threads_synced + threads_delta);
            active.total_posts_synced = Set(cursor_view.total_posts_synced + posts_delta);
            active.total_files_synced = Set(cursor_view.total_files_synced + files_delta);
            active.total_translations_synced =
                Set(cursor_view.total_translations_synced + translations_delta);
            active.updated_at = Set(timestamp);
            active.update(ctx.transaction()).await.or_raise(|| {
                Error::new(
                    "failed to update Wikidot bridge cursor progress",
                    ErrorType::DatabaseImport,
                )
            })?;
        }

        Ok(summarize_bridge_outcomes(
            batch.site_id,
            batch.dry_run,
            skipped_disabled_count,
            outcomes,
        ))
    }

    /// Read-only CDC delta stream of applied Wikidot bridge events joined with
    /// live page/revision/text rows for incremental projection into external
    /// translation corpora (e.g. scp-wiki-translation SQLite + CAS).
    pub async fn corpus_delta(
        transaction: &DatabaseTransaction,
        since_event_id: i64,
        site_id: Option<i64>,
        limit: Option<u64>,
    ) -> Result<Vec<WikidotCorpusDeltaRow>> {
        let capped = limit
            .unwrap_or(DEFAULT_BRIDGE_EVENTS_LIMIT)
            .clamp(1, MAX_BRIDGE_EVENTS_LIMIT) as i64;
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            corpus_delta_sql(),
            vec![
                Value::from(since_event_id),
                match site_id {
                    Some(id) => Value::from(id),
                    None => Value::BigInt(None),
                },
                Value::from(capped),
            ],
        );
        WikidotCorpusDeltaRow::find_by_statement(stmt)
            .all(transaction)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query Wikidot corpus delta stream",
                    ErrorType::DatabaseQuery,
                )
            })
    }

    /// Read-only work queue returning pages with incomplete sync-state bitmasks,
    /// excluding active negative-cache tombstones.
    pub async fn missing_work(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        required_mask: Option<i32>,
        limit: Option<u64>,
    ) -> Result<Vec<WikidotMissingWorkRow>> {
        let mask = required_mask.unwrap_or(0x1FF);
        let capped = limit
            .unwrap_or(DEFAULT_BRIDGE_EVENTS_LIMIT)
            .clamp(1, MAX_BRIDGE_EVENTS_LIMIT) as i64;
        let sql = r#"
            SELECT
                s.site_id,
                s.fullname,
                s.page_id,
                s.wikidot_page_id,
                s.completeness_mask,
                s.remote_revision_count,
                s.remote_comment_count,
                s.forum_thread_id
            FROM wikidot_entity_sync_state s
            LEFT JOIN wikidot_negative_cache nc
                ON nc.site_id = s.site_id
               AND nc.entity_kind = 'page'
               AND nc.entity_key = s.fullname
               AND (nc.retry_after IS NULL OR nc.retry_after > NOW())
            WHERE s.site_id = $1
              AND (s.completeness_mask & $2) <> $2
              AND nc.entity_key IS NULL
            ORDER BY s.remote_updated_at DESC NULLS LAST, s.fullname ASC
            LIMIT $3
        "#;
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            vec![Value::from(site_id), Value::from(mask), Value::from(capped)],
        );
        WikidotMissingWorkRow::find_by_statement(stmt)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query Wikidot missing sync work",
                    ErrorType::DatabaseQuery,
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BridgeEntityKind, BridgeEventStatus, BridgeItemOutcome, WikidotBridgeCursorView,
        WikidotBridgeService, bridge_entity_enabled, compute_bridge_content_hash,
        summarize_bridge_outcomes,
    };
    use sea_orm::{DatabaseBackend, MockDatabase, MockRow, TransactionTrait};
    use time::OffsetDateTime;

    fn sample_cursor(enabled: bool) -> WikidotBridgeCursorView {
        let now = OffsetDateTime::UNIX_EPOCH;
        WikidotBridgeCursorView {
            site_id: 1,
            wikidot_site_id: Some(66711),
            wikidot_unix_name: String::from("scp-wiki"),
            enabled,
            sync_pages: true,
            sync_revisions: true,
            sync_forums: false,
            sync_files: true,
            sync_translations: true,
            last_page_revision_at: None,
            last_forum_post_at: None,
            last_synced_at: None,
            last_error: None,
            total_pages_synced: 0,
            total_revisions_synced: 0,
            total_threads_synced: 0,
            total_posts_synced: 0,
            total_files_synced: 0,
            total_translations_synced: 0,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn bridge_content_hash_is_deterministic_and_length_framed() {
        let a = compute_bridge_content_hash(BridgeEntityKind::Page, &["ab", "c"]);
        let b = compute_bridge_content_hash(BridgeEntityKind::Page, &["a", "bc"]);
        let a_repeat = compute_bridge_content_hash(BridgeEntityKind::Page, &["ab", "c"]);
        let other_kind =
            compute_bridge_content_hash(BridgeEntityKind::PageRevision, &["ab", "c"]);

        assert_eq!(a, a_repeat);
        assert_ne!(a, b);
        assert_ne!(a, other_kind);
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn bridge_entity_toggles_respect_global_and_per_kind_flags() {
        let enabled_cursor = sample_cursor(true);
        assert!(bridge_entity_enabled(
            &enabled_cursor,
            BridgeEntityKind::Page
        ));
        assert!(!bridge_entity_enabled(
            &enabled_cursor,
            BridgeEntityKind::ForumThread
        ));
        assert!(bridge_entity_enabled(
            &enabled_cursor,
            BridgeEntityKind::Translation
        ));

        let paused_cursor = sample_cursor(false);
        assert!(!bridge_entity_enabled(
            &paused_cursor,
            BridgeEntityKind::Page
        ));
        assert!(!bridge_entity_enabled(
            &paused_cursor,
            BridgeEntityKind::Translation
        ));
    }

    #[test]
    fn summarizes_bridge_outcomes_accurately() {
        let report = summarize_bridge_outcomes(
            7,
            false,
            2,
            vec![
                BridgeItemOutcome {
                    entity_kind: BridgeEntityKind::Page,
                    external_id: String::from("page:1"),
                    content_hash: String::from("aaa"),
                    status: BridgeEventStatus::Applied,
                    message: None,
                },
                BridgeItemOutcome {
                    entity_kind: BridgeEntityKind::PageRevision,
                    external_id: String::from("rev:10"),
                    content_hash: String::from("bbb"),
                    status: BridgeEventStatus::SkippedDuplicate,
                    message: None,
                },
                BridgeItemOutcome {
                    entity_kind: BridgeEntityKind::File,
                    external_id: String::from("file:1:img.png"),
                    content_hash: String::from("ccc"),
                    status: BridgeEventStatus::Failed,
                    message: Some(String::from("bad digest")),
                },
            ],
        );
        assert_eq!(report.site_id, 7);
        assert_eq!(report.applied_count, 1);
        assert_eq!(report.skipped_duplicate_count, 1);
        assert_eq!(report.skipped_disabled_count, 2);
        assert_eq!(report.failed_count, 1);
    }

    #[tokio::test]
    async fn corpus_delta_builds_the_revision_resolution_query() {
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([Vec::<MockRow>::new()])
            .into_connection();
        let transaction = database
            .begin()
            .await
            .expect("mock transaction should begin");

        let rows = WikidotBridgeService::corpus_delta(&transaction, 0, None, None)
            .await
            .expect("mock corpus delta query should succeed");

        assert!(rows.is_empty());
    }
}
