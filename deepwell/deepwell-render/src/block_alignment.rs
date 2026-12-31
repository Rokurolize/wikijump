/*
 * services/render/block_alignment.rs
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

//! Generic block-head alignment extraction and validation (WJ-833).
//!
//! Replaces per-block alias lists such as `f<image`, `f>image`, `=image`, and
//! `f<toc` with a declarative `AcceptedAlignments` specification checked
//! centrally during block-head parsing alongside the `_` score flag.

#![warn(missing_docs)]

use serde::{Deserialize, Serialize};
use std::fmt;

/// Alignment prefix parsed from a Wikidot/FTML block head.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum BlockAlignment {
    /// Left alignment (`<`).
    Left,
    /// Right alignment (`>`).
    Right,
    /// Center alignment (`=`).
    Center,
    /// Justify alignment (`==`).
    Justify,
    /// Float-left alignment (`f<`).
    FloatLeft,
    /// Float-right alignment (`f>`).
    FloatRight,
    /// Float-center alignment (`f=`).
    FloatCenter,
}

impl BlockAlignment {
    /// Returns the canonical Wikidot alignment prefix token.
    pub const fn as_prefix(self) -> &'static str {
        match self {
            Self::Left => "<",
            Self::Right => ">",
            Self::Center => "=",
            Self::Justify => "==",
            Self::FloatLeft => "f<",
            Self::FloatRight => "f>",
            Self::FloatCenter => "f=",
        }
    }

    const fn bit(self) -> u8 {
        match self {
            Self::Left => 1 << 0,
            Self::Right => 1 << 1,
            Self::Center => 1 << 2,
            Self::Justify => 1 << 3,
            Self::FloatLeft => 1 << 4,
            Self::FloatRight => 1 << 5,
            Self::FloatCenter => 1 << 6,
        }
    }
}

/// Bitset of [`BlockAlignment`] values accepted by a block rule.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AcceptedAlignments(u8);

impl AcceptedAlignments {
    /// No alignment prefixes accepted.
    pub const NONE: Self = Self(0);

    /// Standard alignments accepted by `[[image]]` (`<`, `>`, `=`, `f<`, `f>`).
    pub const IMAGE: Self = Self(
        BlockAlignment::Left.bit()
            | BlockAlignment::Right.bit()
            | BlockAlignment::Center.bit()
            | BlockAlignment::FloatLeft.bit()
            | BlockAlignment::FloatRight.bit(),
    );

    /// Standard alignments accepted by `[[toc]]` (`f<`, `f>`).
    pub const TOC: Self =
        Self(BlockAlignment::FloatLeft.bit() | BlockAlignment::FloatRight.bit());

    /// All alignment prefixes accepted.
    pub const ALL: Self = Self(
        BlockAlignment::Left.bit()
            | BlockAlignment::Right.bit()
            | BlockAlignment::Center.bit()
            | BlockAlignment::Justify.bit()
            | BlockAlignment::FloatLeft.bit()
            | BlockAlignment::FloatRight.bit()
            | BlockAlignment::FloatCenter.bit(),
    );

    /// Returns a new set containing `self` plus `alignment`.
    pub const fn with(self, alignment: BlockAlignment) -> Self {
        Self(self.0 | alignment.bit())
    }

    /// Returns `true` if `alignment` is permitted by this set.
    pub const fn accepts(self, alignment: BlockAlignment) -> bool {
        (self.0 & alignment.bit()) != 0
    }

    /// Returns `true` if no alignments are permitted.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Declarative alignment and score-flag rules for a block definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockRuleAlignmentSpec {
    /// Canonical lowercase block name (e.g. `"image"`, `"toc"`, `"div"`).
    pub name: &'static str,
    /// Alignment prefixes accepted before the block name.
    pub accepted_alignments: AcceptedAlignments,
    /// Whether the trailing `_` score flag (suppressing paragraph wrapping) is
    /// accepted.
    pub supports_score_flag: bool,
}

/// Built-in alignment spec for `[[image]]`.
pub const IMAGE_BLOCK_ALIGNMENT_SPEC: BlockRuleAlignmentSpec = BlockRuleAlignmentSpec {
    name: "image",
    accepted_alignments: AcceptedAlignments::IMAGE,
    supports_score_flag: false,
};

/// Built-in alignment spec for `[[toc]]`.
pub const TOC_BLOCK_ALIGNMENT_SPEC: BlockRuleAlignmentSpec = BlockRuleAlignmentSpec {
    name: "toc",
    accepted_alignments: AcceptedAlignments::TOC,
    supports_score_flag: false,
};

/// Result of parsing a block head generically for alignment and score flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedBlockHead<'a> {
    /// Canonical block name matched against the rule.
    pub canonical_name: &'static str,
    /// Optional alignment prefix extracted before the block name.
    pub alignment: Option<BlockAlignment>,
    /// Whether the block head carried a trailing `_` score flag.
    pub score_flag: bool,
    /// Remaining argument substring after the block name token.
    pub rest: &'a str,
}

/// Failure reasons returned by [`parse_block_head_with_alignment`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockAlignmentError {
    /// The block head did not start with a non-empty token.
    EmptyHead,
    /// The extracted canonical name did not match the expected rule name.
    NameMismatch {
        /// Expected canonical name.
        expected: &'static str,
        /// Actual extracted name.
        actual: String,
    },
    /// An alignment prefix was present but rejected by the rule.
    DisallowedAlignment {
        /// Canonical block name.
        block: &'static str,
        /// Rejected alignment prefix.
        alignment: BlockAlignment,
    },
    /// A trailing `_` score flag was present but not supported by the rule.
    DisallowedScoreFlag {
        /// Canonical block name.
        block: &'static str,
    },
}

impl fmt::Display for BlockAlignmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyHead => write!(f, "block head is empty"),
            Self::NameMismatch { expected, actual } => {
                write!(f, "expected block '{expected}', found '{actual}'")
            }
            Self::DisallowedAlignment { block, alignment } => {
                write!(
                    f,
                    "block '{block}' does not accept alignment '{}'",
                    alignment.as_prefix()
                )
            }
            Self::DisallowedScoreFlag { block } => {
                write!(f, "block '{block}' does not accept the '_' score flag")
            }
        }
    }
}

impl std::error::Error for BlockAlignmentError {}

/// Extracts a leading [`BlockAlignment`] prefix from a raw block name token,
/// returning `(alignment, remainder)`.
pub fn split_alignment_prefix(raw_name: &str) -> (Option<BlockAlignment>, &str) {
    let bytes = raw_name.as_bytes();
    if bytes.len() >= 2 && (bytes[0] == b'f' || bytes[0] == b'F') {
        match bytes[1] {
            b'<' => return (Some(BlockAlignment::FloatLeft), &raw_name[2..]),
            b'>' => return (Some(BlockAlignment::FloatRight), &raw_name[2..]),
            b'=' => return (Some(BlockAlignment::FloatCenter), &raw_name[2..]),
            _ => {}
        }
    }
    if let Some(rest) = raw_name.strip_prefix("==") {
        return (Some(BlockAlignment::Justify), rest);
    }
    if let Some(rest) = raw_name.strip_prefix('<') {
        return (Some(BlockAlignment::Left), rest);
    }
    if let Some(rest) = raw_name.strip_prefix('>') {
        return (Some(BlockAlignment::Right), rest);
    }
    if let Some(rest) = raw_name.strip_prefix('=') {
        return (Some(BlockAlignment::Center), rest);
    }
    (None, raw_name)
}

/// Parses a block head (the content inside `[[...]]`) against `rule`,
/// extracting alignment and `_` score flag generically.
pub fn parse_block_head_with_alignment<'a>(
    head: &'a str,
    rule: &BlockRuleAlignmentSpec,
) -> Result<ParsedBlockHead<'a>, BlockAlignmentError> {
    let trimmed = head.trim_start();
    if trimmed.is_empty() {
        return Err(BlockAlignmentError::EmptyHead);
    }

    let split_at = trimmed
        .find(|ch: char| ch.is_whitespace())
        .unwrap_or(trimmed.len());
    let raw_token = &trimmed[..split_at];
    let rest = trimmed[split_at..].trim();

    let (alignment, without_align) = split_alignment_prefix(raw_token);
    let (name_token, score_flag) = match without_align.strip_suffix('_') {
        Some(stripped) if !stripped.is_empty() => (stripped, true),
        _ => (without_align, false),
    };

    if !name_token.eq_ignore_ascii_case(rule.name) {
        return Err(BlockAlignmentError::NameMismatch {
            expected: rule.name,
            actual: name_token.to_ascii_lowercase(),
        });
    }

    if let Some(align) = alignment
        && !rule.accepted_alignments.accepts(align)
    {
        return Err(BlockAlignmentError::DisallowedAlignment {
            block: rule.name,
            alignment: align,
        });
    }

    if score_flag && !rule.supports_score_flag {
        return Err(BlockAlignmentError::DisallowedScoreFlag { block: rule.name });
    }

    Ok(ParsedBlockHead {
        canonical_name: rule.name,
        alignment,
        score_flag,
        rest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_image_alignments_generically() {
        let parsed = parse_block_head_with_alignment(
            "f<image statue.jpg width=\"300px\"",
            &IMAGE_BLOCK_ALIGNMENT_SPEC,
        )
        .expect("f<image should parse");
        assert_eq!(parsed.canonical_name, "image");
        assert_eq!(parsed.alignment, Some(BlockAlignment::FloatLeft));
        assert!(!parsed.score_flag);
        assert_eq!(parsed.rest, "statue.jpg width=\"300px\"");

        let centered = parse_block_head_with_alignment(
            "=IMAGE photo.png",
            &IMAGE_BLOCK_ALIGNMENT_SPEC,
        )
        .expect("=IMAGE should parse");
        assert_eq!(centered.alignment, Some(BlockAlignment::Center));
        assert_eq!(centered.rest, "photo.png");
    }

    #[test]
    fn rejects_disallowed_alignment_and_score_flag() {
        let err = parse_block_head_with_alignment("=toc", &TOC_BLOCK_ALIGNMENT_SPEC)
            .expect_err("=toc is not in TOC accepted alignments");
        assert_eq!(
            err,
            BlockAlignmentError::DisallowedAlignment {
                block: "toc",
                alignment: BlockAlignment::Center,
            }
        );

        let err =
            parse_block_head_with_alignment("image_ x.png", &IMAGE_BLOCK_ALIGNMENT_SPEC)
                .expect_err("image does not accept score flag");
        assert_eq!(
            err,
            BlockAlignmentError::DisallowedScoreFlag { block: "image" }
        );
    }

    #[test]
    fn supports_score_flag_and_custom_alignment_rules() {
        let div_rule = BlockRuleAlignmentSpec {
            name: "div",
            accepted_alignments: AcceptedAlignments::NONE.with(BlockAlignment::Justify),
            supports_score_flag: true,
        };
        let parsed = parse_block_head_with_alignment("==div_ class=\"box\"", &div_rule)
            .expect("==div_ should parse");
        assert_eq!(parsed.alignment, Some(BlockAlignment::Justify));
        assert!(parsed.score_flag);
        assert_eq!(parsed.rest, "class=\"box\"");
    }

    #[test]
    fn every_alignment_prefix_round_trips() {
        let rule = BlockRuleAlignmentSpec {
            name: "div",
            accepted_alignments: AcceptedAlignments::ALL,
            supports_score_flag: true,
        };
        for alignment in [
            BlockAlignment::Left,
            BlockAlignment::Right,
            BlockAlignment::Center,
            BlockAlignment::Justify,
            BlockAlignment::FloatLeft,
            BlockAlignment::FloatRight,
            BlockAlignment::FloatCenter,
        ] {
            let head = format!("{}div a", alignment.as_prefix());
            assert_eq!(
                parse_block_head_with_alignment(&head, &rule),
                Ok(ParsedBlockHead {
                    canonical_name: "div",
                    alignment: Some(alignment),
                    score_flag: false,
                    rest: "a",
                }),
                "{head}",
            );
        }
    }

    #[test]
    fn accepted_sets_hold_exactly_their_alignments() {
        assert!(AcceptedAlignments::NONE.is_empty());
        assert!(!AcceptedAlignments::TOC.is_empty());

        let set = AcceptedAlignments::NONE
            .with(BlockAlignment::Left)
            .with(BlockAlignment::FloatCenter);
        assert!(set.accepts(BlockAlignment::Left));
        assert!(set.accepts(BlockAlignment::FloatCenter));
        assert!(!set.accepts(BlockAlignment::Right));
        assert!(!AcceptedAlignments::IMAGE.accepts(BlockAlignment::Justify));
    }

    #[test]
    fn errors_name_the_block_and_the_rejected_part() {
        for (head, message) in [
            ("  ", "block head is empty"),
            ("f<Form x", "expected block 'image', found 'form'"),
            ("form", "expected block 'image', found 'form'"),
            ("==image", "block 'image' does not accept alignment '=='"),
            ("image_", "block 'image' does not accept the '_' score flag"),
        ] {
            assert_eq!(
                parse_block_head_with_alignment(head, &IMAGE_BLOCK_ALIGNMENT_SPEC)
                    .unwrap_err()
                    .to_string(),
                message,
                "{head}",
            );
        }
    }
}
