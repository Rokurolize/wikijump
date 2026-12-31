/*
 * services/render/list_pages/parents.rs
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

use super::batch_cache::{
    ChildCacheRow, ListPagesCacheKey, ListPagesCacheValue, MAX_CACHED_VECTOR_ROWS,
    ParentCacheRow, batch_cache, get_cached, insert_cached,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use crate::services::page_query::FoundPageRow;
use crate::services::render::runtime_page_queries::{
    ViewablePageRef, view_permissions_for_pages,
};
use sea_orm::{ConnectionTrait, FromQueryResult, Statement};
use std::collections::{BTreeMap, BTreeSet};

const MAX_LISTPAGES_CHILD_PERMISSION_SCAN_ROWS: usize = 50_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::services::render) struct ListPagesParentDisplay {
    pub(in crate::services::render) fullname: String,
    pub(in crate::services::render) name: String,
    pub(in crate::services::render) category: String,
    pub(in crate::services::render) title: String,
}

pub(in crate::services::render) async fn load_list_pages_child_counts(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    pages: &[FoundPageRow],
) -> Result<Option<BTreeMap<i64, u64>>> {
    #[derive(FromQueryResult, Debug)]
    struct ChildRow {
        parent_page_id: i64,
        child_page_id: Option<i64>,
        child_site_id: Option<i64>,
        child_category_id: Option<i64>,
        child_slug: Option<String>,
    }

    let page_ids = pages
        .iter()
        .map(|page| page.page_id)
        .collect::<BTreeSet<_>>();
    if page_ids.is_empty() {
        return Ok(Some(BTreeMap::new()));
    }

    let make_error = || {
        Error::new(
            "failed to count child pages for ListPages render",
            ErrorType::Render,
        )
    };
    let cache = batch_cache(ctx);
    let mut rows_by_parent = BTreeMap::<i64, Vec<ChildCacheRow>>::new();
    let mut missing = Vec::new();
    for parent_page_id in &page_ids {
        match get_cached(&cache, &ListPagesCacheKey::ChildRows(*parent_page_id)) {
            Some(ListPagesCacheValue::ChildRows(rows)) => {
                rows_by_parent.insert(*parent_page_id, rows);
            }
            _ => missing.push(*parent_page_id),
        }
    }
    if !missing.is_empty() {
        let values = missing
            .iter()
            .map(|page_id| format!("({page_id})"))
            .collect::<Vec<_>>()
            .join(", ");
        let txn = ctx.transaction();
        let statement = Statement::from_string(
            txn.get_database_backend(),
            format!(
                "WITH input(page_id) AS (VALUES {values}) \
                 SELECT input.page_id AS parent_page_id, child.page_id AS child_page_id, \
                        child.site_id AS child_site_id, \
                        child.page_category_id AS child_category_id, \
                        child.slug AS child_slug \
                 FROM input \
                 LEFT JOIN page_parent ON page_parent.parent_page_id = input.page_id \
                 LEFT JOIN page child ON child.page_id = page_parent.child_page_id \
                     AND child.deleted_at IS NULL \
                 ORDER BY input.page_id, child.page_id \
                 LIMIT {}",
                MAX_LISTPAGES_CHILD_PERMISSION_SCAN_ROWS + 1,
            ),
        );

        let rows = ChildRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(make_error)?;

        if rows.len() > MAX_LISTPAGES_CHILD_PERMISSION_SCAN_ROWS {
            return Ok(None);
        }

        let mut fetched = missing
            .iter()
            .map(|&page_id| (page_id, Vec::new()))
            .collect::<BTreeMap<_, _>>();
        for row in rows {
            fetched
                .entry(row.parent_page_id)
                .or_default()
                .push(ChildCacheRow {
                    child_page_id: row.child_page_id,
                    child_site_id: row.child_site_id,
                    child_category_id: row.child_category_id,
                    child_slug: row.child_slug,
                });
        }
        for parent_page_id in missing {
            let rows = fetched.remove(&parent_page_id).unwrap_or_default();
            if rows.len() <= MAX_CACHED_VECTOR_ROWS {
                insert_cached(
                    &cache,
                    ListPagesCacheKey::ChildRows(parent_page_id),
                    ListPagesCacheValue::ChildRows(rows.clone()),
                );
            }
            rows_by_parent.insert(parent_page_id, rows);
        }
    }

    let scan_rows: usize = rows_by_parent.values().map(Vec::len).sum();
    if scan_rows > MAX_LISTPAGES_CHILD_PERMISSION_SCAN_ROWS {
        return Ok(None);
    }

    let viewable = viewable_page_ids(
        ctx,
        viewer_user_id,
        rows_by_parent.values().flatten().filter_map(|row| {
            Some(ViewablePageRef {
                page_id: row.child_page_id?,
                site_id: row.child_site_id?,
                page_category_id: Some(row.child_category_id?),
                slug: row.child_slug.clone(),
            })
        }),
    )
    .await?;

    Ok(Some(
        rows_by_parent
            .into_iter()
            .map(|(parent_page_id, rows)| {
                let count = rows
                    .iter()
                    .filter_map(|row| row.child_page_id)
                    .filter(|child_page_id| viewable.contains(child_page_id))
                    .count();
                (parent_page_id, count as u64)
            })
            .collect(),
    ))
}

/// The pages the viewer may view, each decided once however often it is listed.
async fn viewable_page_ids(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    pages: impl Iterator<Item = ViewablePageRef>,
) -> Result<BTreeSet<i64>> {
    let pages = pages
        .map(|page| (page.page_id, page))
        .collect::<BTreeMap<_, _>>()
        .into_values()
        .collect::<Vec<_>>();
    let decisions =
        view_permissions_for_pages(ctx, viewer_user_id, &pages, &mut BTreeMap::new())
            .await?;
    Ok(pages
        .into_iter()
        .zip(decisions)
        .filter_map(|(page, viewable)| viewable.then_some(page.page_id))
        .collect())
}

pub(in crate::services::render) async fn load_list_pages_parent_displays(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    pages: &[FoundPageRow],
) -> Result<BTreeMap<i64, ListPagesParentDisplay>> {
    #[derive(FromQueryResult, Debug)]
    struct ParentRow {
        child_page_id: i64,
        parent_page_id: i64,
        parent_site_id: i64,
        parent_category_id: i64,
        parent_slug: String,
        parent_title: String,
    }

    let page_ids = pages
        .iter()
        .map(|page| page.page_id)
        .collect::<BTreeSet<_>>();
    if page_ids.is_empty() {
        return Ok(BTreeMap::new());
    }

    let make_error = || {
        Error::new(
            "failed to load parent page names for ListPages render",
            ErrorType::Render,
        )
    };
    let cache = batch_cache(ctx);
    let mut rows_by_child = BTreeMap::<i64, Vec<ParentCacheRow>>::new();
    let mut missing = Vec::new();
    for child_page_id in &page_ids {
        match get_cached(&cache, &ListPagesCacheKey::ParentRows(*child_page_id)) {
            Some(ListPagesCacheValue::ParentRows(rows)) => {
                rows_by_child.insert(*child_page_id, rows);
            }
            _ => missing.push(*child_page_id),
        }
    }
    if !missing.is_empty() {
        let values = missing
            .iter()
            .map(|page_id| format!("({page_id})"))
            .collect::<Vec<_>>()
            .join(", ");
        let txn = ctx.transaction();
        let statement = Statement::from_string(
            txn.get_database_backend(),
            format!(
                "WITH input(page_id) AS (VALUES {values}) \
                 SELECT page_parent.child_page_id, page.page_id AS parent_page_id, \
                        page.site_id AS parent_site_id, \
                        page.page_category_id AS parent_category_id, \
                        page.slug AS parent_slug, \
                        page_revision.title AS parent_title \
                 FROM input \
                 JOIN page_parent ON page_parent.child_page_id = input.page_id \
                 JOIN page ON page.page_id = page_parent.parent_page_id \
                 JOIN page_revision ON page_revision.revision_id = page.latest_revision_id \
                 WHERE page.deleted_at IS NULL",
            ),
        );

        let rows = ParentRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(make_error)?;

        let mut fetched = missing
            .iter()
            .map(|&page_id| (page_id, Vec::new()))
            .collect::<BTreeMap<_, _>>();
        for row in rows {
            fetched
                .entry(row.child_page_id)
                .or_default()
                .push(ParentCacheRow {
                    parent_page_id: row.parent_page_id,
                    parent_site_id: row.parent_site_id,
                    parent_category_id: row.parent_category_id,
                    parent_slug: row.parent_slug,
                    parent_title: row.parent_title,
                });
        }
        for child_page_id in missing {
            let rows = fetched.remove(&child_page_id).unwrap_or_default();
            if rows.len() <= MAX_CACHED_VECTOR_ROWS {
                insert_cached(
                    &cache,
                    ListPagesCacheKey::ParentRows(child_page_id),
                    ListPagesCacheValue::ParentRows(rows.clone()),
                );
            }
            rows_by_child.insert(child_page_id, rows);
        }
    }

    let viewable = viewable_page_ids(
        ctx,
        viewer_user_id,
        rows_by_child.values().flatten().map(|row| ViewablePageRef {
            page_id: row.parent_page_id,
            site_id: row.parent_site_id,
            page_category_id: Some(row.parent_category_id),
            slug: Some(row.parent_slug.clone()),
        }),
    )
    .await?;

    let mut visible_rows = Vec::new();
    let mut denied_children = BTreeSet::new();
    for (child_page_id, rows) in rows_by_child {
        for row in rows {
            if !viewable.contains(&row.parent_page_id) {
                denied_children.insert(child_page_id);
                continue;
            }
            let ParentCacheRow {
                parent_slug,
                parent_title,
                ..
            } = row;
            let (category, name) = parent_slug
                .split_once(':')
                .map_or(("", parent_slug.as_str()), |(category, name)| {
                    (category, name)
                });
            visible_rows.push((
                child_page_id,
                ListPagesParentDisplay {
                    fullname: parent_slug.clone(),
                    name: name.to_owned(),
                    category: category.to_owned(),
                    title: parent_title,
                },
            ));
        }
    }

    visible_rows.retain(|(child_page_id, _)| !denied_children.contains(child_page_id));
    Ok(collapse_parent_rows(visible_rows.into_iter()))
}

fn collapse_parent_rows(
    rows: impl Iterator<Item = (i64, ListPagesParentDisplay)>,
) -> BTreeMap<i64, ListPagesParentDisplay> {
    let mut parents = BTreeMap::<i64, Option<ListPagesParentDisplay>>::new();
    for (child_page_id, parent) in rows {
        parents
            .entry(child_page_id)
            .and_modify(|slot| *slot = None)
            .or_insert(Some(parent));
    }

    parents
        .into_iter()
        .filter_map(|(child_page_id, parent)| Some((child_page_id, parent?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{relation, role, role_permission, site};
    use crate::services::context::test_state::{sample_page, state_with_database};
    use crate::services::render::wikidot_site;
    use crate::types::{Action, Permission, RelationObjectType, RelationType, Resource};
    use sea_orm::{
        DbBackend, IntoMockRow, MockDatabase, MockRow, TransactionTrait, Value,
    };
    use std::collections::HashSet;
    use time::OffsetDateTime;

    const VIEWER: i64 = 20;
    const SITE: i64 = 1;
    const CATEGORY: i64 = 5;

    fn listed(page_id: i64) -> FoundPageRow {
        FoundPageRow {
            preview: None,
            override_title: None,
            override_description: None,
            page_id,
            site_id: SITE,
            title: None,
            alt_title: None,
            slug: None,
            page_category_id: None,
            page_revision_id: None,
            tags: None,
            created_at: None,
            created_by: None,
            updated_at: None,
            updated_by: None,
            score: None,
            revision_count: None,
        }
    }

    fn child_row(parent: i64, child: Option<(i64, &str)>) -> MockRow {
        BTreeMap::from([
            ("parent_page_id", Value::from(parent)),
            ("child_page_id", Value::from(child.map(|(id, _)| id))),
            ("child_site_id", Value::from(child.map(|_| SITE))),
            ("child_category_id", Value::from(child.map(|_| CATEGORY))),
            ("child_slug", Value::from(child.map(|(_, slug)| slug))),
        ])
        .into_mock_row()
    }

    fn parent_row(child: i64, parent: i64, slug: &str) -> MockRow {
        BTreeMap::from([
            ("child_page_id", Value::from(child)),
            ("parent_page_id", Value::from(parent)),
            ("parent_site_id", Value::from(SITE)),
            ("parent_category_id", Value::from(CATEGORY)),
            ("parent_slug", Value::from(slug)),
            ("parent_title", Value::from(format!("Title {slug}"))),
        ])
        .into_mock_row()
    }

    fn user_relation(
        relation_type: RelationType,
        dest: (RelationObjectType, i64),
        metadata: serde_json::Value,
    ) -> relation::Model {
        relation::Model {
            relation_id: 1,
            relation_type,
            dest_type: dest.0,
            dest_id: dest.1,
            from_type: RelationObjectType::User,
            from_id: VIEWER,
            metadata,
            created_by: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        }
    }

    fn authorship(page_id: i64) -> relation::Model {
        user_relation(
            RelationType::PageAttribution,
            (RelationObjectType::Page, page_id),
            serde_json::json!({
                "attribution_type": "author",
                "attribution_date": "2026-01-01",
            }),
        )
    }

    fn view() -> Permission<'static> {
        Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::View,
        }
    }

    fn edit() -> Permission<'static> {
        Permission {
            action: Action::Edit,
            ..view()
        }
    }

    /// Runs `load` for a viewer whose site-wide permissions are `granted`, and
    /// returns its result with the number of queries it sent.
    async fn run<T>(
        database: MockDatabase,
        granted: Permission<'static>,
        load: impl AsyncFnOnce(&ServiceContext<'_>) -> Result<T>,
    ) -> (T, usize) {
        let database = database.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_allows_view(Some(VIEWER), SITE, true);
        ctx.cache_category_scoped_permission(
            SITE,
            Resource::Page,
            CATEGORY,
            Action::View,
            false,
        );
        ctx.cache_user_permissions_without_page_roles(
            Some(VIEWER),
            SITE,
            &HashSet::from([granted]),
        );
        let loaded = load(&ctx).await.unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .filter(|statement| !matches!(statement.sql.as_str(), "BEGIN" | "COMMIT"))
            .count();
        (loaded, queries)
    }

    /// Appends the queries of one page-scoped check that finds `page_id`
    /// authored by the viewer and grants View through the `PageAuthor` role.
    fn append_page_author_check(database: MockDatabase, page_id: i64) -> MockDatabase {
        let page = crate::models::page::Model {
            page_id,
            ..sample_page()
        };
        database
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([Vec::<role::Model>::new()])
            .append_query_results([[role::Model {
                role_id: 9,
                site_id: SITE,
                name: "page-author".to_owned(),
                description: String::new(),
                from_wikidot: false,
                is_virtual: true,
                require_mfa: false,
                parent_role_id: None,
                revision: 0,
                created_at: OffsetDateTime::UNIX_EPOCH,
                updated_at: None,
                deleted_at: None,
            }]])
            .append_query_results([[user_relation(
                RelationType::SiteMember,
                (RelationObjectType::Site, SITE),
                serde_json::json!({ "accepted": { "cause": "self_joined" } }),
            )]])
            .append_query_results([[page.clone()], [page]])
            .append_query_results([[authorship(page_id)]])
            .append_query_results([[role_permission::Model {
                permission_id: 1,
                role_id: 9,
                site_id: SITE,
                resource_type: Resource::Page,
                resource_category_id: None,
                action: Action::View,
            }]])
            .append_query_results([[open_site()]])
    }

    fn open_site() -> site::Model {
        wikidot_site("test", None)
    }

    #[tokio::test]
    async fn children_share_one_permission_batch() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                child_row(1, Some((10, "a"))),
                child_row(1, Some((11, "b"))),
                child_row(2, Some((11, "b"))),
                child_row(2, Some((12, "_admin"))),
                child_row(3, None),
            ]])
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([[open_site()]]);
        let (counts, queries) = run(database, view(), async |ctx| {
            load_list_pages_child_counts(ctx, Some(VIEWER), &[1, 2, 3, 4].map(listed))
                .await
        })
        .await;
        assert_eq!(
            counts,
            Some(BTreeMap::from([(1, 2), (2, 1), (3, 0), (4, 0)]))
        );
        assert_eq!(
            queries, 3,
            "rows, attributions, and the `_admin` site check"
        );
    }

    #[tokio::test]
    async fn authorship_of_a_child_does_not_show_its_siblings() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                child_row(1, Some((10, "authored"))),
                child_row(1, Some((11, "sibling"))),
                child_row(2, Some((11, "sibling"))),
            ]])
            .append_query_results([[authorship(10)]]);
        let (counts, _) = run(
            append_page_author_check(database, 10),
            edit(),
            async |ctx| {
                load_list_pages_child_counts(ctx, Some(VIEWER), &[1, 2].map(listed)).await
            },
        )
        .await;
        assert_eq!(counts, Some(BTreeMap::from([(1, 1), (2, 0)])));
    }

    #[tokio::test]
    async fn parents_share_one_permission_batch() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                parent_row(1, 10, "hub:a"),
                parent_row(2, 10, "hub:a"),
                parent_row(3, 11, "b"),
            ]])
            .append_query_results([Vec::<relation::Model>::new()]);
        let (parents, queries) = run(database, view(), async |ctx| {
            load_list_pages_parent_displays(ctx, Some(VIEWER), &[1, 2, 3].map(listed))
                .await
        })
        .await;
        assert_eq!(
            parents,
            BTreeMap::from([
                (1, display("hub:a")),
                (2, display("hub:a")),
                (3, display("b")),
            ])
        );
        assert_eq!(queries, 2, "rows and attributions");
    }

    #[tokio::test]
    async fn authorship_of_a_parent_does_not_show_other_parents() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                parent_row(1, 10, "authored"),
                parent_row(2, 11, "sibling"),
                parent_row(3, 10, "authored"),
                parent_row(3, 11, "sibling"),
            ]])
            .append_query_results([[authorship(10)]]);
        let (parents, _) = run(
            append_page_author_check(database, 10),
            edit(),
            async |ctx| {
                load_list_pages_parent_displays(ctx, Some(VIEWER), &[1, 2, 3].map(listed))
                    .await
            },
        )
        .await;
        assert_eq!(parents, BTreeMap::from([(1, display("authored"))]));
    }

    fn display(fullname: &str) -> ListPagesParentDisplay {
        let (category, name) = fullname
            .split_once(':')
            .map_or(("", fullname), |(category, name)| (category, name));
        ListPagesParentDisplay {
            fullname: fullname.to_owned(),
            name: name.to_owned(),
            category: category.to_owned(),
            title: format!("Title {fullname}"),
        }
    }

    fn collapse(rows: Vec<(i64, &str)>) -> BTreeMap<i64, ListPagesParentDisplay> {
        collapse_parent_rows(
            rows.into_iter().map(|(child_page_id, parent_slug)| {
                (child_page_id, display(parent_slug))
            }),
        )
    }

    #[test]
    fn resolves_only_rows_with_exactly_one_live_parent() {
        let resolved = collapse(vec![
            (1, "component:offset-timeline"),
            (2, "component:offset-timeline"),
            (3, "first:parent"),
            (3, "second:parent"),
        ]);

        assert_eq!(
            resolved,
            BTreeMap::from([
                (1, display("component:offset-timeline")),
                (2, display("component:offset-timeline")),
            ]),
        );
        assert!(!resolved.contains_key(&3));
        assert!(!resolved.contains_key(&4));
    }
}
