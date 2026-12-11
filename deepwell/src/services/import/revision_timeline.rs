/*
 * services/import/revision_timeline.rs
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

use super::ImportService;
use super::discussion_structs::DiscussionActor;
use super::structs::ImportPageRevision;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::{page, page_revision, user, wikidot_user};
use crate::services::ServiceContext;
use crate::types::PageRevisionType;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseBackend,
    EntityTrait, IntoActiveModel, QueryFilter, QueryOrder, Set, Statement, Value,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use time::OffsetDateTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryImportMode {
    None,
    SnapshotOnly,
    FullTimeline,
}

impl HistoryImportMode {
    pub fn as_db_str(self) -> &'static str {
        match self {
            HistoryImportMode::None => "none",
            HistoryImportMode::SnapshotOnly => "snapshot_only",
            HistoryImportMode::FullTimeline => "full_timeline",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceRevisionEventKind {
    Create,
    Source,
    Title,
    Move,
    Tags,
    Meta,
    FileUpload,
    FileDelete,
    Rollback,
    Undo,
    Other,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportTimelineEntry {
    pub source_revision_id: i64,
    pub source_revision_number: i32,
    pub event_kind: SourceRevisionEventKind,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option", default)]
    pub updated_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub user_id: Option<i64>,
    #[serde(default)]
    pub anonymous_ip: Option<String>,
    pub wikitext: String,
    #[serde(default)]
    pub comments: String,
    pub title: String,
    pub slug: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportPageRevisionTimeline {
    pub site_id: i64,
    pub page_id: i64,
    pub mode: HistoryImportMode,
    pub source_revision_count: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub observed_at: OffsetDateTime,
    pub reference: String,
    #[serde(default)]
    pub entries: Vec<ImportTimelineEntry>,
    #[serde(default)]
    pub actors: Vec<DiscussionActor>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct RevisionNumberMapping {
    pub source_revision_id: i64,
    pub source_revision_number: i32,
    pub imported_revision_number: Option<i32>,
    pub skipped_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ImportPageRevisionTimelineOutput {
    pub site_id: i64,
    pub page_id: i64,
    pub mode: HistoryImportMode,
    pub source_revision_count: i32,
    pub imported_count: usize,
    pub skipped_existing_count: usize,
    pub skipped_file_event_count: usize,
    pub local_revisions_preserved: bool,
    pub mappings: Vec<RevisionNumberMapping>,
}

#[derive(Clone, Debug)]
pub struct PlannedTimelineRevision {
    pub revision: ImportPageRevision,
    pub source_revision_number: i32,
}

#[derive(Clone, Debug)]
pub struct TimelinePlan {
    pub planned: Vec<PlannedTimelineRevision>,
    pub mappings: Vec<RevisionNumberMapping>,
    pub skipped_file_event_count: usize,
}

fn invalid(message: impl Into<String>) -> crate::error::ExnError {
    Error::new(message, ErrorType::DatabaseImport).into()
}

pub fn plan_revision_timeline(
    site_id: i64,
    page_id: i64,
    mode: HistoryImportMode,
    source_revision_count: i32,
    entries: &[ImportTimelineEntry],
) -> Result<TimelinePlan> {
    if source_revision_count < 0 {
        return Err(invalid("source_revision_count cannot be negative"));
    }
    if mode == HistoryImportMode::SnapshotOnly {
        if !entries.is_empty() {
            return Err(invalid(
                "snapshot_only history mode must not supply fabricated revision entries",
            ));
        }
        return Ok(TimelinePlan {
            planned: Vec::new(),
            mappings: Vec::new(),
            skipped_file_event_count: 0,
        });
    }

    if entries.len() > source_revision_count as usize {
        return Err(invalid(
            "timeline entry count exceeds declared source_revision_count",
        ));
    }

    let mut seen_ids = BTreeSet::new();
    let mut seen_numbers = BTreeSet::new();
    let mut prev_number: Option<i32> = None;
    for entry in entries {
        if entry.source_revision_id <= 0 || entry.source_revision_number < 0 {
            return Err(invalid("invalid source revision ID or number"));
        }
        if !seen_ids.insert(entry.source_revision_id) {
            return Err(invalid(format!(
                "duplicate source revision ID {}",
                entry.source_revision_id
            )));
        }
        if !seen_numbers.insert(entry.source_revision_number) {
            return Err(invalid(format!(
                "duplicate source revision number {}",
                entry.source_revision_number
            )));
        }
        if let Some(prev) = prev_number
            && entry.source_revision_number <= prev
        {
            return Err(invalid(
                "timeline entries must be ordered by ascending source_revision_number",
            ));
        }
        if entry.user_id.is_some() && entry.anonymous_ip.is_some() {
            return Err(invalid(
                "timeline entry cannot specify both user_id and anonymous_ip",
            ));
        }
        prev_number = Some(entry.source_revision_number);
    }

    let mut planned = Vec::new();
    let mut mappings = Vec::with_capacity(entries.len());
    let mut skipped_file_event_count = 0usize;
    let mut last_content: Option<(&str, &str, &str, &[String])> = None;

    for entry in entries {
        let content_unchanged = last_content.is_some_and(|(w, t, s, tags)| {
            w == entry.wikitext
                && t == entry.title
                && s == entry.slug
                && tags == entry.tags.as_slice()
        });
        let is_file_event = matches!(
            entry.event_kind,
            SourceRevisionEventKind::FileUpload | SourceRevisionEventKind::FileDelete
        );

        if content_unchanged {
            if is_file_event {
                skipped_file_event_count += 1;
            }
            mappings.push(RevisionNumberMapping {
                source_revision_id: entry.source_revision_id,
                source_revision_number: entry.source_revision_number,
                imported_revision_number: None,
                skipped_reason: Some(if is_file_event {
                    String::from("file_event_no_content_change")
                } else {
                    String::from("no_content_change")
                }),
            });
            continue;
        }

        let imported_number = planned.len() as i32;
        let revision_type = if imported_number == 0 {
            PageRevisionType::Create
        } else {
            match entry.event_kind {
                SourceRevisionEventKind::Rollback => PageRevisionType::Rollback,
                SourceRevisionEventKind::Undo => PageRevisionType::Undo,
                _ => PageRevisionType::Regular,
            }
        };

        planned.push(PlannedTimelineRevision {
            revision: ImportPageRevision {
                revision_id: entry.source_revision_id,
                revision_type,
                created_at: entry.created_at,
                updated_at: entry.updated_at,
                revision_number: imported_number,
                page_id,
                site_id,
                user_id: entry.user_id,
                anonymous_ip: entry.anonymous_ip.clone(),
                wikitext: entry.wikitext.clone(),
                comments: entry.comments.clone(),
                title: entry.title.clone(),
                slug: entry.slug.clone(),
                tags: entry.tags.clone(),
            },
            source_revision_number: entry.source_revision_number,
        });
        mappings.push(RevisionNumberMapping {
            source_revision_id: entry.source_revision_id,
            source_revision_number: entry.source_revision_number,
            imported_revision_number: Some(imported_number),
            skipped_reason: None,
        });
        last_content = Some((
            entry.wikitext.as_str(),
            entry.title.as_str(),
            entry.slug.as_str(),
            entry.tags.as_slice(),
        ));
    }

    Ok(TimelinePlan {
        planned,
        mappings,
        skipped_file_event_count,
    })
}

async fn execute_sql(
    ctx: &ServiceContext<'_>,
    sql: &str,
    values: Vec<Value>,
) -> Result<()> {
    ctx.transaction()
        .execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            sql,
            values,
        ))
        .await
        .or_raise(|| {
            Error::new(
                "failed to execute revision timeline import statement",
                ErrorType::DatabaseImport,
            )
        })?;
    Ok(())
}

impl ImportService {
    pub async fn sync_page_revision_timeline(
        ctx: &ServiceContext<'_>,
        input: ImportPageRevisionTimeline,
    ) -> Result<ImportPageRevisionTimelineOutput> {
        let plan = plan_revision_timeline(
            input.site_id,
            input.page_id,
            input.mode,
            input.source_revision_count,
            &input.entries,
        )?;

        let txn = ctx.transaction();
        let page_model = page::Entity::find_by_id(input.page_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "cannot load page for timeline import",
                    ErrorType::DatabaseImport,
                )
            })?
            .filter(|p| p.site_id == input.site_id && p.from_wikidot)
            .ok_or_else(|| {
                invalid("timeline import target is not an imported page of this site")
            })?;

        let manifest_bytes = serde_json::to_vec(&input)
            .map_err(|_| invalid("cannot hash revision timeline provenance"))?;
        let manifest_hash = Sha256::digest(&manifest_bytes).to_vec();

        for actor in &input.actors {
            let profile = wikidot_user::Entity::find_by_id(actor.id as i32)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot inspect source actor", ErrorType::DatabaseImport)
                })?;
            let local =
                user::Entity::find_by_id(actor.id)
                    .one(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "cannot inspect actor ID collision",
                            ErrorType::DatabaseImport,
                        )
                    })?;
            if local.is_some() && profile.is_none() {
                return Err(invalid(format!(
                    "source actor ID {} collides with a local account",
                    actor.id
                )));
            }
            execute_sql(
                ctx,
                "INSERT INTO known_user(user_id) VALUES($1) ON CONFLICT DO NOTHING",
                vec![actor.id.into()],
            )
            .await?;
            execute_sql(
                ctx,
                "INSERT INTO wikidot_identity_observation(user_id,source_sha256,observed_at,name,slug,source_reference) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING",
                vec![
                    actor.id.into(),
                    manifest_hash.clone().into(),
                    input.observed_at.into(),
                    actor.name.clone().into(),
                    actor.slug.clone().into(),
                    input.reference.clone().into(),
                ],
            )
            .await?;
        }

        let existing_revisions = page_revision::Entity::find()
            .filter(
                Condition::all()
                    .add(page_revision::Column::SiteId.eq(input.site_id))
                    .add(page_revision::Column::PageId.eq(input.page_id)),
            )
            .order_by_asc(page_revision::Column::RevisionNumber)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "cannot inspect existing page revisions",
                    ErrorType::DatabaseImport,
                )
            })?;

        let existing_imported_ids: BTreeSet<i64> = existing_revisions
            .iter()
            .filter(|rev| rev.from_wikidot)
            .map(|rev| rev.revision_id)
            .collect();
        let has_local_revisions = existing_revisions.iter().any(|rev| !rev.from_wikidot);

        let mut imported_count = 0usize;
        let mut skipped_existing_count = 0usize;

        for item in plan.planned {
            if existing_imported_ids.contains(&item.revision.revision_id) {
                skipped_existing_count += 1;
                continue;
            }
            if has_local_revisions {
                return Err(invalid(
                    "cannot append new source revisions after local-origin revisions without rewriting local history",
                ));
            }
            Self::add_page_revision(ctx, item.revision).await?;
            imported_count += 1;
        }

        let mut active_page = page_model.into_active_model();
        active_page.source_revision_count = Set(Some(input.source_revision_count));
        active_page.history_import_mode = Set(input.mode.as_db_str().to_owned());
        active_page.update(txn).await.or_raise(|| {
            Error::new(
                "cannot update page history import provenance",
                ErrorType::DatabaseImport,
            )
        })?;

        Ok(ImportPageRevisionTimelineOutput {
            site_id: input.site_id,
            page_id: input.page_id,
            mode: input.mode,
            source_revision_count: input.source_revision_count,
            imported_count,
            skipped_existing_count,
            skipped_file_event_count: plan.skipped_file_event_count,
            local_revisions_preserved: has_local_revisions,
            mappings: plan.mappings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Duration;

    fn entry(
        id: i64,
        number: i32,
        kind: SourceRevisionEventKind,
        wikitext: &str,
        tags: &[&str],
    ) -> ImportTimelineEntry {
        ImportTimelineEntry {
            source_revision_id: id,
            source_revision_number: number,
            event_kind: kind,
            created_at: OffsetDateTime::UNIX_EPOCH + Duration::minutes(i64::from(number)),
            updated_at: None,
            user_id: Some(9762095),
            anonymous_ip: None,
            wikitext: wikitext.to_owned(),
            comments: format!("rev {number}"),
            title: String::from("SCP-9506"),
            slug: String::from("scp-9506"),
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        }
    }

    #[test]
    fn plan_revision_timeline_compresses_file_events_and_preserves_rollback() {
        let entries = vec![
            entry(100, 0, SourceRevisionEventKind::Create, "v0", &["scp"]),
            entry(101, 1, SourceRevisionEventKind::FileUpload, "v0", &["scp"]),
            entry(102, 2, SourceRevisionEventKind::Source, "v2", &["scp"]),
            entry(
                103,
                3,
                SourceRevisionEventKind::Tags,
                "v2",
                &["scp", "_licensebox"],
            ),
            entry(
                104,
                4,
                SourceRevisionEventKind::Rollback,
                "v0",
                &["scp", "_licensebox"],
            ),
        ];

        let plan = plan_revision_timeline(
            1,
            1468540301,
            HistoryImportMode::FullTimeline,
            5,
            &entries,
        )
        .unwrap();

        assert_eq!(plan.skipped_file_event_count, 1);
        assert_eq!(plan.planned.len(), 4);
        assert_eq!(
            plan.planned[0].revision.revision_type,
            PageRevisionType::Create
        );
        assert_eq!(plan.planned[0].revision.revision_number, 0);
        assert_eq!(plan.planned[1].revision.revision_number, 1);
        assert_eq!(plan.planned[2].revision.revision_number, 2);
        assert_eq!(
            plan.planned[3].revision.revision_type,
            PageRevisionType::Rollback
        );
        assert_eq!(plan.planned[3].revision.revision_number, 3);
        assert_eq!(plan.mappings[1].imported_revision_number, None);
        assert_eq!(
            plan.mappings[1].skipped_reason.as_deref(),
            Some("file_event_no_content_change")
        );
    }

    #[test]
    fn plan_revision_timeline_rejects_snapshot_only_with_entries() {
        let entries = vec![entry(100, 0, SourceRevisionEventKind::Create, "v0", &[])];
        assert!(
            plan_revision_timeline(1, 10, HistoryImportMode::SnapshotOnly, 49, &entries,)
                .is_err()
        );
        let empty_plan =
            plan_revision_timeline(1, 10, HistoryImportMode::SnapshotOnly, 49, &[])
                .unwrap();
        assert!(empty_plan.planned.is_empty());
    }

    #[test]
    fn plan_revision_timeline_rejects_out_of_order_or_duplicate_entries() {
        let unordered = vec![
            entry(102, 2, SourceRevisionEventKind::Source, "v2", &[]),
            entry(101, 1, SourceRevisionEventKind::Source, "v1", &[]),
        ];
        assert!(
            plan_revision_timeline(
                1,
                10,
                HistoryImportMode::FullTimeline,
                3,
                &unordered,
            )
            .is_err()
        );
    }
}
