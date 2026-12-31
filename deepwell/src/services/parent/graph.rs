/*
 * services/parent/graph.rs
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

use crate::error::prelude::{EnumConversionError, StdResult};
use crate::types::Reference;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::num::NonZeroU32;
use std::str::FromStr;

pub const DEFAULT_PAGE_GRAPH_MAX_NODES: usize = 256;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, Hash, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum PageGraphDirection {
    #[default]
    Down,
    Up,
    Both,
}

impl FromStr for PageGraphDirection {
    type Err = EnumConversionError;

    fn from_str(value: &str) -> StdResult<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "down" | "descendants" | "children" => Ok(Self::Down),
            "up" | "ancestors" | "parents" => Ok(Self::Up),
            "both" | "all" => Ok(Self::Both),
            _ => Err(EnumConversionError::new("PageGraphDirection", value)),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageGraphNode {
    pub page_id: i64,
    pub slug: String,
    pub title: String,
    pub depth: i32,
}

#[derive(
    Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct PageGraphEdge {
    pub from_page_id: i64,
    pub to_page_id: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageGraphData {
    pub root_page_id: i64,
    pub direction: PageGraphDirection,
    pub nodes: Vec<PageGraphNode>,
    pub edges: Vec<PageGraphEdge>,
    pub truncated: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageGraph<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
    #[serde(default)]
    pub depth: Option<NonZeroU32>,
    #[serde(default)]
    pub direction: Option<PageGraphDirection>,
}

fn sort_ids_by_label(ids: &mut [i64], nodes_by_id: &HashMap<i64, (String, String)>) {
    ids.sort_by(|left, right| {
        let left_meta = nodes_by_id.get(left);
        let right_meta = nodes_by_id.get(right);
        match (left_meta, right_meta) {
            (Some((l_slug, l_title)), Some((r_slug, r_title))) => l_title
                .to_lowercase()
                .cmp(&r_title.to_lowercase())
                .then_with(|| l_title.cmp(r_title))
                .then_with(|| l_slug.cmp(r_slug))
                .then_with(|| left.cmp(right)),
            _ => left.cmp(right),
        }
    });
}

pub fn build_page_graph(
    root_page_id: i64,
    direction: PageGraphDirection,
    max_depth: Option<NonZeroU32>,
    nodes_by_id: &HashMap<i64, (String, String)>,
    parent_edges: &[(i64, i64)],
    max_nodes: usize,
) -> PageGraphData {
    let max_nodes = max_nodes.max(1);
    let max_steps = max_depth.map(NonZeroU32::get);

    if !nodes_by_id.contains_key(&root_page_id) {
        return PageGraphData {
            root_page_id,
            direction,
            nodes: Vec::new(),
            edges: Vec::new(),
            truncated: false,
        };
    }

    let mut children_by_parent: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut parents_by_child: HashMap<i64, Vec<i64>> = HashMap::new();
    for &(parent_id, child_id) in parent_edges {
        if nodes_by_id.contains_key(&parent_id) && nodes_by_id.contains_key(&child_id) {
            children_by_parent
                .entry(parent_id)
                .or_default()
                .push(child_id);
            parents_by_child
                .entry(child_id)
                .or_default()
                .push(parent_id);
        }
    }
    for ids in children_by_parent.values_mut() {
        sort_ids_by_label(ids, nodes_by_id);
        ids.dedup();
    }
    for ids in parents_by_child.values_mut() {
        sort_ids_by_label(ids, nodes_by_id);
        ids.dedup();
    }

    let mut depths: HashMap<i64, i32> = HashMap::new();
    depths.insert(root_page_id, 0);
    let mut truncated = false;

    let traverse = |start_id: i64,
                    adjacency: &HashMap<i64, Vec<i64>>,
                    step_delta: i32,
                    depths: &mut HashMap<i64, i32>,
                    truncated: &mut bool| {
        let mut queue = VecDeque::new();
        let mut visited_in_pass = HashSet::new();
        visited_in_pass.insert(start_id);
        queue.push_back((start_id, 0u32));

        while let Some((current, steps)) = queue.pop_front() {
            if max_steps.is_some_and(|limit| steps >= limit) {
                continue;
            }
            let Some(neighbors) = adjacency.get(&current) else {
                continue;
            };
            for &neighbor in neighbors {
                if !visited_in_pass.insert(neighbor) {
                    continue;
                }
                let next_steps = steps.saturating_add(1);
                let next_depth = step_delta * (next_steps as i32);
                if !depths.contains_key(&neighbor) {
                    if depths.len() >= max_nodes {
                        *truncated = true;
                        continue;
                    }
                    depths.insert(neighbor, next_depth);
                }
                queue.push_back((neighbor, next_steps));
            }
        }
    };

    match direction {
        PageGraphDirection::Down => {
            traverse(
                root_page_id,
                &children_by_parent,
                1,
                &mut depths,
                &mut truncated,
            );
        }
        PageGraphDirection::Up => {
            traverse(
                root_page_id,
                &parents_by_child,
                -1,
                &mut depths,
                &mut truncated,
            );
        }
        PageGraphDirection::Both => {
            traverse(
                root_page_id,
                &parents_by_child,
                -1,
                &mut depths,
                &mut truncated,
            );
            traverse(
                root_page_id,
                &children_by_parent,
                1,
                &mut depths,
                &mut truncated,
            );
        }
    }

    let mut nodes: Vec<PageGraphNode> = depths
        .iter()
        .filter_map(|(&page_id, &depth)| {
            let (slug, title) = nodes_by_id.get(&page_id)?;
            Some(PageGraphNode {
                page_id,
                slug: slug.clone(),
                title: title.clone(),
                depth,
            })
        })
        .collect();
    nodes.sort_by(|left, right| {
        left.depth
            .cmp(&right.depth)
            .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
            .then_with(|| left.title.cmp(&right.title))
            .then_with(|| left.slug.cmp(&right.slug))
            .then_with(|| left.page_id.cmp(&right.page_id))
    });

    let mut edges: Vec<PageGraphEdge> = parent_edges
        .iter()
        .filter_map(|&(from_page_id, to_page_id)| {
            (depths.contains_key(&from_page_id) && depths.contains_key(&to_page_id))
                .then_some(PageGraphEdge {
                    from_page_id,
                    to_page_id,
                })
        })
        .collect();
    edges.sort();
    edges.dedup();

    PageGraphData {
        root_page_id,
        direction,
        nodes,
        edges,
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_nodes() -> HashMap<i64, (String, String)> {
        HashMap::from([
            (1, ("root".to_owned(), "Root".to_owned())),
            (2, ("branch-a".to_owned(), "Branch A".to_owned())),
            (3, ("branch-b".to_owned(), "Branch B".to_owned())),
            (4, ("leaf".to_owned(), "Leaf".to_owned())),
            (5, ("grandparent".to_owned(), "Grandparent".to_owned())),
        ])
    }

    #[test]
    fn builds_diamond_dag_and_preserves_both_parent_edges() {
        let nodes = sample_nodes();
        let edges = vec![(5, 1), (1, 2), (1, 3), (2, 4), (3, 4)];

        let graph = build_page_graph(
            1,
            PageGraphDirection::Down,
            None,
            &nodes,
            &edges,
            DEFAULT_PAGE_GRAPH_MAX_NODES,
        );

        assert!(!graph.truncated);
        let ids: Vec<i64> = graph.nodes.iter().map(|n| n.page_id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4]);
        assert_eq!(
            graph.edges,
            vec![
                PageGraphEdge {
                    from_page_id: 1,
                    to_page_id: 2,
                },
                PageGraphEdge {
                    from_page_id: 1,
                    to_page_id: 3,
                },
                PageGraphEdge {
                    from_page_id: 2,
                    to_page_id: 4,
                },
                PageGraphEdge {
                    from_page_id: 3,
                    to_page_id: 4,
                },
            ]
        );
    }

    #[test]
    fn direction_up_and_both_assign_negative_and_positive_depths() {
        let nodes = sample_nodes();
        let edges = vec![(5, 1), (1, 2), (2, 4)];

        let up = build_page_graph(
            2,
            PageGraphDirection::Up,
            None,
            &nodes,
            &edges,
            DEFAULT_PAGE_GRAPH_MAX_NODES,
        );
        let up_depths: Vec<(i64, i32)> =
            up.nodes.iter().map(|n| (n.page_id, n.depth)).collect();
        assert_eq!(up_depths, vec![(5, -2), (1, -1), (2, 0)]);

        let both = build_page_graph(
            1,
            PageGraphDirection::Both,
            NonZeroU32::new(1),
            &nodes,
            &edges,
            DEFAULT_PAGE_GRAPH_MAX_NODES,
        );
        let both_depths: Vec<(i64, i32)> =
            both.nodes.iter().map(|n| (n.page_id, n.depth)).collect();
        assert_eq!(both_depths, vec![(5, -1), (1, 0), (2, 1)]);
    }

    #[test]
    fn handles_cycles_and_node_truncation_cleanly() {
        let nodes = sample_nodes();
        let edges = vec![(1, 2), (2, 3), (3, 1), (3, 4)];

        let graph =
            build_page_graph(1, PageGraphDirection::Down, None, &nodes, &edges, 2);
        assert!(graph.truncated);
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.nodes[0].page_id, 1);
        assert_eq!(graph.nodes[1].page_id, 2);
    }

    #[test]
    fn directions_accept_their_aliases_in_any_case() {
        for (direction, names) in [
            (
                PageGraphDirection::Down,
                ["down", "descendants", "Children"],
            ),
            (PageGraphDirection::Up, ["up", " ancestors ", "PARENTS"]),
            (PageGraphDirection::Both, ["both", "all", "All"]),
        ] {
            for name in names {
                assert_eq!(name.parse::<PageGraphDirection>().unwrap(), direction);
            }
        }
        assert_eq!(
            "sideways"
                .parse::<PageGraphDirection>()
                .unwrap_err()
                .to_string(),
            "failed to convert value 'sideways' to a PageGraphDirection enum value"
        );
    }

    #[test]
    fn an_unknown_root_has_an_empty_graph() {
        let graph = build_page_graph(
            9,
            PageGraphDirection::Both,
            None,
            &sample_nodes(),
            &[(1, 2)],
            DEFAULT_PAGE_GRAPH_MAX_NODES,
        );
        assert_eq!(
            graph,
            PageGraphData {
                root_page_id: 9,
                direction: PageGraphDirection::Both,
                nodes: Vec::new(),
                edges: Vec::new(),
                truncated: false,
            }
        );
    }

    #[test]
    fn siblings_are_ordered_by_title_then_slug_then_page_id() {
        let labels = [
            (1, "root", "Root"),
            (2, "b", "Same"),
            (3, "a", "Same"),
            (4, "a", "Same"),
            (5, "a", "same"),
            (6, "z", "Alpha"),
        ];
        let nodes = HashMap::from(
            labels.map(|(id, slug, title)| (id, (slug.to_owned(), title.to_owned()))),
        );
        let edges = [(1, 5), (1, 4), (1, 2), (1, 3), (1, 6)];
        let ids = |max_nodes| {
            build_page_graph(1, PageGraphDirection::Down, None, &nodes, &edges, max_nodes)
                .nodes
                .iter()
                .map(|node| node.page_id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(DEFAULT_PAGE_GRAPH_MAX_NODES), [1, 6, 3, 4, 2, 5]);
        assert_eq!(ids(4), [1, 6, 3, 4]);

        let mut unlabelled = [9, 7, 8];
        sort_ids_by_label(&mut unlabelled, &nodes);
        assert_eq!(unlabelled, [7, 8, 9]);
    }

    #[test]
    fn a_page_reached_both_ways_keeps_its_ancestor_depth() {
        let graph = build_page_graph(
            1,
            PageGraphDirection::Both,
            None,
            &sample_nodes(),
            &[(1, 2), (2, 1), (1, 99)],
            DEFAULT_PAGE_GRAPH_MAX_NODES,
        );
        let depths = graph
            .nodes
            .iter()
            .map(|node| (node.page_id, node.depth))
            .collect::<Vec<_>>();
        assert_eq!(depths, [(2, -1), (1, 0)]);
        assert_eq!(graph.edges.len(), 2);
        assert!(!graph.truncated);
    }
}
