/*
 * services/render/parse_warnings.rs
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

//! Non-fatal wikitext parse warnings, unused block argument detection, and
//! expanded source warning ranges.
//!
//! FTML's parser emits non-fatal diagnostics under the legacy `ParseError`
//! name. This module presents them using warning terminology (`ParseWarning`),
//! augments them with structured unused-argument warnings (carrying locale-neutral
//! metadata rather than hardcoded English messages), and expands single-token
//! spans into full construct ranges with 1-based line and column coordinates.

#![warn(missing_docs)]

use super::literal_regions::LiteralRegionIndex;
use ftml::Utf16IndexMap;
use ftml::parsing::{ParseError, ParseErrorKind, Token};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::LazyLock;

static BLOCK_OPEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\[\[(?P<name>[a-z][a-z0-9_-]*)(?P<args>[ \t]+[^\]]+)?\]\]"#)
        .expect("block open regex is valid")
});

static KEY_VALUE_ARG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?P<key>[a-z][a-z0-9_-]*)\s*=\s*(?:"[^"]*"|'[^']*'|[^\s\]]+)"#)
        .expect("key-value argument regex is valid")
});

/// Severity level for a wikitext parse diagnostic.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ParseWarningSeverity {
    /// Non-fatal parse warning that allows rendering to continue.
    #[default]
    Warning,
    /// Informational hint for authors.
    Info,
}

/// Machine-readable warning category suitable for client-side localization.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ParseWarningKind {
    /// Non-fatal warning mapped from FTML's `ParseErrorKind`.
    Parser(String),
    /// One or more arguments supplied to a wikitext block are unused.
    UnusedArgument,
}

impl ParseWarningKind {
    /// Maps an FTML [`ParseErrorKind`] into its kebab-case warning identifier.
    pub fn from_ftml_error_kind(kind: ParseErrorKind) -> Self {
        let raw = serde_json::to_value(kind)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("{kind:?}").to_ascii_lowercase());
        Self::Parser(raw)
    }
}

/// Byte and line/column range for a parse warning.
///
/// Retains both the original single-token `token_span` emitted by FTML and the
/// widened `span` covering the enclosing block header or construct.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct WarningRange {
    /// Inclusive start byte offset of the expanded warning range.
    pub start: usize,
    /// Exclusive end byte offset of the expanded warning range.
    pub end: usize,
    /// Original inclusive start byte offset of the triggering token.
    pub token_start: usize,
    /// Original exclusive end byte offset of the triggering token.
    pub token_end: usize,
    /// 1-based starting line number of the expanded range.
    pub line_start: usize,
    /// 1-based starting character column of the expanded range.
    pub col_start: usize,
    /// 1-based ending line number of the expanded range.
    pub line_end: usize,
    /// 1-based ending character column of the expanded range.
    pub col_end: usize,
}

impl WarningRange {
    /// Constructs a [`WarningRange`] from source text, token span, and expanded span.
    pub fn from_spans(
        source: &str,
        token_span: Range<usize>,
        expanded_span: Range<usize>,
    ) -> Self {
        let len = source.len();
        let token_start = token_span.start.min(len);
        let token_end = token_span.end.clamp(token_start, len);
        let start = expanded_span.start.min(len);
        let end = expanded_span.end.clamp(start, len);
        let (line_start, col_start) = byte_offset_to_line_col(source, start);
        let (line_end, col_end) = byte_offset_to_line_col(source, end);
        Self {
            start,
            end,
            token_start,
            token_end,
            line_start,
            col_start,
            line_end,
            col_end,
        }
    }

    /// Returns the expanded byte range as a [`Range<usize>`].
    pub const fn byte_range(&self) -> Range<usize> {
        self.start..self.end
    }

    /// Converts byte offsets in this range to UTF-16 code unit indices.
    #[must_use]
    pub fn to_utf16_indices(&self, map: &Utf16IndexMap) -> Self {
        Self {
            start: map.get_index(self.start),
            end: map.get_index(self.end),
            token_start: map.get_index(self.token_start),
            token_end: map.get_index(self.token_end),
            line_start: self.line_start,
            col_start: self.col_start,
            line_end: self.line_end,
            col_end: self.col_end,
        }
    }
}

/// Structured non-fatal warning produced during wikitext parsing or validation.
///
/// Carries locale-neutral `kind` and structured `metadata` fields so clients
/// can render localized user-facing messages without hardcoded English strings.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct ParseWarning {
    /// Diagnostic severity (defaults to [`ParseWarningSeverity::Warning`]).
    pub severity: ParseWarningSeverity,
    /// Token kind associated with the warning when emitted by the FTML parser.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<Token>,
    /// Rule or block name that triggered the warning.
    pub rule: String,
    /// Expanded source range and original token span.
    pub range: WarningRange,
    /// Machine-readable warning classification.
    pub kind: ParseWarningKind,
    /// Structured key-value payload (for example `block` and `argument`) for localization.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
}

impl ParseWarning {
    /// Converts an FTML [`ParseError`] into a [`ParseWarning`] with expanded range.
    pub fn from_ftml_error(source: &str, error: &ParseError) -> Self {
        let kind = ParseWarningKind::from_ftml_error_kind(error.kind());
        let token_span = error.span();
        let expanded = expand_warning_span(source, token_span.clone(), &kind);
        Self {
            severity: ParseWarningSeverity::Warning,
            token: Some(error.token()),
            rule: error.rule().to_owned(),
            range: WarningRange::from_spans(source, token_span, expanded),
            kind,
            metadata: BTreeMap::new(),
        }
    }

    /// Creates a structured unused-argument warning for a block opening.
    pub fn unused_argument(
        source: &str,
        block: &str,
        argument: &str,
        arg_span: Range<usize>,
        block_span: Range<usize>,
    ) -> Self {
        let mut metadata = BTreeMap::new();
        metadata.insert("block".to_owned(), block.to_ascii_lowercase());
        metadata.insert("argument".to_owned(), argument.to_owned());
        Self {
            severity: ParseWarningSeverity::Warning,
            token: None,
            rule: format!("block-{block}"),
            range: WarningRange::from_spans(source, arg_span, block_span),
            kind: ParseWarningKind::UnusedArgument,
            metadata,
        }
    }

    /// Converts byte spans in this warning to UTF-16 code unit indices.
    #[must_use]
    pub fn to_utf16_indices(&self, map: &Utf16IndexMap) -> Self {
        let mut cloned = self.clone();
        cloned.range = self.range.to_utf16_indices(map);
        cloned
    }
}

/// Converts a slice of FTML [`ParseError`] values into [`ParseWarning`] entries.
pub fn convert_parse_errors_to_warnings(
    source: &str,
    errors: &[ParseError],
) -> Vec<ParseWarning> {
    errors
        .iter()
        .map(|error| ParseWarning::from_ftml_error(source, error))
        .collect()
}

/// Collects all parse warnings for `source`, combining converted FTML parser
/// warnings with Deepwell's unused block argument diagnostics.
pub fn collect_parse_warnings(source: &str, errors: &[ParseError]) -> Vec<ParseWarning> {
    let mut warnings = convert_parse_errors_to_warnings(source, errors);
    warnings.extend(detect_unused_block_arguments(source));
    warnings.sort_by_key(|warning| (warning.range.start, warning.range.end));
    warnings
}

/// Expands a single-token warning span to cover the enclosing `[[...]]` block
/// tag when the token lies inside a block directive.
pub fn expand_warning_span(
    source: &str,
    token_span: Range<usize>,
    _kind: &ParseWarningKind,
) -> Range<usize> {
    let len = source.len();
    let start = token_span.start.min(len);
    let end = token_span.end.clamp(start, len);

    let before = &source[..start];
    let after = &source[end..];

    if let Some(open_rel) = before.rfind("[[") {
        let between = &before[open_rel + 2..];
        if !between.contains("]]")
            && !between.contains('\n')
            && let Some(close_rel) = after.find("]]")
        {
            let candidate_end = end + close_rel + 2;
            let inside_after = &after[..close_rel];
            if !inside_after.contains('\n') {
                return open_rel..candidate_end;
            }
        }
    }

    if source[start..].starts_with("[[")
        && let Some(close_rel) = source[start..].find("]]")
    {
        let header_slice = &source[start..start + close_rel];
        if !header_slice.contains('\n') {
            return start..(start + close_rel + 2);
        }
    }

    start..end
}

const COMMON_HTML_ATTRS: &[&str] = &[
    "id", "class", "style", "title", "dir", "lang", "role", "tabindex",
];

fn allowed_arguments_for_block(block_name: &str) -> Option<&'static [&'static str]> {
    match block_name {
        "div" | "span" | "note" | "table" | "row" | "cell" | "hcell" => {
            Some(COMMON_HTML_ATTRS)
        }
        "a" => Some(&[
            "id", "class", "style", "title", "dir", "lang", "role", "tabindex", "href",
            "target", "rel", "name",
        ]),
        "collapsible" => Some(&[
            "id",
            "class",
            "style",
            "title",
            "show",
            "hide",
            "folded",
            "hidelocation",
            "hide-location",
        ]),
        "code" => Some(&["type", "lang", "language", "class", "id", "style"]),
        "footnoteblock" => Some(&["title", "hide", "class", "id", "style"]),
        "bibliography" => Some(&["title", "hide", "class", "id", "style"]),
        "math" => Some(&["label", "name", "type", "class", "id", "style"]),
        "date" => Some(&["format", "hover", "class", "id", "style"]),
        "image" => Some(&[
            "id", "class", "style", "title", "alt", "width", "height", "size", "link",
            "target",
        ]),
        "embed" | "embedvideo" => {
            Some(&["type", "width", "height", "class", "id", "style"])
        }
        "gallery" => Some(&["size", "class", "id", "style"]),
        "tab" => Some(&["title", "class", "id", "style"]),
        "tabview" => Some(&["class", "id", "style"]),
        "toc" => Some(&["class", "id", "style", "align"]),
        "button" => Some(&["type", "text", "class", "id", "style"]),
        "ifcontext" | "iftags" | "ifcategory" | "iflocked" => Some(&[]),
        _ => None,
    }
}

/// Scans wikitext for key-value arguments on known FTML blocks that are not
/// recognized by that block's schema, emitting structured [`ParseWarning`]s.
pub fn detect_unused_block_arguments(wikitext: &str) -> Vec<ParseWarning> {
    if !wikitext.contains("[[") {
        return Vec::new();
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_conditional_syntax(wikitext);
    let mut warnings = Vec::new();

    for captures in BLOCK_OPEN_REGEX.captures_iter(wikitext) {
        let Some(full_match) = captures.get(0) else {
            continue;
        };
        if literal_regions.contains(full_match.start()) {
            continue;
        }
        let Some(name_match) = captures.name("name") else {
            continue;
        };
        let block_name = name_match.as_str().to_ascii_lowercase();
        let Some(allowed) = allowed_arguments_for_block(&block_name) else {
            continue;
        };
        let Some(args_match) = captures.name("args") else {
            continue;
        };

        let args_str = args_match.as_str();
        let args_offset = args_match.start();
        for arg_cap in KEY_VALUE_ARG_REGEX.captures_iter(args_str) {
            let Some(whole_arg) = arg_cap.get(0) else {
                continue;
            };
            let Some(key_match) = arg_cap.name("key") else {
                continue;
            };
            let key_lower = key_match.as_str().to_ascii_lowercase();
            if key_lower.starts_with("data-") || key_lower.starts_with("aria-") {
                continue;
            }
            if allowed.iter().any(|candidate| *candidate == key_lower) {
                continue;
            }
            let arg_span =
                (args_offset + whole_arg.start())..(args_offset + whole_arg.end());
            warnings.push(ParseWarning::unused_argument(
                wikitext,
                &block_name,
                key_match.as_str(),
                arg_span,
                full_match.range(),
            ));
        }
    }

    warnings
}

fn byte_offset_to_line_col(source: &str, byte_offset: usize) -> (usize, usize) {
    let clamped = byte_offset.min(source.len());
    let prefix = &source[..clamped];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map_or(0, |idx| idx + 1);
    let col = prefix[line_start..].chars().count() + 1;
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftml::data::{PageInfo, ScoreValue};
    use ftml::layout::Layout;
    use ftml::settings::{WikitextMode, WikitextSettings};
    use std::borrow::Cow;

    fn sample_page_info() -> PageInfo<'static> {
        PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("sandbox"),
            title: Cow::Borrowed("Test Page"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        }
    }

    #[test]
    fn detects_unused_block_arguments_with_structured_metadata() {
        let source = "[[div class=\"box\" unknown=\"1\" data-ok=\"2\"]]\nhello\n[[/div]]";
        let warnings = detect_unused_block_arguments(source);
        assert_eq!(warnings.len(), 1);
        let warning = &warnings[0];
        assert_eq!(warning.kind, ParseWarningKind::UnusedArgument);
        assert_eq!(warning.severity, ParseWarningSeverity::Warning);
        assert_eq!(
            warning.metadata.get("block").map(String::as_str),
            Some("div")
        );
        assert_eq!(
            warning.metadata.get("argument").map(String::as_str),
            Some("unknown")
        );
        assert_eq!(
            &source[warning.range.byte_range()],
            "[[div class=\"box\" unknown=\"1\" data-ok=\"2\"]]"
        );
        assert_eq!(
            &source[warning.range.token_start..warning.range.token_end],
            "unknown=\"1\""
        );
    }

    #[test]
    fn ignores_unused_arguments_inside_code_blocks_and_comments() {
        let source =
            "[[code]]\n[[div bogus=\"1\"]]\n[[/code]]\n[!-- [[span nope=\"2\"]] --]";
        let warnings = detect_unused_block_arguments(source);
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    }

    #[test]
    fn converts_ftml_parse_errors_into_warnings_with_expanded_ranges() {
        let source = "[[collapsible show=\"Open\"]]\nbody without closer";
        let tokens = ftml::tokenize(source);
        let page_info = sample_page_info();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let (_, errors) = ftml::parse(&tokens, &page_info, &settings).into();
        assert!(!errors.is_empty());

        let warnings = convert_parse_errors_to_warnings(source, &errors);
        assert_eq!(warnings.len(), errors.len());
        assert!(
            warnings
                .iter()
                .all(|w| w.severity == ParseWarningSeverity::Warning)
        );
        assert!(warnings.iter().any(|w| {
            w.range.start == 0
                && w.range.end >= "[[collapsible show=\"Open\"]]".len()
                && w.range.line_start == 1
                && w.range.col_start == 1
        }));
    }

    #[test]
    fn expands_mid_block_token_span_to_full_block_header() {
        let source = "prefix [[collapsible bad=\"x\"]] body";
        let token_start = source.find("bad").unwrap();
        let token_end = token_start + 3;
        let expanded = expand_warning_span(
            source,
            token_start..token_end,
            &ParseWarningKind::UnusedArgument,
        );
        assert_eq!(&source[expanded], "[[collapsible bad=\"x\"]]");
    }
}
