use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

use ftml::tree::VariableMap;
use regex::Regex;
use uuid::Uuid;

static INCLUDE_OPEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\[\[[ \t\n]*include"#).unwrap());
static ATTACHMENT_MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"__wj_attachment_[0-9a-f]{32}__"#).unwrap());
const MAX_ATTACHMENT_DIRECTIVE_NESTING: usize = 64;
const MAX_FOLDED_INCLUDE_VARIABLE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct WikidotIncludeArgument<'a> {
    pub raw_key: &'a str,
    pub value: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentOwner {
    pub site_slug: String,
    pub page_slug: String,
}

pub type AttachmentVariableOwners = HashMap<String, AttachmentOwner>;

#[derive(Debug, Default)]
pub struct AttachmentProvenanceRegistry {
    entries: HashMap<String, AttachmentProvenanceEntry>,
}

#[derive(Debug)]
struct AttachmentProvenanceEntry {
    value: String,
    restore_value: String,
    owner: AttachmentOwner,
}

impl AttachmentProvenanceRegistry {
    pub fn issue(
        &mut self,
        value: &str,
        restore_value: String,
        owner: &AttachmentOwner,
    ) -> String {
        let marker = format!("__wj_attachment_{}__", Uuid::new_v4().simple());
        self.entries.insert(
            marker.clone(),
            AttachmentProvenanceEntry {
                value: value.to_owned(),
                restore_value,
                owner: owner.clone(),
            },
        );
        marker
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn decode(&self, value: &str) -> Option<(&String, &AttachmentOwner)> {
        self.entries
            .get(value.trim())
            .map(|entry| (&entry.value, &entry.owner))
    }

    pub fn restore_unresolved(&mut self, source: &mut String) {
        if self.entries.is_empty() {
            return;
        }
        if ATTACHMENT_MARKER.is_match(source) {
            *source = ATTACHMENT_MARKER
                .replace_all(source, |matched: &regex::Captures<'_>| {
                    let marker = matched.get(0).expect("whole marker match").as_str();
                    self.entries.get(marker).map_or_else(
                        || marker.to_owned(),
                        |entry| entry.restore_value.clone(),
                    )
                })
                .into_owned();
        }
        self.entries.clear();
    }
}

pub fn fold_include_attachment_variables(
    arguments: &[(&str, &str, &AttachmentOwner)],
) -> (VariableMap<'static>, AttachmentVariableOwners) {
    fold_include_attachment_variables_with_limit(
        arguments,
        MAX_FOLDED_INCLUDE_VARIABLE_BYTES,
    )
}

fn fold_include_attachment_variables_with_limit(
    arguments: &[(&str, &str, &AttachmentOwner)],
    max_bytes: usize,
) -> (VariableMap<'static>, AttachmentVariableOwners) {
    let mut folded_variables = VariableMap::new();
    let mut folded_owners = AttachmentVariableOwners::new();
    let mut seen = HashSet::with_capacity(arguments.len());

    for (first_index, (key, _, _)) in arguments.iter().enumerate() {
        if !seen.insert(*key) {
            continue;
        }
        let mut current = format!("{{${key}}}");
        let mut owner: Option<&AttachmentOwner> = None;
        for (arg_key, arg_value, arg_owner) in &arguments[first_index..] {
            if !current.contains("{$") {
                break;
            }
            let exact = current.len() == arg_key.len() + 3
                && current.starts_with("{$")
                && current.ends_with('}')
                && &current[2..current.len() - 1] == *arg_key;
            if exact {
                if *arg_value != current {
                    current = (*arg_value).to_owned();
                    owner = Some(*arg_owner);
                }
                continue;
            }
            let placeholder = format!("{{${arg_key}}}");
            let occurrences = current.matches(&placeholder).count();
            if occurrences == 0 {
                continue;
            }
            let projected = current
                .len()
                .saturating_sub(occurrences.saturating_mul(placeholder.len()))
                .saturating_add(occurrences.saturating_mul(arg_value.len()));
            if projected > max_bytes {
                owner = None;
                break;
            }
            current = current.replace(&placeholder, arg_value);
        }
        if let Some(owner) = owner {
            folded_variables.insert(Cow::Owned((*key).to_owned()), Cow::Owned(current));
            folded_owners.insert((*key).to_owned(), owner.clone());
        }
    }

    (folded_variables, folded_owners)
}

pub fn semantic_attachment_value(value: &str) -> Option<&str> {
    let value = value.trim();
    let first = value.as_bytes().first().copied();
    let last = value.as_bytes().last().copied();
    let starts_quote = first.is_some_and(|byte| matches!(byte, b'"' | b'\''));
    let ends_quote = last.is_some_and(|byte| matches!(byte, b'"' | b'\''));

    match (starts_quote, ends_quote) {
        (false, false) => Some(value),
        (true, true)
            if value.len() >= 2 && first == last && !terminal_quote_is_escaped(value) =>
        {
            Some(&value[1..value.len() - 1])
        }
        _ => None,
    }
}

pub fn wikidot_include_directive_ranges(source: &str) -> Vec<Range<usize>> {
    wikidot_include_directive_ranges_with_work(source).0
}

pub fn wikidot_include_directive_ranges_with_work(
    source: &str,
) -> (Vec<Range<usize>>, usize) {
    let mut work = source.len();
    let mut cache = DirectiveScanCache::default();
    let opens = collect_include_opens(source, &mut cache, &mut work);
    if opens.is_empty() {
        return (Vec::new(), work);
    }
    work = work.saturating_add(source.len().saturating_mul(3));
    let next_close = next_delimiter_offsets(source, b"]]");
    let next_non_plain = next_non_plain_directive_offsets(source);
    let double_open_prefix = double_open_prefix_counts(source);
    let mut ranges = Vec::new();
    let mut open_index = 0;
    let mut search_start = 0;
    let mut recovery_line = IncludeRecoveryLine::default();
    while open_index < opens.len() {
        let (whole_start, body_start) = opens[open_index];
        open_index += 1;
        work += 1;
        if whole_start >= search_start {
            let next_open = opens.get(open_index).map(|open| open.0);
            let recovery_start = next_open.filter(|&next| {
                recovery_line.is_recovery_target(source, next, &mut work)
            });
            let scan_limit = recovery_start.unwrap_or(source.len());
            let found_end = if next_close[body_start] >= scan_limit
                || (next_non_plain[body_start] >= next_close[body_start]
                    && double_open_prefix[next_close[body_start]]
                        - double_open_prefix[body_start]
                        >= MAX_ATTACHMENT_DIRECTIVE_NESTING)
            {
                work += 1;
                None
            } else {
                let (scan, scanned) = cache.scan(
                    source,
                    body_start,
                    scan_limit,
                    recovery_start.is_none() && next_open.is_some(),
                );
                work += scanned;
                match scan {
                    DirectiveEndScan::Found(whole_end) => Some(whole_end),
                    _ => None,
                }
            };
            if let Some(whole_end) = found_end {
                ranges.push(whole_start..whole_end);
                search_start = whole_end;
            } else if let Some(start) = recovery_start {
                search_start = start;
            } else if let Some(line_end) = source[body_start..].find('\n') {
                work += line_end + 1;
                search_start = body_start + line_end + 1;
            } else {
                work += source.len() - body_start;
                search_start = source.len();
            }
        }
    }
    (ranges, work)
}

fn next_delimiter_offsets(source: &str, delimiter: &[u8]) -> Vec<usize> {
    let bytes = source.as_bytes();
    let mut next = vec![source.len(); source.len() + 1];
    for index in (0..source.len()).rev() {
        next[index] = if bytes[index..].starts_with(delimiter) {
            index
        } else {
            next[index + 1]
        };
    }
    next
}

fn next_non_plain_directive_offsets(source: &str) -> Vec<usize> {
    let bytes = source.as_bytes();
    let mut next = vec![source.len(); source.len() + 1];
    for index in (0..source.len()).rev() {
        let starts_pair = bytes[index] == b'[' && bytes.get(index + 1) == Some(&b'[');
        let continues_pair = include_continues_double_open(bytes, index);
        let triple_open = starts_pair && bytes.get(index + 2) == Some(&b'[');
        let non_plain = matches!(bytes[index], b'"' | b'\'')
            || triple_open
            || (bytes[index] == b'[' && !starts_pair && !continues_pair);
        next[index] = if non_plain { index } else { next[index + 1] };
    }
    next
}

fn double_open_prefix_counts(source: &str) -> Vec<usize> {
    let bytes = source.as_bytes();
    let mut prefix = vec![0; source.len() + 1];
    for index in 0..source.len() {
        prefix[index + 1] = prefix[index]
            + usize::from(bytes[index] == b'[' && bytes.get(index + 1) == Some(&b'['));
    }
    prefix
}

fn collect_include_opens(
    source: &str,
    cache: &mut DirectiveScanCache,
    work: &mut usize,
) -> Vec<(usize, usize)> {
    let mut opens = Vec::new();
    let mut search = 0;
    while let Some(head) = INCLUDE_OPEN.find_at(source, search) {
        *work += 1;
        search = head.end();
        loop {
            let space_count = source.as_bytes()[search..]
                .iter()
                .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
                .count();
            *work += space_count + 1;
            search += space_count;
            if !source[search..].starts_with("[!--") {
                break;
            }
            let Some(end) = delimited_end(
                source,
                search + 4,
                source.len(),
                "--]",
                Some(&mut cache.comment),
                work,
            ) else {
                break;
            };
            search = end;
        }
        if search > head.end() {
            opens.push((head.start(), search));
        }
    }
    opens
}

fn include_continues_double_open(bytes: &[u8], index: usize) -> bool {
    index > 0 && bytes[index] == b'[' && bytes[index - 1] == b'['
}

#[derive(Default)]
struct IncludeRecoveryLine {
    scanned_to: usize,
    last_newline: Option<usize>,
    last_non_whitespace: Option<usize>,
}

impl IncludeRecoveryLine {
    fn is_recovery_target(
        &mut self,
        source: &str,
        start: usize,
        work: &mut usize,
    ) -> bool {
        for (relative, character) in source[self.scanned_to..start].char_indices() {
            let offset = self.scanned_to + relative;
            if character == '\n' {
                self.last_newline = Some(offset);
            } else if !character.is_whitespace() {
                self.last_non_whitespace = Some(offset);
            }
        }
        *work += start - self.scanned_to;
        self.scanned_to = start;
        self.last_newline.is_some_and(|newline| {
            self.last_non_whitespace
                .is_none_or(|non_whitespace| non_whitespace < newline)
        })
    }
}

#[derive(Default)]
struct DirectiveScanCache {
    comment: Option<Vec<usize>>,
    triple_bracket: Option<Vec<usize>>,
    single_bracket: Option<Vec<usize>>,
    track_failure: bool,
    path: Vec<(usize, u64)>,
    failed_depths: HashMap<usize, u64>,
}

impl DirectiveScanCache {
    fn scan(
        &mut self,
        source: &str,
        start: usize,
        limit: usize,
        track_failure: bool,
    ) -> (DirectiveEndScan, usize) {
        self.track_failure = track_failure;
        let (result, mut work) = find_wikidot_directive_end_with_value_quote_policy(
            source,
            start,
            limit,
            false,
            Some(self),
        );
        if matches!(result, DirectiveEndScan::Found(_)) {
            self.path.clear();
        } else {
            work += self.path.len();
            for (offset, depth) in self.path.drain(..) {
                *self.failed_depths.entry(offset).or_default() |= depth;
            }
        }
        (result, work)
    }

    fn revisit_failed_state(&mut self, offset: usize, depth: usize) -> bool {
        let depth = 1 << (depth - 1);
        if self
            .failed_depths
            .get(&offset)
            .is_some_and(|&failed| failed & depth != 0)
        {
            return true;
        }
        self.path.push((offset, depth));
        false
    }
}

fn delimited_end(
    source: &str,
    offset: usize,
    limit: usize,
    delimiter: &str,
    next_offsets: Option<&mut Option<Vec<usize>>>,
    work: &mut usize,
) -> Option<usize> {
    if let Some(next_offsets) = next_offsets {
        let next = next_offsets.get_or_insert_with(|| {
            *work += source.len();
            next_delimiter_offsets(source, delimiter.as_bytes())
        });
        *work += 1;
        let end = next[offset] + delimiter.len();
        return (end <= limit).then_some(end);
    }
    let end = source[offset..limit]
        .find(delimiter)
        .map(|start| offset + start + delimiter.len());
    *work += end.unwrap_or(limit) - offset;
    end
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DirectiveEndScan {
    Found(usize),
    UnterminatedQuote,
    NotFound,
}

pub fn find_wikidot_directive_end(
    source: &str,
    offset: usize,
    scan_limit: usize,
) -> DirectiveEndScan {
    find_wikidot_directive_end_with_value_quote_policy(
        source, offset, scan_limit, false, None,
    )
    .0
}

pub fn find_wikidot_image_block_directive_end(
    source: &str,
    offset: usize,
    scan_limit: usize,
) -> DirectiveEndScan {
    find_wikidot_directive_end_with_value_quote_policy(
        source, offset, scan_limit, true, None,
    )
    .0
}

fn find_wikidot_directive_end_with_value_quote_policy(
    source: &str,
    mut offset: usize,
    scan_limit: usize,
    only_quote_argument_values: bool,
    mut cache: Option<&mut DirectiveScanCache>,
) -> (DirectiveEndScan, usize) {
    let bytes = source.as_bytes();
    let start = offset;
    let mut quote = None;
    let mut escaped = false;
    let mut depth = 1usize;
    let mut work = 0usize;
    while offset < scan_limit {
        work += 1;
        if let Some(expected) = quote {
            if bytes[offset] == b'\n' {
                return (DirectiveEndScan::UnterminatedQuote, work);
            }
            if bytes[offset] == expected && !escaped {
                quote = None;
            }
            escaped = bytes[offset] == b'\\' && !escaped;
            offset = advance_one_char(source, offset);
            continue;
        }
        if let Some(cache) = cache.as_deref_mut().filter(|cache| cache.track_failure)
            && (offset == start
                || matches!(bytes[offset], b'[' | b']' | b'"' | b'\'')
                || matches!(bytes[offset - 1], b'[' | b']' | b'"' | b'\''))
        {
            work += 1;
            if cache.revisit_failed_state(offset, depth) {
                return (DirectiveEndScan::NotFound, work);
            }
        }

        if matches!(bytes[offset], b'"' | b'\'')
            && (!only_quote_argument_values
                || quote_starts_argument_value(source, offset))
        {
            quote = Some(bytes[offset]);
            offset += 1;
        } else if offset + 4 <= scan_limit
            && source[offset..scan_limit].starts_with("[!--")
        {
            let Some(end) = delimited_end(
                source,
                offset + 4,
                scan_limit,
                "--]",
                cache.as_deref_mut().map(|cache| &mut cache.comment),
                &mut work,
            ) else {
                return (DirectiveEndScan::NotFound, work);
            };
            offset = end;
        } else if offset + 3 <= scan_limit
            && source[offset..scan_limit].starts_with("[[[")
        {
            let Some(end) = delimited_end(
                source,
                offset + 3,
                scan_limit,
                "]]]",
                cache.as_deref_mut().map(|cache| &mut cache.triple_bracket),
                &mut work,
            ) else {
                return (DirectiveEndScan::NotFound, work);
            };
            offset = end;
        } else if offset + 2 <= scan_limit && source[offset..scan_limit].starts_with("[[")
        {
            depth += 1;
            if depth > MAX_ATTACHMENT_DIRECTIVE_NESTING {
                return (DirectiveEndScan::NotFound, work);
            }
            offset += 2;
        } else if source[offset..].starts_with("]]") {
            if offset + 2 > scan_limit {
                return (DirectiveEndScan::NotFound, work);
            }
            depth -= 1;
            offset += 2;
            if depth == 0 {
                return (DirectiveEndScan::Found(offset), work);
            }
        } else if bytes[offset] == b'[' {
            let Some(end) = delimited_end(
                source,
                offset + 1,
                scan_limit,
                "]",
                cache.as_deref_mut().map(|cache| &mut cache.single_bracket),
                &mut work,
            ) else {
                return (DirectiveEndScan::NotFound, work);
            };
            offset = end;
        } else {
            offset = advance_one_char(source, offset);
        }
    }
    if quote.is_some() {
        (DirectiveEndScan::UnterminatedQuote, work)
    } else {
        (DirectiveEndScan::NotFound, work)
    }
}

pub fn parse_wikidot_include_argument(
    segment: &str,
) -> Option<WikidotIncludeArgument<'_>> {
    let mut offset = skip_include_space(segment, 0);
    let key_start = offset;
    while offset < segment.len()
        && (segment.as_bytes()[offset].is_ascii_alphanumeric()
            || matches!(segment.as_bytes()[offset], b'_' | b'-'))
    {
        offset += 1;
    }
    if key_start == offset {
        return None;
    }
    let raw_key = &segment[key_start..offset];
    offset = skip_include_space(segment, offset);
    if segment.as_bytes().get(offset) != Some(&b'=') {
        return None;
    }
    offset = skip_include_space(segment, offset + 1);
    let value_start = offset;
    let value_end = trim_include_space_end(segment, value_start)?;
    Some(WikidotIncludeArgument {
        raw_key,
        value: &segment[value_start..value_end],
    })
}

pub fn wikidot_include_segment_is_space(segment: &str) -> bool {
    skip_include_space(segment, 0) == segment.len()
}

fn skip_include_space(source: &str, mut offset: usize) -> usize {
    loop {
        offset = skip_ascii_whitespace(source, offset);
        if !source[offset..].starts_with("[!--") {
            return offset;
        }
        let Some(close) = source[offset + 4..].find("--]") else {
            return offset;
        };
        offset += 4 + close + 3;
    }
}

fn trim_include_space_end(source: &str, minimum: usize) -> Option<usize> {
    let mut offset = minimum;
    let mut semantic_end = minimum;
    while offset < source.len() {
        if source.as_bytes()[offset].is_ascii_whitespace() {
            offset += 1;
        } else if source[offset..].starts_with("[!--") {
            let close = source[offset + 4..].find("--]")?;
            offset += 4 + close + 3;
        } else {
            offset = advance_one_char(source, offset);
            semantic_end = offset;
        }
    }
    Some(semantic_end)
}

pub fn split_wikidot_image_block_argument_segments(source: &str) -> Option<Vec<&str>> {
    split_wikidot_argument_segments_with_value_quote_policy(source, true)
}

fn split_wikidot_argument_segments_with_value_quote_policy(
    source: &str,
    only_quote_argument_values: bool,
) -> Option<Vec<&str>> {
    let mut segments = Vec::new();
    let mut segment_start = 0;
    while let Some(segment_end) =
        next_top_level_pipe(source, segment_start, only_quote_argument_values)?
    {
        segments.push(&source[segment_start..segment_end]);
        segment_start = segment_end + 1;
    }
    segments.push(&source[segment_start..]);
    Some(segments)
}

fn next_top_level_pipe(
    source: &str,
    mut offset: usize,
    only_quote_argument_values: bool,
) -> Option<Option<usize>> {
    let bytes = source.as_bytes();
    let mut quote = None;
    while offset < bytes.len() {
        if let Some(expected) = quote {
            if bytes[offset] == expected && !quote_is_escaped_at(source, offset) {
                quote = None;
            }
            offset = advance_one_char(source, offset);
            continue;
        }
        if matches!(bytes[offset], b'"' | b'\'')
            && (!only_quote_argument_values
                || quote_starts_argument_value(source, offset))
        {
            quote = Some(bytes[offset]);
            offset += 1;
        } else if source[offset..].starts_with("[!--") {
            let close = source[offset + 4..].find("--]")?;
            offset += 4 + close + 3;
        } else if source[offset..].starts_with("[[[") {
            let close = source[offset + 3..].find("]]]")?;
            offset += 3 + close + 3;
        } else if source[offset..].starts_with("[[") {
            let scan = find_wikidot_directive_end_with_value_quote_policy(
                source,
                offset + 2,
                source.len(),
                only_quote_argument_values,
                None,
            );
            if let DirectiveEndScan::Found(directive_end) = scan.0 {
                offset = directive_end;
            } else {
                return None;
            }
        } else if bytes[offset] == b'[' {
            let close = source[offset + 1..].find(']')?;
            offset += 1 + close + 1;
        } else if bytes[offset] == b'|' {
            return Some(Some(offset));
        } else {
            offset = advance_one_char(source, offset);
        }
    }
    Some(None)
}

fn quote_starts_argument_value(source: &str, offset: usize) -> bool {
    let bytes = source.as_bytes();
    let mut previous = offset;
    while previous > 0 && bytes[previous - 1].is_ascii_whitespace() {
        previous -= 1;
    }
    previous > 0 && bytes[previous - 1] == b'='
}

fn skip_ascii_whitespace(source: &str, mut offset: usize) -> usize {
    while offset < source.len() && source.as_bytes()[offset].is_ascii_whitespace() {
        offset += 1;
    }
    offset
}

fn advance_one_char(source: &str, offset: usize) -> usize {
    offset
        + source[offset..]
            .chars()
            .next()
            .expect("offset is inside source")
            .len_utf8()
}

fn quote_is_escaped_at(source: &str, quote: usize) -> bool {
    source.as_bytes()[..quote]
        .iter()
        .rev()
        .take_while(|byte| **byte == b'\\')
        .count()
        % 2
        == 1
}

fn terminal_quote_is_escaped(value: &str) -> bool {
    value.as_bytes()[..value.len() - 1]
        .iter()
        .rev()
        .take_while(|byte| **byte == b'\\')
        .count()
        % 2
        == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_block_argument_scanning_keeps_apostrophes_and_quoted_delimiters_distinct() {
        let arguments = r#"caption="quoted | closer" | next=Researcher O'Conner|"#;
        assert_eq!(
            split_wikidot_image_block_argument_segments(arguments),
            Some(vec![
                r#"caption="quoted | closer" "#,
                " next=Researcher O'Conner",
                "",
            ]),
        );

        let closed = r#"[[include component:image-block caption="quoted ]] | closer" | width=100%]]"#;
        assert_eq!(
            find_wikidot_image_block_directive_end(
                closed,
                "[[include component:image-block ".len(),
                closed.len(),
            ),
            DirectiveEndScan::Found(closed.len()),
        );

        let unclosed = r#"[[include component:image-block caption="unclosed ]]"#;
        assert_eq!(
            find_wikidot_image_block_directive_end(
                unclosed,
                "[[include component:image-block ".len(),
                unclosed.len(),
            ),
            DirectiveEndScan::UnterminatedQuote,
        );
    }

    #[test]
    fn image_block_directive_end_unterminated_quote_cannot_pair_with_later_lines() {
        let crossed = concat!(
            "[[include component:image-block name=a.png|link=\"https://example.com/a.png|width=100%]]\n",
            "[[/collapsible]]\n",
            "[[[some-page|Label \"Quoted\" title]]]\n",
        );
        assert_eq!(
            find_wikidot_image_block_directive_end(
                crossed,
                "[[include component:image-block ".len(),
                crossed.len(),
            ),
            DirectiveEndScan::UnterminatedQuote,
        );

        let multiline = concat!(
            "[[include component:image-block\n",
            "caption=\"quoted ]] | closer\" |\n",
            "width=100%]]\n",
        );
        assert_eq!(
            find_wikidot_image_block_directive_end(
                multiline,
                "[[include component:image-block ".len(),
                multiline.len(),
            ),
            DirectiveEndScan::Found(multiline.len() - 1),
        );
    }

    #[test]
    fn mismatched_or_escaped_value_quotes_have_no_semantic_value() {
        for value in [
            r#""one-sided.png"#,
            r#"one-sided.png""#,
            r#""mismatched.png'"#,
            r#"'mismatched.png""#,
            r#""escaped.png\""#,
            r#"'escaped.png\'"#,
        ] {
            assert_eq!(semantic_attachment_value(value), None, "value={value:?}");
        }
        assert_eq!(semantic_attachment_value(" bare.png "), Some("bare.png"));
        assert_eq!(
            semantic_attachment_value("'two words.png'"),
            Some("two words.png")
        );
    }

    #[test]
    fn include_ranges_scan_nested_values_and_recover_after_malformed_heads() {
        let ranges = |source: &str| {
            wikidot_include_directive_ranges(source)
                .into_iter()
                .map(|range| source[range].to_owned())
                .collect::<Vec<_>>()
        };
        let child = concat!(
            "[[include child | caption=\"quoted ]] | closer\" | ",
            "nested=[[[page|日本語 label]]] | exact={$asset}]]",
        );
        let commented =
            "[[include\n[!-- gap ]] --]\nchild | a=[[span]]x[[/span]] | b=y]]";
        let source = format!(
            "[[include broken | value=\"unterminated\n{child}\n{commented}\ntail",
        );
        assert_eq!(ranges(&source), [child, commented]);

        for broken in [
            "[[[unterminated".to_owned(),
            "[a".repeat(10_000),
            "[[".repeat(65),
        ] {
            let source = format!(
                "[[include broken | value={broken}\n[[include child]]\n[[include last | v={broken}",
            );
            assert_eq!(ranges(&source), ["[[include child]]"]);
        }
    }

    #[test]
    fn provenance_registry_restores_only_the_markers_it_issued() {
        let owner = AttachmentOwner {
            site_slug: "site".into(),
            page_slug: "page".into(),
        };
        let mut registry = AttachmentProvenanceRegistry::default();
        let marker = registry.issue("hidden.png", "hidden.png ".to_owned(), &owner);
        assert_eq!(
            registry.decode(&marker),
            Some((&"hidden.png".to_owned(), &owner)),
        );
        let foreign = "__wj_attachment_00000000000000000000000000000000__";
        let mut source = format!("before {marker} after {foreign}");
        registry.restore_unresolved(&mut source);
        assert_eq!(source, format!("before hidden.png  after {foreign}"));
        assert_eq!(registry.entry_count(), 0);
    }

    #[test]
    fn fold_include_attachment_variables_follows_ordered_argument_semantics() {
        let owner_a = AttachmentOwner {
            site_slug: "site-a".into(),
            page_slug: "page-a".into(),
        };
        let owner_b = AttachmentOwner {
            site_slug: "site-b".into(),
            page_slug: "page-b".into(),
        };

        let (vars, owners) = fold_include_attachment_variables(&[
            ("v", "{$v}", &owner_a),
            ("v", "false", &owner_b),
        ]);
        assert_eq!(vars.get("v").map(Cow::as_ref), Some("false"));
        assert_eq!(owners.get("v"), Some(&owner_b));

        let (vars, owners) = fold_include_attachment_variables(&[
            ("v", "first", &owner_a),
            ("v", "second", &owner_b),
        ]);
        assert_eq!(vars.get("v").map(Cow::as_ref), Some("first"));
        assert_eq!(owners.get("v"), Some(&owner_a));

        let (vars, owners) =
            fold_include_attachment_variables(&[("v", "{$v}", &owner_a)]);
        assert!(vars.is_empty());
        assert!(owners.is_empty());

        let (vars, owners) = fold_include_attachment_variables(&[
            ("v", "{$v}", &owner_a),
            ("w", "other", &owner_a),
            ("v", "fallback", &owner_b),
        ]);
        assert_eq!(vars.get("v").map(Cow::as_ref), Some("fallback"));
        assert_eq!(owners.get("v"), Some(&owner_b));

        let (vars, owners) = fold_include_attachment_variables(&[
            ("a", "{$b}", &owner_a),
            ("b", "leaf.png", &owner_b),
        ]);
        assert_eq!(vars.get("a").map(Cow::as_ref), Some("leaf.png"));
        assert_eq!(owners.get("a"), Some(&owner_b));

        let (vars, owners) = fold_include_attachment_variables(&[
            ("a", "prefix-{$b}", &owner_a),
            ("b", "tail", &owner_b),
        ]);
        assert_eq!(vars.get("a").map(Cow::as_ref), Some("prefix-tail"));
        assert_eq!(owners.get("a"), Some(&owner_a));

        let (vars, owners) = fold_include_attachment_variables_with_limit(
            &[
                ("a", "prefix-{$b}", &owner_a),
                ("b", "very-long-tail", &owner_b),
            ],
            12,
        );
        assert!(!vars.contains_key("a"));
        assert!(!owners.contains_key("a"));
        assert_eq!(vars.get("b").map(Cow::as_ref), Some("very-long-tail"));
    }

    fn directive_end(source: &str) -> DirectiveEndScan {
        find_wikidot_directive_end(source, 2, source.len())
    }

    #[test]
    fn directive_ends_skip_nested_constructs() {
        for source in [
            "[[a [!-- ]] --] x]]",
            "[[a [[[b]] c]]] x]]",
            "[[a [[b]] x]]",
            "[[a [b]c] x]]",
            r#"[[a "]]\"" x]]"#,
            "[[é]]",
        ] {
            assert_eq!(
                directive_end(source),
                DirectiveEndScan::Found(source.len()),
                "{source}",
            );
        }
    }

    #[test]
    fn incomplete_directives_have_no_end() {
        for source in ["[[a", "[[a [!-- ]]", "[[a [[[ ]]", "[[a [b", "[[a [[b]]"] {
            assert_eq!(
                directive_end(source),
                DirectiveEndScan::NotFound,
                "{source}"
            );
        }
        assert_eq!(
            find_wikidot_directive_end("[[a]]", 2, 4),
            DirectiveEndScan::NotFound,
        );
        assert_eq!(
            directive_end("[[a \"b\nc\"]]"),
            DirectiveEndScan::UnterminatedQuote,
        );
        let nested =
            |depth: usize| format!("{}{}", "[[a ".repeat(depth), "]]".repeat(depth));
        let deepest = nested(MAX_ATTACHMENT_DIRECTIVE_NESTING);
        assert_eq!(
            directive_end(&deepest),
            DirectiveEndScan::Found(deepest.len())
        );
        assert_eq!(
            directive_end(&nested(MAX_ATTACHMENT_DIRECTIVE_NESTING + 1)),
            DirectiveEndScan::NotFound,
        );
    }

    #[test]
    fn include_arguments_ignore_surrounding_comments() {
        for (segment, expected) in [
            (" key = value ", Some(("key", "value"))),
            (
                "[!-- a --]k-1_[!-- b --]=[!-- c --] v w [!-- d --] ",
                Some(("k-1_", "v w")),
            ),
            ("key=", Some(("key", ""))),
            ("key=é", Some(("key", "é"))),
            ("key", None),
            ("=value", None),
            ("[!-- open key=value", None),
            ("key=value [!-- open", None),
        ] {
            assert_eq!(
                parse_wikidot_include_argument(segment)
                    .map(|argument| (argument.raw_key, argument.value)),
                expected,
                "{segment}",
            );
        }
    }

    #[test]
    fn include_segments_of_space_and_comments_are_blank() {
        for (segment, blank) in [
            ("", true),
            (" \n", true),
            (" [!-- a --] [!-- b --]", true),
            ("[!-- open", false),
            ("x", false),
        ] {
            assert_eq!(
                wikidot_include_segment_is_space(segment),
                blank,
                "{segment}"
            );
        }
    }

    #[test]
    fn argument_segments_split_only_at_top_level_pipes() {
        for (source, expected) in [
            ("a|b", Some(vec!["a", "b"])),
            ("a[!-- | --]|b", Some(vec!["a[!-- | --]", "b"])),
            ("[[[a|b]]]|c", Some(vec!["[[[a|b]]]", "c"])),
            ("[[a|b]]|c", Some(vec!["[[a|b]]", "c"])),
            ("[a|b]|c", Some(vec!["[a|b]", "c"])),
            (r#"k = "a|b"|c"#, Some(vec![r#"k = "a|b""#, "c"])),
            ("[!-- a|b", None),
            ("[[[a|b", None),
            ("[[a|b", None),
            ("[a|b", None),
        ] {
            assert_eq!(
                split_wikidot_image_block_argument_segments(source),
                expected,
                "{source}",
            );
        }
    }

    #[test]
    fn restoring_without_markers_only_clears_the_registry() {
        let owner = AttachmentOwner {
            site_slug: "site".to_owned(),
            page_slug: "page".to_owned(),
        };
        let mut registry = AttachmentProvenanceRegistry::default();
        let mut source = "__wj_attachment_x__ text".to_owned();
        registry.restore_unresolved(&mut source);
        assert_eq!(source, "__wj_attachment_x__ text");

        registry.issue("a", "a".to_owned(), &owner);
        registry.restore_unresolved(&mut source);
        assert_eq!(source, "__wj_attachment_x__ text");
        assert_eq!(registry.entry_count(), 0);
    }

    #[test]
    fn include_ranges_keep_closed_midline_directives_and_skip_unclosed_suffixes() {
        let source = "head [[include box]]\n[[include child]]\nx [[include y\n";
        let ranges = wikidot_include_directive_ranges(source)
            .into_iter()
            .map(|range| source[range].to_owned())
            .collect::<Vec<_>>();
        assert_eq!(ranges, ["[[include box]]", "[[include child]]"]);

        let quoted = "[[include box]]\nx [[include y | a=\"z\"]]\n";
        let quoted_ranges = wikidot_include_directive_ranges(quoted)
            .into_iter()
            .map(|range| quoted[range].to_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            quoted_ranges,
            ["[[include box]]", "[[include y | a=\"z\"]]"]
        );

        assert!(wikidot_include_directive_ranges("x [[include y").is_empty());
        let adjacent = "[[includechild]]\n[[include child]]";
        let ranges = wikidot_include_directive_ranges(adjacent);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&adjacent[ranges[0].clone()], "[[include child]]");

        let nested = "[[include outer | cap=[[include inner]]]]\n[[include after]]";
        let nested_ranges = wikidot_include_directive_ranges(nested)
            .into_iter()
            .map(|range| nested[range].to_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            nested_ranges,
            [
                "[[include outer | cap=[[include inner]]]]",
                "[[include after]]"
            ]
        );
    }

    #[test]
    fn include_directive_range_scan_stays_linear_with_midline_openers() {
        for n in [4_000usize, 8_000] {
            for suffix in ["x [[include y\n".repeat(n), "[[include y\n".repeat(n)] {
                let source = format!("[[module Rate]]\n[[include box{{2}}]]\n{suffix}");
                let (ranges, work) = wikidot_include_directive_ranges_with_work(&source);
                assert_eq!(ranges.len(), 1);
                assert_eq!(&source[ranges[0].clone()], "[[include box{2}]]");
                assert!(
                    work <= source.len() * 8 + 128,
                    "work {work} for {} byte input",
                    source.len()
                );
            }
            let closed_tail = format!(
                "[[module Rate]]\n[[include box{{2}}]]\n{}]]\n",
                "x [[include y\n".repeat(n)
            );
            let (ranges, work) = wikidot_include_directive_ranges_with_work(&closed_tail);
            assert_eq!(&closed_tail[ranges[0].clone()], "[[include box{2}]]");
            assert!(
                work <= closed_tail.len() * 8 + 128,
                "work {work} for {} byte input",
                closed_tail.len()
            );
        }
    }

    #[test]
    fn include_directive_recovery_does_not_rescan_long_lines_or_unclosed_delimiters() {
        for count in [4_000, 8_000] {
            for (suffix, expected_ranges) in [
                ("x [[include y [!--\n".repeat(count) + "]]\n", 1),
                ("x [[include y [[[\n".repeat(count) + "]]\n", 1),
                ("x [[include y]] ".repeat(count), count + 1),
                (
                    "[!-- comment --]\n[[include box{license}]]\n".repeat(count),
                    count + 1,
                ),
            ] {
                let source = format!("[[module Rate]]\n[[include box{{2}}]]\n{suffix}");
                let (ranges, work) = wikidot_include_directive_ranges_with_work(&source);
                assert_eq!(ranges.len(), expected_ranges);
                assert_eq!(&source[ranges[0].clone()], "[[include box{2}]]");
                assert!(
                    work <= source.len() * 8 + 128,
                    "{work} for {} bytes",
                    source.len()
                );
            }
        }
    }

    #[test]
    fn include_directive_recovery_reuses_suffix_work_after_delimiter_jumps() {
        for count in [4_000, 8_000] {
            for (opening, closing) in [("[!--", "--]"), ("[[[", "]]]"), ("[", "]")] {
                let repeated = format!("x [[include y {opening}\n").repeat(count);
                let tail = "x".repeat(count);
                let source = format!("{repeated}{closing}\n{tail}[[inner]]\n");
                let (ranges, work) = wikidot_include_directive_ranges_with_work(&source);
                assert!(ranges.is_empty(), "{opening}");
                assert!(
                    work <= source.len() * 8 + 128,
                    "{work} for {} bytes",
                    source.len()
                );
            }
            let source = "x [[include [!--\n".repeat(count) + "]]\n";
            let (ranges, work) = wikidot_include_directive_ranges_with_work(&source);
            assert!(ranges.is_empty());
            assert!(
                work <= source.len() * 8 + 128,
                "{work} for {} bytes",
                source.len()
            );
        }
    }

    #[test]
    fn include_free_source_skips_delimiter_table_work() {
        let source = "plain Wikidot paragraph\n".repeat(64);
        let (ranges, work) = wikidot_include_directive_ranges_with_work(&source);
        assert!(ranges.is_empty());
        assert_eq!(work, source.len());
    }
}
