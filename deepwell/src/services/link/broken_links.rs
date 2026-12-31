/*
 * services/link/broken_links.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::page_connection::{self, Entity as PageConnection};
use crate::models::page_connection_missing::{self, Entity as PageConnectionMissing};
use crate::models::page_move_history::{self, Entity as PageMoveHistory};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::services::{PageService, ServiceContext};
use crate::types::{ConnectionType, Reference};
use sea_orm::sea_query::extension::postgres::PgFunc;
use sea_orm::sea_query::{Expr, ExprTrait};
use sea_orm::{
    ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use time::OffsetDateTime;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum BrokenLinkReason {
    TargetDeleted {
        deleted_page_id: i64,
        #[serde(with = "time::serde::rfc3339")]
        deleted_at: OffsetDateTime,
    },
    TargetMoved {
        moved_page_id: i64,
        from_slug: String,
        to_slug: String,
        #[serde(with = "time::serde::rfc3339")]
        moved_at: OffsetDateTime,
    },
    TargetMissing,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct BrokenLinkEntry {
    pub from_page_id: i64,
    pub from_page_slug: String,
    pub from_page_title: String,
    pub target_site_id: i64,
    pub target_slug: String,
    pub connection_type: ConnectionType,
    pub count: i32,
    pub reason: BrokenLinkReason,
    #[serde(with = "time::serde::rfc3339::option")]
    pub broken_at: Option<OffsetDateTime>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetBrokenLinks<'a> {
    pub site_id: i64,
    #[serde(default)]
    pub page: Option<Reference<'a>>,
    #[serde(default)]
    pub connection_types: Option<Vec<ConnectionType>>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub since: Option<OffsetDateTime>,
    #[serde(default)]
    pub include_never_existed: bool,
    #[serde(default)]
    pub limit: Option<u64>,
    #[serde(default)]
    pub offset: Option<u64>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GetBrokenLinksOutput {
    pub broken_links: Vec<BrokenLinkEntry>,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveHistoryTarget {
    pub page_id: i64,
    pub to_slug: String,
    pub moved_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedPageTarget {
    pub page_id: i64,
    pub deleted_at: OffsetDateTime,
}

/// Follows a chain of recorded page moves from `start_slug` to the latest destination
/// slug without looping on cycles.
pub fn resolve_move_chain_target(
    start_slug: &str,
    moves_by_from_slug: &HashMap<String, MoveHistoryTarget>,
) -> Option<MoveHistoryTarget> {
    let first = moves_by_from_slug.get(start_slug)?;
    let mut current_slug = first.to_slug.as_str();
    let mut latest = first.clone();
    let mut visited = HashSet::from([start_slug, current_slug]);

    while let Some(next) = moves_by_from_slug.get(current_slug) {
        if next.moved_at >= latest.moved_at {
            latest = next.clone();
        }
        if !visited.insert(next.to_slug.as_str()) {
            break;
        }
        current_slug = next.to_slug.as_str();
    }

    Some(latest)
}

/// Classifies a missing link target against recorded moves and soft-deleted pages.
pub fn classify_missing_target(
    target_slug: &str,
    moves_by_from_slug: &HashMap<String, MoveHistoryTarget>,
    deleted_by_slug: &HashMap<String, DeletedPageTarget>,
    include_never_existed: bool,
) -> Option<(BrokenLinkReason, Option<OffsetDateTime>)> {
    let moved = resolve_move_chain_target(target_slug, moves_by_from_slug);
    let deleted = deleted_by_slug.get(target_slug);

    match (moved, deleted) {
        (Some(move_info), Some(delete_info)) => {
            if delete_info.deleted_at >= move_info.moved_at {
                Some((
                    BrokenLinkReason::TargetDeleted {
                        deleted_page_id: delete_info.page_id,
                        deleted_at: delete_info.deleted_at,
                    },
                    Some(delete_info.deleted_at),
                ))
            } else {
                Some((
                    BrokenLinkReason::TargetMoved {
                        moved_page_id: move_info.page_id,
                        from_slug: target_slug.to_owned(),
                        to_slug: move_info.to_slug,
                        moved_at: move_info.moved_at,
                    },
                    Some(move_info.moved_at),
                ))
            }
        }
        (Some(move_info), None) => Some((
            BrokenLinkReason::TargetMoved {
                moved_page_id: move_info.page_id,
                from_slug: target_slug.to_owned(),
                to_slug: move_info.to_slug,
                moved_at: move_info.moved_at,
            },
            Some(move_info.moved_at),
        )),
        (None, Some(delete_info)) => Some((
            BrokenLinkReason::TargetDeleted {
                deleted_page_id: delete_info.page_id,
                deleted_at: delete_info.deleted_at,
            },
            Some(delete_info.deleted_at),
        )),
        (None, None) if include_never_existed => {
            Some((BrokenLinkReason::TargetMissing, None))
        }
        (None, None) => None,
    }
}

/// Filters by `since`, sorts most recently broken first, and paginates results.
pub fn finalize_broken_links(
    mut entries: Vec<BrokenLinkEntry>,
    since: Option<OffsetDateTime>,
    limit: Option<u64>,
    offset: Option<u64>,
) -> GetBrokenLinksOutput {
    if let Some(since) = since {
        entries.retain(|entry| entry.broken_at.is_some_and(|at| at >= since));
    }

    entries.sort_by(|left, right| {
        right
            .broken_at
            .cmp(&left.broken_at)
            .then_with(|| left.from_page_slug.cmp(&right.from_page_slug))
            .then_with(|| left.target_slug.cmp(&right.target_slug))
            .then_with(|| left.from_page_id.cmp(&right.from_page_id))
    });

    let total = entries.len();
    let start = offset.unwrap_or(0) as usize;
    let broken_links = if start >= entries.len() {
        Vec::new()
    } else {
        let slice = entries.into_iter().skip(start);
        match limit {
            Some(limit) => slice.take(limit as usize).collect(),
            None => slice.collect(),
        }
    };

    GetBrokenLinksOutput {
        broken_links,
        total,
    }
}

pub(super) async fn get_broken_links(
    ctx: &ServiceContext<'_>,
    input: GetBrokenLinks<'_>,
) -> Result<GetBrokenLinksOutput> {
    let txn = ctx.transaction();
    let make_error = || {
        Error::new(
            format!(
                "failed to detect broken links for site ID {}",
                input.site_id
            ),
            ErrorType::PageLink,
        )
    };

    let source_pages = match input.page {
        Some(reference) => {
            let page = PageService::get(ctx, input.site_id, reference)
                .await
                .or_raise(make_error)?;
            vec![page]
        }
        None => Page::find()
            .filter(page::Column::SiteId.eq(input.site_id))
            .filter(page::Column::DeletedAt.is_null())
            .all(txn)
            .await
            .or_raise(make_error)?,
    };

    if source_pages.is_empty() {
        return Ok(GetBrokenLinksOutput {
            broken_links: Vec::new(),
            total: 0,
        });
    }

    let source_page_ids = source_pages
        .iter()
        .map(|page| page.page_id)
        .collect::<Vec<_>>();
    let source_by_id = source_pages
        .into_iter()
        .map(|page| (page.page_id, page))
        .collect::<HashMap<_, _>>();

    let mut present_condition = Condition::all()
        .add(page_connection::Column::FromPageId.is_in(source_page_ids.clone()));
    let mut missing_condition = Condition::all()
        .add(page_connection_missing::Column::FromPageId.is_in(source_page_ids));
    if let Some(connection_types) = input.connection_types.as_ref()
        && !connection_types.is_empty()
    {
        present_condition = present_condition.add(
            page_connection::Column::ConnectionType
                .is_in(connection_types.iter().copied()),
        );
        missing_condition = missing_condition.add(
            page_connection_missing::Column::ConnectionType
                .is_in(connection_types.iter().copied()),
        );
    }

    let (present_connections, missing_connections) = join!(
        PageConnection::find().filter(present_condition).all(txn),
        PageConnectionMissing::find()
            .filter(missing_condition)
            .all(txn),
    );
    let (present_connections, missing_connections) =
        raise_multiple!(present_connections, missing_connections; make_error);

    let mut entries = Vec::new();

    if !present_connections.is_empty() {
        let target_ids = present_connections
            .iter()
            .map(|conn| conn.to_page_id)
            .collect::<HashSet<_>>();
        let deleted_targets = Page::find()
            .filter(page::Column::PageId.is_in(target_ids))
            .filter(page::Column::DeletedAt.is_not_null())
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|page| (page.page_id, page))
            .collect::<HashMap<_, _>>();

        for conn in present_connections {
            let Some(deleted_target) = deleted_targets.get(&conn.to_page_id) else {
                continue;
            };
            let Some(deleted_at) = deleted_target.deleted_at else {
                continue;
            };
            let Some(source) = source_by_id.get(&conn.from_page_id) else {
                continue;
            };
            entries.push(BrokenLinkEntry {
                from_page_id: source.page_id,
                from_page_slug: source.slug.clone(),
                from_page_title: source.slug.clone(),
                target_site_id: deleted_target.site_id,
                target_slug: deleted_target.slug.clone(),
                connection_type: conn.connection_type,
                count: conn.count,
                reason: BrokenLinkReason::TargetDeleted {
                    deleted_page_id: deleted_target.page_id,
                    deleted_at,
                },
                broken_at: Some(deleted_at),
            });
        }
    }

    if !missing_connections.is_empty() {
        let target_site_ids = missing_connections
            .iter()
            .map(|conn| conn.to_site_id)
            .collect::<HashSet<_>>();

        let (move_rows, deleted_rows) = join!(
            PageMoveHistory::find()
                .filter(page_move_history::Column::SiteId.is_in(target_site_ids.clone()))
                .order_by_desc(page_move_history::Column::MovedAt)
                .all(txn),
            Page::find()
                .filter(page::Column::SiteId.is_in(target_site_ids))
                .filter(page::Column::DeletedAt.is_not_null())
                .order_by_desc(page::Column::DeletedAt)
                .all(txn),
        );
        let (move_rows, deleted_rows) =
            raise_multiple!(move_rows, deleted_rows; make_error);

        let mut moves_by_site = HashMap::<i64, HashMap<String, MoveHistoryTarget>>::new();
        for row in move_rows {
            moves_by_site
                .entry(row.site_id)
                .or_default()
                .entry(row.from_slug)
                .or_insert(MoveHistoryTarget {
                    page_id: row.page_id,
                    to_slug: row.to_slug,
                    moved_at: row.moved_at,
                });
        }

        let mut deleted_by_site =
            HashMap::<i64, HashMap<String, DeletedPageTarget>>::new();
        for row in deleted_rows {
            if let Some(deleted_at) = row.deleted_at {
                deleted_by_site
                    .entry(row.site_id)
                    .or_default()
                    .entry(row.slug)
                    .or_insert(DeletedPageTarget {
                        page_id: row.page_id,
                        deleted_at,
                    });
            }
        }

        let empty_moves = HashMap::new();
        let empty_deleted = HashMap::new();
        for conn in missing_connections {
            let site_moves = moves_by_site.get(&conn.to_site_id).unwrap_or(&empty_moves);
            let site_deleted = deleted_by_site
                .get(&conn.to_site_id)
                .unwrap_or(&empty_deleted);
            let Some((reason, broken_at)) = classify_missing_target(
                &conn.to_page_slug,
                site_moves,
                site_deleted,
                input.include_never_existed,
            ) else {
                continue;
            };
            let Some(source) = source_by_id.get(&conn.from_page_id) else {
                continue;
            };
            entries.push(BrokenLinkEntry {
                from_page_id: source.page_id,
                from_page_slug: source.slug.clone(),
                from_page_title: source.slug.clone(),
                target_site_id: conn.to_site_id,
                target_slug: conn.to_page_slug,
                connection_type: conn.connection_type,
                count: conn.count,
                reason,
                broken_at,
            });
        }
    }

    let mut output =
        finalize_broken_links(entries, input.since, input.limit, input.offset);
    let from_page_ids = output
        .broken_links
        .iter()
        .map(|entry| entry.from_page_id)
        .collect::<BTreeSet<_>>();
    let titles =
        latest_titles(ctx, input.site_id, from_page_ids.into_iter().collect()).await?;
    for entry in &mut output.broken_links {
        if let Some(title) = titles.get(&entry.from_page_id) {
            entry.from_page_title.clone_from(title);
        }
    }
    Ok(output)
}

async fn latest_titles(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_ids: Vec<i64>,
) -> Result<HashMap<i64, String>> {
    if page_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let titles = PageRevision::find()
        .select_only()
        .column(page_revision::Column::PageId)
        .column(page_revision::Column::Title)
        .distinct_on([page_revision::Column::PageId])
        .filter(page_revision::Column::SiteId.eq(site_id))
        .filter(
            Expr::col(page_revision::Column::PageId).eq(PgFunc::any(Expr::val(page_ids))),
        )
        .order_by_asc(page_revision::Column::PageId)
        .order_by_desc(page_revision::Column::RevisionNumber)
        .into_tuple::<(i64, String)>()
        .all(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to load page titles for site ID {site_id}"),
                ErrorType::PageLink,
            )
        })?;
    Ok(titles.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::{
        BrokenLinkEntry, BrokenLinkReason, DeletedPageTarget, GetBrokenLinks,
        MoveHistoryTarget, ServiceContext, classify_missing_target,
        finalize_broken_links, get_broken_links, latest_titles,
        resolve_move_chain_target,
    };
    use crate::error::ErrorType;
    use crate::models::{page, page_move_history};
    use crate::services::context::test_state::{sample_page, state_with_database};
    use crate::types::ConnectionType;
    use sea_orm::{DatabaseBackend, DbErr, MockDatabase, TransactionTrait, Value};
    use std::collections::{BTreeMap, HashMap};
    use time::OffsetDateTime;
    use time::macros::datetime;

    #[test]
    fn follows_chained_page_moves_and_breaks_cycles() {
        let mut moves = HashMap::new();
        moves.insert(
            "old-slug".to_owned(),
            MoveHistoryTarget {
                page_id: 10,
                to_slug: "mid-slug".to_owned(),
                moved_at: datetime!(2026-12-01 10:00:00 UTC),
            },
        );
        moves.insert(
            "mid-slug".to_owned(),
            MoveHistoryTarget {
                page_id: 10,
                to_slug: "final-slug".to_owned(),
                moved_at: datetime!(2026-12-05 12:00:00 UTC),
            },
        );

        let resolved = resolve_move_chain_target("old-slug", &moves).unwrap();
        assert_eq!(resolved.to_slug, "final-slug");
        assert_eq!(resolved.moved_at, datetime!(2026-12-05 12:00:00 UTC));

        moves.insert(
            "final-slug".to_owned(),
            MoveHistoryTarget {
                page_id: 10,
                to_slug: "old-slug".to_owned(),
                moved_at: datetime!(2026-12-06 00:00:00 UTC),
            },
        );
        assert!(resolve_move_chain_target("old-slug", &moves).is_some());
    }

    #[test]
    fn classifies_moved_deleted_and_never_existed_targets() {
        let mut moves = HashMap::new();
        moves.insert(
            "moved-page".to_owned(),
            MoveHistoryTarget {
                page_id: 7,
                to_slug: "renamed-page".to_owned(),
                moved_at: datetime!(2026-12-02 09:00:00 UTC),
            },
        );

        let mut deleted = HashMap::new();
        deleted.insert(
            "deleted-page".to_owned(),
            DeletedPageTarget {
                page_id: 8,
                deleted_at: datetime!(2026-12-03 15:30:00 UTC),
            },
        );

        assert_eq!(
            classify_missing_target("moved-page", &moves, &deleted, false),
            Some((
                BrokenLinkReason::TargetMoved {
                    moved_page_id: 7,
                    from_slug: "moved-page".to_owned(),
                    to_slug: "renamed-page".to_owned(),
                    moved_at: datetime!(2026-12-02 09:00:00 UTC),
                },
                Some(datetime!(2026-12-02 09:00:00 UTC)),
            ))
        );
        assert_eq!(
            classify_missing_target("deleted-page", &moves, &deleted, false),
            Some((
                BrokenLinkReason::TargetDeleted {
                    deleted_page_id: 8,
                    deleted_at: datetime!(2026-12-03 15:30:00 UTC),
                },
                Some(datetime!(2026-12-03 15:30:00 UTC)),
            ))
        );
        assert_eq!(
            classify_missing_target("never-existed", &moves, &deleted, false),
            None
        );
        assert_eq!(
            classify_missing_target("never-existed", &moves, &deleted, true),
            Some((BrokenLinkReason::TargetMissing, None))
        );
    }

    #[test]
    fn sorts_broken_links_most_recent_first_and_applies_since_and_pagination() {
        let older = BrokenLinkEntry {
            from_page_id: 1,
            from_page_slug: "a".to_owned(),
            from_page_title: "A".to_owned(),
            target_site_id: 1,
            target_slug: "gone-1".to_owned(),
            connection_type: ConnectionType::Link,
            count: 1,
            reason: BrokenLinkReason::TargetDeleted {
                deleted_page_id: 100,
                deleted_at: datetime!(2026-12-01 00:00:00 UTC),
            },
            broken_at: Some(datetime!(2026-12-01 00:00:00 UTC)),
        };
        let newer = BrokenLinkEntry {
            from_page_id: 2,
            from_page_slug: "b".to_owned(),
            from_page_title: "B".to_owned(),
            target_site_id: 1,
            target_slug: "moved-2".to_owned(),
            connection_type: ConnectionType::IncludeMessy,
            count: 2,
            reason: BrokenLinkReason::TargetMoved {
                moved_page_id: 101,
                from_slug: "moved-2".to_owned(),
                to_slug: "dest-2".to_owned(),
                moved_at: datetime!(2026-12-09 12:00:00 UTC),
            },
            broken_at: Some(datetime!(2026-12-09 12:00:00 UTC)),
        };

        let out = finalize_broken_links(
            vec![older.clone(), newer.clone()],
            Some(datetime!(2026-12-05 00:00:00 UTC)),
            Some(10),
            None,
        );
        assert_eq!(out.total, 1);
        assert_eq!(out.broken_links, vec![newer.clone()]);

        let paged =
            finalize_broken_links(vec![older.clone(), newer], None, Some(1), Some(1));
        assert_eq!(paged.total, 2);
        assert_eq!(paged.broken_links, vec![older]);
    }

    #[tokio::test]
    async fn titles_are_loaded_once_for_the_returned_entries() {
        let source = |page_id, slug: &str| page::Model {
            page_id,
            slug: slug.to_owned(),
            ..sample_page()
        };
        let target = page::Model {
            page_id: 20,
            slug: "deleted-target".to_owned(),
            deleted_at: Some(datetime!(2026-12-01 10:00:00 UTC)),
            ..sample_page()
        };
        // The mock cannot decode a model's database enum, only its text.
        let link = |from_page_id: i64| {
            BTreeMap::from([
                ("from_page_id", Value::from(from_page_id)),
                ("to_page_id", Value::from(20_i64)),
                ("to_site_id", Value::from(1_i64)),
                ("to_page_slug", Value::from("never-existed")),
                ("connection_type", Value::from("link")),
                (
                    "created_at",
                    Value::from(datetime!(2026-11-01 10:00:00 UTC)),
                ),
                ("updated_at", Value::from(None::<OffsetDateTime>)),
                ("count", Value::from(1_i32)),
            ])
        };
        let mut database = MockDatabase::new(DatabaseBackend::Postgres);
        for titles_fail in [false, true] {
            database = database
                .append_query_results([[source(10, "titled"), source(11, "untitled")]])
                .append_query_results([[link(10)], [link(11)]])
                .append_query_results([[target.clone()]])
                .append_query_results([Vec::<page_move_history::Model>::new()])
                .append_query_results([Vec::<page::Model>::new()]);
            database = if titles_fail {
                database.append_query_errors([DbErr::Custom("titles failed".to_owned())])
            } else {
                database.append_query_results([[BTreeMap::from([
                    ("0_page_id", Value::from(10_i64)),
                    ("1_title", Value::from("A title")),
                ])]])
            };
        }
        let database = database
            .append_query_results([Vec::<page::Model>::new()])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let load = || {
            get_broken_links(
                &ctx,
                GetBrokenLinks {
                    site_id: 1,
                    page: None,
                    connection_types: None,
                    since: None,
                    include_never_existed: true,
                    limit: None,
                    offset: None,
                },
            )
        };

        let output = load().await.unwrap();
        let mut titles = output
            .broken_links
            .iter()
            .map(|entry| entry.from_page_title.as_str())
            .collect::<Vec<_>>();
        titles.sort_unstable();
        assert_eq!(titles, ["A title", "untitled"]);
        let error = load()
            .await
            .expect_err("a failed title query should be reported");
        assert_eq!(error.error_type, ErrorType::PageLink);
        assert!(load().await.unwrap().broken_links.is_empty());
        assert!(latest_titles(&ctx, 1, Vec::new()).await.unwrap().is_empty());
    }
}
