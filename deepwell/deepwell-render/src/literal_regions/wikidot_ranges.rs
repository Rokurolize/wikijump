/*
 * services/render/literal_regions/wikidot_ranges.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use std::ops::Range;

pub(super) fn collect_wikidot_tag_ranges(source: &str, ranges: &mut Vec<Range<usize>>) {
    let mut cursor = 0;
    let bytes = source.as_bytes();
    for (start, _) in source.match_indices("[[") {
        if start < cursor {
            continue;
        }
        cursor = start + 2;
        let mut quote = None;
        while cursor < bytes.len() && bytes[cursor] != b'\n' {
            match (quote, bytes[cursor]) {
                (Some(expected), actual) if expected == actual => quote = None,
                (None, b'\'' | b'"') => quote = Some(bytes[cursor]),
                (None, b']') if bytes.get(cursor + 1) == Some(&b']') => {
                    cursor += 2;
                    break;
                }
                _ => {}
            }
            cursor += 1;
        }
        if bytes.get(cursor) == Some(&b'\n') || cursor + 1 == bytes.len() {
            cursor += 1;
        }
        ranges.push(start..cursor);
    }
}

#[derive(Clone, Copy)]
struct WikidotLiteralBlock {
    close: &'static str,
    quote_depth: usize,
    start: usize,
}

pub(super) fn collect_wikidot_block_ranges(source: &str, ranges: &mut Vec<Range<usize>>) {
    let mut offset = 0usize;
    let mut active: Option<WikidotLiteralBlock> = None;

    for line in source.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        let (quote_depth, logical) = quote_depth_and_body(body);
        let logical_start = offset + body.len() - logical.len();
        if active.is_none() && !logical.starts_with("[[") {
            offset += line.len();
            continue;
        }

        if let Some(block) = active {
            if block.quote_depth > 0 && quote_depth < block.quote_depth {
                ranges.push(block.start..offset);
                active = None;
            } else {
                let close_depth_matches =
                    block.quote_depth == 0 || quote_depth == block.quote_depth;
                if close_depth_matches
                    && let Some(close_start) = find_close(logical, block.close)
                {
                    ranges.push(
                        block.start..logical_start + close_start + block.close.len(),
                    );
                    active = None;
                }
                offset += line.len();
                continue;
            }
        }

        if let Some((close, opener_end)) = wikidot_literal_block(logical) {
            let block = WikidotLiteralBlock {
                close,
                quote_depth,
                start: logical_start,
            };
            if let Some(relative_close) = find_close(&logical[opener_end..], close) {
                ranges.push(
                    logical_start
                        ..logical_start + opener_end + relative_close + close.len(),
                );
            } else {
                active = Some(block);
            }
        }
        offset += line.len();
    }

    if let Some(block) = active {
        ranges.push(block.start..source.len());
    }
}

fn quote_depth_and_body(mut body: &str) -> (usize, &str) {
    let mut quote_depth = 0;
    body = body.trim_start_matches([' ', '\t']);
    while let Some(rest) = body.strip_prefix('>') {
        quote_depth += 1;
        body = rest.trim_start_matches([' ', '\t']);
    }
    (quote_depth, body)
}

fn find_close(source: &str, close: &str) -> Option<usize> {
    source
        .match_indices("[[/")
        .map(|(start, _)| start)
        .find(|&start| {
            source.as_bytes()[start..]
                .get(..close.len())
                .is_some_and(|candidate| candidate.eq_ignore_ascii_case(close.as_bytes()))
        })
}

fn wikidot_literal_block(source: &str) -> Option<(&'static str, usize)> {
    let marker = source.strip_prefix("[[")?.trim_start();
    let (head, tail) = marker.split_once("]]")?;
    let opener_end = source.len() - tail.len();
    let name = head.trim_end().split_ascii_whitespace().next()?;
    let close = if name.eq_ignore_ascii_case("code") {
        "[[/code]]"
    } else if name.eq_ignore_ascii_case("html") {
        "[[/html]]"
    } else if name.eq_ignore_ascii_case("raw") {
        "[[/raw]]"
    } else {
        return None;
    };
    Some((close, opener_end))
}
