use std::collections::HashMap;
use std::ops::Range;

use super::super::literal_regions::{
    LiteralRegionCursor, LiteralRegionIndex, TextTokenCursor, WikidotTagScan,
    scan_wikidot_tag,
};

pub(in crate::services::render) fn collect_unproven_scope_ranges(
    source: &str,
    literals: &LiteralRegionIndex,
) -> Vec<Range<usize>> {
    collect_unproven_scope_ranges_with_closure(source, literals)
        .into_iter()
        .map(|(range, _closed)| range)
        .collect()
}

/// Like [`collect_unproven_scope_ranges`], but each range carries a flag
/// saying whether the scope was closed by an actual matching close tag.
/// Scopes still open at end of input report `false`; their range runs to
/// the end of the source, which may overstate the body live Wikidot
/// assigns them (an unclosed opener whose close never appears is inert
/// literal text there), so callers that need live pairing semantics
/// should consult the flag.
pub(in crate::services::render) fn collect_unproven_scope_ranges_with_closure(
    source: &str,
    literals: &LiteralRegionIndex,
) -> Vec<(Range<usize>, bool)> {
    let bytes = source.as_bytes();
    let mut literal_cursor = literals.monotone_cursor();
    let mut text_tokens = TextTokenCursor::new(source);
    let mut open_scopes = BoundedOpenSourceScopes::new();
    let mut ranges = Vec::new();
    let mut cursor = 0usize;

    while cursor < bytes.len() {
        crate::scan_work::record_scan_work();
        if let Some(end) = literal_cursor.advance_to_containing_end(cursor) {
            cursor = end;
            continue;
        }
        if bytes.get(cursor..cursor + 2) != Some(&b"[["[..]) {
            cursor += 1;
            continue;
        }

        text_tokens.advance_to(cursor);
        let mut scanned_tokens = text_tokens.clone();
        match scan_wikidot_tag(
            bytes,
            cursor,
            bytes.len(),
            true,
            true,
            &mut scanned_tokens,
        ) {
            WikidotTagScan::Complete(end) => {
                match source_scope_tag(bytes, cursor, end) {
                    Some(SourceScopeTag::Open(head)) => {
                        let identity = source_scope_rule(&head.name)
                            .map(|mut rule| {
                                if !rule.accepts_open(&head) {
                                    rule.safety = SourceScopeSafety::Unproven;
                                }
                                SourceScopeIdentity::Known(rule)
                            })
                            .unwrap_or(SourceScopeIdentity::Unknown(head.name));
                        if !open_scopes.try_push(OpenSourceScope {
                            identity,
                            start: cursor,
                        }) {
                            return vec![(0..source.len(), false)];
                        }
                    }
                    Some(SourceScopeTag::Close(name)) => {
                        if let Some(open) = open_scopes.take_matching_close(&name)
                            && !open.is_proven_safe()
                        {
                            ranges.push((open.start..end, true));
                        }
                    }
                    None => {}
                }
                text_tokens = scanned_tokens;
                cursor = end;
            }
            WikidotTagScan::Malformed { resume } => cursor = resume.max(cursor + 1),
            WikidotTagScan::Unclosed => break,
        }
    }

    for open in open_scopes {
        crate::scan_work::record_scan_work();
        if open.is_known_body_owner() {
            ranges.push((open.start..source.len(), false));
        }
    }

    crate::scan_work::record_scan_work_units(text_tokens.advances());
    ranges
}

pub(in crate::services::render) fn collect_module_closes(
    source: &str,
    literals: &LiteralRegionIndex,
) -> (HashMap<usize, Range<usize>>, usize) {
    let bytes = source.as_bytes();
    let mut literal_cursor = literals.monotone_cursor();
    let mut text_tokens = TextTokenCursor::new(source);
    let mut inline_cursor = InlineFormattingCursor::default();
    let mut scopes = Vec::<Option<usize>>::new();
    let mut active = Vec::<usize>::new();
    let mut close_names = HashMap::<String, Vec<usize>>::new();
    let mut closes = HashMap::new();
    let mut cursor = 0;

    while cursor < bytes.len() {
        crate::scan_work::record_scan_work();
        if let Some(end) = literal_cursor.advance_to_containing_end(cursor) {
            cursor = end;
            continue;
        }
        if let Some(end) = inline_cursor.span_end(source, cursor) {
            cursor = end;
            continue;
        }
        if bytes.get(cursor..cursor + 2) != Some(&b"[["[..]) {
            cursor += 1;
            continue;
        }

        text_tokens.advance_to(cursor);
        let mut scanned_tokens = text_tokens.clone();
        match scan_wikidot_tag(
            bytes,
            cursor,
            bytes.len(),
            true,
            true,
            &mut scanned_tokens,
        ) {
            WikidotTagScan::Complete(end) => {
                match source_scope_tag(bytes, cursor, end) {
                    Some(SourceScopeTag::Open(head)) => {
                        let index = scopes.len();
                        if let Some(rule) = source_scope_rule(&head.name) {
                            for &name in rule.close_names {
                                close_names
                                    .entry(name.to_owned())
                                    .or_default()
                                    .push(index);
                            }
                        } else {
                            close_names.entry(head.name).or_default().push(index);
                        }
                        active.push(index);
                        scopes.push(Some(cursor));
                    }
                    Some(SourceScopeTag::Close(name)) => {
                        if let Some(indices) = close_names.get_mut(&name) {
                            while let Some(index) = indices.pop() {
                                let Some(start) = scopes[index].take() else {
                                    continue;
                                };
                                if active.last() == Some(&index) {
                                    if matches!(name.as_str(), "module" | "module654") {
                                        closes.insert(start, cursor..end);
                                    }
                                    while active
                                        .last()
                                        .is_some_and(|&top| scopes[top].is_none())
                                    {
                                        active.pop();
                                    }
                                }
                                break;
                            }
                        }
                    }
                    None => {}
                }
                text_tokens = scanned_tokens;
                cursor = end;
            }
            WikidotTagScan::Malformed { resume } => cursor = resume.max(cursor + 1),
            WikidotTagScan::Unclosed => break,
        }
    }

    let advances = literal_cursor.advances() + text_tokens.advances();
    crate::scan_work::record_scan_work_units(advances);
    (closes, advances)
}

pub(in crate::services::render) fn matching_source_scope_close_with_cursors(
    source: &str,
    literal_cursor: &mut LiteralRegionCursor<'_>,
    text_tokens: &mut TextTokenCursor,
    scope_start: usize,
) -> Option<Range<usize>> {
    let bytes = source.as_bytes();
    if bytes.get(scope_start..scope_start + 2) != Some(&b"[["[..]) {
        return None;
    }
    let mut inline_cursor = InlineFormattingCursor::default();
    let mut open_scopes = BoundedOpenSourceScopes::new();
    let mut cursor = scope_start;

    while cursor < bytes.len() {
        crate::scan_work::record_scan_work();
        if let Some(end) = literal_cursor.advance_to_containing_end(cursor) {
            cursor = end;
            continue;
        }
        if let Some(end) = inline_cursor.span_end(source, cursor) {
            cursor = end;
            continue;
        }
        if bytes.get(cursor..cursor + 2) != Some(&b"[["[..]) {
            cursor += 1;
            continue;
        }

        text_tokens.advance_to(cursor);
        let mut scanned_tokens = text_tokens.clone();
        match scan_wikidot_tag(
            bytes,
            cursor,
            bytes.len(),
            true,
            true,
            &mut scanned_tokens,
        ) {
            WikidotTagScan::Complete(end) => {
                match source_scope_tag(bytes, cursor, end) {
                    Some(SourceScopeTag::Open(head)) => {
                        let identity = source_scope_rule(&head.name)
                            .map(SourceScopeIdentity::Known)
                            .unwrap_or(SourceScopeIdentity::Unknown(head.name));
                        if !open_scopes.try_push(OpenSourceScope {
                            identity,
                            start: cursor,
                        }) {
                            return None;
                        }
                    }
                    Some(SourceScopeTag::Close(name)) => {
                        // A close only terminates `scope_start` when that scope
                        // is the innermost open one. A `[[module Rate]]` nested
                        // under still-open div scopes must not bind to a
                        // distant `[[/module]]` that belongs to another module
                        // (its opener was skipped as literal): live leaves the
                        // rate module self-closing there, and swallowing to
                        // that close drops the collapsibles in between.
                        let target_is_innermost =
                            open_scopes.scopes.last().is_some_and(|open| {
                                open.start == scope_start && open.accepts_close(&name)
                            });
                        let removed = open_scopes.take_matching_close(&name);
                        if target_is_innermost {
                            *text_tokens = scanned_tokens;
                            return Some(cursor..end);
                        }
                        if removed.is_some_and(|open| open.start == scope_start) {
                            return None;
                        }
                    }
                    None => {}
                }
                *text_tokens = scanned_tokens;
                cursor = end;
            }
            WikidotTagScan::Malformed { resume } => cursor = resume.max(cursor + 1),
            WikidotTagScan::Unclosed => return None,
        }
        if open_scopes.scopes.is_empty() {
            return None;
        }
    }
    None
}

enum SourceScopeTag {
    Open(SourceScopeOpenHead),
    Close(String),
}

struct SourceScopeOpenHead {
    name: String,
    starred: bool,
    scored: bool,
}

#[derive(Clone, Copy)]
struct SourceScopeRule {
    close_names: &'static [&'static str],
    safety: SourceScopeSafety,
    accepts_star: bool,
    accepts_score: bool,
}

impl SourceScopeRule {
    fn accepts_open(&self, head: &SourceScopeOpenHead) -> bool {
        (!head.starred || self.accepts_star) && (!head.scored || self.accepts_score)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum SourceScopeSafety {
    ProvenSafe,
    Unproven,
}

enum SourceScopeIdentity {
    Known(SourceScopeRule),
    Unknown(String),
}

struct OpenSourceScope {
    identity: SourceScopeIdentity,
    start: usize,
}

impl OpenSourceScope {
    fn accepts_close(&self, name: &str) -> bool {
        match &self.identity {
            SourceScopeIdentity::Known(rule) => rule.close_names.contains(&name),
            SourceScopeIdentity::Unknown(open_name) => open_name == name,
        }
    }

    fn is_proven_safe(&self) -> bool {
        matches!(
            &self.identity,
            SourceScopeIdentity::Known(SourceScopeRule {
                safety: SourceScopeSafety::ProvenSafe,
                ..
            })
        )
    }

    fn is_known_body_owner(&self) -> bool {
        matches!(&self.identity, SourceScopeIdentity::Known(_))
    }
}

struct BoundedOpenSourceScopes {
    scopes: Vec<OpenSourceScope>,
}

impl BoundedOpenSourceScopes {
    const MAX_DEPTH: usize = 1_024;

    fn new() -> Self {
        Self { scopes: Vec::new() }
    }

    fn try_push(&mut self, scope: OpenSourceScope) -> bool {
        if self.scopes.len() >= Self::MAX_DEPTH {
            return false;
        }
        self.scopes.push(scope);
        true
    }

    fn take_matching_close(&mut self, name: &str) -> Option<OpenSourceScope> {
        let index = self
            .scopes
            .iter()
            .rposition(|open| open.accepts_close(name))?;
        Some(self.scopes.remove(index))
    }
}

impl IntoIterator for BoundedOpenSourceScopes {
    type Item = OpenSourceScope;
    type IntoIter = std::vec::IntoIter<OpenSourceScope>;

    fn into_iter(self) -> Self::IntoIter {
        self.scopes.into_iter()
    }
}

#[derive(Default)]
struct InlineFormattingCursor {
    line_range: Option<(usize, usize)>,
    no_color_pipe_until: usize,
}

impl InlineFormattingCursor {
    fn line_end(&mut self, source: &str, start: usize) -> usize {
        if let Some((cached_start, cached_end)) = self.line_range
            && start >= cached_start
            && start <= cached_end
        {
            return cached_end;
        }
        let end = source[start..]
            .find('\n')
            .map_or(source.len(), |offset| start + offset);
        crate::scan_work::record_scan_work_units(end - start);
        self.line_range = Some((start, end));
        end
    }

    fn span_end(&mut self, source: &str, start: usize) -> Option<usize> {
        let rest = source.get(start..)?;
        if rest.starts_with("**") {
            let line_end = self.line_end(source, start);
            let close = source[start + 2..line_end].find("**")?;
            return Some(start + 2 + close + 2);
        }
        if rest.starts_with("##") {
            if start < self.no_color_pipe_until {
                return None;
            }
            let line_end = self.line_end(source, start);
            let spec_start = start + 2;
            let search_end = (spec_start + 129).min(line_end);
            let Some(pipe_offset) = source.as_bytes()[spec_start..search_end]
                .iter()
                .position(|&byte| byte == b'|')
            else {
                if search_end == line_end {
                    self.no_color_pipe_until = line_end;
                }
                crate::scan_work::record_scan_work_units(search_end - spec_start);
                return None;
            };
            crate::scan_work::record_scan_work_units(pipe_offset + 1);
            let spec_end = spec_start + pipe_offset;
            let spec = &source[spec_start..spec_end];
            if spec.is_empty()
                || !spec.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric()
                        || matches!(
                            byte,
                            b'#' | b'(' | b')' | b',' | b'.' | b'%' | b'-' | b'_'
                        )
                })
            {
                return None;
            }
            let close = source[spec_end + 1..line_end].find("##")?;
            return Some(spec_end + 1 + close + 2);
        }
        None
    }
}

fn source_scope_tag(bytes: &[u8], start: usize, end: usize) -> Option<SourceScopeTag> {
    let close_body_end = end.checked_sub(2)?;
    let mut cursor = start + 2;
    while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        crate::scan_work::record_scan_work();
        cursor += 1;
    }
    let closing = bytes.get(cursor) == Some(&b'/');
    let mut starred = false;
    if closing {
        cursor += 1;
        while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
            crate::scan_work::record_scan_work();
            cursor += 1;
        }
    } else if bytes.get(cursor) == Some(&b'*') {
        starred = true;
        cursor += 1;
        while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
            crate::scan_work::record_scan_work();
            cursor += 1;
        }
    }
    let name_start = cursor;
    while cursor < close_body_end
        && !matches!(bytes[cursor], b' ' | b'\t' | b'\r' | b'\n')
    {
        cursor += 1;
    }
    let name = bytes.get(name_start..cursor)?;
    if name.is_empty() {
        return None;
    }
    if closing
        && !bytes[cursor..close_body_end]
            .iter()
            .all(|byte| matches!(*byte, b' ' | b'\t'))
    {
        return None;
    }
    let (name, scored) = normalize_source_scope_name(name);
    Some(if closing {
        SourceScopeTag::Close(name)
    } else {
        SourceScopeTag::Open(SourceScopeOpenHead {
            name,
            starred,
            scored,
        })
    })
}

fn normalize_source_scope_name(name: &[u8]) -> (String, bool) {
    let name = String::from_utf8_lossy(name).to_ascii_lowercase();
    let scored = name.ends_with('_');
    (name.strip_suffix('_').unwrap_or(&name).to_owned(), scored)
}

fn source_scope_rule(name: &str) -> Option<SourceScopeRule> {
    use SourceScopeSafety::{ProvenSafe, Unproven};

    let (close_names, safety): (&[&str], SourceScopeSafety) = match name {
        "div" => (&["div"], ProvenSafe),
        "blockquote" | "quote" => (&["blockquote", "quote"], ProvenSafe),
        "<" => (&["<"], ProvenSafe),
        ">" => (&[">"], ProvenSafe),
        "=" => (&["="], ProvenSafe),
        "==" => (&["=="], ProvenSafe),
        "a" | "anchor" => (&["a", "anchor"], Unproven),
        "bibliography" => (&["bibliography"], Unproven),
        "b" | "bold" | "strong" => (&["b", "bold", "strong"], Unproven),
        "code" => (&["code"], Unproven),
        "collapsible" => (&["collapsible"], Unproven),
        "del" | "deletion" => (&["del", "deletion"], Unproven),
        "footnote" => (&["footnote"], Unproven),
        "hidden" => (&["hidden"], Unproven),
        "html" => (&["html"], Unproven),
        "ifcategory" => (&["ifcategory"], Unproven),
        "iftags" => (&["iftags"], Unproven),
        "ins" | "insertion" => (&["ins", "insertion"], Unproven),
        "invisible" => (&["invisible"], Unproven),
        "i" | "italics" | "em" | "emphasis" => {
            (&["i", "italics", "em", "emphasis"], Unproven)
        }
        "ul" => (&["ul"], Unproven),
        "ol" => (&["ol"], Unproven),
        "li" => (&["li"], Unproven),
        "mark" | "highlight" => (&["mark", "highlight"], Unproven),
        "math" => (&["math"], Unproven),
        "module" | "module654" => (&["module", "module654"], Unproven),
        "tt" | "mono" | "monospace" => (&["tt", "mono", "monospace"], Unproven),
        "p" | "paragraph" => (&["p", "paragraph"], Unproven),
        "raw" => (&["raw"], Unproven),
        "ruby" => (&["ruby"], Unproven),
        "rt" | "rubytext" => (&["rt", "rubytext"], Unproven),
        "rb" | "ruby2" => (&["rb", "ruby2"], Unproven),
        "s" | "strikethrough" => (&["s", "strikethrough"], Unproven),
        "size" => (&["size"], Unproven),
        "span" => (&["span"], Unproven),
        "sub" | "subscript" => (&["sub", "subscript"], Unproven),
        "sup" | "super" | "superscript" => (&["sup", "super", "superscript"], Unproven),
        "table" => (&["table"], Unproven),
        "row" => (&["row"], Unproven),
        "cell" => (&["cell"], Unproven),
        "hcell" => (&["hcell", "cell"], Unproven),
        "tabview" | "tabs" => (&["tabview", "tabs"], Unproven),
        "tab" => (&["tab"], Unproven),
        "u" | "underline" => (&["u", "underline"], Unproven),
        _ => return None,
    };

    Some(SourceScopeRule {
        close_names,
        safety,
        accepts_star: false,
        accepts_score: name == "div",
    })
}
