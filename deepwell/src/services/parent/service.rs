/*
 * services/parent/service.rs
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

use super::graph::{
    DEFAULT_PAGE_GRAPH_MAX_NODES, PageGraphData, PageGraphDirection, build_page_graph,
};
use super::structs::{ParentDescription, ParentalRelationshipType, RemoveParentOutput};
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::page::{self, Entity as Page, Model as PageModel};
use crate::models::page_parent::{self, Entity as PageParent, Model as PageParentModel};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::services::relation::RelationObject;
use crate::services::{PageService, RelationService, ServiceContext};
use crate::types::{PageId, Reference, RerenderDepth};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, DeleteResult,
    EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set, Statement, Value,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::num::NonZeroU32;

#[derive(Debug)]
pub struct ParentService;

impl ParentService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        ParentDescription {
            site_id,
            parent: parent_reference,
            child: child_reference,
        }: ParentDescription<'_>,
    ) -> Result<Option<PageParentModel>> {
        let txn = ctx.transaction();

        let ParentAndChild {
            parent_page,
            child_page,
        } = Self::get_parent_child(ctx, site_id, parent_reference, child_reference)
            .await
            .or_raise(|| {
                Error::new("failed to create page parents", ErrorType::PageParent)
            })?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to create page parents for parent '{}' (ID {}) to child '{}' (ID {})",
                    parent_page.slug,
                    parent_page.page_id,
                    child_page.slug,
                    child_page.page_id,
                ),
                ErrorType::PageParent,
            )
        };

        RelationService::assert_distinct_relation_objects(
            RelationObject::Page(parent_page.page_id),
            RelationObject::Page(child_page.page_id),
        )?;

        let first_page_id = parent_page.page_id.min(child_page.page_id);
        let second_page_id = parent_page.page_id.max(child_page.page_id);
        Self::lock_pages(ctx, first_page_id, second_page_id).await?;

        let relationship =
            PageParent::find_by_id((parent_page.page_id, child_page.page_id))
                .one(txn)
                .await
                .or_raise(make_error)?;

        match relationship {
            None => {
                let cyclic =
                    Self::check_cycle(ctx, parent_page.page_id, child_page.page_id)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to check if setting page parent forms a cycle",
                                ErrorType::PageParent,
                            )
                        })?;

                if cyclic {
                    error!(
                        "Setting parent {} for page {} creates a cycle",
                        parent_page.page_id, child_page.page_id
                    );
                    bail!(Error::new(
                        format!(
                            "Setting parent {} for page {} creates a cycle",
                            parent_page.page_id, child_page.page_id
                        ),
                        ErrorType::PageParent
                    ));
                }

                let model = page_parent::ActiveModel {
                    parent_page_id: Set(parent_page.page_id),
                    child_page_id: Set(child_page.page_id),
                    ..Default::default()
                };

                let relationship = model.insert(txn).await.or_raise(make_error)?;
                ctx.defer_rerender_page(
                    PageId::from_page_model(&parent_page),
                    RerenderDepth::default(),
                )
                .or_raise(make_error)?;
                Ok(Some(relationship))
            }

            Some(_) => Ok(None),
        }
    }

    pub async fn record_parent_metadata_revision(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        child_reference: Reference<'_>,
        parent_reference: Reference<'_>,
        user_id: i64,
    ) -> Result<crate::services::page_revision::CreatePageRevisionOutput> {
        PageService::record_parent_metadata_revision(
            ctx,
            site_id,
            child_reference,
            parent_reference,
            user_id,
        )
        .await
    }

    async fn lock_pages(
        ctx: &ServiceContext<'_>,
        first_page_id: i64,
        second_page_id: i64,
    ) -> Result<()> {
        ctx.transaction()
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT pg_advisory_xact_lock(hashtextextended('wikijump-page-parent:' || page_id::TEXT, 0)) \
                 FROM unnest(ARRAY[$1, $2]::BIGINT[]) AS page_id",
                [Value::from(first_page_id), Value::from(second_page_id)],
            ))
            .await
            .or_raise(|| {
                Error::new("failed to lock page parents", ErrorType::PageParent)
            })?;
        Ok(())
    }

    pub async fn remove(
        ctx: &ServiceContext<'_>,
        ParentDescription {
            site_id,
            parent: parent_reference,
            child: child_reference,
        }: ParentDescription<'_>,
    ) -> Result<RemoveParentOutput> {
        let txn = ctx.transaction();

        let ParentAndChild {
            parent_page,
            child_page,
        } = Self::get_parent_child(ctx, site_id, parent_reference, child_reference)
            .await
            .or_raise(|| {
                Error::new("failed to remove page parents", ErrorType::PageParent)
            })?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to remove page parents for parent '{}' (ID {}) to child '{}' (ID {})",
                    parent_page.slug,
                    parent_page.page_id,
                    child_page.slug,
                    child_page.page_id,
                ),
                ErrorType::PageParent,
            )
        };

        let DeleteResult { rows_affected, .. } =
            PageParent::delete_by_id((parent_page.page_id, child_page.page_id))
                .exec(txn)
                .await
                .or_raise(make_error)?;

        debug_assert!(
            rows_affected <= 1,
            "Rows deleted using ID was more than 1: {rows_affected}",
        );

        let was_deleted = rows_affected == 1;
        if was_deleted {
            ctx.defer_rerender_page(
                PageId::from_page_model(&parent_page),
                RerenderDepth::default(),
            )
            .or_raise(make_error)?;
        }
        Ok(RemoveParentOutput { was_deleted })
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        ParentDescription {
            site_id,
            parent: parent_reference,
            child: child_reference,
        }: ParentDescription<'_>,
    ) -> Result<Option<PageParentModel>> {
        let txn = ctx.transaction();

        let ParentAndChild {
            parent_page,
            child_page,
        } = Self::get_parent_child(ctx, site_id, parent_reference, child_reference)
            .await
            .or_raise(|| {
                Error::new("failed to get page parents", ErrorType::PageParent)
            })?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to get page parents for parent '{}' (ID {}) to child '{}' (ID {})",
                    parent_page.slug,
                    parent_page.page_id,
                    child_page.slug,
                    child_page.page_id,
                ),
                ErrorType::PageParent,
            )
        };

        let model = PageParent::find_by_id((parent_page.page_id, child_page.page_id))
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(model)
    }

    pub async fn get_relationships(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
        relationship_type: ParentalRelationshipType,
    ) -> Result<Vec<PageParentModel>> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!(
                    "failed to get page parents relations in site ID {} for {:?} {:?}",
                    site_id, reference, relationship_type,
                ),
                ErrorType::PageParent,
            )
        };

        let page_id = PageService::get_id(ctx, site_id, reference.borrow())
            .await
            .or_raise(make_error)?;

        let column = match relationship_type {
            ParentalRelationshipType::Parent => page_parent::Column::ChildPageId,
            ParentalRelationshipType::Child => page_parent::Column::ParentPageId,
        };

        let models = PageParent::find()
            .filter(column.eq(page_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        Self::retain_live_edges(ctx, models)
            .await
            .or_raise(make_error)
    }

    pub async fn get_children(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<Vec<PageParentModel>> {
        Self::get_relationships(
            ctx,
            site_id,
            reference.borrow(),
            ParentalRelationshipType::Child,
        )
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to get children of page {:?} in site ID {}",
                    reference, site_id,
                ),
                ErrorType::PageParent,
            )
        })
    }

    pub async fn get_parents(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<Vec<PageParentModel>> {
        Self::get_relationships(
            ctx,
            site_id,
            reference.borrow(),
            ParentalRelationshipType::Parent,
        )
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to get parents of page {:?} in site ID {}",
                    reference, site_id,
                ),
                ErrorType::PageParent,
            )
        })
    }

    pub async fn get_parents_batch(
        ctx: &ServiceContext<'_>,
        page_ids: &[i64],
    ) -> Result<BTreeMap<i64, Vec<PageParentModel>>> {
        if page_ids.is_empty() {
            return Ok(BTreeMap::new());
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to get page parent relations for {} pages in batch",
                    page_ids.len(),
                ),
                ErrorType::PageParent,
            )
        };
        let models = PageParent::find()
            .filter(page_parent::Column::ChildPageId.is_in(page_ids.iter().copied()))
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let models = Self::retain_live_edges(ctx, models)
            .await
            .or_raise(make_error)?;

        let mut grouped = page_ids
            .iter()
            .copied()
            .map(|page_id| (page_id, Vec::new()))
            .collect::<BTreeMap<_, _>>();
        for model in models {
            grouped.entry(model.child_page_id).or_default().push(model);
        }
        Ok(grouped)
    }

    pub async fn get_parents_multi(
        ctx: &ServiceContext<'_>,
        children_id: Vec<i64>,
    ) -> Result<Vec<PageParentModel>> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to get parents of pages {:?}", children_id,),
                ErrorType::PageParent,
            )
        };
        let models = PageParent::find()
            .filter(page_parent::Column::ChildPageId.is_in(children_id.clone()))
            .all(txn)
            .await
            .or_raise(make_error)?;
        Self::retain_live_edges(ctx, models)
            .await
            .or_raise(make_error)
    }

    /// Defers rerenders for the parents of a page being deleted or restored.
    ///
    /// The parent rows themselves are preserved across the tombstone so that
    /// restoring the page brings the graph back; every read path filters out
    /// edges touching deleted pages instead.
    pub async fn outdate_parents(ctx: &ServiceContext<'_>, page_id: i64) -> Result<()> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to outdate parents of page ID {}", page_id,),
                ErrorType::PageParent,
            )
        };

        let parent_ids: Vec<i64> = PageParent::find()
            .select_only()
            .column(page_parent::Column::ParentPageId)
            .filter(page_parent::Column::ChildPageId.eq(page_id))
            .into_tuple()
            .all(txn)
            .await
            .or_raise(make_error)?;

        if parent_ids.is_empty() {
            return Ok(());
        }

        let live_parents: HashMap<i64, PageId> = Page::find()
            .select_only()
            .column(page::Column::PageId)
            .column(page::Column::SiteId)
            .column(page::Column::PageCategoryId)
            .filter(page::Column::PageId.is_in(parent_ids.iter().copied()))
            .filter(page::Column::DeletedAt.is_null())
            .into_tuple::<(i64, i64, i64)>()
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|(page_id, site_id, category_id)| {
                let id = PageId {
                    site_id,
                    category_id,
                    page_id,
                };
                (page_id, id)
            })
            .collect();

        for id in parent_ids.iter().filter_map(|id| live_parents.get(id)) {
            ctx.defer_rerender_page(*id, RerenderDepth::default())
                .or_raise(make_error)?;
        }

        Ok(())
    }

    async fn retain_live_edges(
        ctx: &ServiceContext<'_>,
        models: Vec<PageParentModel>,
    ) -> Result<Vec<PageParentModel>> {
        if models.is_empty() {
            return Ok(models);
        }

        let make_error = || {
            Error::new(
                "failed to filter parent edges to live pages",
                ErrorType::PageParent,
            )
        };

        let mut page_ids = HashSet::with_capacity(models.len() * 2);
        for model in &models {
            page_ids.insert(model.parent_page_id);
            page_ids.insert(model.child_page_id);
        }

        let live: Vec<i64> = Page::find()
            .select_only()
            .column(page::Column::PageId)
            .filter(page::Column::PageId.is_in(page_ids.into_iter().collect::<Vec<_>>()))
            .filter(page::Column::DeletedAt.is_null())
            .into_tuple()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let live: HashSet<i64> = live.into_iter().collect();

        Ok(models
            .into_iter()
            .filter(|model| {
                live.contains(&model.parent_page_id)
                    && live.contains(&model.child_page_id)
            })
            .collect())
    }

    /// Whether `child_id` is `parent_id` itself or one of its ancestors,
    /// following only edges between live pages.
    pub async fn check_cycle(
        ctx: &ServiceContext<'_>,
        parent_id: i64,
        child_id: i64,
    ) -> Result<bool> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to check cycle for parent page ID {} and child page ID {}",
                    parent_id, child_id
                ),
                ErrorType::PageParent,
            )
        };

        ctx.transaction()
            .query_one_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "WITH RECURSIVE ancestor(page_id) AS ( \
                    SELECT $1::BIGINT \
                    UNION \
                    SELECT edge.parent_page_id \
                    FROM ancestor \
                    JOIN page AS child ON child.page_id = ancestor.page_id \
                    JOIN page_parent AS edge ON edge.child_page_id = ancestor.page_id \
                    JOIN page AS parent ON parent.page_id = edge.parent_page_id \
                    WHERE ancestor.page_id <> $2 \
                      AND child.deleted_at IS NULL \
                      AND parent.deleted_at IS NULL \
                 ) \
                 SELECT EXISTS (SELECT FROM ancestor WHERE page_id = $2) AS cyclic",
                [Value::from(parent_id), Value::from(child_id)],
            ))
            .await
            .or_raise(make_error)?
            .ok_or_raise(make_error)?
            .try_get("", "cyclic")
            .or_raise(make_error)
    }

    pub async fn get_graph(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        root_page_id: i64,
        direction: PageGraphDirection,
        max_depth: Option<NonZeroU32>,
        max_nodes: usize,
    ) -> Result<PageGraphData> {
        const MAX_GRAPH_SCAN_ROWS: usize = 5_000;
        let scan_limit = MAX_GRAPH_SCAN_ROWS as u64 + 1;
        let make_error = || {
            Error::new(
                format!(
                    "failed to build page relation graph for site ID {site_id} page ID {root_page_id}"
                ),
                ErrorType::PageParent,
            )
        };

        let pages = Page::find()
            .select_only()
            .column(page::Column::PageId)
            .column(page::Column::Slug)
            .column(page::Column::LatestRevisionId)
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::DeletedAt.is_null())
            .order_by_asc(page::Column::PageId)
            .limit(scan_limit)
            .into_tuple::<(i64, String, i64)>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let scan_truncated = pages.len() > MAX_GRAPH_SCAN_ROWS;
        let pages = if scan_truncated {
            &pages[..MAX_GRAPH_SCAN_ROWS]
        } else {
            &pages[..]
        };

        let revision_ids: Vec<i64> = pages
            .iter()
            .map(|(_, _, revision_id)| *revision_id)
            .collect();
        let titles: HashMap<i64, String> = if revision_ids.is_empty() {
            HashMap::new()
        } else {
            PageRevision::find()
                .select_only()
                .column(page_revision::Column::RevisionId)
                .column(page_revision::Column::Title)
                .filter(page_revision::Column::RevisionId.is_in(revision_ids))
                .into_tuple::<(i64, String)>()
                .all(ctx.transaction())
                .await
                .or_raise(make_error)?
                .into_iter()
                .collect()
        };

        let mut nodes_by_id = HashMap::with_capacity(pages.len());
        let mut page_ids = Vec::with_capacity(pages.len());
        for (page_id, slug, revision_id) in pages {
            page_ids.push(*page_id);
            let title = titles
                .get(revision_id)
                .cloned()
                .unwrap_or_else(|| slug.clone());
            nodes_by_id.insert(*page_id, (slug.clone(), title));
        }

        let parent_edges: Vec<(i64, i64)> = if page_ids.is_empty() {
            Vec::new()
        } else {
            PageParent::find()
                .select_only()
                .column(page_parent::Column::ParentPageId)
                .column(page_parent::Column::ChildPageId)
                .filter(page_parent::Column::ParentPageId.is_in(page_ids.clone()))
                .filter(page_parent::Column::ChildPageId.is_in(page_ids))
                .into_tuple::<(i64, i64)>()
                .all(ctx.transaction())
                .await
                .or_raise(make_error)?
        };

        let mut graph = build_page_graph(
            root_page_id,
            direction,
            max_depth,
            &nodes_by_id,
            &parent_edges,
            if max_nodes == 0 {
                DEFAULT_PAGE_GRAPH_MAX_NODES
            } else {
                max_nodes
            },
        );
        if scan_truncated {
            graph.truncated = true;
        }
        Ok(graph)
    }
}

#[derive(Debug)]
struct ParentAndChild {
    parent_page: PageModel,
    child_page: PageModel,
}

impl ParentService {
    async fn get_parent_child(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        parent_reference: Reference<'_>,
        child_reference: Reference<'_>,
    ) -> Result<ParentAndChild> {
        let make_error = || {
            Error::new(
                "failed to get parent and child from reference",
                ErrorType::PageParent,
            )
        };

        let (parent_page_result, child_page_result) = join!(
            PageService::get(ctx, site_id, parent_reference),
            PageService::get(ctx, site_id, child_reference),
        );

        let (parent_page, child_page) =
            raise_multiple!(parent_page_result, child_page_result; make_error);

        Ok(ParentAndChild {
            parent_page,
            child_page,
        })
    }
}

#[cfg(test)]
mod relationship_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_state::{inserted_id_row, state_with_database};
    use sea_orm::{DbErr, MockDatabase, MockExecResult, TransactionTrait};

    #[tokio::test]
    async fn cycle_checks_use_one_query() {
        let answer = |cyclic: bool| [BTreeMap::from([("cyclic", Value::from(cyclic))])];
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([answer(true), answer(false)])
            .append_query_errors([DbErr::Custom("cycle query failed".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        assert!(ParentService::check_cycle(&ctx, 11, 10).await.unwrap());
        assert!(!ParentService::check_cycle(&ctx, 11, 10).await.unwrap());
        let error = ParentService::check_cycle(&ctx, 11, 10)
            .await
            .expect_err("a failed cycle query should be reported");
        assert_eq!(error.error_type, ErrorType::PageParent);
    }

    #[tokio::test]
    async fn parent_pages_are_locked_with_one_statement() {
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_exec_results([MockExecResult {
                last_insert_id: 0,
                rows_affected: 2,
            }])
            .append_exec_errors([DbErr::Custom("lock failed".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ParentService::lock_pages(&ctx, 10, 11).await.unwrap();
        let error = ParentService::lock_pages(&ctx, 10, 11)
            .await
            .expect_err("a failed lock should be reported");
        assert_eq!(error.error_type, ErrorType::PageParent);
    }

    #[tokio::test]
    async fn outdating_parents_defers_each_live_parent_in_order() {
        fn parent_page(page_id: i64) -> BTreeMap<&'static str, Value> {
            BTreeMap::from([
                ("0_page_id", Value::from(page_id)),
                ("1_site_id", Value::from(1_i64)),
                ("2_page_category_id", Value::from(5_i64)),
            ])
        }

        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([
                [13_i64, 11, 12].map(|id| inserted_id_row("parent_page_id", id))
            ])
            .append_query_results([[parent_page(11), parent_page(13)]])
            .append_query_results([Vec::<PageParentModel>::new()])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ParentService::outdate_parents(&ctx, 10).await.unwrap();
        let actions = ctx.drain_post_commit_actions_vec().unwrap();
        let deferred = actions
            .iter()
            .map(|action| format!("{action:?}"))
            .collect::<Vec<_>>();
        assert_eq!(deferred.len(), 2, "{deferred:?}");
        assert!(deferred[0].contains("page_id: 13"), "{deferred:?}");
        assert!(deferred[1].contains("page_id: 11"), "{deferred:?}");

        ParentService::outdate_parents(&ctx, 10).await.unwrap();
        assert!(ctx.drain_post_commit_actions_vec().unwrap().is_empty());
    }
}
