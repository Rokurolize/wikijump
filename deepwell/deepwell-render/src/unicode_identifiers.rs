/*
 * services/render/unicode_identifiers.rs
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

//! Unicode-letter identifier tokenization for FTML wikitext (WJ-683).
//!
//! FTML's core lexer currently classifies only ASCII alphanumerics as
//! `Identifier` tokens, emitting non-ASCII letters (such as accented Latin,
//! Cyrillic, Greek, CJK, Kana, or Hangul) as `Other`. This module extends
//! identifier scanning to accept any Unicode letter (`\p{L}` via
//! `char::is_alphabetic`) so spell-checkers and multilingual editor tooling
//! receive whole-word identifier tokens with accurate UTF-8 and UTF-16 spans.

#![warn(missing_docs)]

use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Classification of a token emitted by [`tokenize_with_unicode_identifiers`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum UnicodeTokenKind {
    /// Word/identifier starting with a Unicode letter (`\p{L}`) or `_` and
    /// continuing with Unicode alphanumerics or `_`.
    Identifier,
    /// Numeric literal (ASCII or Unicode numeric characters).
    Number,
    /// Horizontal or vertical whitespace.
    Whitespace,
    /// Punctuation or symbol character.
    Punctuation,
}

/// Token slice with both UTF-8 byte offsets and UTF-16 code-unit offsets.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct UnicodeToken {
    /// Token classification.
    pub kind: UnicodeTokenKind,
    /// Exact text slice from the source wikitext.
    pub slice: String,
    /// UTF-8 byte range in the original input.
    pub byte_span: Range<usize>,
    /// UTF-16 code-unit range in the original input.
    pub utf16_span: Range<usize>,
}

/// Returns `true` if `ch` can start a Unicode identifier (`\p{L}` or `_`).
pub fn is_unicode_identifier_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_'
}

/// Returns `true` if `ch` can continue a Unicode identifier (`\p{L}`, `\p{N}`,
/// or `_`).
pub fn is_unicode_identifier_continue(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Tokenizes `input`, recognizing any Unicode letter (`\p{L}`) as an identifier
/// character and computing both UTF-8 byte spans and UTF-16 code-unit spans.
pub fn tokenize_with_unicode_identifiers(input: &str) -> Vec<UnicodeToken> {
    let mut tokens = Vec::new();
    let mut chars = input.char_indices().peekable();
    let mut utf16_pos = 0usize;

    while let Some(&(start_byte, ch)) = chars.peek() {
        let start_utf16 = utf16_pos;

        if is_unicode_identifier_start(ch) {
            let mut end_byte = start_byte;
            while let Some(&(idx, next_ch)) = chars.peek() {
                if is_unicode_identifier_continue(next_ch) {
                    end_byte = idx + next_ch.len_utf8();
                    utf16_pos += next_ch.len_utf16();
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(UnicodeToken {
                kind: UnicodeTokenKind::Identifier,
                slice: input[start_byte..end_byte].to_owned(),
                byte_span: start_byte..end_byte,
                utf16_span: start_utf16..utf16_pos,
            });
            continue;
        }

        if ch.is_numeric() {
            let mut end_byte = start_byte;
            while let Some(&(idx, next_ch)) = chars.peek() {
                if next_ch.is_numeric() {
                    end_byte = idx + next_ch.len_utf8();
                    utf16_pos += next_ch.len_utf16();
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(UnicodeToken {
                kind: UnicodeTokenKind::Number,
                slice: input[start_byte..end_byte].to_owned(),
                byte_span: start_byte..end_byte,
                utf16_span: start_utf16..utf16_pos,
            });
            continue;
        }

        if ch.is_whitespace() {
            let mut end_byte = start_byte;
            while let Some(&(idx, next_ch)) = chars.peek() {
                if next_ch.is_whitespace() {
                    end_byte = idx + next_ch.len_utf8();
                    utf16_pos += next_ch.len_utf16();
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(UnicodeToken {
                kind: UnicodeTokenKind::Whitespace,
                slice: input[start_byte..end_byte].to_owned(),
                byte_span: start_byte..end_byte,
                utf16_span: start_utf16..utf16_pos,
            });
            continue;
        }

        let end_byte = start_byte + ch.len_utf8();
        utf16_pos += ch.len_utf16();
        chars.next();
        tokens.push(UnicodeToken {
            kind: UnicodeTokenKind::Punctuation,
            slice: input[start_byte..end_byte].to_owned(),
            byte_span: start_byte..end_byte,
            utf16_span: start_utf16..utf16_pos,
        });
    }

    tokens
}

/// Extracts all Unicode identifier slices from `input` in source order.
pub fn extract_unicode_identifiers(input: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut chars = input.char_indices().peekable();
    while let Some(&(start, ch)) = chars.peek() {
        if is_unicode_identifier_start(ch) {
            let mut end = start;
            while let Some(&(idx, next_ch)) = chars.peek() {
                if is_unicode_identifier_continue(next_ch) {
                    end = idx + next_ch.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            out.push(&input[start..end]);
        } else {
            chars.next();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_multilingual_unicode_letters_as_identifiers() {
        let input = "Café объект 財団 αλφα 한글_123 **bold**";
        let idents = extract_unicode_identifiers(input);
        assert_eq!(
            idents,
            vec!["Café", "объект", "財団", "αλφα", "한글_123", "bold"]
        );
    }

    #[test]
    fn tracks_utf8_and_utf16_spans_across_surrogate_pairs() {
        let input = "😀 財団";
        let tokens = tokenize_with_unicode_identifiers(input);
        let cjk = tokens
            .iter()
            .find(|tok| tok.kind == UnicodeTokenKind::Identifier)
            .expect("CJK identifier token");
        assert_eq!(cjk.slice, "財団");
        // 😀 is 4 UTF-8 bytes (2 UTF-16 code units), space is 1 byte (1 UTF-16 unit).
        assert_eq!(cjk.byte_span, 5..11);
        assert_eq!(cjk.utf16_span, 3..5);
    }

    #[test]
    fn numbers_and_identifiers_end_at_the_first_other_character() {
        let slices = |input: &str| {
            tokenize_with_unicode_identifiers(input)
                .into_iter()
                .map(|token| (token.kind, token.slice, token.byte_span, token.utf16_span))
                .collect::<Vec<_>>()
        };

        assert_eq!(
            slices("é1-42½ x"),
            [
                (UnicodeTokenKind::Identifier, "é1".to_owned(), 0..3, 0..2),
                (UnicodeTokenKind::Punctuation, "-".to_owned(), 3..4, 2..3),
                (UnicodeTokenKind::Number, "42½".to_owned(), 4..8, 3..6),
                (UnicodeTokenKind::Whitespace, " ".to_owned(), 8..9, 6..7),
                (UnicodeTokenKind::Identifier, "x".to_owned(), 9..10, 7..8),
            ],
        );
        assert_eq!(
            slices("7"),
            [(UnicodeTokenKind::Number, "7".to_owned(), 0..1, 0..1)]
        );
    }
}
