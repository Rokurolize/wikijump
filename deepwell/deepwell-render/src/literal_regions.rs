/*
 * services/render/literal_regions.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

mod anchor_candidates;
mod base_candidates;
mod block_candidates;
mod count_pages;
mod downstream_protectors;
pub mod list_pages_protection;
mod parser_candidates;
mod text_owners;
mod token_boundaries;
mod wikidot;
mod wikidot_ranges;

use self::count_pages::collect_count_pages_literal_ranges;
pub use self::list_pages_protection::ListPagesSourceProjection;
pub use self::list_pages_protection::collect_list_pages_css_yield_openers;
#[cfg(test)]
use self::list_pages_protection::collect_list_pages_runtime_recovery_ranges;
pub use self::list_pages_protection::project_list_pages_typography_in_place;
use self::list_pages_protection::{
    collect_already_projected_list_pages_literal_ranges,
    collect_list_pages_downstream_css_ranges, collect_list_pages_literal_ranges,
};
use self::text_owners::collect_monospace_owner_ranges;
pub use self::token_boundaries::{
    TextTokenCursor, TextTokenIndex, WikidotArgumentValueKind, WikidotTagArgumentScan,
    WikidotTagScan, WikidotWholeHeadScan,
    classify_wikidot_right_bracket_and_advance_text_tokens, left_block_start_in_run,
    right_bracket_token, rollback_start_in_left_run, scan_wikidot_tag,
    scan_wikidot_whole_head_value, wikidot_trimmed_name,
};
use self::wikidot::{
    collect_wikidot_conditional_literal_ranges, collect_wikidot_iftags_literal_ranges,
};
pub use self::wikidot::{double_quote_ends_wikidot_argument, quote_is_escaped};
use self::wikidot_ranges::{collect_wikidot_block_ranges, collect_wikidot_tag_ranges};
use ftml::wikidot_raw_escape::raw_spans;
use regex::Regex;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::ops::Range;
use std::rc::Rc;
use std::sync::LazyLock;

static WIKIDOT_ANCHOR_MARKER_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[\[#\s+(?P<name>[^\]\n]+)\]\]")
        .expect("the Wikidot anchor marker regex is valid")
});

struct RecentScan<T> {
    source: String,
    result: T,
}

type ScanSlot<T> = RefCell<Option<RecentScan<T>>>;
type LocalScanSlot<T> = std::thread::LocalKey<ScanSlot<T>>;

const MAX_RETAINED_SOURCE_BYTES: usize = 96 * 1024;
const MAX_RETAINED_LIST_PAGES_SOURCE_BYTES: usize = 32 * 1024;

/// While one is alive, repeated scans of the same source on this thread are
/// reused even when the source is too large to retain. Dropping the outermost
/// scope releases those scans.
#[derive(Debug)]
pub struct LargeScanScope(PhantomData<*const ()>);

impl LargeScanScope {
    pub fn enter() -> Self {
        LARGE_SCAN_SCOPES.set(LARGE_SCAN_SCOPES.get() + 1);
        Self(PhantomData)
    }
}

impl Drop for LargeScanScope {
    fn drop(&mut self) {
        let outer = LARGE_SCAN_SCOPES.get() - 1;
        LARGE_SCAN_SCOPES.set(outer);
        if outer == 0 {
            release_large_scan(&LAST_SYNTAX, MAX_RETAINED_SOURCE_BYTES);
            release_large_scan(&LAST_CONDITIONAL, MAX_RETAINED_SOURCE_BYTES);
            release_large_scan(&LAST_IFTAGS, MAX_RETAINED_SOURCE_BYTES);
            release_large_scan(&LAST_MODULE, MAX_RETAINED_SOURCE_BYTES);
            release_large_scan(&LAST_LIST_PAGES, MAX_RETAINED_LIST_PAGES_SOURCE_BYTES);
        }
    }
}

fn release_large_scan<T>(slot: &'static LocalScanSlot<T>, max_source_bytes: usize) {
    slot.with_borrow_mut(|last| {
        last.take_if(|scan| scan.source.capacity() > max_source_bytes);
    });
}

fn reuse_scan_in_scope<T: Clone>(
    slot: &'static LocalScanSlot<T>,
    max_retained_source_bytes: usize,
    source: &str,
    compute: impl FnOnce() -> T,
    len: impl FnOnce(&T) -> usize,
) -> T {
    if source.len() <= max_retained_source_bytes {
        reuse_scan(slot, source, compute, len)
    } else if LARGE_SCAN_SCOPES.get() > 0 {
        reuse_last_scan(slot, source, compute, |_| 0)
    } else {
        compute()
    }
}

fn reuse_scan<T: Clone>(
    slot: &'static LocalScanSlot<T>,
    source: &str,
    compute: impl FnOnce() -> T,
    len: impl FnOnce(&T) -> usize,
) -> T {
    if !(256..=MAX_RETAINED_SOURCE_BYTES).contains(&source.len()) {
        return compute();
    }
    reuse_last_scan(slot, source, compute, len)
}

fn reuse_last_scan<T: Clone>(
    slot: &'static LocalScanSlot<T>,
    source: &str,
    compute: impl FnOnce() -> T,
    len: impl FnOnce(&T) -> usize,
) -> T {
    if let Some(result) = slot.with_borrow(|last| {
        last.as_ref()
            .filter(|scan| scan.source == source)
            .map(|scan| scan.result.clone())
    }) {
        return result;
    }
    let result = compute();
    if len(&result) <= 1024 {
        slot.with_borrow_mut(|last| {
            let mut storage = last.take().map(|scan| scan.source).unwrap_or_default();
            storage.clear();
            storage.push_str(source);
            *last = Some(RecentScan {
                source: storage,
                result: result.clone(),
            });
        });
    }
    result
}

thread_local! {
    static LAST_SYNTAX: ScanSlot<LiteralRegionIndex> = const { RefCell::new(None) };
    static LAST_CONDITIONAL: ScanSlot<LiteralRegionIndex> = const { RefCell::new(None) };
    static LAST_IFTAGS: ScanSlot<LiteralRegionIndex> = const { RefCell::new(None) };
    static LAST_MODULE: ScanSlot<LiteralRegionIndex> = const { RefCell::new(None) };
    static LAST_LIST_PAGES: ScanSlot<Result<Rc<ListPagesScan>, usize>> = const { RefCell::new(None) };
    static LARGE_SCAN_SCOPES: Cell<usize> = const { Cell::new(0) };
}

#[derive(Debug, Default, Clone)]
pub struct LiteralRegionIndex {
    ranges: Vec<Range<usize>>,
}

#[derive(Debug)]
pub struct ListPagesScannerLiteralIndexes {
    pub direct: LiteralRegionIndex,
    pub projected: Option<LiteralRegionIndex>,
    pub original_css: Option<LiteralRegionIndex>,
    pub original_anchors: Option<LiteralRegionIndex>,
}

pub(crate) struct ListPagesScan {
    pub projection: Option<ListPagesSourceProjection>,
    pub projected_lowercase: Option<String>,
    pub indexes: ListPagesScannerLiteralIndexes,
}

impl ListPagesScan {
    pub(crate) fn for_source(source: &str) -> Result<Rc<Self>, usize> {
        let scan = || {
            let projection = ListPagesSourceProjection::new(source);
            let indexes = LiteralRegionIndex::new_list_pages_scanner_indexes(
                source,
                projection.as_ref(),
            )?;
            let projected_lowercase = projection
                .as_ref()
                .map(|projection| projection.source().to_ascii_lowercase());
            Ok(Rc::new(Self {
                projection,
                projected_lowercase,
                indexes,
            }))
        };
        reuse_scan_in_scope(
            &LAST_LIST_PAGES,
            MAX_RETAINED_LIST_PAGES_SOURCE_BYTES,
            source,
            scan,
            |result| match result {
                Ok(scan) => {
                    let indexes = &scan.indexes;
                    [
                        Some(&indexes.direct),
                        indexes.projected.as_ref(),
                        indexes.original_css.as_ref(),
                        indexes.original_anchors.as_ref(),
                    ]
                    .into_iter()
                    .flatten()
                    .map(|index| index.ranges.len())
                    .sum()
                }
                Err(_) => usize::MAX,
            },
        )
    }
}

#[derive(Clone, Debug)]
pub struct LiteralRegionCursor<'a> {
    ranges: &'a [Range<usize>],
    index: usize,
    last_offset: Option<usize>,
    advances: usize,
}

impl LiteralRegionIndex {
    pub fn new(source: &str) -> Self {
        Self::build(source, true)
    }

    pub fn new_wikidot_syntax(source: &str) -> Self {
        reuse_scan_in_scope(
            &LAST_SYNTAX,
            MAX_RETAINED_SOURCE_BYTES,
            source,
            || Self::build(source, false),
            |index| index.ranges.len(),
        )
    }

    pub fn new_wikidot_syntax_without_comments(source: &str) -> Self {
        let index = Self::new_wikidot_syntax(source);
        Self {
            ranges: index
                .ranges
                .into_iter()
                .filter(|range| {
                    !source
                        .get(range.start..)
                        .is_some_and(|text| text.starts_with("[!--"))
                })
                .collect(),
        }
    }

    pub fn new_wikidot_block_syntax(source: &str) -> Self {
        let mut ranges = Vec::new();
        collect_wikidot_block_ranges(source, &mut ranges);
        Self {
            ranges: coalesce_sorted_ranges(ranges),
        }
    }

    pub fn new_wikidot_monospace_syntax(source: &str) -> Self {
        Self {
            ranges: collect_monospace_owner_ranges(source),
        }
    }

    pub fn new_wikidot_conditional_syntax(source: &str) -> Self {
        reuse_scan_in_scope(
            &LAST_CONDITIONAL,
            MAX_RETAINED_SOURCE_BYTES,
            source,
            || {
                let mut ranges = Vec::new();
                collect_wikidot_conditional_literal_ranges(source, &mut ranges);
                Self {
                    ranges: coalesce_sorted_ranges(ranges),
                }
            },
            |index| index.ranges.len(),
        )
    }

    pub fn new_wikidot_iftags_syntax(source: &str) -> Self {
        reuse_scan_in_scope(
            &LAST_IFTAGS,
            MAX_RETAINED_SOURCE_BYTES,
            source,
            || {
                let mut ranges = Vec::new();
                collect_wikidot_iftags_literal_ranges(source, &mut ranges);
                Self {
                    ranges: coalesce_sorted_ranges(ranges),
                }
            },
            |index| index.ranges.len(),
        )
    }

    pub fn containing_range(&self, offset: usize) -> Option<&Range<usize>> {
        let index = self.ranges.partition_point(|range| range.end <= offset);
        self.ranges.get(index).filter(|range| range.start <= offset)
    }

    pub fn new_count_pages_syntax(source: &str) -> Self {
        Self {
            ranges: collect_count_pages_literal_ranges(source),
        }
    }

    #[cfg(test)]
    pub fn new_list_pages_syntax(source: &str) -> Self {
        let mut index = Self {
            ranges: collect_list_pages_literal_ranges(source).unwrap_or_else(|_| {
                (!source.is_empty())
                    .then_some(0..source.len())
                    .into_iter()
                    .collect()
            }),
        };
        index.merge_sorted_ranges(collect_list_pages_runtime_recovery_ranges(source));
        index.merge_sorted_ranges(collect_wikidot_anchor_ranges(source));
        index
    }

    pub fn new_list_pages_scanner_syntax(source: &str) -> Result<Self, usize> {
        let mut index = Self {
            ranges: collect_list_pages_literal_ranges(source)?,
        };
        index.merge_sorted_ranges(collect_wikidot_anchor_ranges(source));
        Ok(index)
    }

    pub fn new_list_pages_scanner_indexes(
        source: &str,
        projection: Option<&ListPagesSourceProjection>,
    ) -> Result<ListPagesScannerLiteralIndexes, usize> {
        let Some(projection) = projection else {
            return Ok(ListPagesScannerLiteralIndexes {
                direct: Self::new_list_pages_scanner_syntax(source)?,
                projected: None,
                original_css: None,
                original_anchors: None,
            });
        };

        let projected_ranges =
            collect_already_projected_list_pages_literal_ranges(projection.source())?;
        let original_css_ranges = collect_list_pages_downstream_css_ranges(source);
        let original_anchor_ranges = collect_wikidot_anchor_ranges(source);
        let projected_anchor_ranges = collect_wikidot_anchor_ranges(projection.source());

        let mapped_ranges = projection.map_ranges(projected_ranges.clone(), source.len());
        let mut direct = Self {
            ranges: merge_sorted_ranges(original_css_ranges.clone(), mapped_ranges),
        };
        direct.merge_sorted_ranges(original_anchor_ranges.clone());

        let mut projected = Self {
            ranges: projected_ranges,
        };
        projected.merge_sorted_ranges(projected_anchor_ranges);

        Ok(ListPagesScannerLiteralIndexes {
            direct,
            projected: Some(projected),
            original_css: Some(Self {
                ranges: original_css_ranges,
            }),
            original_anchors: Some(Self {
                ranges: original_anchor_ranges,
            }),
        })
    }

    #[cfg(test)]
    pub fn new_already_projected_list_pages_syntax(source: &str) -> Self {
        let mut index = Self {
            ranges: collect_already_projected_list_pages_literal_ranges(source)
                .unwrap_or_else(|_| {
                    (!source.is_empty())
                        .then_some(0..source.len())
                        .into_iter()
                        .collect()
                }),
        };
        index.merge_sorted_ranges(collect_wikidot_anchor_ranges(source));
        index
    }

    #[cfg(test)]
    pub fn new_list_pages_anchor_syntax(source: &str) -> Self {
        Self {
            ranges: collect_wikidot_anchor_ranges(source),
        }
    }

    #[cfg(test)]
    pub fn new_list_pages_downstream_css_syntax(source: &str) -> Self {
        Self {
            ranges: collect_list_pages_downstream_css_ranges(source),
        }
    }

    pub fn new_wikidot_protection(source: &str) -> Self {
        let mut index = Self::new_wikidot_inline_protection(source);
        let mut ranges = Vec::new();
        collect_html_tag_ranges(source, &mut ranges);
        index.merge_sorted_ranges(ranges);
        index
    }

    pub fn new_wikidot_module_body(source: &str) -> Self {
        static MODULE_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?is)\[\[\s*(?P<close>/)?module\b[^\]]*\]\]")
                .expect("the Wikidot module tag regex is valid")
        });

        let literal_regions = Self::new_wikidot_syntax(source);
        let mut depth = 0usize;
        let mut module_start = 0usize;
        let mut ranges = Vec::new();
        for tag in MODULE_TAG_REGEX.find_iter(source) {
            if literal_regions.contains(tag.start()) {
                continue;
            }
            let is_close = source[tag.start()..tag.end()]
                .to_ascii_lowercase()
                .starts_with("[[/");
            if is_close {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        ranges.push(module_start..tag.end());
                    }
                }
            } else {
                if depth == 0 {
                    module_start = tag.start();
                }
                depth = depth.saturating_add(1);
            }
        }
        if depth > 0 {
            ranges.push(module_start..source.len());
        }
        Self {
            ranges: coalesce_sorted_ranges(ranges),
        }
    }

    pub fn new_wikidot_inline_protection(source: &str) -> Self {
        let mut index = Self::new_wikidot_conditional_syntax(source);
        let mut ranges = Vec::new();
        collect_wikidot_tag_ranges(source, &mut ranges);
        index.merge_sorted_ranges(ranges);
        index
    }

    pub fn new_wikidot_module_recognition(source: &str) -> Self {
        reuse_scan_in_scope(
            &LAST_MODULE,
            MAX_RETAINED_SOURCE_BYTES,
            source,
            || {
                let mut index = Self::build(source, true);
                let mut ranges = Vec::new();
                collect_paired_ranges(source, "<!--", "-->", &mut ranges);
                index.merge_sorted_ranges(ranges);
                let mut ranges = Vec::new();
                collect_wikidot_tag_ranges(source, &mut ranges);
                collect_html_tag_ranges(source, &mut ranges);
                ranges.sort_unstable_by_key(|range| (range.start, range.end));
                index.merge_sorted_ranges(
                    ranges
                        .into_iter()
                        .filter_map(|range| {
                            (range.start + 1 < range.end)
                                .then_some(range.start + 1..range.end)
                        })
                        .collect(),
                );
                index
            },
            |index| index.ranges.len(),
        )
    }

    #[cfg(test)]
    pub fn new_html_restoration(source: &str) -> Self {
        let mut index = Self::build(source, true);
        let mut ranges = Vec::new();
        collect_html_tag_ranges(source, &mut ranges);
        index.merge_sorted_ranges(ranges);
        let mut ranges = Vec::new();
        collect_paired_ranges(source, "<!--", "-->", &mut ranges);
        index.merge_sorted_ranges(ranges);
        index
    }

    pub fn new_html_color_restoration(source: &str) -> HtmlColorRestorationIndex {
        let mut index = Self { ranges: Vec::new() };
        let mut ranges = Vec::new();
        collect_html_literal_ranges(
            source,
            &mut ranges,
            HtmlLiteralContext::RenderedHtml,
        );
        index.merge_sorted_ranges(ranges);
        let mut ranges = Vec::new();
        collect_html_tag_ranges(source, &mut ranges);
        index.merge_sorted_ranges(ranges);
        let mut ranges = Vec::new();
        collect_paired_ranges(source, "<!--", "-->", &mut ranges);
        index.merge_sorted_ranges(ranges);
        HtmlColorRestorationIndex { index }
    }

    fn build(source: &str, include_rendered_html: bool) -> Self {
        let mut block_ranges = Vec::new();
        collect_wikidot_block_ranges(source, &mut block_ranges);
        let comment_ranges = collect_comment_ranges(source, &block_ranges);
        let raw_ranges = collect_raw_span_ranges(source, &block_ranges, &comment_ranges);
        let mut ranges =
            select_owned_ranges([&block_ranges, &raw_ranges, &comment_ranges]);
        if include_rendered_html {
            let mut html_ranges = Vec::new();
            collect_html_literal_ranges(
                source,
                &mut html_ranges,
                HtmlLiteralContext::WikitextSource,
            );
            ranges = merge_sorted_ranges(ranges, html_ranges);
        }

        Self {
            ranges: coalesce_sorted_ranges(ranges),
        }
    }

    fn merge_sorted_ranges(&mut self, ranges: Vec<Range<usize>>) {
        self.ranges = merge_sorted_ranges(std::mem::take(&mut self.ranges), ranges);
    }

    pub fn contains(&self, offset: usize) -> bool {
        let insertion = self.ranges.partition_point(|range| range.start <= offset);
        insertion > 0 && offset < self.ranges[insertion - 1].end
    }

    pub fn monotone_cursor(&self) -> LiteralRegionCursor<'_> {
        LiteralRegionCursor {
            ranges: &self.ranges,
            index: 0,
            last_offset: None,
            advances: 0,
        }
    }
}

fn collect_wikidot_anchor_ranges(source: &str) -> Vec<Range<usize>> {
    WIKIDOT_ANCHOR_MARKER_REGEX
        .find_iter(source)
        .map(|matched| matched.range())
        .collect()
}

fn select_owned_ranges<const N: usize>(
    streams: [&[Range<usize>]; N],
) -> Vec<Range<usize>> {
    let mut indices = [0usize; N];
    let capacity = streams.iter().map(|stream| stream.len()).sum();
    let mut selected = Vec::with_capacity(capacity);

    loop {
        let next = streams
            .iter()
            .enumerate()
            .filter_map(|(stream, ranges)| {
                ranges.get(indices[stream]).map(|range| (stream, range))
            })
            .min_by_key(|(stream, range)| (range.start, range.end, *stream));
        let Some((stream, range)) = next else {
            break;
        };
        indices[stream] += 1;

        if selected
            .last()
            .is_none_or(|previous: &Range<usize>| previous.end <= range.start)
        {
            selected.push(range.clone());
        }
    }

    selected
}

impl LiteralRegionCursor<'_> {
    pub fn contains(&mut self, offset: usize) -> bool {
        self.advance_to_containing_end(offset).is_some()
    }

    pub fn advance_to_containing_end(&mut self, offset: usize) -> Option<usize> {
        debug_assert!(
            self.last_offset.is_none_or(|previous| previous <= offset),
            "literal-region cursor offsets must be monotone",
        );
        self.last_offset = Some(offset);
        while self
            .ranges
            .get(self.index)
            .is_some_and(|range| range.end <= offset)
        {
            self.index += 1;
            self.advances += 1;
        }
        self.ranges
            .get(self.index)
            .filter(|range| range.start <= offset && offset < range.end)
            .map(|range| range.end)
    }

    pub fn advances(&self) -> usize {
        self.advances
    }
}

fn merge_sorted_ranges(
    left: Vec<Range<usize>>,
    right: Vec<Range<usize>>,
) -> Vec<Range<usize>> {
    let mut left = left.into_iter().peekable();
    let mut right = right.into_iter().peekable();
    let mut merged = Vec::with_capacity(left.len() + right.len());

    loop {
        let take_left = match (left.peek(), right.peek()) {
            (Some(left), Some(right)) => {
                (left.start, left.end) <= (right.start, right.end)
            }
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => return merged,
        };
        let range = if take_left {
            left.next().expect("left range exists")
        } else {
            right.next().expect("right range exists")
        };
        push_coalesced_range(&mut merged, range);
    }
}

fn coalesce_sorted_ranges(ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut merged = Vec::with_capacity(ranges.len());
    for range in ranges {
        push_coalesced_range(&mut merged, range);
    }
    merged
}

fn push_coalesced_range(ranges: &mut Vec<Range<usize>>, range: Range<usize>) {
    if range.start >= range.end {
        return;
    }
    if let Some(previous) = ranges.last_mut()
        && range.start <= previous.end
    {
        previous.end = previous.end.max(range.end);
    } else {
        ranges.push(range);
    }
}

#[derive(Debug, Default)]
pub struct WikidotNativeQuoteIndex {
    ranges: Vec<Range<usize>>,
}

impl WikidotNativeQuoteIndex {
    pub fn new(source: &str) -> Self {
        let mut ranges = Vec::new();
        let mut line_start = 0;
        for line in source.split_inclusive('\n') {
            let bytes = line.as_bytes();
            let mut cursor = 0;
            while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
                cursor += 1;
            }
            let quote_start = cursor;
            while bytes.get(cursor) == Some(&b'>') {
                cursor += 1;
            }
            if cursor > quote_start && matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
                ranges.push(line_start + cursor + 1..line_start + line.len());
            }
            line_start += line.len();
        }
        Self { ranges }
    }

    pub fn contains(&self, offset: usize) -> bool {
        let insertion = self.ranges.partition_point(|range| range.start <= offset);
        insertion > 0 && offset < self.ranges[insertion - 1].end
    }
}

fn collect_html_tag_ranges(source: &str, ranges: &mut Vec<Range<usize>>) {
    let mut cursor = 0usize;
    while let Some(relative_start) = source[cursor..].find('<') {
        let start = cursor + relative_start;
        let Some(end) = html_tag_end(source, start) else {
            cursor = start + 1;
            continue;
        };
        ranges.push(start..end);
        cursor = end;
    }
}

/// The first round settles which blocks and closed comments start outside a raw
/// span; the second pairs raw delimiters around those owners.
fn collect_raw_span_ranges(
    source: &str,
    block_ranges: &[Range<usize>],
    comment_ranges: &[Range<usize>],
) -> Vec<Range<usize>> {
    let raw_span_ranges = |opaque: &[Range<usize>]| -> Vec<Range<usize>> {
        raw_spans(source, opaque)
            .into_iter()
            .map(|span| span.start..span.end)
            .collect()
    };
    let unguarded = raw_span_ranges(&[]);
    if unguarded.is_empty() {
        return unguarded;
    }
    let mut opaque = select_owned_ranges([block_ranges, &unguarded, comment_ranges]);
    opaque.retain(|range| {
        source.as_bytes()[range.start] == b'[' && range.end < source.len()
    });
    raw_span_ranges(&opaque)
}

fn collect_comment_ranges(
    source: &str,
    block_ranges: &[Range<usize>],
) -> Vec<Range<usize>> {
    let mut blocks = block_ranges.iter().peekable();
    let mut ranges = Vec::new();
    let mut cursor = 0;
    'comments: loop {
        let relative = source[cursor..].find("[!--");
        ftml::work::record_work(relative.map_or(source.len() - cursor, |pos| pos + 4));
        let Some(relative) = relative else { break };
        let start = cursor + relative;
        while let Some(block) = blocks.next_if(|block| block.start < start) {
            if block.start >= cursor && start < block.end {
                cursor = block.end;
                continue 'comments;
            }
        }
        let body = start + "[!--".len();
        cursor = source[body..]
            .find("--]")
            .map_or(source.len(), |close| body + close + "--]".len());
        ftml::work::record_work(cursor - body);
        ranges.push(start..cursor);
    }
    ranges
}

fn collect_paired_ranges(
    source: &str,
    opening: &str,
    closing: &str,
    ranges: &mut Vec<Range<usize>>,
) {
    let mut cursor = 0usize;
    while let Some(relative_start) = source[cursor..].find(opening) {
        let start = cursor + relative_start;
        let body_start = start + opening.len();
        let end = source[body_start..]
            .find(closing)
            .map_or(source.len(), |relative_end| {
                body_start + relative_end + closing.len()
            });
        ranges.push(start..end);
        cursor = end;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HtmlLiteralContext {
    WikitextSource,
    RenderedHtml,
}

#[derive(Debug, Default)]
pub struct HtmlColorRestorationIndex {
    index: LiteralRegionIndex,
}

impl HtmlColorRestorationIndex {
    pub fn contains(&self, offset: usize) -> bool {
        self.index.contains(offset)
    }
}

fn collect_html_literal_ranges(
    source: &str,
    ranges: &mut Vec<Range<usize>>,
    context: HtmlLiteralContext,
) {
    let mut cursor = 0usize;
    let mut active: Option<(String, usize, usize)> = None;

    while let Some(relative_start) = source[cursor..].find('<') {
        let tag_start = cursor + relative_start;
        let Some(tag_end) = html_tag_end(source, tag_start) else {
            cursor = tag_start + 1;
            continue;
        };
        let tag = &source[tag_start..tag_end];
        let Some((name, closing, self_closing)) = html_tag_name(tag) else {
            cursor = tag_end;
            continue;
        };

        if let Some((root_name, content_start, depth)) = active.as_mut() {
            if name == *root_name {
                if closing {
                    *depth = depth.saturating_sub(1);
                    if *depth == 0 {
                        ranges.push(*content_start..tag_start);
                        active = None;
                    }
                } else if !self_closing {
                    *depth += 1;
                }
            }
        } else if !closing
            && !self_closing
            && html_tag_starts_literal(&name, tag, context)
        {
            active = Some((name, tag_end, 1));
        }
        cursor = tag_end;
    }

    if let Some((_, content_start, _)) = active {
        ranges.push(content_start..source.len());
    }
}

fn html_tag_end(source: &str, start: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut cursor = start + 1;
    match bytes.get(cursor).copied()? {
        b'/' => {
            cursor += 1;
            if !bytes.get(cursor).is_some_and(u8::is_ascii_alphabetic) {
                return None;
            }
            while bytes.get(cursor).is_some_and(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b':' | b'_')
            }) {
                cursor += 1;
            }
            while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
                cursor += 1;
            }
            return (bytes.get(cursor) == Some(&b'>')).then_some(cursor + 1);
        }
        b'!' | b'?' => {
            cursor += 1;
            if !bytes.get(cursor).is_some_and(u8::is_ascii_alphabetic) {
                return None;
            }
            while let Some(byte) = bytes.get(cursor).copied() {
                match byte {
                    b'>' => return Some(cursor + 1),
                    b'\n' | b'\r' | b'<' => return None,
                    _ => cursor += 1,
                }
            }
            return None;
        }
        byte if byte.is_ascii_alphabetic() => {}
        _ => return None,
    }
    while bytes.get(cursor).is_some_and(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b':' | b'_')
    }) {
        cursor += 1;
    }
    loop {
        let ws_start = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        match bytes.get(cursor).copied() {
            Some(b'>') => return Some(cursor + 1),
            Some(b'/') => {
                return (bytes.get(cursor + 1) == Some(&b'>')).then_some(cursor + 2);
            }
            Some(byte)
                if cursor > ws_start
                    && (byte.is_ascii_alphabetic() || matches!(byte, b'_' | b':')) => {}
            _ => return None,
        }
        while bytes.get(cursor).is_some_and(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':' | b'-')
        }) {
            cursor += 1;
        }
        let after_name = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        if bytes.get(cursor) == Some(&b'=') {
            cursor += 1;
            while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
                cursor += 1;
            }
            match bytes.get(cursor).copied() {
                Some(quote @ (b'"' | b'\'')) => {
                    cursor += 1;
                    let rel = bytes[cursor..].iter().position(|&byte| byte == quote)?;
                    cursor += rel + 1;
                }
                _ => {
                    let val_start = cursor;
                    while bytes.get(cursor).is_some_and(|&byte| {
                        !byte.is_ascii_whitespace()
                            && !matches!(
                                byte,
                                b'"' | b'\'' | b'=' | b'<' | b'>' | b'`' | b'[' | b']'
                            )
                    }) {
                        cursor += 1;
                    }
                    if cursor == val_start {
                        return None;
                    }
                }
            }
        } else {
            cursor = after_name;
        }
    }
}

fn html_tag_name(tag: &str) -> Option<(String, bool, bool)> {
    let inner = tag.strip_prefix('<')?.strip_suffix('>')?.trim();
    if inner.is_empty() || inner.starts_with('!') || inner.starts_with('?') {
        return None;
    }
    let closing = inner.starts_with('/');
    let inner = if closing {
        inner[1..].trim_start()
    } else {
        inner
    };
    let name = inner
        .split(|character: char| {
            character.is_ascii_whitespace() || character == '/' || character == '>'
        })
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    (!name.is_empty()).then(|| (name, closing, inner.ends_with('/')))
}

fn html_tag_starts_literal(name: &str, tag: &str, context: HtmlLiteralContext) -> bool {
    if name == "code" {
        return context == HtmlLiteralContext::WikitextSource;
    }
    if matches!(name, "pre" | "script" | "style" | "textarea") {
        return true;
    }
    if name != "div" || context != HtmlLiteralContext::WikitextSource {
        return false;
    }
    let lower = tag.to_ascii_lowercase();
    lower.contains(r#"class="code""#) || lower.contains("class='code'")
}

#[cfg(test)]
mod tests;
