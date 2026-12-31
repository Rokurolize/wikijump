/*
 * services/view/children_tree.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::service::ViewService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::page_parent::{self, Entity as PageParent};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::services::permission::PermissionService;
use crate::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use crate::services::{PageRevisionService, PageService, ServiceContext};
use crate::types::Reference;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_CHILDREN_TREE_ROWS: u64 = 1000;
const MAX_CHILDREN_TREE_DEPTH: usize = 32;

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageChildrenTreeView<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageChildrenTreeNode {
    pub page_id: i64,
    pub slug: String,
    pub title: String,
    pub children: Vec<PageChildrenTreeNode>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageChildrenTreeView {
    pub root_page_id: i64,
    pub root_slug: String,
    pub root_title: String,
    pub children: Vec<PageChildrenTreeNode>,
    pub rendered_html: String,
}

#[derive(Debug, Clone)]
pub struct ChildTreePageInfo {
    pub page_id: i64,
    pub slug: String,
    pub title: String,
}

fn escape_html_text(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_html_attr(input: &str) -> String {
    escape_html_text(input)
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn build_children_tree_nodes(
    root_page_id: i64,
    nodes_by_id: &HashMap<i64, ChildTreePageInfo>,
    child_ids_by_parent: &HashMap<i64, Vec<i64>>,
) -> Vec<PageChildrenTreeNode> {
    let mut visited = HashSet::new();
    visited.insert(root_page_id);
    build_children_recursive(
        root_page_id,
        nodes_by_id,
        child_ids_by_parent,
        &mut visited,
        0,
    )
}

fn build_children_recursive(
    parent_id: i64,
    nodes_by_id: &HashMap<i64, ChildTreePageInfo>,
    child_ids_by_parent: &HashMap<i64, Vec<i64>>,
    visited: &mut HashSet<i64>,
    depth: usize,
) -> Vec<PageChildrenTreeNode> {
    if depth >= MAX_CHILDREN_TREE_DEPTH {
        return Vec::new();
    }
    let Some(raw_children) = child_ids_by_parent.get(&parent_id) else {
        return Vec::new();
    };
    let mut child_infos: Vec<&ChildTreePageInfo> = raw_children
        .iter()
        .filter(|id| !visited.contains(id))
        .filter_map(|id| nodes_by_id.get(id))
        .collect();
    child_infos.sort_by(|left, right| {
        left.title
            .to_lowercase()
            .cmp(&right.title.to_lowercase())
            .then_with(|| left.title.cmp(&right.title))
            .then_with(|| left.slug.cmp(&right.slug))
            .then_with(|| left.page_id.cmp(&right.page_id))
    });

    let mut result = Vec::with_capacity(child_infos.len());
    for info in child_infos {
        if !visited.insert(info.page_id) {
            continue;
        }
        let grandchildren = build_children_recursive(
            info.page_id,
            nodes_by_id,
            child_ids_by_parent,
            visited,
            depth + 1,
        );
        result.push(PageChildrenTreeNode {
            page_id: info.page_id,
            slug: info.slug.clone(),
            title: info.title.clone(),
            children: grandchildren,
        });
    }
    result
}

pub fn render_children_tree_html(children: &[PageChildrenTreeNode]) -> String {
    if children.is_empty() {
        return String::new();
    }
    let mut out = String::from(r#"<div class="page-tree-box">"#);
    write_children_list(&mut out, children);
    out.push_str("</div>");
    out
}

fn write_children_list(out: &mut String, nodes: &[PageChildrenTreeNode]) {
    out.push_str("<ul>");
    for node in nodes {
        let label = if node.title.trim().is_empty() {
            &node.slug
        } else {
            &node.title
        };
        out.push_str(r#"<li><a href="/"#);
        out.push_str(&escape_html_attr(node.slug.trim_start_matches('/')));
        out.push_str(r#"">"#);
        out.push_str(&escape_html_text(label));
        out.push_str("</a>");
        if !node.children.is_empty() {
            write_children_list(out, &node.children);
        }
        out.push_str("</li>");
    }
    out.push_str("</ul>");
}

impl ViewService {
    pub async fn children_tree(
        ctx: &ServiceContext<'_>,
        input: GetPageChildrenTreeView<'_>,
    ) -> Result<PageChildrenTreeView> {
        let make_error =
            || Error::new("failed to get page children tree view", ErrorType::Page);
        let Some(target) = PageService::get_optional(ctx, input.site_id, input.page)
            .await
            .or_raise(make_error)?
        else {
            return Err(
                Error::new("page is not viewable", ErrorType::PermissionDenied).into(),
            );
        };
        let target_is_viewable = PermissionService::check_user_can_view_page(
            ctx,
            ctx.request().user_id,
            &target,
        )
        .await
        .or_raise(make_error)?;
        if !target_is_viewable {
            return Err(
                Error::new("page is not viewable", ErrorType::PermissionDenied).into(),
            );
        }

        let target_revision =
            PageRevisionService::get_latest(ctx, target.site_id, target.page_id)
                .await
                .or_raise(make_error)?;

        let txn = ctx.transaction();
        let mut child_ids_by_parent: HashMap<i64, Vec<i64>> = HashMap::new();
        let mut reachable = Vec::new();
        let mut seen = HashSet::new();
        seen.insert(target.page_id);
        let mut frontier = vec![target.page_id];
        for _ in 0..MAX_CHILDREN_TREE_DEPTH {
            if frontier.is_empty() || reachable.len() as u64 >= MAX_CHILDREN_TREE_ROWS {
                break;
            }
            let remaining = MAX_CHILDREN_TREE_ROWS.saturating_sub(reachable.len() as u64);
            let edges = PageParent::find()
                .select_only()
                .column(page_parent::Column::ParentPageId)
                .column(page_parent::Column::ChildPageId)
                .filter(page_parent::Column::ParentPageId.is_in(frontier))
                .limit(remaining)
                .into_tuple::<(i64, i64)>()
                .all(txn)
                .await
                .or_raise(make_error)?;
            let mut next_frontier = Vec::new();
            for (parent_id, child_id) in edges {
                child_ids_by_parent
                    .entry(parent_id)
                    .or_default()
                    .push(child_id);
                if seen.insert(child_id) {
                    reachable.push(child_id);
                    next_frontier.push(child_id);
                }
            }
            frontier = next_frontier;
        }

        if reachable.is_empty() {
            return Ok(PageChildrenTreeView {
                root_page_id: target.page_id,
                root_slug: target.slug,
                root_title: target_revision.title,
                children: Vec::new(),
                rendered_html: String::new(),
            });
        }

        let pages = Page::find()
            .filter(page::Column::PageId.is_in(reachable))
            .filter(page::Column::SiteId.eq(target.site_id))
            .filter(page::Column::DeletedAt.is_null())
            .all(txn)
            .await
            .or_raise(make_error)?;

        let refs: Vec<ViewablePageRef> = pages
            .iter()
            .map(|p| ViewablePageRef {
                page_id: p.page_id,
                site_id: p.site_id,
                page_category_id: Some(p.page_category_id),
                slug: Some(p.slug.clone()),
            })
            .collect();
        let mut category_permissions = BTreeMap::new();
        let viewable = view_decisions_for_scanned_pages(
            ctx,
            ctx.request().user_id,
            &refs,
            &mut category_permissions,
        )
        .await
        .or_raise(make_error)?;

        let viewable_pages: Vec<_> = pages
            .into_iter()
            .zip(viewable)
            .filter_map(|(p, ok)| ok.then_some(p))
            .collect();

        let revision_ids: Vec<i64> = viewable_pages
            .iter()
            .filter_map(|p| p.latest_revision_id)
            .collect();
        let titles_by_rev: HashMap<i64, String> = PageRevision::find()
            .select_only()
            .column(page_revision::Column::RevisionId)
            .column(page_revision::Column::Title)
            .filter(page_revision::Column::RevisionId.is_in(revision_ids))
            .into_tuple::<(i64, String)>()
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .collect();

        let nodes_by_id: HashMap<i64, ChildTreePageInfo> = viewable_pages
            .into_iter()
            .map(|p| {
                let title = p
                    .latest_revision_id
                    .and_then(|rev_id| titles_by_rev.get(&rev_id).cloned())
                    .unwrap_or_else(|| p.slug.clone());
                (
                    p.page_id,
                    ChildTreePageInfo {
                        page_id: p.page_id,
                        slug: p.slug,
                        title,
                    },
                )
            })
            .collect();

        let children =
            build_children_tree_nodes(target.page_id, &nodes_by_id, &child_ids_by_parent);
        let rendered_html = render_children_tree_html(&children);

        Ok(PageChildrenTreeView {
            root_page_id: target.page_id,
            root_slug: target.slug,
            root_title: target_revision.title,
            children,
            rendered_html,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::role_permission;
    use crate::services::RequestContext;
    use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
    use crate::services::context::test_state::{
        sample_page, sample_revision, sample_site,
    };
    use crate::types::{Action, Resource};
    use sea_orm::{MockRow, Value};

    #[test]
    fn builds_nested_children_tree_sorted_and_cycle_safe() {
        let mut nodes = HashMap::new();
        nodes.insert(
            2,
            ChildTreePageInfo {
                page_id: 2,
                slug: str!("fragment:scp-5000-2"),
                title: str!("Offset 2"),
            },
        );
        nodes.insert(
            3,
            ChildTreePageInfo {
                page_id: 3,
                slug: str!("fragment:scp-5000-1"),
                title: str!("Offset 1"),
            },
        );
        nodes.insert(
            4,
            ChildTreePageInfo {
                page_id: 4,
                slug: str!("fragment:scp-5000-1-sub"),
                title: str!("Nested Addendum"),
            },
        );

        let mut edges = HashMap::new();
        edges.insert(1, vec![2, 3]);
        edges.insert(3, vec![4, 1]); // includes cycle back to root

        let tree = build_children_tree_nodes(1, &nodes, &edges);
        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0].slug, "fragment:scp-5000-1");
        assert_eq!(tree[0].children.len(), 1);
        assert_eq!(tree[0].children[0].slug, "fragment:scp-5000-1-sub");
        assert_eq!(tree[1].slug, "fragment:scp-5000-2");

        let html = render_children_tree_html(&tree);
        assert!(html.contains(r#"<div class="page-tree-box"><ul>"#));
        assert!(html.contains(r#"<a href="/fragment:scp-5000-1">Offset 1</a><ul><li><a href="/fragment:scp-5000-1-sub">Nested Addendum</a></li></ul>"#));
        assert!(html.contains(r#"<a href="/fragment:scp-5000-2">Offset 2</a>"#));
    }

    fn info(page_id: i64, slug: &str, title: &str) -> (i64, ChildTreePageInfo) {
        let info = ChildTreePageInfo {
            page_id,
            slug: slug.to_owned(),
            title: title.to_owned(),
        };
        (page_id, info)
    }

    #[test]
    fn siblings_are_ordered_by_title_then_slug_then_page_id() {
        let nodes = HashMap::from([
            info(2, "b", "Same"),
            info(3, "a", "Same"),
            info(4, "a", "Same"),
            info(5, "a", "same"),
            info(6, "z", "Alpha"),
        ]);
        let edges = HashMap::from([(1, vec![5, 4, 2, 3, 6, 4])]);
        let ids = build_children_tree_nodes(1, &nodes, &edges)
            .iter()
            .map(|node| node.page_id)
            .collect::<Vec<_>>();
        assert_eq!(ids, [6, 3, 4, 2, 5]);
    }

    #[test]
    fn a_chain_is_cut_at_the_depth_limit() {
        let nodes = (2..=40).map(|id| info(id, "link", "Link")).collect();
        let edges = (1..40).map(|id| (id, vec![id + 1])).collect();
        let tree = build_children_tree_nodes(1, &nodes, &edges);
        let mut level = &tree;
        let mut depth = 0;
        while let Some(node) = level.first() {
            level = &node.children;
            depth += 1;
        }
        assert_eq!(depth, MAX_CHILDREN_TREE_DEPTH);
    }

    #[test]
    fn links_are_escaped_and_untitled_pages_show_their_slug() {
        let child = PageChildrenTreeNode {
            page_id: 2,
            slug: str!("/a\"b"),
            title: str!(" "),
            children: Vec::new(),
        };
        assert_eq!(
            render_children_tree_html(&[child]),
            r#"<div class="page-tree-box"><ul><li><a href="/a&quot;b">/a"b</a></li></ul></div>"#
        );
        assert_eq!(render_children_tree_html(&[]), "");
    }

    fn ids(first: i64, second: i64) -> MockRow {
        row([("0", Value::from(first)), ("1", Value::from(second))])
    }

    fn child(page_id: i64, latest_revision_id: Option<i64>) -> page::Model {
        page::Model {
            page_id,
            latest_revision_id,
            slug: format!("child-{page_id}"),
            ..sample_page()
        }
    }

    fn sample_with_viewer(scenario: TestDatabase) -> TestDatabase {
        scenario
            .rows(["FROM \"page\"", "\"page_id\" = 10"], [sample_page()])
            .rows("FROM \"page_revision\"", [sample_revision()])
            .rows("FROM \"site\"", [sample_site()])
            .request(RequestContext {
                user_id: Some(1),
                site_id: Some(1),
                ..Default::default()
            })
    }

    fn viewable_sample(scenario: TestDatabase) -> TestDatabase {
        sample_with_viewer(scenario).grants([(Resource::Page, Action::View)])
    }

    async fn sample_tree(ctx: &ServiceContext<'_>) -> Result<PageChildrenTreeView> {
        let input = GetPageChildrenTreeView {
            site_id: 1,
            page: Reference::Id(10),
        };
        ViewService::children_tree(ctx, input).await
    }

    async fn family() -> TestRuntime {
        let category_is_scoped = role_permission::Model {
            permission_id: 2,
            role_id: 8,
            site_id: 1,
            resource_type: Resource::Page,
            resource_category_id: Some(6),
            action: Action::View,
        };
        let hidden = page::Model {
            page_category_id: 6,
            ..child(13, Some(23))
        };
        let title = |revision_id: i64, title: &str| {
            row([("0", Value::from(revision_id)), ("1", Value::from(title))])
        };
        let edges = "FROM \"page_parent\"";
        let scenario = TestDatabase::new()
            .rows(
                [edges, "\"parent_page_id\" IN (10)"],
                [ids(10, 11), ids(10, 13), ids(10, 14)],
            )
            .rows([edges, "IN (11, 13, 14)"], [ids(11, 12), ids(13, 12)])
            .rows([edges, "\"parent_page_id\" IN (12)"], [ids(12, 10)])
            .rows(
                ["FROM \"page\"", "\"page_id\" IN (11, 13, 14, 12)"],
                [
                    child(11, Some(21)),
                    child(12, Some(22)),
                    hidden,
                    child(14, None),
                ],
            )
            .rows(
                ["FROM \"page_revision\"", "\"revision_id\" IN (21, 22)"],
                [title(21, "Zeta"), title(22, "Nested")],
            )
            .rows(
                ["FROM \"role_permission\"", "\"resource_category_id\" IN"],
                [category_is_scoped],
            );
        viewable_sample(scenario).start().await
    }

    #[tokio::test]
    async fn the_tree_shows_only_descendants_the_viewer_may_see() {
        let runtime = family().await;
        let tree = sample_tree(&runtime.ctx()).await.unwrap();
        assert_eq!(
            (
                tree.root_page_id,
                tree.root_slug.as_str(),
                tree.root_title.as_str()
            ),
            (10, "sample", "Sample")
        );
        assert_eq!(
            tree.rendered_html,
            concat!(
                r#"<div class="page-tree-box"><ul>"#,
                r#"<li><a href="/child-14">child-14</a></li>"#,
                r#"<li><a href="/child-11">Zeta</a>"#,
                r#"<ul><li><a href="/child-12">Nested</a></li></ul></li>"#,
                r#"</ul></div>"#,
            )
        );
        let shown = tree.children.iter().map(|n| n.page_id).collect::<Vec<_>>();
        assert_eq!(shown, [14, 11]);
        assert_eq!(runtime.count("FROM \"page_parent\""), 3);
    }

    #[tokio::test]
    async fn every_failed_query_of_the_tree_is_reported() {
        let runtime = family().await;
        let failed = runtime.assert_every_failure_is_reported(sample_tree).await;
        assert!(failed > 8, "{failed}");
    }

    #[tokio::test]
    async fn a_page_without_children_has_an_empty_tree() {
        let runtime = viewable_sample(TestDatabase::new()).start().await;
        let tree = sample_tree(&runtime.ctx()).await.unwrap();
        assert_eq!(tree.root_title, "Sample");
        assert!(tree.children.is_empty());
        assert_eq!(tree.rendered_html, "");
        assert_eq!(runtime.count("FROM \"page_parent\""), 1);
    }

    #[tokio::test]
    async fn the_walk_stops_once_a_thousand_pages_are_reached() {
        let children = (1001..=2000).map(|child_id| ids(10, child_id));
        let titles =
            "SELECT \"page_revision\".\"revision_id\", \"page_revision\".\"title\" FROM";
        let scenario = TestDatabase::new()
            .rows("FROM \"page_parent\"", children)
            .rows::<MockRow>(titles, []);
        let runtime = viewable_sample(scenario).start().await;
        let tree = sample_tree(&runtime.ctx()).await.unwrap();
        assert!(tree.children.is_empty());
        assert_eq!(runtime.count(["FROM \"page_parent\"", "LIMIT 1000"]), 1);
        assert_eq!(runtime.count("FROM \"page_parent\""), 1);
    }

    #[tokio::test]
    async fn a_missing_page_and_a_hidden_page_are_refused_alike() {
        for scenario in [TestDatabase::new(), sample_with_viewer(TestDatabase::new())] {
            let runtime = scenario.start().await;
            let error = sample_tree(&runtime.ctx()).await.unwrap_err();
            assert_eq!(error.error_type, ErrorType::PermissionDenied);
            assert_eq!(error.message, "page is not viewable");
            assert_eq!(runtime.count("FROM \"page_parent\""), 0);
        }
    }
}
