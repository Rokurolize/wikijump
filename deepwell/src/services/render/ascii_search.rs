/*
 * services/render/ascii_search.rs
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

//! ASCII case-insensitive substring search that does not copy the haystack.
//!
//! Every function gives the answer of the same `str` method on
//! `haystack.to_ascii_lowercase()` with a lowercase needle. Non-ASCII bytes
//! compare exactly, so an offset is always a character boundary.

use std::ops::Range;

const BLOCK_BYTES: usize = 32;

#[derive(Clone, Copy)]
struct Anchor {
    offset: usize,
    lowercase: u8,
    case_bit: u8,
}

impl Anchor {
    fn new(needle: &[u8], offset: usize) -> Self {
        let byte = needle[offset];
        Self {
            offset,
            lowercase: byte.to_ascii_lowercase(),
            case_bit: if byte.is_ascii_alphabetic() { 0x20 } else { 0 },
        }
    }

    #[inline(always)]
    fn matches(self, byte: u8) -> bool {
        byte | self.case_bit == self.lowercase
    }
}

/// Picks two different needle bytes that a page rarely holds at that distance,
/// because every such pair in the haystack costs a full comparison. Letters of
/// "SCP" and the closing bracket of links and tags count as common.
fn anchors(needle: &[u8]) -> (Anchor, Anchor) {
    let rarity = |offset: usize| match needle[offset].to_ascii_lowercase() {
        b' ' | b'a' | b'c' | b'd' | b'e' | b'h' | b'i' | b'l' | b'n' | b'o' | b'p'
        | b'r' | b's' | b't' | b']' => 0,
        b'a'..=b'z' | b'[' | b'/' => 1,
        _ => 2,
    };
    let first = (0..needle.len())
        .rev()
        .max_by_key(|&offset| rarity(offset))
        .expect("search needles are not empty");
    let second = (0..needle.len())
        .filter(|&offset| needle[offset] != needle[first])
        .max_by_key(|&offset| rarity(offset))
        .unwrap_or(first);
    (Anchor::new(needle, first), Anchor::new(needle, second))
}

/// Returns the index of the first block pair that holds both anchors at the same
/// position. A block has no early exit and the anchors arrive as plain values,
/// which lets the compiler compare whole blocks with vector instructions.
#[inline(never)]
fn candidate_block(
    first_blocks: &[[u8; BLOCK_BYTES]],
    second_blocks: &[[u8; BLOCK_BYTES]],
    first: Anchor,
    second: Anchor,
) -> Option<usize> {
    first_blocks
        .iter()
        .zip(second_blocks)
        .position(|(first_block, second_block)| {
            let mut found = false;
            for index in 0..BLOCK_BYTES {
                found |= first.matches(first_block[index])
                    & second.matches(second_block[index]);
            }
            found
        })
}

fn find_from(
    haystack: &[u8],
    needle: &[u8],
    (first, second): (Anchor, Anchor),
    from: usize,
) -> Option<usize> {
    let end = (haystack.len() + 1).checked_sub(needle.len())?;
    let first_bytes = haystack[first.offset..].get(from..end)?;
    let second_bytes = &haystack[second.offset..][from..end];
    let (first_blocks, _) = first_bytes.as_chunks::<BLOCK_BYTES>();
    let (second_blocks, _) = second_bytes.as_chunks::<BLOCK_BYTES>();
    let verify = |mut starts: Range<usize>| {
        starts.find(|&start| {
            first.matches(haystack[start + first.offset])
                && second.matches(haystack[start + second.offset])
                && haystack[start..start + needle.len()].eq_ignore_ascii_case(needle)
        })
    };

    let mut block = 0;
    while let Some(skipped) = candidate_block(
        &first_blocks[block..],
        &second_blocks[block..],
        first,
        second,
    ) {
        block += skipped;
        let block_start = from + block * BLOCK_BYTES;
        if let Some(start) = verify(block_start..block_start + BLOCK_BYTES) {
            return Some(start);
        }
        block += 1;
    }
    verify(from + first_blocks.len() * BLOCK_BYTES..end)
}

/// Yields the start of every occurrence, overlapping ones included.
pub(in crate::services::render) fn match_starts_ignore_ascii_case<'a>(
    haystack: &'a str,
    needle: &'static str,
) -> impl Iterator<Item = usize> + 'a {
    let (haystack, needle) = (haystack.as_bytes(), needle.as_bytes());
    let anchors = anchors(needle);
    let mut from = 0;
    std::iter::from_fn(move || {
        let start = find_from(haystack, needle, anchors, from)?;
        from = start + 1;
        Some(start)
    })
}

pub(in crate::services::render) fn find_ignore_ascii_case(
    haystack: &str,
    needle: &'static str,
) -> Option<usize> {
    match_starts_ignore_ascii_case(haystack, needle).next()
}

pub(in crate::services::render) fn rfind_ignore_ascii_case(
    haystack: &str,
    needle: &'static str,
) -> Option<usize> {
    match_starts_ignore_ascii_case(haystack, needle).last()
}

pub(in crate::services::render) fn contains_ignore_ascii_case(
    haystack: &str,
    needle: &'static str,
) -> bool {
    find_ignore_ascii_case(haystack, needle).is_some()
}

pub(in crate::services::render) fn contains_any_ignore_ascii_case(
    haystack: &str,
    needles: &[&'static str],
) -> bool {
    needles
        .iter()
        .any(|needle| contains_ignore_ascii_case(haystack, needle))
}

pub(in crate::services::render) fn starts_with_ignore_ascii_case(
    haystack: &str,
    prefix: &str,
) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;
    use std::time::{Duration, Instant};

    const NEEDLES: &[&str] = &[
        "[[component",
        "[[/module]]",
        "collapse-all",
        "embedvideo",
        "%%url_data",
        "hide",
        "aa",
        "k",
    ];

    fn lowercase_starts(haystack: &str, needle: &str) -> Vec<usize> {
        let lowercase = haystack.to_ascii_lowercase();
        (0..=lowercase.len())
            .filter(|&start| lowercase.as_bytes()[start..].starts_with(needle.as_bytes()))
            .collect()
    }

    fn assert_matches_lowercase_search(haystack: &str, needle: &'static str) {
        let expected = lowercase_starts(haystack, needle);
        assert_eq!(
            match_starts_ignore_ascii_case(haystack, needle).collect::<Vec<_>>(),
            expected,
            "{needle:?} in {haystack:?}",
        );
        assert_eq!(
            find_ignore_ascii_case(haystack, needle),
            haystack.to_ascii_lowercase().find(needle),
        );
        assert_eq!(
            rfind_ignore_ascii_case(haystack, needle),
            haystack.to_ascii_lowercase().rfind(needle),
        );
        assert_eq!(
            contains_ignore_ascii_case(haystack, needle),
            !expected.is_empty(),
        );
    }

    #[test]
    fn finds_a_needle_at_every_distance_from_a_block_edge() {
        for &needle in NEEDLES {
            for before in 0..=2 * BLOCK_BYTES + 1 {
                for after in [0, 1, BLOCK_BYTES - 1, BLOCK_BYTES, BLOCK_BYTES + 1] {
                    let haystack = format!(
                        "{}{}{}",
                        "_".repeat(before),
                        needle.to_ascii_uppercase(),
                        "_".repeat(after),
                    );
                    assert_matches_lowercase_search(&haystack, needle);
                }
            }
        }
    }

    #[test]
    fn agrees_with_lowercase_search_on_near_misses() {
        const PIECES: &[&str] = &[
            "[[",
            "[",
            "/",
            "Module",
            "mod",
            "]]",
            "COMPONENT",
            "comp",
            "collapse",
            "-All",
            "%%",
            "URL_",
            "data",
            "hi",
            "DE",
            "a",
            "A",
            "\u{7f}",
            "@",
            "`",
            "{",
            "\u{212a}",
            "\u{131}",
            "\u{ff21}",
            "\u{8ca1}\u{56e3}",
            "\u{1f600}",
            " ",
            "\n",
        ];
        let mut state = 1u32;
        for _ in 0..400 {
            let mut haystack = String::new();
            for _ in 0..24 {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                haystack.push_str(PIECES[(state >> 16) as usize % PIECES.len()]);
            }
            for &needle in NEEDLES {
                assert_matches_lowercase_search(&haystack, needle);
            }
        }
    }

    #[test]
    fn folds_ascii_letters_only() {
        assert!(!contains_ignore_ascii_case("\u{212a}", "k"));
        assert!(!contains_ignore_ascii_case("{{/module}}", "[[/module]]"));
        assert!(!contains_ignore_ascii_case("", "hide"));
        assert!(!contains_ignore_ascii_case("hid", "hide"));
        assert_eq!(
            find_ignore_ascii_case("\u{8ca1}\u{56e3}[[Hide]]", "hide"),
            Some(8),
        );
    }

    #[test]
    fn matches_any_needle_and_prefix() {
        assert!(contains_any_ignore_ascii_case(
            "[[Link",
            &["[[stylesheet", "[[link"]
        ));
        assert!(!contains_any_ignore_ascii_case(
            "[[lin",
            &["[[stylesheet", "[[link"]
        ));
        assert!(starts_with_ignore_ascii_case("[[CODE type", "[[code"));
        assert!(!starts_with_ignore_ascii_case("[[cod", "[[code"));
        assert!(!starts_with_ignore_ascii_case("\u{8ca1}\u{56e3}", "[[code"));
    }

    fn article(bytes: usize) -> String {
        const PARAGRAPH: &str = "**Item #:** SCP-049\n\n[[div class=\"blockquote\"]]\nThe subject prefers English or medieval French. [[[SCP-049|\u{8ca1}\u{56e3}]]] is monitored.\n[[/div]]\n";
        PARAGRAPH.repeat(bytes.div_ceil(PARAGRAPH.len()))
    }

    fn median_time(mut search: impl FnMut() -> bool, expected: bool) -> Duration {
        let mut samples = (0..15)
            .map(|_| {
                let started = Instant::now();
                assert_eq!(black_box(search()), expected);
                started.elapsed()
            })
            .collect::<Vec<_>>();
        samples.sort_unstable();
        samples[samples.len() / 2]
    }

    #[test]
    fn benchmark_250_kb_body_against_lowercase_copy() {
        let without_match = article(250_000);
        let with_match = format!("{without_match}[[Collapse-All]]");
        for (body, expected) in [(&without_match, false), (&with_match, true)] {
            let copied = median_time(
                || {
                    black_box(body.as_str())
                        .to_ascii_lowercase()
                        .contains("collapse-all")
                },
                expected,
            );
            let borrowed = median_time(
                || contains_ignore_ascii_case(black_box(body), "collapse-all"),
                expected,
            );
            println!(
                "{} bytes, match {expected}: lowercase copy {copied:?}, borrowed {borrowed:?}",
                body.len(),
            );
        }
    }
}
