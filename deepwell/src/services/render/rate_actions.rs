/*
 * services/render/rate_actions.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::legacy_actions::LegacyActionDescriptor;
use super::literal_regions::{LiteralRegionCursor, LiteralRegionIndex, TextTokenCursor};
use super::native_list_context::{
    collect_unproven_scope_ranges_with_closure, matching_source_scope_close_with_cursors,
};
use super::service::RATE_MODULE_REGEX;
use crate::hash::k12_hash;
use crate::services::settings::PageRatingType;
use ftml::data::PageRef;
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

static MODULE_CLOSE_CANDIDATE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[[ \t]*/[ \t]*module(?:654)?_?[ \t]*\]\]").unwrap()
});

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case", tag = "type")]
pub enum RateBrowserAction {
    Rate {
        index: usize,
        fingerprint: String,
        value: i16,
    },
    RateCancel {
        index: usize,
        fingerprint: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RateBrowserActionRegistry {
    site_id: i64,
    page_id: i64,
    revision_id: i64,
    current_value: Option<i16>,
    actions: Vec<RateBrowserAction>,
}

impl RateBrowserActionRegistry {
    pub fn site_id(&self) -> i64 {
        self.site_id
    }

    pub fn page_id(&self) -> i64 {
        self.page_id
    }

    pub fn revision_id(&self) -> i64 {
        self.revision_id
    }

    pub fn current_value(&self) -> Option<i16> {
        self.current_value
    }

    pub fn actions(&self) -> &[RateBrowserAction] {
        &self.actions
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateActionPolicy {
    pub enabled: bool,
    pub rating_disabled: bool,
    pub locked: bool,
    pub rating_type: PageRatingType,
}

impl RateActionPolicy {
    pub fn authored_registry(self, source: &str) -> Option<RateActionRegistry> {
        if !self.enabled || self.rating_disabled || self.locked {
            return None;
        }
        let registry =
            RateActionRegistry::from_authored_wikidot_source(source, self.rating_type);
        (!registry.is_empty()).then_some(registry)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateActionRegistry {
    rating_type: PageRatingType,
    module_count: usize,
    actions: Vec<LegacyActionDescriptor>,
}

impl RateActionRegistry {
    pub(in crate::services::render) fn for_rendered_modules(
        module_count: usize,
        rating_type: PageRatingType,
    ) -> Self {
        let mut actions = Vec::with_capacity(
            module_count
                * match rating_type {
                    PageRatingType::Plus => 2,
                    PageRatingType::PlusMinus => 3,
                    PageRatingType::Stars => 5,
                },
        );
        for _ in 0..module_count {
            match rating_type {
                PageRatingType::Plus => {
                    actions.push(LegacyActionDescriptor::Rate(1));
                    actions.push(LegacyActionDescriptor::CancelRate);
                }
                PageRatingType::PlusMinus => {
                    actions.push(LegacyActionDescriptor::Rate(1));
                    actions.push(LegacyActionDescriptor::Rate(-1));
                    actions.push(LegacyActionDescriptor::CancelRate);
                }
                PageRatingType::Stars => {
                    actions.extend((1..=5).map(LegacyActionDescriptor::Rate));
                }
            }
        }
        Self {
            rating_type,
            module_count,
            actions,
        }
    }

    pub fn from_authored_wikidot_source(
        source: &str,
        rating_type: PageRatingType,
    ) -> Self {
        Self::from_authored_wikidot_source_with_scan_count(source, rating_type).0
    }

    fn from_authored_wikidot_source_with_scan_count(
        source: &str,
        rating_type: PageRatingType,
    ) -> (Self, usize) {
        if !RATE_MODULE_REGEX.is_match(source) {
            return (Self::for_rendered_modules(0, rating_type), 0);
        }

        let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(source);
        let (multiline_includes, include_scan_bytes) =
            rate_multiline_include_ranges_with_scan_count(source);
        let footnote_ranges = rate_module_footnote_scope_ends(source, &literal_regions);
        let last_module_close = MODULE_CLOSE_CANDIDATE_REGEX
            .find_iter(source)
            .last()
            .map(|matched| matched.start());
        let mut line_cursor = LineBoundsCursor::new(source);
        let mut literal_cursor = literal_regions.monotone_cursor();
        let mut text_tokens = TextTokenCursor::new(source);
        let mut include_cursor = 0usize;
        let mut include_cursor_advances = 0usize;
        let mut footnote_cursor = 0usize;
        let mut footnote_cursor_advances = 0usize;
        let mut extra_literal_advances = 0usize;
        let mut extra_token_advances = 0usize;
        let mut cursor = 0;
        let mut module_count = 0;
        for matched in RATE_MODULE_REGEX.find_iter(source) {
            while include_cursor < multiline_includes.len()
                && multiline_includes[include_cursor].end <= matched.start()
            {
                include_cursor += 1;
                include_cursor_advances += 1;
            }
            let include_masked = include_cursor < multiline_includes.len()
                && multiline_includes[include_cursor].start <= matched.start();
            let masked = matched.start() < cursor
                || literal_cursor.contains(matched.start())
                || include_masked;
            if masked {
                continue;
            }
            if line_cursor.starts_with_quote_before(matched.start()) {
                continue;
            }
            let occurrence_end = if source[matched.end()..].starts_with("[[/module]]") {
                matched.end() + "[[/module]]".len()
            } else if last_module_close.is_some_and(|close| matched.end() < close) {
                let before_advances = literal_cursor.advances();
                text_tokens.advance_to(matched.start());
                let before_token_advances = text_tokens.advances();
                let mut sub_literal_cursor = literal_cursor.clone();
                let mut sub_text_tokens = text_tokens.clone();
                let (end, _) = rate_module_occurrence_body_with_cursors(
                    source,
                    matched.start(),
                    matched.end(),
                    &mut sub_literal_cursor,
                    &mut sub_text_tokens,
                );
                if end > matched.end() {
                    literal_cursor = sub_literal_cursor;
                    text_tokens = sub_text_tokens;
                } else {
                    extra_literal_advances +=
                        sub_literal_cursor.advances() - before_advances;
                    extra_token_advances +=
                        sub_text_tokens.advances() - before_token_advances;
                }
                end
            } else {
                matched.end()
            };
            cursor = occurrence_end;
            let self_closing =
                source[matched.end()..occurrence_end].starts_with("[[/module]]");
            if self_closing
                || line_cursor.has_non_ws_before(matched.start())
                || (matched.end() == occurrence_end
                    && line_cursor.has_non_ws_after(occurrence_end))
            {
                continue;
            }
            while footnote_cursor < footnote_ranges.len()
                && footnote_ranges[footnote_cursor].0 < matched.start()
            {
                footnote_cursor += 1;
                footnote_cursor_advances += 1;
            }
            if footnote_cursor > 0
                && footnote_ranges[footnote_cursor - 1].1 >= occurrence_end
            {
                continue;
            }
            module_count += 1;
        }
        crate::scan_work::record_scan_work_units(
            include_cursor_advances
                + footnote_cursor_advances
                + text_tokens.advances()
                + extra_token_advances,
        );

        (
            Self::for_rendered_modules(module_count, rating_type),
            include_scan_bytes
                + line_cursor.scanned_bytes
                + literal_cursor.advances()
                + extra_literal_advances
                + include_cursor_advances
                + footnote_cursor_advances
                + text_tokens.advances()
                + extra_token_advances,
        )
    }

    pub fn resolve(
        &self,
        index: usize,
        fingerprint: &str,
    ) -> Option<&LegacyActionDescriptor> {
        (self.fingerprint(index).as_deref() == Some(fingerprint))
            .then(|| self.actions.get(index))
            .flatten()
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    fn fingerprint(&self, index: usize) -> Option<String> {
        let descriptor = self.actions.get(index)?;
        let mut input = b"wikijump-rate-action\0".to_vec();
        input.extend_from_slice(&index.to_le_bytes());
        match descriptor {
            LegacyActionDescriptor::Rate(value) => {
                input.push(b'r');
                input.extend_from_slice(&value.to_le_bytes());
            }
            LegacyActionDescriptor::CancelRate => input.push(b'c'),
            _ => return None,
        }
        Some(hex::encode(k12_hash(&input)))
    }

    fn browser_actions(&self) -> Vec<RateBrowserAction> {
        self.actions
            .iter()
            .enumerate()
            .map(|(index, descriptor)| {
                let fingerprint = self
                    .fingerprint(index)
                    .expect("Rate descriptors always have fingerprints");
                match descriptor {
                    LegacyActionDescriptor::Rate(value) => RateBrowserAction::Rate {
                        index,
                        fingerprint,
                        value: *value,
                    },
                    LegacyActionDescriptor::CancelRate => {
                        RateBrowserAction::RateCancel { index, fingerprint }
                    }
                    _ => unreachable!("Rate registries contain only Rate descriptors"),
                }
            })
            .collect()
    }

    pub fn browser_registry_for_wikidot_html(
        &self,
        body: &str,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        current_value: Option<i16>,
    ) -> Option<RateBrowserActionRegistry> {
        if self.module_count == 0 || !self.matches_rendered_html(body) {
            return None;
        }
        Some(RateBrowserActionRegistry {
            site_id,
            page_id,
            revision_id,
            current_value,
            actions: self.browser_actions(),
        })
    }

    fn matches_rendered_html(&self, body: &str) -> bool {
        let point_widgets = body.matches(r#"class="page-rate-widget-box""#).count();
        let star_widgets = body.matches(r#"class="page-rate-widget""#).count();
        let star_starts = body.matches(r#"class="page-rate-widget-start""#).count();
        let up_controls = body.matches(r#"class="rateup btn btn-default""#).count();
        let down_controls = body.matches(r#"class="ratedown btn btn-default""#).count();
        let cancel_controls = body.matches(r#"class="cancel btn btn-default""#).count();
        let up_handlers = body
            .matches(
                r#"onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, 1)""#,
            )
            .count();
        let down_handlers = body
            .matches(
                r#"onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, -1)""#,
            )
            .count();
        let cancel_handlers = body
            .matches(
                r#"onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)""#,
            )
            .count();

        match self.rating_type {
            PageRatingType::Plus => {
                point_widgets == self.module_count
                    && star_widgets == 0
                    && star_starts == 0
                    && up_controls == self.module_count
                    && up_handlers == self.module_count
                    && down_controls == 0
                    && down_handlers == 0
                    && cancel_controls == self.module_count
                    && cancel_handlers == self.module_count
            }
            PageRatingType::PlusMinus => {
                point_widgets == self.module_count
                    && star_widgets == 0
                    && star_starts == 0
                    && up_controls == self.module_count
                    && up_handlers == self.module_count
                    && down_controls == self.module_count
                    && down_handlers == self.module_count
                    && cancel_controls == self.module_count
                    && cancel_handlers == self.module_count
            }
            PageRatingType::Stars => {
                point_widgets == 0
                    && star_widgets == self.module_count
                    && star_starts == self.module_count
                    && up_controls == 0
                    && down_controls == 0
                    && cancel_controls == 0
                    && up_handlers == 0
                    && down_handlers == 0
                    && cancel_handlers == 0
            }
        }
    }
}

pub(in crate::services::render) fn rate_module_occurrence_body<'a>(
    source: &'a str,
    module_start: usize,
    open_end: usize,
    literal_regions: &LiteralRegionIndex,
) -> (usize, Option<&'a str>) {
    let mut literal_cursor = literal_regions.monotone_cursor();
    let mut text_tokens = TextTokenCursor::new(source);
    rate_module_occurrence_body_with_cursors(
        source,
        module_start,
        open_end,
        &mut literal_cursor,
        &mut text_tokens,
    )
}

fn rate_module_occurrence_body_with_cursors<'a>(
    source: &'a str,
    module_start: usize,
    open_end: usize,
    literal_cursor: &mut LiteralRegionCursor<'_>,
    text_tokens: &mut TextTokenCursor,
) -> (usize, Option<&'a str>) {
    let suffix = &source[open_end..];
    if suffix.starts_with("[[/module]]") {
        return (open_end + "[[/module]]".len(), Some(""));
    }

    if !suffix
        .chars()
        .next()
        .is_some_and(|character| matches!(character, '\n' | '\r'))
    {
        return (open_end, None);
    }

    let Some(close) = matching_source_scope_close_with_cursors(
        source,
        literal_cursor,
        text_tokens,
        module_start,
    ) else {
        return (open_end, None);
    };
    (close.end, Some(&source[open_end..close.start]))
}

pub(in crate::services::render) fn rate_module_footnote_scope_ends(
    source: &str,
    literal_regions: &LiteralRegionIndex,
) -> Vec<(usize, usize)> {
    let collected = collect_unproven_scope_ranges_with_closure(source, literal_regions);
    // The end of the last footnote close on the page. An unclosed
    // footnote opener still ends there: live pairs the first close with
    // the open footnote. When no close follows at all, the opener is
    // inert literal text on live (its close was lost, e.g. eaten by an
    // include-argument truncation like the one on
    // theme:redsquare-jp), so it must not turn every later rate module
    // into footnote text (muse-probe-rate-unclosedfn,
    // muse-probe-rate-infootnote).
    let last_close_end = collected
        .iter()
        .filter(|(range, closed)| {
            *closed && wikidot_scope_head_is(source, range.start, "footnote")
        })
        .map(|(range, _)| range.end)
        .max()
        .unwrap_or(0);
    let mut ranges = collected
        .into_iter()
        .filter(|(range, _)| wikidot_scope_head_is(source, range.start, "footnote"))
        .filter_map(|(range, closed)| {
            if closed {
                Some((range.start, range.end))
            } else if last_close_end > range.start {
                Some((range.start, last_close_end))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    ranges.sort_unstable_by_key(|(start, _)| *start);
    let mut max_end = 0;
    for (_, end) in &mut ranges {
        max_end = max_end.max(*end);
        *end = max_end;
    }
    ranges
}

pub(in crate::services::render) fn rate_module_is_inside_footnote_scope(
    ranges: &[(usize, usize)],
    module_start: usize,
    occurrence_end: usize,
) -> bool {
    let count = ranges.partition_point(|(start, _)| *start < module_start);
    count > 0 && ranges[count - 1].1 >= occurrence_end
}

pub(in crate::services::render) fn rate_module_is_inline_source_text(
    source: &str,
    module_start: usize,
    occurrence_end: usize,
) -> bool {
    let occurrence = &source[module_start..occurrence_end];
    let Some(head_end) = occurrence.find("]]").map(|index| index + 2) else {
        return true;
    };
    if occurrence[head_end..].starts_with("[[/module]]") {
        return true;
    }
    let line_start = source[..module_start]
        .rfind('\n')
        .map_or(0, |index| index + 1);
    if !source[line_start..module_start].trim().is_empty() {
        return true;
    }
    if module_start + head_end != occurrence_end {
        // The occurrence carries a body bound by a real [[/module]]:
        // text after that close is following content, not part of the
        // module's own line (live renders it after the widget:
        // muse-probe-rate-closetail).
        return false;
    }
    let line_end = source[occurrence_end..]
        .find('\n')
        .map_or(source.len(), |index| occurrence_end + index);
    !source[occurrence_end..line_end].trim().is_empty()
}

fn wikidot_scope_head_is(source: &str, start: usize, expected: &str) -> bool {
    let Some(tail) = source.get(start + 2..) else {
        return false;
    };
    let Some(end) = tail.find("]]") else {
        return false;
    };
    tail[..end].trim().eq_ignore_ascii_case(expected)
}

struct LineBoundsCursor<'a> {
    source: &'a str,
    line_start: usize,
    line_end: usize,
    first_non_ws: Option<usize>,
    last_non_ws_end: usize,
    scanned_bytes: usize,
    initialized: bool,
}

impl<'a> LineBoundsCursor<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            line_start: 0,
            line_end: 0,
            first_non_ws: None,
            last_non_ws_end: 0,
            scanned_bytes: 0,
            initialized: false,
        }
    }

    fn advance_to(&mut self, offset: usize) {
        let mut moved = false;
        while !self.initialized
            || (offset > self.line_end && self.line_end < self.source.len())
        {
            let start = if self.initialized {
                self.line_end + 1
            } else {
                0
            };
            let end = self.source[start..]
                .find('\n')
                .map_or(self.source.len(), |index| start + index);
            self.line_start = start;
            self.line_end = end;
            self.scanned_bytes += (end - start) + usize::from(end < self.source.len());
            self.initialized = true;
            moved = true;
        }
        if moved {
            let line = &self.source[self.line_start..self.line_end];
            self.scanned_bytes += line.len();
            self.first_non_ws = line
                .char_indices()
                .find(|(_, ch)| !ch.is_whitespace())
                .map(|(index, _)| self.line_start + index);
            self.last_non_ws_end = line
                .char_indices()
                .rev()
                .find(|(_, ch)| !ch.is_whitespace())
                .map_or(self.line_start, |(index, ch)| {
                    self.line_start + index + ch.len_utf8()
                });
        }
    }

    fn starts_with_quote_before(&mut self, offset: usize) -> bool {
        self.advance_to(offset);
        self.first_non_ws
            .is_some_and(|pos| pos < offset && self.source[pos..].starts_with('>'))
    }

    fn has_non_ws_before(&mut self, offset: usize) -> bool {
        self.advance_to(offset);
        self.first_non_ws.is_some_and(|pos| pos < offset)
    }

    fn has_non_ws_after(&mut self, offset: usize) -> bool {
        self.advance_to(offset);
        self.last_non_ws_end > offset
    }
}

fn consume_include_ws(bytes: &[u8], mut offset: usize) -> usize {
    while offset < bytes.len() {
        match bytes[offset] {
            b' ' | b'\t' | b'\n' => offset += 1,
            b'\r' if bytes.get(offset + 1) == Some(&b'\n') => offset += 2,
            _ => break,
        }
    }
    offset
}

fn is_include_terminator_at(bytes: &[u8], index: usize) -> bool {
    let candidate_end = index + 2;
    candidate_end <= bytes.len()
        && bytes[index] == b']'
        && bytes[index + 1] == b']'
        && (candidate_end == bytes.len()
            || bytes[candidate_end..].starts_with(b"\n")
            || bytes[candidate_end..].starts_with(b"\r\n"))
}

fn valid_include_after_target(
    source: &str,
    after_keyword: usize,
    scanned_bytes: &mut usize,
) -> Option<usize> {
    let bytes = source.as_bytes();
    let target_start = consume_include_ws(bytes, after_keyword);
    if target_start == after_keyword {
        return None;
    }
    let target_len = source[target_start..]
        .char_indices()
        .find(|(_, ch)| {
            matches!(
                ch,
                ' ' | '\n'
                    | '\r'
                    | '\t'
                    | '['
                    | '|'
                    | ']'
                    | '"'
                    | '\''
                    | '\u{85}'
                    | '\u{a0}'
            )
        })
        .map_or(source.len() - target_start, |(index, _)| index);
    *scanned_bytes += (target_start - after_keyword) + target_len;
    let target_end = target_start + target_len;
    if target_end == target_start
        || PageRef::parse_include(&source[target_start..target_end]).is_err()
    {
        return None;
    }
    if is_include_terminator_at(bytes, target_end)
        || consume_include_ws(bytes, target_end) > target_end
    {
        Some(target_end)
    } else {
        None
    }
}

fn rate_multiline_include_ranges_with_scan_count(
    source: &str,
) -> (Vec<Range<usize>>, usize) {
    let bytes = source.as_bytes();
    let doc_start = bytes
        .iter()
        .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
        .count();
    let non_comment_literal_regions =
        LiteralRegionIndex::new_wikidot_syntax_without_comments(source);
    let mut non_comment_literal_cursor = non_comment_literal_regions.monotone_cursor();
    let mut ranges = Vec::new();
    let mut cursor = doc_start;
    let mut scanned_bytes = doc_start;
    let mut terminator_scan_pos = 0;
    while cursor < bytes.len() {
        scanned_bytes += 1;
        let at_column_zero = cursor == doc_start || bytes[cursor - 1] == b'\n';
        let is_include = at_column_zero
            && bytes[cursor] == b'['
            && bytes.get(cursor + 1) == Some(&b'[')
            && source
                .get(cursor + 2..cursor + 9)
                .is_some_and(|head| head.eq_ignore_ascii_case("include"))
            && !non_comment_literal_cursor.contains(cursor);
        let Some(after_target) = is_include
            .then(|| valid_include_after_target(source, cursor + 9, &mut scanned_bytes))
            .flatten()
        else {
            cursor += 1;
            continue;
        };

        let mut index = terminator_scan_pos.max(after_target);
        let mut end = None;
        while index + 2 <= bytes.len() {
            scanned_bytes += 1;
            if is_include_terminator_at(bytes, index) {
                end = Some(index + 2);
                terminator_scan_pos = index + 2;
                break;
            }
            index += 1;
        }
        let Some(end) = end else { break };
        if source[cursor..end].contains('\n') {
            ranges.push(cursor..end);
        }
        cursor = end;
    }
    let literal_advances = non_comment_literal_cursor.advances();
    crate::scan_work::record_scan_work_units(literal_advances);
    (ranges, scanned_bytes + literal_advances)
}

#[cfg(test)]
mod tests;
