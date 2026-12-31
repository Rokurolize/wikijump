/*
 * services/render/literal_regions/wikidot.rs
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

use super::token_boundaries::{
    TextTokenCursor, WikidotTagScan, find_block_close, find_token_unowned_delimiter,
    right_bracket_token, scan_wikidot_tag, wikidot_trimmed_name,
};
pub use super::token_boundaries::{double_quote_ends_wikidot_argument, quote_is_escaped};
use super::wikidot_ranges::collect_wikidot_block_ranges;
use super::{collect_comment_ranges, collect_raw_span_ranges};

pub(super) struct PhysicalLines<'a> {
    source: &'a str,
    cursor: usize,
}

impl<'a> PhysicalLines<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        Self { source, cursor: 0 }
    }
}

impl<'a> Iterator for PhysicalLines<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        if self.cursor >= self.source.len() {
            return None;
        }
        let bytes = self.source.as_bytes();
        let start = self.cursor;
        while self.cursor < bytes.len() {
            match bytes[self.cursor] {
                b'\n' => {
                    self.cursor += 1;
                    return Some(&self.source[start..self.cursor]);
                }
                b'\r' => {
                    self.cursor += 1;
                    if bytes.get(self.cursor) == Some(&b'\n') {
                        self.cursor += 1;
                    }
                    return Some(&self.source[start..self.cursor]);
                }
                _ => self.cursor += 1,
            }
        }
        Some(&self.source[start..self.cursor])
    }
}

pub(super) fn physical_line_body(line: &str) -> &str {
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .or_else(|| line.strip_suffix('\r'))
        .unwrap_or(line)
}

pub(super) fn wikidot_multiline_tag_end(
    bytes: &[u8],
    start: usize,
    text_tokens: &mut TextTokenCursor,
) -> Option<usize> {
    let mut lookahead_tokens = text_tokens.clone();
    let scan = scan_wikidot_tag(
        bytes,
        start,
        bytes.len(),
        true,
        false,
        &mut lookahead_tokens,
    );
    match scan {
        WikidotTagScan::Complete(end) => {
            *text_tokens = lookahead_tokens;
            Some(end)
        }
        WikidotTagScan::Malformed { .. } | WikidotTagScan::Unclosed => None,
    }
}

#[derive(Clone, Copy)]
struct WikidotLiteralBlock {
    close: &'static str,
    quote_depth: usize,
    start: usize,
    content_start: usize,
}

#[derive(Clone, Copy)]
enum WikidotLiteralState {
    Normal,
    Comment { start: usize },
    Block(WikidotLiteralBlock),
}

#[derive(Clone, Copy)]
struct WikidotLiteralPolicy {
    runtime_extended: bool,
    own_module_bodies: bool,
    block_tags_at_line_start: bool,
}

#[cfg(test)]
const LIST_PAGES_LITERAL_POLICY: WikidotLiteralPolicy = WikidotLiteralPolicy {
    runtime_extended: true,
    own_module_bodies: false,
    block_tags_at_line_start: false,
};

const CONDITIONAL_LITERAL_POLICY: WikidotLiteralPolicy = WikidotLiteralPolicy {
    runtime_extended: false,
    own_module_bodies: true,
    block_tags_at_line_start: false,
};

const IFTAGS_LITERAL_POLICY: WikidotLiteralPolicy = WikidotLiteralPolicy {
    runtime_extended: false,
    own_module_bodies: true,
    block_tags_at_line_start: true,
};

pub(super) fn collect_wikidot_conditional_literal_ranges(
    source: &str,
    ranges: &mut Vec<Range<usize>>,
) {
    collect_wikidot_literal_ranges(source, ranges, CONDITIONAL_LITERAL_POLICY);
}

pub(super) fn collect_wikidot_iftags_literal_ranges(
    source: &str,
    ranges: &mut Vec<Range<usize>>,
) {
    collect_wikidot_literal_ranges(source, ranges, IFTAGS_LITERAL_POLICY);
}

fn collect_wikidot_literal_ranges(
    source: &str,
    ranges: &mut Vec<Range<usize>>,
    policy: WikidotLiteralPolicy,
) {
    let bytes = source.as_bytes();
    let mut offset = 0usize;
    let mut state = WikidotLiteralState::Normal;
    let mut skip_until = 0usize;
    let mut text_tokens = TextTokenCursor::new(source);
    let mut block_ranges = Vec::new();
    collect_wikidot_block_ranges(source, &mut block_ranges);
    let comment_ranges = collect_comment_ranges(source, &block_ranges);
    let mut raw_ranges = collect_raw_span_ranges(source, &block_ranges, &comment_ranges)
        .into_iter()
        .peekable();

    for line in PhysicalLines::new(source) {
        let line_end = offset + line.len();
        let body = physical_line_body(line);
        let body_end = offset + body.len();
        let (quote_depth, logical) = quote_depth_and_body(body);
        let logical_start = offset + body.len() - logical.len();
        let mut cursor = offset.max(skip_until);

        if let WikidotLiteralState::Block(block) = state {
            if block.quote_depth > 0 && quote_depth < block.quote_depth {
                ranges.push(block.start..offset);
                state = WikidotLiteralState::Normal;
            } else {
                let close_depth_matches =
                    block.quote_depth == 0 || quote_depth == block.quote_depth;
                let close_search_start = logical_start.max(block.content_start);
                let close_start =
                    find_block_close(source, close_search_start, body_end, block.close);
                if close_depth_matches && let Some(close_start) = close_start {
                    let end = close_start + block.close.len();
                    ranges.push(block.start..end);
                    state = WikidotLiteralState::Normal;
                    cursor = end;
                } else {
                    offset = line_end;
                    continue;
                }
            }
        }

        while cursor < line_end {
            let remaining = &bytes[cursor..line_end];
            match state {
                WikidotLiteralState::Normal
                    if policy.runtime_extended && remaining.starts_with(b"[[$") =>
                {
                    if let Some(close) = find_token_unowned_delimiter(
                        source,
                        cursor + 3,
                        body_end,
                        "$]]",
                        &mut text_tokens,
                    ) {
                        let end = close + 3;
                        ranges.push(cursor..end);
                        cursor = end;
                    } else {
                        ranges.push(cursor..body_end);
                        cursor = body_end;
                    }
                }
                WikidotLiteralState::Normal if remaining.starts_with(b"[[") => {
                    if let Some((close, opener_end)) = wikidot_literal_block(
                        source,
                        cursor,
                        body_end,
                        policy,
                        cursor == offset,
                        &mut text_tokens,
                    ) {
                        if let Some(close_start) =
                            find_block_close(source, opener_end, body_end, close)
                        {
                            let end = close_start + close.len();
                            ranges.push(cursor..end);
                            cursor = end;
                        } else {
                            state = WikidotLiteralState::Block(WikidotLiteralBlock {
                                close,
                                quote_depth,
                                start: cursor,
                                content_start: opener_end,
                            });
                            cursor = line_end;
                        }
                    } else if wikidot_multiline_map_head(source, cursor)
                        && let Some(end) =
                            wikidot_multiline_tag_end(bytes, cursor, &mut text_tokens)
                    {
                        skip_until = end;
                        cursor = end;
                    } else {
                        match scan_wikidot_tag(
                            bytes,
                            cursor,
                            bytes.len(),
                            true,
                            true,
                            &mut text_tokens,
                        ) {
                            WikidotTagScan::Complete(end) => {
                                if end > body_end {
                                    skip_until = end;
                                }
                                cursor = end;
                            }
                            WikidotTagScan::Malformed { resume } => {
                                skip_until = skip_until.max(resume);
                                cursor = resume;
                            }
                            WikidotTagScan::Unclosed => {
                                skip_until = source.len();
                                cursor = source.len();
                            }
                        }
                    }
                }
                WikidotLiteralState::Normal
                    if (remaining.starts_with(b"@@") || remaining.starts_with(b"@<"))
                        && !text_tokens.advance_and_contains(cursor) =>
                {
                    while raw_ranges.next_if(|range| range.start < cursor).is_some() {}
                    if let Some(range) = raw_ranges.next_if(|range| range.start == cursor)
                    {
                        cursor = range.end;
                        skip_until = skip_until.max(range.end);
                        ranges.push(range);
                    } else if policy.runtime_extended {
                        ranges.push(cursor..body_end);
                        cursor = body_end;
                    } else {
                        cursor += 1;
                    }
                }
                WikidotLiteralState::Normal if remaining.starts_with(b"[!--") => {
                    state = WikidotLiteralState::Comment { start: cursor };
                    cursor += 4;
                }
                WikidotLiteralState::Comment { start }
                    if remaining.starts_with(b"--]")
                        && !text_tokens.advance_and_contains(cursor) =>
                {
                    cursor += 3;
                    ranges.push(start..cursor);
                    state = WikidotLiteralState::Normal;
                }
                _ => cursor += 1,
            }
        }
        offset = line_end;
    }

    match state {
        WikidotLiteralState::Comment { start } => {
            ranges.push(start..source.len());
        }
        WikidotLiteralState::Block(block) => ranges.push(block.start..source.len()),
        WikidotLiteralState::Normal => {}
    }
}

pub(super) fn quote_depth_and_body(mut body: &str) -> (usize, &str) {
    let mut quote_depth = 0;
    body = body.trim_start_matches([' ', '\t']);
    while let Some(rest) = body.strip_prefix('>') {
        quote_depth += 1;
        body = rest.trim_start_matches([' ', '\t']);
    }
    (quote_depth, body)
}

fn wikidot_literal_block(
    source: &str,
    start: usize,
    line_end: usize,
    policy: WikidotLiteralPolicy,
    at_line_start: bool,
    text_tokens: &mut TextTokenCursor,
) -> Option<(&'static str, usize)> {
    let mut lookahead_tokens = text_tokens.clone();
    let (name, name_end) = wikidot_tag_name(source, start)?;
    if name.eq_ignore_ascii_case("raw") {
        let content_start = match source.as_bytes().get(name_end) {
            Some(b' ' | b'\t' | b'\n' | b'\r') => name_end,
            Some(b']')
                if right_bracket_token(source.as_bytes(), name_end, source.len()).0 =>
            {
                name_end + 2
            }
            _ => return None,
        };
        *text_tokens = lookahead_tokens;
        return Some(("[[/raw]]", content_start));
    }
    let module_candidate =
        policy.own_module_bodies && name.eq_ignore_ascii_case("module");
    let line_start_gated = name.eq_ignore_ascii_case("code")
        || name.eq_ignore_ascii_case("html")
        || module_candidate
        || (policy.runtime_extended && name.eq_ignore_ascii_case("math"));
    if policy.block_tags_at_line_start && !at_line_start && line_start_gated {
        return None;
    }
    let (opener_end, head_end) = if line_start_gated {
        let end =
            wikidot_multiline_tag_end(source.as_bytes(), start, &mut lookahead_tokens)?;
        (end, end - 2)
    } else {
        let end = first_wikidot_tag_end(source.as_bytes(), start, line_end)?;
        (end, end - 2)
    };
    let is_module =
        module_candidate && module_body(source, opener_end) == ModuleBody::Paired;
    let close = if name.eq_ignore_ascii_case("code") {
        "[[/code]]"
    } else if name.eq_ignore_ascii_case("html") {
        "[[/html]]"
    } else if is_module {
        "[[/module]]"
    } else if policy.runtime_extended && name.eq_ignore_ascii_case("math") {
        "[[/math]]"
    } else if policy.runtime_extended
        && name.eq_ignore_ascii_case("embed")
        && source[name_end..head_end].trim().is_empty()
    {
        "[[/embed]]"
    } else {
        return None;
    };
    *text_tokens = lookahead_tokens;
    Some((close, opener_end))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModuleBody {
    Paired,
    Claimed,
    Unclosed,
}

fn module_body(source: &str, opener_end: usize) -> ModuleBody {
    let Some(close) = find_block_close(source, opener_end, source.len(), "[[/module]]")
    else {
        return ModuleBody::Unclosed;
    };
    let claimed = source[opener_end..close]
        .match_indices('\n')
        .map(|(offset, _)| opener_end + offset + 1)
        .any(|line_start| {
            source[line_start..].starts_with("[[")
                && wikidot_multiline_map_head(source, line_start)
        });
    if claimed {
        ModuleBody::Claimed
    } else {
        ModuleBody::Paired
    }
}

fn wikidot_multiline_map_head(source: &str, start: usize) -> bool {
    wikidot_tag_name(source, start).is_some_and(|(name, _)| {
        name.eq_ignore_ascii_case("module") || name.eq_ignore_ascii_case("module654")
    })
}

fn wikidot_tag_name(source: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = source.as_bytes();
    let mut cursor = start + 2;
    while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        cursor += 1;
    }
    let (name, name_end) = wikidot_trimmed_name(bytes, cursor);
    let name = std::str::from_utf8(name?).ok()?;
    Some((name, name_end))
}

fn first_wikidot_tag_end(bytes: &[u8], start: usize, end: usize) -> Option<usize> {
    let mut cursor = start + 2;
    while cursor < end {
        if bytes[cursor] == b']' {
            let (right_block, token_len) = right_bracket_token(bytes, cursor, end);
            if right_block {
                return Some(cursor + token_len);
            }
            if token_len == 3 {
                return None;
            }
            cursor += token_len;
        } else {
            cursor += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn literal_ranges(source: &str) -> Vec<Range<usize>> {
        let mut ranges = Vec::new();
        collect_wikidot_literal_ranges(source, &mut ranges, LIST_PAGES_LITERAL_POLICY);
        ranges
    }

    fn is_owned(ranges: &[Range<usize>], offset: usize) -> bool {
        ranges
            .iter()
            .any(|range| range.start <= offset && offset < range.end)
    }

    #[test]
    fn pinned_url_email_delimiters_follow_ftml_token_boundaries() {
        for (source, opener, opener_owned, lp_owned) in [
            (
                "foo@bar.example@@x [[code]] @@ LP [[/code]]",
                "@@",
                true,
                false,
            ),
            (
                "https://e.test/a@@b [[code]] @@ LP [[/code]]",
                "@@",
                true,
                false,
            ),
            (
                "foo@bar.example@<x [[code]] >@ LP [[/code]]",
                "@<",
                true,
                false,
            ),
            (
                "https://e.test/a@<b [[code]] >@ LP [[/code]]",
                "@<",
                false,
                true,
            ),
        ] {
            let ranges = literal_ranges(source);

            assert_eq!(
                is_owned(&ranges, source.find(opener).unwrap()),
                opener_owned,
                "{source:?}",
            );
            assert_eq!(
                is_owned(&ranges, source.find("LP").unwrap()),
                lp_owned,
                "{source:?}"
            );
        }
    }

    #[test]
    fn pinned_url_email_delimiters_preserve_inline_literal_boundaries() {
        for (owner, dollar_owned) in
            [("foo@bar.example", false), ("https://e.test/a", true)]
        {
            for (source, hidden, live) in [
                (format!("@@{owner}@@x hidden @@ live"), false, true),
                (
                    format!("[[$ {owner}$]]x hidden $]] live"),
                    dollar_owned,
                    false,
                ),
                (format!("[!--{owner}--]x hidden --] live"), true, false),
            ] {
                let ranges = literal_ranges(&source);

                assert_eq!(
                    is_owned(&ranges, source.find("hidden").unwrap()),
                    hidden,
                    "{source:?}"
                );
                assert_eq!(
                    is_owned(&ranges, source.find("live").unwrap()),
                    live,
                    "{source:?}"
                );
            }
        }
    }

    #[test]
    fn list_pages_scanner_policy_does_not_premask_generic_tag_heads() {
        for line_end in ["\n", "\r\n", "\r"] {
            let source = format!(
                "[[div{line_end}class=\"[[module ListPages name='fake']]X[[/module]]\"{line_end}data-kind=\"compatibility\"]]{line_end}[[module ListPages name=\"live\"]]Y[[/module]]",
            );
            let ranges = literal_ranges(&source);

            assert!(
                !is_owned(&ranges, source.find("fake").unwrap()),
                "{line_end:?}"
            );
            assert!(
                !is_owned(&ranges, source.find("name=\"live\"").unwrap()),
                "{line_end:?}",
            );
        }
    }

    #[test]
    fn malformed_generic_heads_recover_at_pinned_boundaries() {
        for source in [
            "[[span title='unterminated\n[[module ListPages name=\"live\"]]Y[[/module]]",
            "[[span class=unterminated\r\n[[module ListPages name=\"live\"]]Y[[/module]]",
            "[[span title=\"malformed\"]]][[module ListPages name=\"live\"]]Y[[/module]]",
            "[[span [[module ListPages name=\"live\"]]Y[[/module]]",
        ] {
            let ranges = literal_ranges(source);

            assert!(
                !is_owned(&ranges, source.find("name=\"live\"").unwrap()),
                "{source:?}",
            );
        }
    }

    #[test]
    fn raw_close_after_the_name_terminator_does_not_own_the_suffix() {
        for source in [
            "[[raw [[/raw]] [[module ListPages name='live']]X[[/module]]",
            "[[raw abc [[/raw]] [[module ListPages name='live']]X[[/module]]",
        ] {
            let ranges = literal_ranges(source);

            assert!(
                is_owned(&ranges, source.find("[[raw").unwrap()),
                "{source:?}"
            );
            assert!(
                !is_owned(&ranges, source.find("name='live'").unwrap()),
                "{source:?}",
            );
        }

        let source = concat!(
            "[[raw ]]] [[module ListPages name='hidden']]X[[/module]] [[/raw]] ",
            "[[module ListPages name='live']]Y[[/module]]",
        );
        let ranges = literal_ranges(source);
        assert!(is_owned(&ranges, source.find("name='hidden'").unwrap()));
        assert!(!is_owned(&ranges, source.find("name='live'").unwrap()));
    }

    #[test]
    fn unicode_trimmed_block_names_open_literal_regions() {
        let source = "[[code\u{a0} ]]hidden[[/code]] live";
        let ranges = literal_ranges(source);

        assert!(is_owned(&ranges, source.find("hidden").unwrap()));
        assert!(!is_owned(&ranges, source.find("live").unwrap()));

        for block in ["code", "html", "math", "raw"] {
            for leading in ['\u{000b}', '\u{000c}'] {
                let source = format!("[[{leading}{block} ]]hidden[[/{block}]] live",);
                let ranges = literal_ranges(&source);
                assert!(
                    is_owned(&ranges, source.find("hidden").unwrap()),
                    "{source:?}"
                );
                assert!(
                    !is_owned(&ranges, source.find("live").unwrap()),
                    "{source:?}"
                );
            }
        }

        let source = "[[raw\u{a0}\n]]\nhidden\n[[/raw]] live";
        let ranges = literal_ranges(source);

        assert!(is_owned(&ranges, source.find("hidden").unwrap()));
        assert!(!is_owned(&ranges, source.find("live").unwrap()));
    }

    #[test]
    fn repeated_right_link_brackets_do_not_end_literal_block_heads_or_tails() {
        for block in ["code", "html", "math", "raw", "embed"] {
            let malformed_open =
                format!("[[{block}]]][[module ListPages name=\"live\"]]Y[[/module]]",);
            let ranges = literal_ranges(&malformed_open);
            assert!(
                !is_owned(&ranges, malformed_open.find("name=\"live\"").unwrap()),
                "{block}",
            );
        }

        let source = concat!(
            "[[code]]hidden[[/code]]]still-hidden[[/CoDe]] ",
            "[[module ListPages name=\"live\"]]Y[[/module]]",
        );
        let ranges = literal_ranges(source);
        assert!(is_owned(&ranges, source.find("still-hidden").unwrap()));
        assert!(!is_owned(&ranges, source.find("name=\"live\"").unwrap()));
    }

    #[test]
    fn repeated_brackets_after_independent_inline_closers_remain_live() {
        for source in [
            "@@hidden@@]]] live",
            "[[$ hidden $]]] live",
            "[!--hidden--]]] live",
        ] {
            let ranges = literal_ranges(source);

            assert!(
                is_owned(&ranges, source.find("hidden").unwrap()),
                "{source:?}"
            );
            assert!(
                !is_owned(&ranges, source.find("live").unwrap()),
                "{source:?}"
            );
        }
    }

    #[test]
    fn dense_same_line_literal_blocks_have_local_close_searches() {
        const BLOCKS: usize = 10_000;
        let source = "[[code]]x[[/CoDe]]".repeat(BLOCKS);
        let ranges = literal_ranges(&source);

        assert_eq!(ranges.len(), BLOCKS);
        assert_eq!(ranges.first().unwrap().start, 0);
        assert_eq!(ranges.last().unwrap().end, source.len());
    }

    fn conditional_text(source: &str) -> Vec<&str> {
        let mut ranges = Vec::new();
        collect_wikidot_conditional_literal_ranges(source, &mut ranges);
        ranges.into_iter().map(|range| &source[range]).collect()
    }

    #[test]
    fn a_quoted_block_ends_with_its_quote() {
        assert_eq!(
            conditional_text("> [[code]]\n> hidden\nlive"),
            ["[[code]]\n> hidden\n"]
        );
        assert_eq!(
            conditional_text("> [[code]]\n>> [[/code]]\n> [[/code]] live"),
            ["[[code]]\n>> [[/code]]\n> [[/code]]"]
        );
    }

    #[test]
    fn unclosed_comments_and_blocks_own_the_rest() {
        for source in ["[!-- hidden", "[[code]]\nhidden\n", "[[html]]"] {
            assert_eq!(conditional_text(source), [source], "{source:?}");
        }
    }

    #[test]
    fn unfinished_tags_own_nothing() {
        for source in [
            "[[div class=\"a\"",
            "[[code type=\"a\"",
            "[[rawr",
            "[[raw",
            "[[ ]] @@",
            "[[embed]]a[[/embed]]",
        ] {
            assert!(conditional_text(source).is_empty(), "{source:?}");
        }
    }

    #[test]
    fn modules_with_a_nested_module_line_are_not_literal() {
        assert_eq!(
            conditional_text("[[module CSS]]a[[/module]] live"),
            ["[[module CSS]]a[[/module]]"]
        );
        assert_eq!(
            conditional_text("[[module ListPages]]\n[[module CSS]]\n[[/module]]"),
            ["[[module CSS]]\n[[/module]]"]
        );
        assert!(conditional_text("[[module ListPages]]\na").is_empty());
    }

    #[test]
    fn list_pages_embeds_need_an_empty_head() {
        let owned = |source: &str| {
            literal_ranges(source)
                .into_iter()
                .map(|range| source[range].to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(owned("[[embed ]]a[[/embed]] b"), ["[[embed ]]a[[/embed]]"]);
        assert!(owned("[[embed x]]a[[/embed]] b").is_empty());
        assert!(owned("[[embed]a]b").is_empty());
        assert_eq!(owned("[[embed]a]]b[[/embed]]"), Vec::<String>::new());
        assert_eq!(owned("[[$ a b\nc $]]"), ["[[$ a b"]);
        assert_eq!(owned("@@ a b\nc"), ["@@ a b"]);
    }
}
