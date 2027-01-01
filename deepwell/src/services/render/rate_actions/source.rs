use super::super::include_resolution::wikidot_include_section_target_ends_with_work;
use super::super::literal_regions::LiteralRegionIndex;
use super::super::native_list_context::{
    collect_module_closes, collect_unproven_scope_ranges_with_closure,
};
use super::super::service::RATE_MODULE_REGEX;
use ftml::data::PageRef;
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::LazyLock;

static MODULE_CLOSE_CANDIDATE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[[ \t]*/[ \t]*module(?:654)?_?[ \t]*\]\]").unwrap()
});

pub(in crate::services::render) struct RateOccurrence<'a> {
    pub start: usize,
    pub end: usize,
    pub body: Option<&'a str>,
    pub inline: bool,
    pub footnote: bool,
    pub inline_scope_end: Option<usize>,
}

pub(in crate::services::render) fn scan_rate_occurrences(
    source: &str,
) -> (Vec<RateOccurrence<'_>>, usize) {
    if !RATE_MODULE_REGEX.is_match(source) {
        return (Vec::new(), 0);
    }

    let (includes, include_scan_bytes) = rate_include_ranges_with_scan_count(source);
    let structural_source = mask_rate_include_ranges(source, &includes);
    let literal_regions =
        LiteralRegionIndex::new_wikidot_module_recognition(&structural_source);
    let collected =
        collect_unproven_scope_ranges_with_closure(&structural_source, &literal_regions);
    let footnotes = rate_module_footnote_scope_ends(&structural_source, &collected);
    let inline_scopes = rate_module_inline_scope_ends(&structural_source, &collected);
    let (module_closes, pairing_advances) =
        if MODULE_CLOSE_CANDIDATE_REGEX.is_match(&structural_source) {
            collect_module_closes(&structural_source, &literal_regions)
        } else {
            (Default::default(), 0)
        };

    let mut occurrences = Vec::new();
    let mut lines = LineBoundsCursor::new(source);
    let mut literals = literal_regions.monotone_cursor();
    let mut include_cursor = 0;
    let mut footnote_cursor = ScopeCursor::default();
    let mut inline_scope_cursor = ScopeCursor::default();
    for matched in RATE_MODULE_REGEX.find_iter(source) {
        crate::scan_work::record_scan_work();
        let start = matched.start();
        let open_end = matched.end();
        while includes
            .get(include_cursor)
            .is_some_and(|range| range.end <= start)
        {
            include_cursor += 1;
        }
        if includes
            .get(include_cursor)
            .is_some_and(|range| range.start < open_end)
            || literals.contains(start)
            || lines.starts_with_quote_before(start)
        {
            continue;
        }

        let suffix = &source[open_end..];
        let immediate_close = suffix.starts_with("[[/module]]");
        let (end, body) = if immediate_close {
            (open_end + "[[/module]]".len(), Some(""))
        } else if suffix.starts_with(['\n', '\r'])
            && let Some(close) = module_closes.get(&start)
        {
            (close.end, Some(&source[open_end..close.start]))
        } else {
            (open_end, None)
        };
        let inline = immediate_close
            || lines.has_non_ws_before(start)
            || (end == open_end && lines.has_non_ws_after(end));
        occurrences.push(RateOccurrence {
            start,
            end,
            body,
            inline,
            footnote: footnote_cursor
                .enclosing_end(&footnotes, start, end)
                .is_some(),
            inline_scope_end: inline_scope_cursor.enclosing_end(
                &inline_scopes,
                start,
                end,
            ),
        });
    }

    let cursor_work = lines.scanned_bytes
        + literals.advances()
        + include_cursor
        + footnote_cursor.index
        + inline_scope_cursor.index;
    crate::scan_work::record_scan_work_units(cursor_work);
    (
        occurrences,
        include_scan_bytes + pairing_advances + cursor_work,
    )
}

#[derive(Default)]
struct ScopeCursor {
    index: usize,
    max_end: usize,
}

impl ScopeCursor {
    fn enclosing_end(
        &mut self,
        ranges: &[(usize, usize)],
        start: usize,
        end: usize,
    ) -> Option<usize> {
        while let Some(&(scope_start, scope_end)) = ranges.get(self.index) {
            if scope_start >= start {
                break;
            }
            self.max_end = self.max_end.max(scope_end);
            self.index += 1;
        }
        (self.max_end >= end).then_some(self.max_end)
    }
}

fn rate_module_footnote_scope_ends(
    source: &str,
    collected: &[(Range<usize>, bool)],
) -> Vec<(usize, usize)> {
    let last_close_end = collected
        .iter()
        .filter(|(range, closed)| {
            *closed && wikidot_scope_head_is(source, range.start, "footnote")
        })
        .map(|(range, _)| range.end)
        .max()
        .unwrap_or(0);
    collected
        .iter()
        .filter(|(range, _)| wikidot_scope_head_is(source, range.start, "footnote"))
        .filter_map(|(range, closed)| {
            if *closed {
                Some((range.start, range.end))
            } else if last_close_end > range.start {
                Some((range.start, last_close_end))
            } else {
                None
            }
        })
        .collect()
}

fn rate_module_inline_scope_ends(
    source: &str,
    collected: &[(Range<usize>, bool)],
) -> Vec<(usize, usize)> {
    collected
        .iter()
        .filter(|(range, _)| {
            let Some(head) = source
                .get(range.start..range.end)
                .and_then(|scope| scope.strip_prefix("[["))
            else {
                return false;
            };
            let name = head
                .trim_start()
                .split(|character: char| {
                    character.is_ascii_whitespace() || character == ']'
                })
                .next()
                .unwrap_or_default();
            ["span", "size", "a"]
                .iter()
                .any(|expected| name.eq_ignore_ascii_case(expected))
        })
        .map(|(range, _)| (range.start, range.end))
        .collect()
}

pub(super) fn wikidot_scope_head_is(source: &str, start: usize, expected: &str) -> bool {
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
    section_target_ends: &mut Option<HashSet<usize>>,
    section_scan_work: &mut usize,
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
                ' ' | '\n' | '\t' | '[' | '|' | ']' | '"' | '\'' | '\u{85}' | '\u{a0}'
            )
        })
        .map_or(source.len() - target_start, |(index, _)| index);
    *scanned_bytes += (target_start - after_keyword) + target_len;
    let target_end = target_start + target_len;
    if !is_include_terminator_at(bytes, target_end)
        && consume_include_ws(bytes, target_end) == target_end
    {
        return None;
    }
    let target = &source[target_start..target_end];
    if PageRef::parse_include(target).is_err() {
        let section_target = target.trim_end_matches('\r');
        if !section_target.ends_with('}')
            || !section_target_ends
                .get_or_insert_with(|| {
                    let section_scan =
                        wikidot_include_section_target_ends_with_work(source);
                    *section_scan_work = section_scan.1;
                    section_scan.0
                })
                .contains(&(target_start + section_target.len()))
        {
            return None;
        }
    }
    Some(target_end)
}

fn mask_rate_include_ranges<'a>(
    source: &'a str,
    ranges: &[Range<usize>],
) -> Cow<'a, str> {
    if ranges.is_empty() {
        return Cow::Borrowed(source);
    }
    let mut masked = String::with_capacity(source.len());
    let mut previous_end = 0;
    for range in ranges {
        masked.push_str(&source[previous_end..range.start]);
        masked.extend(
            source.as_bytes()[range.clone()]
                .iter()
                .map(|&byte| if byte == b'\n' { '\n' } else { ' ' }),
        );
        previous_end = range.end;
    }
    masked.push_str(&source[previous_end..]);
    Cow::Owned(masked)
}

pub(super) fn rate_include_ranges_with_scan_count(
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
    let mut section_target_ends = None;
    let mut section_scan_work = 0;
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
            .then(|| {
                valid_include_after_target(
                    source,
                    cursor + 9,
                    &mut scanned_bytes,
                    &mut section_target_ends,
                    &mut section_scan_work,
                )
            })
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
        ranges.push(cursor..end);
        cursor = end;
    }
    let literal_advances = non_comment_literal_cursor.advances();
    crate::scan_work::record_scan_work_units(literal_advances + section_scan_work);
    (ranges, scanned_bytes + literal_advances + section_scan_work)
}
