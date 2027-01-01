/*
 * services/render/literal_regions/token_boundaries.rs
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
use std::sync::Arc;

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    static EMAIL_SCAN_BYTES_EXAMINED: Cell<usize> = const { Cell::new(0) };
}

#[inline]
fn record_email_bytes_examined(count: usize) {
    ftml::work::record_work(count);
    #[cfg(test)]
    EMAIL_SCAN_BYTES_EXAMINED.with(|total| total.set(total.get() + count));
}

struct TextTokenScanCursor {
    position: usize,
    failed_email_until: usize,
}

impl TextTokenScanCursor {
    fn new() -> Self {
        Self {
            position: 0,
            failed_email_until: 0,
        }
    }

    fn email_scan_is_proven_futile(&self, start: usize) -> bool {
        start < self.failed_email_until
    }

    fn record_failed_email_scan(&mut self, safe_until: usize) {
        self.failed_email_until = self.failed_email_until.max(safe_until);
    }
}

#[derive(Clone, Debug)]
pub struct TextTokenIndex {
    ranges: Arc<[Range<usize>]>,
}

#[derive(Clone, Debug)]
pub struct TextTokenCursor {
    ranges: Arc<[Range<usize>]>,
    cursor: usize,
    previous: Option<Range<usize>>,
    advances: usize,
}

impl TextTokenIndex {
    pub fn new(source: &str) -> Self {
        thread_local! {
            static TOKENS: super::ScanSlot<TextTokenIndex> = const { std::cell::RefCell::new(None) };
        }
        super::reuse_scan(
            &TOKENS,
            source,
            || Self::scan(source),
            |index| index.ranges.len(),
        )
    }

    fn scan(source: &str) -> Self {
        let separator = source.find('@');
        record_email_bytes_examined(separator.map_or(source.len(), |at| at + 1));
        if separator.is_some() {
            return Self::scan_urls_and_emails(source);
        }
        let mut ranges = Vec::new();
        let mut consumed = 0;
        for (colon, _) in source.match_indices(':') {
            if colon < consumed {
                continue;
            }
            let before = &source[..colon];
            let Some(scheme) = ["http", "https", "ftp", "mailto"]
                .into_iter()
                .find(|scheme| before.ends_with(scheme))
            else {
                continue;
            };
            let start = colon - scheme.len();
            if start < consumed
                || (start > consumed
                    && source.as_bytes()[start - 1].is_ascii_alphanumeric())
            {
                continue;
            }
            if let Some(end) = scan_url(source, start) {
                ranges.push(start..end);
                consumed = end;
            }
        }
        Self {
            ranges: ranges.into(),
        }
    }

    fn scan_urls_and_emails(source: &str) -> Self {
        let bytes = source.as_bytes();
        let mut ranges = Vec::new();
        let mut scan = TextTokenScanCursor::new();
        while scan.position < bytes.len() {
            crate::scan_work::record_scan_work();
            let cursor = scan.position;
            if bytes[cursor].is_ascii_alphanumeric() {
                if matches!(bytes[cursor], b'f' | b'h' | b'm')
                    && let Some(end) = scan_url(source, cursor)
                {
                    ranges.push(cursor..end);
                    scan.position = end;
                    continue;
                }
                let identifier_end = scan_identifier(bytes, cursor);
                if !scan.email_scan_is_proven_futile(cursor)
                    && let Some(end) = scan_email(bytes, &mut scan, identifier_end)
                {
                    ranges.push(cursor..end);
                    scan.position = end;
                    continue;
                }
                scan.position = identifier_end;
            } else {
                scan.position += source[cursor..]
                    .chars()
                    .next()
                    .expect("cursor is before the UTF-8 source end")
                    .len_utf8();
            }
        }
        Self {
            ranges: ranges.into(),
        }
    }

    pub fn cursor(&self) -> TextTokenCursor {
        TextTokenCursor {
            ranges: Arc::clone(&self.ranges),
            cursor: 0,
            previous: None,
            advances: 0,
        }
    }
}

impl TextTokenCursor {
    pub fn new(source: &str) -> Self {
        TextTokenIndex::new(source).cursor()
    }

    pub fn advance_to(&mut self, offset: usize) {
        while self
            .ranges
            .get(self.cursor)
            .is_some_and(|range| range.end <= offset)
        {
            self.previous = self.ranges.get(self.cursor).cloned();
            self.cursor += 1;
            self.advances += 1;
        }
    }

    pub fn advances(&self) -> usize {
        self.advances
    }

    pub fn advance_and_contains(&mut self, offset: usize) -> bool {
        self.advance_to(offset);
        self.ranges
            .get(self.cursor)
            .is_some_and(|range| range.start <= offset && offset < range.end)
            || self
                .previous
                .as_ref()
                .is_some_and(|range| range.start <= offset && offset < range.end)
    }

    pub fn advance_to_range_end_at(&mut self, offset: usize) -> Option<usize> {
        self.advance_and_contains(offset);
        self.ranges
            .get(self.cursor)
            .filter(|range| range.start == offset)
            .map(|range| range.end)
    }
}

fn scan_identifier(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while bytes.get(end).is_some_and(u8::is_ascii_alphanumeric) {
        crate::scan_work::record_scan_work();
        end += 1;
    }
    end
}

fn is_discarded_control(byte: u8) -> bool {
    matches!(
        byte,
        b'\0'
            | b'\x01'
            | b'\x08'
            | b'\x0b'
            | b'\x0c'
            | b'\x0e'
            | b'\x1a'
            | b'\x1b'
            | b'\x1c'
            | b'\x1f'
            | b'\x7f'
    )
}

fn scan_email(
    bytes: &[u8],
    scan: &mut TextTokenScanCursor,
    identifier_end: usize,
) -> Option<usize> {
    let start = scan.position;
    match bytes.get(identifier_end) {
        Some(b' ' | b'\t' | b'\n' | b'\r') | None => {
            scan.record_failed_email_scan(identifier_end);
            return None;
        }
        _ => {}
    }

    let local_end = scan_email_dotted(bytes, start, is_email_local_byte);
    debug_assert!(local_end >= identifier_end);
    record_email_bytes_examined(local_end - start);
    if bytes.get(local_end) != Some(&b'@') {
        scan.record_failed_email_scan(local_end);
        return None;
    }
    let domain_start = local_end + 1;
    let domain_end = scan_email_dotted(bytes, domain_start, is_email_label_byte);
    record_email_bytes_examined(domain_end - domain_start);
    if bytes[domain_start..domain_end].contains(&b'.') {
        Some(domain_end)
    } else {
        scan.record_failed_email_scan(local_end);
        None
    }
}

fn is_email_local_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

fn is_email_label_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-'
}

fn scan_email_dotted(bytes: &[u8], start: usize, part: fn(u8) -> bool) -> usize {
    let mut end = start;
    while bytes.get(end).copied().is_some_and(part) {
        crate::scan_work::record_scan_work();
        end += 1;
        if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).copied().is_some_and(part)
        {
            end += 1;
        }
    }
    end
}

fn scan_url(source: &str, start: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let body_start = if bytes[start..].starts_with(b"http://") {
        start + 7
    } else if bytes[start..].starts_with(b"https://") {
        start + 8
    } else if bytes[start..].starts_with(b"ftp://") {
        start + 6
    } else if bytes[start..].starts_with(b"mailto:") {
        start + 7
    } else {
        return None;
    };
    let mut end = body_start;
    while end < bytes.len() {
        crate::scan_work::record_scan_work();
        let character = source[end..].chars().next()?;
        if is_discarded_control(bytes[end])
            || matches!(
                bytes[end],
                b'\n' | b'\r' | b' ' | b'\t' | b'"' | b'\'' | b'|' | b'[' | b']'
            )
            || character.is_whitespace()
            || bytes[end..].starts_with(b">@")
            || bytes[end..].starts_with(b"@@")
        {
            break;
        }
        end += character.len_utf8();
    }
    (end > body_start).then_some(end)
}

pub(super) fn comment_close_is_token(bytes: &[u8], start: usize) -> bool {
    bytes.get(start.wrapping_sub(1)) != Some(&b'-')
}

pub(super) fn block_close_is_token(bytes: &[u8], start: usize, end: usize) -> bool {
    left_block_start_in_run(bytes, start).0 == Some(start)
        && right_bracket_token(bytes, end - 2, bytes.len()) == (true, 2)
}

pub(super) fn find_token_unowned_delimiter(
    source: &str,
    start: usize,
    end: usize,
    delimiter: &str,
    text_tokens: &mut TextTokenCursor,
) -> Option<usize> {
    let mut cursor = start;
    while let Some(relative) = source[cursor..end].find(delimiter) {
        let candidate = cursor + relative;
        if !text_tokens.advance_and_contains(candidate) {
            return Some(candidate);
        }
        cursor = candidate + 1;
    }
    None
}

pub(super) fn find_block_close(
    source: &str,
    start: usize,
    end: usize,
    close: &str,
) -> Option<usize> {
    let bytes = source.as_bytes();
    let close = close.as_bytes();
    debug_assert!(close.is_ascii());
    let mut cursor = start;
    loop {
        let relative = bytes
            .get(cursor..end)?
            .iter()
            .position(|byte| *byte == close[0])?;
        let candidate = cursor + relative;
        let candidate_end = candidate + close.len();
        if candidate_end <= end
            && bytes[candidate..candidate_end].eq_ignore_ascii_case(close)
            && block_close_is_token(bytes, candidate, candidate_end)
        {
            return Some(candidate);
        }
        cursor = candidate + 1;
    }
}

pub fn right_bracket_token(bytes: &[u8], start: usize, end: usize) -> (bool, usize) {
    debug_assert_eq!(bytes.get(start), Some(&b']'));
    let remaining = &bytes[start..end];
    let run_start = (0..start)
        .rev()
        .find(|index| bytes[*index] != b']')
        .map_or(0, |index| index + 1);
    let trailing_right_link = (start - run_start) % 4 == 3;
    if remaining.starts_with(b"]]]") && !trailing_right_link {
        (false, 3)
    } else if remaining.starts_with(b"]]") && !trailing_right_link {
        (true, 2)
    } else {
        (false, 1)
    }
}

fn has_bytes(bytes: &[u8], start: usize, literal: &[u8]) -> bool {
    bytes
        .get(start..start.saturating_add(literal.len()))
        .is_some_and(|candidate| candidate == literal)
}

// Pinned ftml tokenizer rule (ftml 9bcfe3b9258ff7c4e3bb62ac7d192008cae9a7d3):
// `$]]]` is the tail of a triple link, not a math closer, unless a `[[$` math
// opener is still open or the run is followed by another `]`.
pub fn math_dollar_closes(bytes: &[u8], start: usize) -> bool {
    if !(has_bytes(bytes, start, b"$]]]") && bytes.get(start + 4) != Some(&b']')) {
        return true;
    }
    let mut index = 0;
    let mut math_open = false;
    while index < start {
        if has_bytes(bytes, index, b"[!--")
            && let Some(relative) = bytes[index + 4..]
                .windows(3)
                .position(|window| window == b"--]")
        {
            index += 4 + relative + 3;
            continue;
        }
        if has_bytes(bytes, index, b"[[[") {
            index += 3;
            continue;
        }
        if has_bytes(bytes, index, b"[[$") {
            math_open = true;
            index += 3;
            continue;
        }
        if math_open && has_bytes(bytes, index, b"$]]") {
            math_open = false;
            index += 3;
            continue;
        }
        index += 1;
    }
    math_open
}

pub fn classify_wikidot_right_bracket_and_advance_text_tokens(
    bytes: &[u8],
    start: usize,
    end: usize,
    text_tokens: &mut TextTokenCursor,
) -> (bool, usize) {
    if start > 0
        && bytes[start - 1] == b'$'
        && !text_tokens.advance_and_contains(start - 1)
        && math_dollar_closes(bytes, start - 1)
    {
        return (false, 2.min(end - start));
    }
    if start >= 2
        && bytes.get(start - 2..start) == Some(&b"--"[..])
        && comment_close_is_token(bytes, start - 2)
        && !text_tokens.advance_and_contains(start - 2)
    {
        return (false, 1);
    }
    right_bracket_token(bytes, start, end)
}

pub fn left_block_start_in_run(bytes: &[u8], candidate: usize) -> (Option<usize>, usize) {
    debug_assert_eq!(bytes.get(candidate..candidate + 2), Some(&b"[["[..]));
    let mut run_start = candidate;
    while run_start > 0 && bytes[run_start - 1] == b'[' {
        run_start -= 1;
    }
    let mut run_end = candidate + 2;
    while bytes.get(run_end) == Some(&b'[') {
        run_end += 1;
    }
    let run_len = run_end - run_start;
    let block_start = (run_len % 4 == 2).then_some(run_end - 2);
    (block_start.filter(|start| *start >= candidate), run_end)
}

pub fn rollback_start_in_left_run(
    bytes: &[u8],
    candidate: usize,
    block_start: Option<usize>,
    run_end: usize,
) -> Option<usize> {
    let parser_function_start = (candidate..run_end.saturating_sub(1))
        .find(|start| bytes.get(*start..*start + 3) == Some(&b"[[#"[..]));
    match (block_start, parser_function_start) {
        (Some(block), Some(function)) => Some(block.min(function)),
        (Some(block), None) => Some(block),
        (None, Some(function)) => Some(function),
        (None, None) => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WikidotTagScan {
    Complete(usize),
    Malformed { resume: usize },
    Unclosed,
}

pub fn scan_wikidot_tag(
    bytes: &[u8],
    start: usize,
    end: usize,
    allow_multiline: bool,
    reject_unquoted_values: bool,
    text_tokens: &mut TextTokenCursor,
) -> WikidotTagScan {
    debug_assert_eq!(bytes.get(start..start + 2), Some(&b"[["[..]));
    let (block_start, run_end) = left_block_start_in_run(bytes, start);
    if block_start != Some(start) {
        return WikidotTagScan::Malformed {
            resume: block_start.unwrap_or(run_end),
        };
    }
    let mut cursor = start + 2;
    let mut quote = None;
    let mut malformed_unquoted_value = false;
    let mut bare_image_link = false;
    let argument_scan = WikidotTagArgumentScan::new(bytes, start, text_tokens);
    if argument_scan.whole_head_value() {
        return match scan_wikidot_whole_head_value(
            bytes,
            argument_scan.name_end(),
            end,
            text_tokens,
        ) {
            WikidotWholeHeadScan::Complete { end, .. } => WikidotTagScan::Complete(end),
            WikidotWholeHeadScan::Malformed { resume, .. } => {
                WikidotTagScan::Malformed { resume }
            }
            WikidotWholeHeadScan::Unclosed { .. } => WikidotTagScan::Unclosed,
        };
    }
    while cursor < end {
        if bare_image_link {
            if matches!(bytes[cursor], b' ' | b'\t' | b'\n' | b'\r') {
                bare_image_link = false;
            } else if bytes[cursor] == b']' {
                let (right_block, token_len) =
                    classify_wikidot_right_bracket_and_advance_text_tokens(
                        bytes,
                        cursor,
                        end,
                        text_tokens,
                    );
                if right_block {
                    return WikidotTagScan::Complete(cursor + token_len);
                }
                cursor += token_len;
                continue;
            } else {
                cursor += 1;
                continue;
            }
        }
        if argument_scan.in_positional_value(cursor) {
            cursor += 1;
            continue;
        }
        if matches!(bytes[cursor], b'\n' | b'\r') {
            if !allow_multiline || quote.is_some() || malformed_unquoted_value {
                return WikidotTagScan::Malformed {
                    resume: physical_line_resume(bytes, cursor, end),
                };
            }
            cursor = physical_line_resume(bytes, cursor, end);
            continue;
        }
        if quote.is_none() && cursor > start + 2 && bytes[cursor..end].starts_with(b"[[")
        {
            let (block_start, run_end) = left_block_start_in_run(bytes, cursor);
            return WikidotTagScan::Malformed {
                resume: block_start.unwrap_or(run_end),
            };
        }
        match (quote, bytes[cursor]) {
            (Some(b'"'), b'"')
                if !quote_is_escaped(bytes, cursor, text_tokens)
                    && !text_tokens.advance_and_contains(cursor)
                    && double_quote_ends_wikidot_argument(bytes, cursor, text_tokens) =>
            {
                quote = None;
            }
            (Some(b'\''), b'\'')
                if !quote_is_escaped(bytes, cursor, text_tokens)
                    && !text_tokens.advance_and_contains(cursor) =>
            {
                quote = None;
            }
            (None, b'\'' | b'"')
                if !quote_is_escaped(bytes, cursor, text_tokens)
                    && !text_tokens.advance_and_contains(cursor) =>
            {
                quote = Some(bytes[cursor]);
            }
            (None, b'=')
                if reject_unquoted_values
                    && !text_tokens.advance_and_contains(cursor) =>
            {
                let mut value_start = cursor + 1;
                while matches!(bytes.get(value_start), Some(b' ' | b'\t')) {
                    value_start += 1;
                }
                match argument_scan.classify(bytes, cursor, value_start) {
                    WikidotArgumentValueKind::Accepted => {}
                    WikidotArgumentValueKind::BareImageLink => {
                        bare_image_link = true;
                        cursor = value_start;
                        continue;
                    }
                    WikidotArgumentValueKind::Malformed => {
                        malformed_unquoted_value = true;
                    }
                }
            }
            (None, b']') => {
                let (right_block, token_len) =
                    classify_wikidot_right_bracket_and_advance_text_tokens(
                        bytes,
                        cursor,
                        end,
                        text_tokens,
                    );
                if right_block {
                    return WikidotTagScan::Complete(cursor + token_len);
                }
                if token_len == 3 && !argument_scan.in_positional_value(cursor) {
                    return WikidotTagScan::Malformed {
                        resume: cursor + token_len,
                    };
                }
                cursor += token_len;
                continue;
            }
            _ => {}
        }
        cursor += 1;
    }
    WikidotTagScan::Unclosed
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WikidotArgumentValueKind {
    Accepted,
    BareImageLink,
    Malformed,
}

#[derive(Clone, Copy, Debug)]
pub struct WikidotTagArgumentScan {
    positional_end: Option<usize>,
    image: bool,
    whole_head_value: bool,
    name_end: usize,
}

impl WikidotTagArgumentScan {
    pub fn new(bytes: &[u8], start: usize, text_tokens: &mut TextTokenCursor) -> Self {
        let (positional, image, whole_head_value, name_end) =
            wikidot_tag_argument_shape(bytes, start);
        let positional_end = positional.then(|| {
            let mut lookahead_tokens = text_tokens.clone();
            let mut cursor = name_end;
            skip_wikidot_name_delimiter(bytes, &mut cursor, bytes.len());
            while let Some(byte) = bytes.get(cursor) {
                if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                    break;
                }
                if *byte == b']' {
                    let (right_block, token_len) =
                        classify_wikidot_right_bracket_and_advance_text_tokens(
                            bytes,
                            cursor,
                            bytes.len(),
                            &mut lookahead_tokens,
                        );
                    if right_block {
                        break;
                    }
                    cursor += token_len;
                } else {
                    cursor += 1;
                }
            }
            *text_tokens = lookahead_tokens;
            cursor
        });
        Self {
            positional_end,
            image,
            whole_head_value,
            name_end,
        }
    }

    pub fn whole_head_value(self) -> bool {
        self.whole_head_value
    }

    pub fn name_end(self) -> usize {
        self.name_end
    }

    pub fn in_positional_value(self, offset: usize) -> bool {
        self.positional_end.is_some_and(|end| offset < end)
    }

    pub fn classify(
        self,
        bytes: &[u8],
        equals: usize,
        value_start: usize,
    ) -> WikidotArgumentValueKind {
        if self
            .positional_end
            .is_some_and(|source_end| equals < source_end)
        {
            return WikidotArgumentValueKind::Accepted;
        }
        let Some(key) = wikidot_argument_key_before_equals(bytes, equals) else {
            return WikidotArgumentValueKind::Accepted;
        };
        if matches!(bytes.get(value_start), Some(b'\'' | b'"')) {
            return WikidotArgumentValueKind::Accepted;
        }
        if self.image
            && key.eq_ignore_ascii_case(b"link")
            && bytes.get(value_start).is_some_and(|byte| {
                !(matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
                    || *byte == b']'
                        && right_bracket_token(bytes, value_start, bytes.len()).0)
            })
        {
            WikidotArgumentValueKind::BareImageLink
        } else {
            WikidotArgumentValueKind::Malformed
        }
    }
}

fn wikidot_tag_argument_shape(bytes: &[u8], start: usize) -> (bool, bool, bool, usize) {
    let mut name_start = start + 2;
    let star = bytes.get(name_start) == Some(&b'*');
    if star {
        name_start += 1;
    }
    while matches!(bytes.get(name_start), Some(b' ' | b'\t')) {
        name_start += 1;
    }
    let (name, name_end) = wikidot_trimmed_name(bytes, name_start);
    let Some(unstarred) = name else {
        return (false, false, false, name_end);
    };
    let star_allowed = !star
        || unstarred.eq_ignore_ascii_case(b"radio")
        || unstarred.eq_ignore_ascii_case(b"radio-button")
        || unstarred.eq_ignore_ascii_case(b"user");
    let image = !star
        && (unstarred.eq_ignore_ascii_case(b"image")
            || unstarred.eq_ignore_ascii_case(b"=image")
            || unstarred.eq_ignore_ascii_case(b"<image")
            || unstarred.eq_ignore_ascii_case(b">image")
            || unstarred.eq_ignore_ascii_case(b"f<image")
            || unstarred.eq_ignore_ascii_case(b"f>image"));
    let positional = star_allowed
        && (image
            || unstarred.eq_ignore_ascii_case(b"date")
            || unstarred.eq_ignore_ascii_case(b"embed")
            || unstarred.eq_ignore_ascii_case(b"iframe")
            || unstarred.eq_ignore_ascii_case(b"include-elements")
            || unstarred.eq_ignore_ascii_case(b"audio")
            || unstarred.eq_ignore_ascii_case(b"video")
            || unstarred.eq_ignore_ascii_case(b"radio")
            || unstarred.eq_ignore_ascii_case(b"radio-button")
            || unstarred.eq_ignore_ascii_case(b"module")
            || unstarred.eq_ignore_ascii_case(b"module654"));
    let (unscored, score) = unstarred
        .strip_suffix(b"_")
        .map_or((unstarred, false), |name| (name, true));
    let whole_head_value = star_allowed
        && matches_whole_head_value_name(unscored)
        && (!star || unscored.eq_ignore_ascii_case(b"user"))
        && (!score || unscored.eq_ignore_ascii_case(b"bibcite"));
    (positional, image, whole_head_value, name_end)
}

pub fn wikidot_trimmed_name(bytes: &[u8], mut cursor: usize) -> (Option<&[u8]>, usize) {
    while !wikidot_name_delimiter(bytes, cursor) {
        let Some((character, len)) = next_utf8_character(bytes, cursor) else {
            return (None, cursor);
        };
        if !character.is_whitespace() {
            break;
        }
        cursor += len;
    }
    let name_start = cursor;
    while !wikidot_name_delimiter(bytes, cursor) {
        let Some((character, len)) = next_utf8_character(bytes, cursor) else {
            return (None, cursor);
        };
        if character.is_whitespace() {
            break;
        }
        cursor += len;
        if cursor - name_start > 24 {
            return (None, cursor);
        }
    }
    let name_end = cursor;
    while !wikidot_name_delimiter(bytes, cursor) {
        let Some((character, len)) = next_utf8_character(bytes, cursor) else {
            return (None, cursor);
        };
        if !character.is_whitespace() {
            return (None, cursor);
        }
        cursor += len;
    }
    (
        (name_start < name_end).then_some(&bytes[name_start..name_end]),
        cursor,
    )
}

fn wikidot_name_delimiter(bytes: &[u8], cursor: usize) -> bool {
    match bytes.get(cursor) {
        None | Some(b' ' | b'\t' | b'\n' | b'\r') => true,
        Some(b']') => right_bracket_token(bytes, cursor, bytes.len()).0,
        _ => false,
    }
}

fn next_utf8_character(bytes: &[u8], cursor: usize) -> Option<(char, usize)> {
    let width = match *bytes.get(cursor)? {
        0x00..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    std::str::from_utf8(bytes.get(cursor..cursor + width)?)
        .ok()?
        .chars()
        .next()
        .map(|character| (character, width))
}

fn matches_whole_head_value_name(name: &[u8]) -> bool {
    [
        &b"target"[..],
        b"anchortarget",
        b"equation",
        b"eref",
        b"eqref",
        b"tab",
        b"bibcite",
        b"lines",
        b"newlines",
        b"rb",
        b"ruby2",
        b"char",
        b"character",
        b"math",
        b"ifcategory",
        b"size",
        b"user",
        b"iftags",
    ]
    .into_iter()
    .any(|accepted| name.eq_ignore_ascii_case(accepted))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WikidotWholeHeadScan {
    Complete {
        end: usize,
        first_rollback_marker: Option<usize>,
    },
    Malformed {
        resume: usize,
        first_rollback_marker: Option<usize>,
    },
    Unclosed {
        first_rollback_marker: Option<usize>,
    },
}

pub fn scan_wikidot_whole_head_value(
    bytes: &[u8],
    mut cursor: usize,
    end: usize,
    text_tokens: &mut TextTokenCursor,
) -> WikidotWholeHeadScan {
    skip_wikidot_name_delimiter(bytes, &mut cursor, end);
    let mut first_rollback_marker = None;
    while cursor < end {
        match bytes[cursor] {
            b'\n' | b'\r' => {
                return WikidotWholeHeadScan::Malformed {
                    resume: physical_line_resume(bytes, cursor, end),
                    first_rollback_marker,
                };
            }
            b'[' if bytes.get(cursor + 1) == Some(&b'[') => {
                let (block_start, run_end) = left_block_start_in_run(bytes, cursor);
                first_rollback_marker = first_rollback_marker.or(
                    rollback_start_in_left_run(bytes, cursor, block_start, run_end),
                );
                cursor = run_end;
            }
            b']' => {
                let (right_block, token_len) =
                    classify_wikidot_right_bracket_and_advance_text_tokens(
                        bytes,
                        cursor,
                        end,
                        text_tokens,
                    );
                cursor += token_len;
                if right_block {
                    return WikidotWholeHeadScan::Complete {
                        end: cursor,
                        first_rollback_marker,
                    };
                }
            }
            _ => cursor += 1,
        }
    }
    WikidotWholeHeadScan::Unclosed {
        first_rollback_marker,
    }
}

fn skip_wikidot_name_delimiter(bytes: &[u8], cursor: &mut usize, end: usize) {
    if matches!(bytes.get(*cursor), Some(b' ' | b'\t')) {
        while matches!(bytes.get(*cursor), Some(b' ' | b'\t')) {
            *cursor += 1;
        }
    } else if matches!(bytes.get(*cursor), Some(b'\n' | b'\r')) {
        while *cursor < end && matches!(bytes.get(*cursor), Some(b'\n' | b'\r')) {
            *cursor = physical_line_resume(bytes, *cursor, end);
        }
        while matches!(bytes.get(*cursor), Some(b' ' | b'\t')) {
            *cursor += 1;
        }
    }
}

fn wikidot_argument_key_before_equals(bytes: &[u8], equals: usize) -> Option<&[u8]> {
    let mut key_end = equals;
    while key_end > 0 && matches!(bytes[key_end - 1], b' ' | b'\t') {
        key_end -= 1;
    }
    let mut key_start = key_end;
    while key_start > 0
        && (bytes[key_start - 1].is_ascii_alphanumeric()
            || matches!(bytes[key_start - 1], b'_' | b'-'))
    {
        key_start -= 1;
    }
    let boundary = key_start.checked_sub(1).and_then(|index| bytes.get(index));
    (key_start < key_end
        && boundary.is_some_and(|byte| {
            byte.is_ascii_whitespace() || matches!(byte, b'\'' | b'"')
        }))
    .then_some(&bytes[key_start..key_end])
}

fn physical_line_resume(bytes: &[u8], cursor: usize, end: usize) -> usize {
    if bytes.get(cursor) == Some(&b'\r')
        && cursor + 1 < end
        && bytes.get(cursor + 1) == Some(&b'\n')
    {
        cursor + 2
    } else {
        cursor + 1
    }
}

pub fn quote_is_escaped(
    bytes: &[u8],
    quote: usize,
    text_tokens: &TextTokenCursor,
) -> bool {
    if bytes.get(quote.wrapping_sub(1)) != Some(&b'\\') {
        return false;
    }
    let mut lookbehind_tokens = text_tokens.clone();
    if lookbehind_tokens.advance_and_contains(quote - 1) {
        return false;
    }
    let backslashes = bytes[..quote]
        .iter()
        .rev()
        .take_while(|byte| **byte == b'\\')
        .count();
    backslashes % 2 == 1
}

pub fn double_quote_ends_wikidot_argument(
    bytes: &[u8],
    quote: usize,
    text_tokens: &TextTokenCursor,
) -> bool {
    let mut lookahead_tokens = text_tokens.clone();
    let mut cursor = quote + 1;
    if cursor >= bytes.len()
        || (bytes[cursor] == b']'
            && classify_wikidot_right_bracket_and_advance_text_tokens(
                bytes,
                cursor,
                bytes.len(),
                &mut lookahead_tokens,
            )
            .0)
        || matches!(bytes[cursor], b'\n' | b'\r')
    {
        return true;
    }
    if !matches!(bytes[cursor], b' ' | b'\t') {
        return false;
    }

    while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        cursor += 1;
    }
    if cursor >= bytes.len() || matches!(bytes[cursor], b'\n' | b'\r') {
        return true;
    }
    if bytes.get(cursor) == Some(&b']')
        && classify_wikidot_right_bracket_and_advance_text_tokens(
            bytes,
            cursor,
            bytes.len(),
            &mut lookahead_tokens,
        )
        .0
    {
        return true;
    }
    let key_start = cursor;
    while bytes
        .get(cursor)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        cursor += 1;
    }
    if cursor == key_start {
        return false;
    }
    if lookahead_tokens.advance_and_contains(key_start) {
        return false;
    }
    while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        cursor += 1;
    }
    bytes.get(cursor) == Some(&b'=') && !lookahead_tokens.advance_and_contains(cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_only_scan_matches_full_tokenization_at_identifier_and_url_boundaries() {
        for prefix in [
            "",
            "a",
            "2",
            "_",
            "漢",
            "http://one/",
            ":https://foo[",
            "mailto:",
            "http://://",
        ] {
            for url in [
                "http://a",
                "https://b",
                "ftp://c",
                "mailto:d",
                "https://",
                "mailto:",
                "HTTPS://abc",
            ] {
                let text = format!("{prefix}{url} https://foo\n'ftp://二' [[mailto:hi]]");
                assert_eq!(
                    super::TextTokenIndex::scan(&text).ranges,
                    super::TextTokenIndex::scan_urls_and_emails(&text).ranges,
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn unicode_trimmed_tag_names_keep_the_consumed_name_end() {
        for (source, positional, whole_head_value) in [
            ("[[user\u{a0} alice]]", false, true),
            ("[[*user\u{a0} alice]]", false, true),
            ("[[image\u{a0} source]]", true, false),
        ] {
            let (actual_positional, _, actual_whole_head_value, name_end) =
                wikidot_tag_argument_shape(source.as_bytes(), 0);

            assert_eq!(actual_positional, positional, "{source:?}");
            assert_eq!(actual_whole_head_value, whole_head_value, "{source:?}");
            assert_eq!(name_end, source.find(' ').unwrap(), "{source:?}");
        }
    }

    #[test]
    fn many_urls_in_a_long_page_index_in_linear_time() {
        let source =
            "see https://scp-wiki.wikidot.com/scp-173 and ü日本\n".repeat(32_768);
        ftml::reset_work();
        ftml::work::observe_input(source.len());
        let index = TextTokenIndex::new(&source);

        assert_eq!(index.ranges.len(), 32_768);
        assert_eq!(
            &source[index.ranges[1].clone()],
            "https://scp-wiki.wikidot.com/scp-173",
        );
        assert!(
            ftml::work_within_linear_bound(256, 4096),
            "work {} exceeded linear bound for {} input bytes",
            ftml::work_units(),
            ftml::input_bytes(),
        );
    }

    #[test]
    fn text_token_ranges_match_pinned_url_and_email_scans() {
        let source = concat!(
            "foo@bar.example@@x ",
            "foo@bar.example$]] ",
            "foo@bar.example--] ",
            "foo@bar.example@<x ",
            "https://e.test/a@@b ",
            "https://e.test/a$]] ",
            "https://e.test/a--] ",
            "https://e.test/a@<b",
        );
        let cursor = TextTokenCursor::new(source);
        let ranges = [
            0..15,
            19..34,
            38..55,
            57..72,
            76..92,
            96..113,
            116..134,
            136..155,
        ]
        .into_iter()
        .collect::<Vec<_>>();

        assert_eq!(cursor.ranges.as_ref(), ranges.as_slice());
    }

    #[test]
    fn failed_email_suffix_scans_stay_linear_before_list_pages() {
        const SEGMENTS: usize = 8_192;
        for suffix in ["", "\n@"] {
            let source = format!(
                "{}[[module ListPages name=\"live\"]]body[[/module]]{suffix}",
                "a!".repeat(SEGMENTS),
            );
            let list_pages_start = source.find("[[module ListPages").unwrap();

            EMAIL_SCAN_BYTES_EXAMINED.with(|total| total.set(0));
            let index = super::super::LiteralRegionIndex::new_list_pages_syntax(&source);
            let examined = EMAIL_SCAN_BYTES_EXAMINED.with(Cell::get);

            assert!(!index.contains(list_pages_start));
            assert!(
                examined >= SEGMENTS,
                "instrumentation did not observe the dense suffix"
            );
            assert!(
                examined <= source.len() * 2,
                "email scans examined {examined} bytes for a {}-byte source",
                source.len(),
            );
        }
    }

    #[test]
    fn repeated_brackets_follow_pinned_right_link_precedence() {
        assert_eq!(right_bracket_token(b"]]", 0, 2), (true, 2));
        assert_eq!(right_bracket_token(b"]]]", 0, 3), (false, 3));
        assert_eq!(right_bracket_token(b"]]]]", 0, 4), (false, 3));

        let six = b"]]]]]]";
        assert_eq!(right_bracket_token(six, 0, six.len()), (false, 3));
        assert_eq!(right_bracket_token(six, 3, six.len()), (false, 1));
        assert_eq!(right_bracket_token(six, 4, six.len()), (true, 2));

        let triple_function = b"[[[#if true";
        let (block_start, run_end) = left_block_start_in_run(triple_function, 0);
        assert_eq!(block_start, None);
        assert_eq!(
            rollback_start_in_left_run(triple_function, 0, block_start, run_end,),
            Some(1),
        );
    }

    #[test]
    fn block_close_search_is_ascii_insensitive_and_skips_right_links() {
        let source = "λ [[/code]]] ignored [[/CoDe]] live";
        let expected = source.rfind("[[/CoDe]]").unwrap();

        assert_eq!(
            find_block_close(source, 0, source.len(), "[[/code]]"),
            Some(expected)
        );
    }

    #[test]
    fn trailing_horizontal_whitespace_before_newline_ends_double_quoted_argument() {
        let list_pages = "[[module ListPages\nname=\"a\" \n]]\nq\n[[/module]]";
        let css = "[[module CSS\nshow=\"a\"\t\r\n]]\nbody\n[[/module]]";
        for source in [list_pages, css] {
            let mut cursor = TextTokenCursor::new(source);
            let head = scan_wikidot_tag(
                source.as_bytes(),
                0,
                source.len(),
                true,
                false,
                &mut cursor,
            );
            assert!(
                matches!(head, WikidotTagScan::Complete(_)),
                "{source:?} => {head:?}",
            );
        }
    }

    fn scan_strict(source: &str) -> WikidotTagScan {
        scan_wikidot_tag(
            source.as_bytes(),
            0,
            source.len(),
            true,
            true,
            &mut TextTokenCursor::new(source),
        )
    }

    #[test]
    fn strict_tag_scans_accept_bare_image_links() {
        for (source, expected) in [
            ("[[image a.png link=/x]]", WikidotTagScan::Complete(23)),
            ("[[image a.png link=/x]y]]", WikidotTagScan::Complete(25)),
            (
                "[[image a.png link= /x alt=\"b\"]]",
                WikidotTagScan::Complete(32),
            ),
            (
                "[[image a.png link=/x alt=b\n]]",
                WikidotTagScan::Malformed { resume: 28 },
            ),
            ("[[image a.png link=/x", WikidotTagScan::Unclosed),
            (
                "[[image a.png link=mailto:a\u{1}b\tc]]",
                WikidotTagScan::Complete(33),
            ),
            ("[[image a=b.png link=/x]]", WikidotTagScan::Complete(25)),
            ("[[image a.png link=]]]x]]", WikidotTagScan::Complete(25)),
            ("[[div a=b\n]]", WikidotTagScan::Malformed { resume: 10 }),
        ] {
            assert_eq!(scan_strict(source), expected, "{source:?}");
        }
    }

    #[test]
    fn tag_scans_outside_a_block_opener_and_whole_value_heads() {
        for (source, expected) in [
            ("[[[div]]", WikidotTagScan::Malformed { resume: 3 }),
            ("[[size a]]", WikidotTagScan::Complete(10)),
            ("[[size a", WikidotTagScan::Unclosed),
            ("[[size a\nb]]", WikidotTagScan::Malformed { resume: 9 }),
        ] {
            assert_eq!(scan_strict(source), expected, "{source:?}");
        }
    }

    #[test]
    fn math_closers_look_back_past_comments_links_and_closed_math() {
        for (source, closes) in [
            ("$]]", true),
            ("$]]]", false),
            ("$]]]]", true),
            ("[[$ a $]]]", true),
            ("[!-- [[$ --] $]]]", false),
            ("[!-- [[$ $]]]", true),
            ("[[[$ $]]]", false),
            ("[[$ a $]] $]]]", false),
        ] {
            let start = source.rfind("$]]").unwrap();
            assert_eq!(
                math_dollar_closes(source.as_bytes(), start),
                closes,
                "{source}"
            );
        }
    }

    #[test]
    fn names_stop_at_invalid_bytes_and_at_the_length_limit() {
        let none = |cursor| (None, cursor);
        assert_eq!(wikidot_trimmed_name(b"\xffcode]]", 0), none(0));
        assert_eq!(wikidot_trimmed_name(b"co\xff]]", 0), none(2));
        assert_eq!(wikidot_trimmed_name(b"code\x0b\xff]]", 0), none(5));
        assert_eq!(wikidot_trimmed_name(&[b'a'; 25], 0), none(25));
        assert_eq!(
            wikidot_trimmed_name(&[b'a'; 24], 0),
            (Some(&[b'a'; 24][..]), 24)
        );
        assert_eq!(
            wikidot_trimmed_name("\u{1f427}]]".as_bytes(), 0),
            (Some("\u{1f427}".as_bytes()), 4)
        );
        assert_eq!(wikidot_trimmed_name(b"\xf0\x9f]]", 0), none(0));
    }

    #[test]
    fn a_delimiter_owned_by_a_text_token_is_not_found() {
        let source = "https://e.test/a$]]b $]]";
        let find = |end| {
            find_token_unowned_delimiter(
                source,
                0,
                end,
                "$]]",
                &mut TextTokenCursor::new(source),
            )
        };
        assert_eq!(find(source.len()), Some(21));
        assert_eq!(find(20), None);
    }

    #[test]
    fn a_quote_followed_by_a_text_token_does_not_end_its_argument() {
        let source = "\" mailto:a=";
        assert!(!double_quote_ends_wikidot_argument(
            source.as_bytes(),
            0,
            &TextTokenCursor::new(source),
        ));
        let source = "\" title=";
        assert!(double_quote_ends_wikidot_argument(
            source.as_bytes(),
            0,
            &TextTokenCursor::new(source),
        ));
    }

    #[test]
    fn an_equals_sign_inside_a_positional_value_is_not_an_argument() {
        let source = "[[image a=b.png link=c]]";
        let scan = WikidotTagArgumentScan::new(
            source.as_bytes(),
            0,
            &mut TextTokenCursor::new(source),
        );
        let classify = |equals| scan.classify(source.as_bytes(), equals, equals + 1);
        assert_eq!(classify(9), WikidotArgumentValueKind::Accepted);
        assert_eq!(classify(20), WikidotArgumentValueKind::BareImageLink);
    }

    #[test]
    fn quotes_and_tabs_never_belong_to_a_text_token() {
        for source in [
            "https://e.test/a\"b",
            "https://e.test/a'b",
            "https://e.test/a\tb",
            "mailto:foo@bar.example\"b",
            "foo@bar.example'b",
            "foo@bar.example\tb",
        ] {
            let mut tokens = TextTokenCursor::new(source);
            assert!(tokens.advance_and_contains(0), "{source:?}");
            let end = source.len() - 2;
            assert!(!tokens.advance_and_contains(end), "{source:?}");
        }
    }

    #[test]
    fn text_token_cursor_advance_to_counts_each_skipped_range() {
        let source = "https://one.test/ https://two.test/ tail";
        let mut tokens = TextTokenCursor::new(source);
        assert_eq!(tokens.advances(), 0);
        tokens.advance_to(source.find("tail").unwrap());
        assert_eq!(tokens.advances(), 2);
        tokens.advance_to(source.len());
        assert_eq!(tokens.advances(), 2);
    }
}
