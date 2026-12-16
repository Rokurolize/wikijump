/*
 * services/page_query/service/relational_filtering.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::{
    AuthorSelector, ColumnTrait, Condition, ConnectionType, Expr, ExprTrait, Page,
    PageConnection, PageParent, PageParentSelector, PageService, Query, Reference,
    Result, ServiceContext, SimpleExpr, current_parent_ids,
    normalize_wikidot_author_name, page, page_connection, page_parent,
    postgres_bind_placeholders, wikidot_author_name_sql,
};

/// Live page IDs, for parent selectors that must ignore edges kept across a
/// page's tombstone (deleted pages keep their parent rows so undelete can
/// restore them; reads filter to live pages instead).
fn live_page_ids_subquery() -> sea_query::SelectStatement {
    Query::select()
        .column(page::Column::PageId)
        .from(Page)
        .and_where(page::Column::DeletedAt.is_null())
        .to_owned()
}

pub(super) enum PageParentFilter {
    Condition(Condition),
    NoParentAntiJoin,
}

pub(super) fn live_parented_children_subquery() -> sea_query::SelectStatement {
    Query::select()
        .column(page_parent::Column::ChildPageId)
        .distinct()
        .from(PageParent)
        .and_where(
            page_parent::Column::ParentPageId.in_subquery(live_page_ids_subquery()),
        )
        .to_owned()
}

pub(super) async fn page_parent_condition(
    ctx: &ServiceContext<'_>,
    current_site_id: i64,
    queried_site_id: i64,
    current_page_id: i64,
    page_parent: PageParentSelector<'_>,
) -> Result<Option<PageParentFilter>> {
    if matches!(page_parent, PageParentSelector::All) {
        return Ok(None);
    }
    let mut condition = Condition::all();

    match page_parent {
        PageParentSelector::All => unreachable!(),
        PageParentSelector::NoParent => {
            return Ok(Some(PageParentFilter::NoParentAntiJoin));
        }
        PageParentSelector::SameParents => {
            condition = condition.add(
                page::Column::PageId.in_subquery(
                    Query::select()
                        .column(page_parent::Column::ChildPageId)
                        .from(PageParent)
                        .and_where(
                            page_parent::Column::ParentPageId.is_in(
                                current_parent_ids(ctx, current_site_id, current_page_id)
                                    .await?,
                            ),
                        )
                        .to_owned(),
                ),
            );
        }
        PageParentSelector::DifferentParents => {
            condition = condition
                .add(
                    page::Column::PageId.in_subquery(
                        Query::select()
                            .column(page_parent::Column::ChildPageId)
                            .from(PageParent)
                            .and_where(
                                page_parent::Column::ParentPageId
                                    .in_subquery(live_page_ids_subquery()),
                            )
                            .to_owned(),
                    ),
                )
                .add(
                    page::Column::PageId.not_in_subquery(
                        Query::select()
                            .column(page_parent::Column::ChildPageId)
                            .from(PageParent)
                            .and_where(
                                page_parent::Column::ParentPageId.is_in(
                                    current_parent_ids(
                                        ctx,
                                        current_site_id,
                                        current_page_id,
                                    )
                                    .await?,
                                ),
                            )
                            .to_owned(),
                    ),
                );
        }
        PageParentSelector::ChildOf => {
            condition = condition.add(
                page::Column::PageId.in_subquery(
                    Query::select()
                        .column(page_parent::Column::ChildPageId)
                        .from(PageParent)
                        .and_where(page_parent::Column::ParentPageId.eq(current_page_id))
                        .to_owned(),
                ),
            );
        }
        PageParentSelector::HasParents(parents) => {
            // Wikidot's parent selector is any-of rather than all-of.
            let parent_ids = PageService::get_pages(ctx, queried_site_id, &parents)
                .await?
                .into_iter()
                .map(|page| page.page_id);
            condition = condition.add(
                page::Column::PageId.in_subquery(
                    Query::select()
                        .column(page_parent::Column::ChildPageId)
                        .from(PageParent)
                        .and_where(page_parent::Column::ParentPageId.is_in(parent_ids))
                        .to_owned(),
                ),
            );
        }
    }

    Ok(Some(PageParentFilter::Condition(condition)))
}

fn postgres_bind_placeholders_after(start: usize, count: usize) -> String {
    (start..start + count)
        .map(|index| format!("${index}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn first_revision_author_page_ids_sql(placeholders: &str, site_id: i64) -> String {
    format!(
        "SELECT first_author.page_id FROM page_revision first_author \
         WHERE first_author.site_id = {site_id} \
         AND first_author.revision_number = 0 \
         AND first_author.user_id IN ({placeholders}) \
         UNION \
         SELECT first_author.page_id FROM page_revision first_author \
         WHERE first_author.site_id = {site_id} \
         AND first_author.user_id IN ({placeholders}) \
         AND NOT EXISTS (\
             SELECT 1 FROM page_revision zero_author \
             WHERE zero_author.site_id = first_author.site_id \
             AND zero_author.page_id = first_author.page_id \
             AND zero_author.revision_number = 0\
         ) \
         AND NOT EXISTS (\
             SELECT 1 FROM page_revision earlier_author \
             WHERE earlier_author.site_id = first_author.site_id \
             AND earlier_author.page_id = first_author.page_id \
             AND (\
                 earlier_author.revision_number < first_author.revision_number \
                 OR (\
                     earlier_author.revision_number = first_author.revision_number \
                     AND earlier_author.revision_id < first_author.revision_id\
                 )\
             )\
         )"
    )
}

fn snapshot_author_page_ids_sql(placeholders: &str) -> String {
    let normalized_name_sql = wikidot_author_name_sql("snapshot.created_by_name");
    format!(
        "SELECT snapshot.page_id FROM wikidot_page_snapshot snapshot \
         WHERE {normalized_name_sql} IN ({placeholders})"
    )
}

pub(super) fn author_condition(
    author: AuthorSelector<'_>,
    queried_site_id: i64,
) -> Option<Condition> {
    if matches!(author, AuthorSelector::All) {
        return None;
    }
    let mut condition = Condition::all();

    match author {
        AuthorSelector::All => unreachable!(),
        AuthorSelector::None => {
            condition = condition.add(SimpleExpr::Custom("FALSE".into()));
        }
        AuthorSelector::Any {
            user_ids,
            wikidot_snapshot_names,
        } => {
            let normalized_snapshot_names = wikidot_snapshot_names
                .iter()
                .map(|name| normalize_wikidot_author_name(name))
                .filter(|name| !name.is_empty())
                .collect::<Vec<_>>();
            let mut author_page_id_queries = Vec::new();
            let mut values = Vec::new();

            if !user_ids.is_empty() {
                let placeholders = postgres_bind_placeholders(user_ids.len());
                author_page_id_queries.push(first_revision_author_page_ids_sql(
                    &placeholders,
                    queried_site_id,
                ));
                values.extend(user_ids.iter().copied().map(sea_query::Value::from));
            }

            if !normalized_snapshot_names.is_empty() {
                let placeholders = postgres_bind_placeholders_after(
                    user_ids.len() + 1,
                    normalized_snapshot_names.len(),
                );
                author_page_id_queries.push(snapshot_author_page_ids_sql(&placeholders));
                values.extend(
                    normalized_snapshot_names
                        .into_iter()
                        .map(sea_query::Value::from),
                );
            }

            if author_page_id_queries.is_empty() {
                condition = condition.add(SimpleExpr::Custom("FALSE".into()));
            } else {
                let mut ids = author_page_id_queries.join(" UNION ALL ");
                if author_page_id_queries.len() > 1 {
                    ids = format!(
                        "WITH author_pages AS MATERIALIZED ({ids}) SELECT page_id FROM author_pages"
                    );
                }
                condition = condition.add(Expr::cust_with_values(
                    format!("page.page_id IN ({ids})"),
                    values,
                ));
            }
        }
        AuthorSelector::NotAny {
            user_ids,
            wikidot_snapshot_names,
        } => {
            let normalized_snapshot_names = wikidot_snapshot_names
                .iter()
                .map(|name| normalize_wikidot_author_name(name))
                .filter(|name| !name.is_empty())
                .collect::<Vec<_>>();

            if user_ids.is_empty() && normalized_snapshot_names.is_empty() {
                return None;
            }

            if !user_ids.is_empty() {
                let placeholders = postgres_bind_placeholders(user_ids.len());
                condition = condition.add(Expr::cust_with_values(
                    format!(
                        "page.page_id NOT IN ({})",
                        first_revision_author_page_ids_sql(
                            &placeholders,
                            queried_site_id
                        )
                    ),
                    user_ids.iter().copied(),
                ));
            }

            if !normalized_snapshot_names.is_empty() {
                let placeholders =
                    postgres_bind_placeholders(normalized_snapshot_names.len());
                let normalized_name_sql =
                    wikidot_author_name_sql("snapshot.created_by_name");
                condition = condition.add(Expr::cust_with_values(
                    format!(
                        "NOT EXISTS (SELECT 1 FROM wikidot_page_snapshot snapshot WHERE snapshot.page_id = page.page_id AND {normalized_name_sql} IN ({placeholders}))"
                    ),
                    normalized_snapshot_names,
                ));
            }
        }
    }

    Some(condition)
}

pub(super) async fn outgoing_link_condition(
    ctx: &ServiceContext<'_>,
    queried_site_id: i64,
    contains_outgoing_links: &[Reference<'_>],
) -> Result<Option<Condition>> {
    if contains_outgoing_links.is_empty() {
        return Ok(None);
    }

    ctx.note_link_graph_read();

    let mut condition = Condition::all();
    let incoming_ids =
        PageService::get_pages(ctx, queried_site_id, contains_outgoing_links)
            .await?
            .into_iter()
            .map(|page| page.page_id);
    condition = condition.add(
        page::Column::PageId.in_subquery(
            Query::select()
                .column(page_connection::Column::FromPageId)
                .from(PageConnection)
                .and_where(page_connection::Column::ToPageId.is_in(incoming_ids))
                .and_where(
                    page_connection::Column::ConnectionType.eq(ConnectionType::Link),
                )
                .and_where(
                    Expr::col(page_connection::Column::FromPageId)
                        .ne(Expr::col(page_connection::Column::ToPageId)),
                )
                .to_owned(),
        ),
    );

    Ok(Some(condition))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconstrained_author_selectors_do_not_add_conditions() {
        assert!(author_condition(AuthorSelector::All, 6000000).is_none());
        assert!(
            author_condition(
                AuthorSelector::NotAny {
                    user_ids: &[],
                    wikidot_snapshot_names: &[],
                },
                6000000,
            )
            .is_none()
        );
    }
}
