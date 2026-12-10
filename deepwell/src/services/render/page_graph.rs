/*
 * services/render/page_graph.rs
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

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU32;
use std::sync::LazyLock;

use ftml::settings::WikitextSettings;
use regex::Regex;
use wikidot_normalize::normalize;

use super::compat::CompatHtmlFragments;
use super::literal_regions::LiteralRegionIndex;
use super::module_arguments::{module_arguments_are_complete, wikidot_module_arguments};
use super::service::{
    RenderService, escape_list_pages_html_attr, escape_list_pages_html_text,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::parent::{
    DEFAULT_PAGE_GRAPH_MAX_NODES, PageGraphData, PageGraphDirection,
};
use crate::services::{PageService, ParentService, ServiceContext};
use crate::types::Reference;

pub(super) static PAGE_GRAPH_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^(?P<module>\[\[module[\t ]+PageGraph(?P<head>(?:[\t ]+[^\]\r\n]*)?)\]\])[\t ]*\r?$",
    )
    .expect("PageGraph module expression is valid")
});

const NODE_WIDTH: usize = 160;
const NODE_HEIGHT: usize = 36;
const HORIZONTAL_GAP: usize = 24;
const VERTICAL_GAP: usize = 44;
const PADDING: usize = 20;
const MAX_LABEL_CHARS: usize = 22;

#[derive(Debug, PartialEq, Eq)]
struct PageGraphArguments<'a> {
    root: Option<&'a str>,
    depth: Option<NonZeroU32>,
    direction: PageGraphDirection,
}

fn page_graph_argument<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    wikidot_module_arguments(head)?
        .into_iter()
        .rev()
        .find(|argument| argument.key.eq_ignore_ascii_case(name))
        .map(|argument| argument.value)
}

fn parse_page_graph_arguments(head: &str) -> Option<PageGraphArguments<'_>> {
    if !module_arguments_are_complete(head) {
        return None;
    }

    let direction = match page_graph_argument(head, "direction") {
        Some(raw) => raw.parse::<PageGraphDirection>().ok()?,
        None => PageGraphDirection::Down,
    };

    Some(PageGraphArguments {
        root: page_graph_argument(head, "root"),
        depth: page_graph_argument(head, "depth").and_then(|value| value.parse().ok()),
        direction,
    })
}

fn root_is_supported(root: Option<&str>) -> bool {
    root.is_none_or(|root| {
        !root.starts_with(':')
            && !root.contains("://")
            && !root.starts_with("//")
            && !root.contains('@')
    })
}

fn truncate_label(label: &str) -> String {
    let mut chars = label.chars();
    let prefix: String = chars.by_ref().take(MAX_LABEL_CHARS).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

pub fn render_page_graph_svg(graph: &PageGraphData) -> String {
    if graph.nodes.is_empty() {
        return String::from(
            "<div class=\"page-graph-module\" data-node-count=\"0\" data-edge-count=\"0\"></div>",
        );
    }

    let mut layers: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
    for (index, node) in graph.nodes.iter().enumerate() {
        layers.entry(node.depth).or_default().push(index);
    }

    let max_nodes_in_layer = layers.values().map(Vec::len).max().unwrap_or(1);
    let layer_count = layers.len().max(1);
    let canvas_width = PADDING * 2
        + max_nodes_in_layer * NODE_WIDTH
        + max_nodes_in_layer.saturating_sub(1) * HORIZONTAL_GAP;
    let canvas_height = PADDING * 2
        + layer_count * NODE_HEIGHT
        + layer_count.saturating_sub(1) * VERTICAL_GAP;

    let mut positions: HashMap<i64, (usize, usize)> =
        HashMap::with_capacity(graph.nodes.len());
    for (layer_idx, node_indices) in layers.values().enumerate() {
        let row_width = node_indices.len() * NODE_WIDTH
            + node_indices.len().saturating_sub(1) * HORIZONTAL_GAP;
        let start_x = canvas_width.saturating_sub(row_width) / 2;
        let y = PADDING + layer_idx * (NODE_HEIGHT + VERTICAL_GAP);
        for (col_idx, &node_idx) in node_indices.iter().enumerate() {
            let x = start_x + col_idx * (NODE_WIDTH + HORIZONTAL_GAP);
            positions.insert(graph.nodes[node_idx].page_id, (x, y));
        }
    }

    let mut output = String::new();
    output.push_str("<div class=\"page-graph-module\" data-root-page-id=\"");
    output.push_str(&graph.root_page_id.to_string());
    output.push_str("\" data-node-count=\"");
    output.push_str(&graph.nodes.len().to_string());
    output.push_str("\" data-edge-count=\"");
    output.push_str(&graph.edges.len().to_string());
    if graph.truncated {
        output.push_str("\" data-truncated=\"true");
    }
    output.push_str("\">\n<svg class=\"page-graph-svg\" role=\"img\" aria-label=\"Page relation graph\" viewBox=\"0 0 ");
    output.push_str(&canvas_width.to_string());
    output.push(' ');
    output.push_str(&canvas_height.to_string());
    output.push_str("\" width=\"");
    output.push_str(&canvas_width.to_string());
    output.push_str("\" height=\"");
    output.push_str(&canvas_height.to_string());
    output.push_str("\" xmlns=\"http://www.w3.org/2000/svg\">\n");
    output.push_str(
        "<defs><marker id=\"page-graph-arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"6\" markerHeight=\"6\" orient=\"auto-start-reverse\"><path d=\"M 0 0 L 10 5 L 0 10 z\" fill=\"currentColor\"/></marker></defs>\n",
    );

    output.push_str("<g class=\"page-graph-edges\">\n");
    for edge in &graph.edges {
        let (Some(&(from_x, from_y)), Some(&(to_x, to_y))) = (
            positions.get(&edge.from_page_id),
            positions.get(&edge.to_page_id),
        ) else {
            continue;
        };
        let x1 = from_x + NODE_WIDTH / 2;
        let y1 = from_y + NODE_HEIGHT;
        let x2 = to_x + NODE_WIDTH / 2;
        let y2 = to_y;
        output.push_str("<line class=\"page-graph-edge\" data-from=\"");
        output.push_str(&edge.from_page_id.to_string());
        output.push_str("\" data-to=\"");
        output.push_str(&edge.to_page_id.to_string());
        output.push_str("\" x1=\"");
        output.push_str(&x1.to_string());
        output.push_str("\" y1=\"");
        output.push_str(&y1.to_string());
        output.push_str("\" x2=\"");
        output.push_str(&x2.to_string());
        output.push_str("\" y2=\"");
        output.push_str(&y2.to_string());
        output.push_str("\" stroke=\"currentColor\" stroke-width=\"1.5\" marker-end=\"url(#page-graph-arrow)\"/>\n");
    }
    output.push_str("</g>\n<g class=\"page-graph-nodes\">\n");

    for node in &graph.nodes {
        let Some(&(x, y)) = positions.get(&node.page_id) else {
            continue;
        };
        let is_root = node.page_id == graph.root_page_id;
        let node_class = if is_root {
            "page-graph-node page-graph-node-root"
        } else {
            "page-graph-node"
        };
        let escaped_slug = escape_list_pages_html_attr(&node.slug);
        let escaped_full_title = escape_list_pages_html_text(&node.title);
        let escaped_short_title =
            escape_list_pages_html_text(&truncate_label(&node.title));
        let text_x = x + NODE_WIDTH / 2;
        let text_y = y + NODE_HEIGHT / 2 + 4;

        output.push_str("<a href=\"/");
        output.push_str(&escaped_slug);
        output.push_str("\" class=\"");
        output.push_str(node_class);
        output.push_str("\" data-page-id=\"");
        output.push_str(&node.page_id.to_string());
        output.push_str("\"><title>");
        output.push_str(&escaped_full_title);
        output.push_str("</title><rect x=\"");
        output.push_str(&x.to_string());
        output.push_str("\" y=\"");
        output.push_str(&y.to_string());
        output.push_str("\" width=\"");
        output.push_str(&NODE_WIDTH.to_string());
        output.push_str("\" height=\"");
        output.push_str(&NODE_HEIGHT.to_string());
        output.push_str("\" rx=\"6\" ry=\"6\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"/><text x=\"");
        output.push_str(&text_x.to_string());
        output.push_str("\" y=\"");
        output.push_str(&text_y.to_string());
        output.push_str(
            "\" text-anchor=\"middle\" font-size=\"12\" fill=\"currentColor\">",
        );
        output.push_str(&escaped_short_title);
        output.push_str("</text></a>\n");
    }

    output.push_str("</g>\n</svg>\n</div>");
    output
}

fn remove_page_graph_module_invocations(wikitext: String) -> String {
    let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(&wikitext);
    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0;
    for captures in PAGE_GRAPH_MODULE_REGEX.captures_iter(&wikitext) {
        let matched = captures
            .get(0)
            .expect("a PageGraph capture always has a complete match");
        if literal_regions.contains(matched.start()) {
            continue;
        }
        output.push_str(&wikitext[cursor..matched.start()]);
        cursor = matched.end();
    }
    if cursor == 0 {
        return wikitext;
    }
    output.push_str(&wikitext[cursor..]);
    output
}

impl RenderService {
    pub(super) async fn expand_page_graph_modules(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        settings: &WikitextSettings,
        current_site_id: Option<i64>,
        current_page_id: Option<i64>,
        page_preview: bool,
        compat_html: &mut CompatHtmlFragments,
    ) -> Result<String> {
        if !settings.enable_page_syntax || !PAGE_GRAPH_MODULE_REGEX.is_match(&wikitext) {
            return Ok(wikitext);
        }

        let Some(site_id) = current_site_id else {
            if page_preview && current_page_id.is_none() {
                return Ok(remove_page_graph_module_invocations(wikitext));
            }
            return Ok(wikitext);
        };

        let literal_regions =
            LiteralRegionIndex::new_wikidot_module_recognition(&wikitext);
        let mut invocations = Vec::new();
        for captures in PAGE_GRAPH_MODULE_REGEX.captures_iter(&wikitext) {
            let matched = captures
                .get(0)
                .expect("a PageGraph capture always has a complete match");
            if literal_regions.contains(matched.start()) {
                continue;
            }
            let head = captures.name("head").map_or("", |value| value.as_str());
            let Some(arguments) = parse_page_graph_arguments(head) else {
                continue;
            };
            if !root_is_supported(arguments.root) {
                continue;
            }
            invocations.push((matched.start(), matched.end(), arguments));
        }
        if invocations.is_empty() {
            return Ok(wikitext);
        }

        let make_error =
            || Error::new("failed to render PageGraph module", ErrorType::Render);

        let mut output = String::with_capacity(wikitext.len());
        let mut cursor = 0;
        for (start, end, arguments) in invocations {
            let root_page_id = match arguments.root {
                Some(raw_root) => {
                    let mut slug = raw_root.trim().to_owned();
                    normalize(&mut slug);
                    if slug.is_empty() {
                        current_page_id
                    } else {
                        PageService::get_optional(
                            ctx,
                            site_id,
                            Reference::from(slug.as_str()),
                        )
                        .await
                        .or_raise(make_error)?
                        .map(|page| page.page_id)
                    }
                }
                None => current_page_id,
            };

            let Some(root_page_id) = root_page_id else {
                continue;
            };

            let graph = ParentService::get_graph(
                ctx,
                site_id,
                root_page_id,
                arguments.direction,
                arguments.depth,
                DEFAULT_PAGE_GRAPH_MAX_NODES,
            )
            .await
            .or_raise(make_error)?;

            let html = render_page_graph_svg(&graph);
            output.push_str(&wikitext[cursor..start]);
            output.push_str(&compat_html.push_block_html(html));
            cursor = end;
        }

        if cursor == 0 {
            return Ok(wikitext);
        }
        output.push_str(&wikitext[cursor..]);
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::parent::{PageGraphEdge, PageGraphNode};

    #[test]
    fn parses_page_graph_arguments_and_regex() {
        assert!(PAGE_GRAPH_MODULE_REGEX.is_match("[[module PageGraph]]"));
        assert!(PAGE_GRAPH_MODULE_REGEX.is_match(
            "[[module PageGraph root=\"hub\" depth=\"3\" direction=\"both\"]]"
        ));
        assert!(!PAGE_GRAPH_MODULE_REGEX.is_match("inline [[module PageGraph]]"));

        assert_eq!(
            parse_page_graph_arguments(" root=\"hub\" depth=\"2\" direction=\"up\""),
            Some(PageGraphArguments {
                root: Some("hub"),
                depth: NonZeroU32::new(2),
                direction: PageGraphDirection::Up,
            })
        );
        assert_eq!(
            parse_page_graph_arguments(""),
            Some(PageGraphArguments {
                root: None,
                depth: None,
                direction: PageGraphDirection::Down,
            })
        );
        assert_eq!(parse_page_graph_arguments(" direction=\"sideways\""), None);
    }

    #[test]
    fn renders_directed_svg_with_escaped_titles_and_edges() {
        let graph = PageGraphData {
            root_page_id: 1,
            direction: PageGraphDirection::Down,
            nodes: vec![
                PageGraphNode {
                    page_id: 1,
                    slug: "hub".to_owned(),
                    title: "Main <Hub>".to_owned(),
                    depth: 0,
                },
                PageGraphNode {
                    page_id: 2,
                    slug: "child-page".to_owned(),
                    title: "Child & Page".to_owned(),
                    depth: 1,
                },
            ],
            edges: vec![PageGraphEdge {
                from_page_id: 1,
                to_page_id: 2,
            }],
            truncated: false,
        };

        let svg = render_page_graph_svg(&graph);
        assert!(svg.contains("class=\"page-graph-module\""));
        assert!(svg.contains("data-node-count=\"2\""));
        assert!(svg.contains("data-edge-count=\"1\""));
        assert!(svg.contains("marker-end=\"url(#page-graph-arrow)\""));
        assert!(svg.contains("href=\"/hub\""));
        assert!(svg.contains("href=\"/child-page\""));
        assert!(svg.contains("Main &lt;Hub&gt;"));
        assert!(svg.contains("Child &amp; Page"));
        assert!(svg.contains("page-graph-node-root"));
    }
}
