/*
 * tests/ftml_proptests.rs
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

//! Separated FTML property-test / fuzzing suite (WJ-1003).
//!
//! Every test in this target is marked `#[ignore]` so normal `cargo test` runs
//! stay fast. Execute the full property suite via
//! `scripts/run-ftml-proptests.sh` (or
//! `cargo test --manifest-path deepwell/Cargo.toml -p deepwell-core --test ftml_proptests -- --ignored`).

use deepwell_core::services::render::{
    IncrementalWikitextParser, ReverseRenderOptions, SourceMapOptions, TextEdit,
    expand_hide_shorthand_blocks, render_html_with_source_map, render_whitespace,
    reverse_render_forum_html, tokenize_with_unicode_identifiers,
};
use ftml::data::{PageInfo, ScoreValue};
use ftml::layout::Layout;
use ftml::settings::{WikitextMode, WikitextSettings};
use std::borrow::Cow;

struct XorShift64(u64);

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        let idx = (self.next_u64() as usize) % items.len();
        &items[idx]
    }
}

fn prop_cases() -> usize {
    std::env::var("FTML_PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(250)
}

fn prop_seed() -> u64 {
    std::env::var("FTML_PROPTEST_SEED")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0x5eed_2026_1211)
}

fn random_scalar(rng: &mut XorShift64) -> char {
    const INTERESTING: &[char] = &[
        '\0', '\r', '\t', '[', ']', '<', '>', '@', '|', '\\', '\'', '"', '`', '%',
        '\u{feff}', '\u{2028}', '\u{0301}', '彫', '😀',
    ];
    if !rng.next_u64().is_multiple_of(3) {
        return *rng.pick(INTERESTING);
    }
    loop {
        if let Some(ch) = char::from_u32((rng.next_u64() % 0x1_0000) as u32) {
            return ch;
        }
    }
}

fn generate_wikitext(rng: &mut XorShift64, max_fragments: usize) -> String {
    const FRAGMENTS: &[&str] = &[
        "**bold**",
        "//italic//",
        "[[div]]\nhello\n[[/div]]",
        "[[hide]]secret[[/hide]]",
        "[[include comp:test\n  a=one |\n  b=two\n]]",
        "[!-- comment --]",
        "+ Heading\n",
        "* item\n",
        "[[[scp-173|彫刻]]]",
        "Café объект 財団 αλφα 😀",
        "\n\n",
        "plain text ",
        "[[code]]\nlet x = a >> 2;\n[[/code]]",
        "[[",
        "]]",
        "[[div",
        "[[/div]]",
        "[[module ListPages",
        "%%total%%",
        "@@",
        "\r\n",
    ];
    let count = 1 + ((rng.next_u64() as usize) % max_fragments.max(1));
    let mut out = String::new();
    for _ in 0..count {
        out.push_str(rng.pick(FRAGMENTS));
        if rng.next_u64().is_multiple_of(3) {
            let noise_len = 1 + ((rng.next_u64() as usize) % 24);
            for _ in 0..noise_len {
                out.push(random_scalar(rng));
            }
        }
    }
    out
}

fn default_page_info() -> PageInfo<'static> {
    PageInfo {
        page: Cow::Borrowed("prop-page"),
        category: None,
        site: Cow::Borrowed("prop-site"),
        title: Cow::Borrowed("Prop Page"),
        alt_title: None,
        score: ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("en"),
    }
}

#[test]
#[ignore = "ftml property test suite; run via scripts/run-ftml-proptests.sh"]
fn prop_whitespace_renderer_preserves_char_count_and_newlines() {
    let mut rng = XorShift64::new(prop_seed());
    for _ in 0..prop_cases() {
        let input = generate_wikitext(&mut rng, 12);
        let output = render_whitespace(&input);
        assert_eq!(output.chars().count(), input.chars().count());
        let in_nl: Vec<usize> = input
            .chars()
            .enumerate()
            .filter_map(|(i, c)| (c == '\n').then_some(i))
            .collect();
        let out_nl: Vec<usize> = output
            .chars()
            .enumerate()
            .filter_map(|(i, c)| (c == '\n').then_some(i))
            .collect();
        assert_eq!(in_nl, out_nl);
    }
}

#[test]
#[ignore = "ftml property test suite; run via scripts/run-ftml-proptests.sh"]
fn prop_hide_expansion_is_idempotent_and_never_panics() {
    let mut rng = XorShift64::new(prop_seed().wrapping_add(1));
    for _ in 0..prop_cases() {
        let input = generate_wikitext(&mut rng, 12);
        let once = expand_hide_shorthand_blocks(&input);
        let twice = expand_hide_shorthand_blocks(&once);
        assert_eq!(once, twice);
    }
}

#[test]
#[ignore = "ftml property test suite; run via scripts/run-ftml-proptests.sh"]
fn prop_unicode_tokenizer_covers_full_input_bytes() {
    let mut rng = XorShift64::new(prop_seed().wrapping_add(2));
    for _ in 0..prop_cases() {
        let input = generate_wikitext(&mut rng, 10);
        let tokens = tokenize_with_unicode_identifiers(&input);
        let reconstructed: String = tokens.iter().map(|t| t.slice.as_str()).collect();
        assert_eq!(reconstructed, input);
    }
}

#[test]
#[ignore = "ftml property test suite; run via scripts/run-ftml-proptests.sh"]
fn prop_incremental_parser_and_source_map_and_reverse_render_never_panic() {
    let mut rng = XorShift64::new(prop_seed().wrapping_add(3));
    let page_info = default_page_info();
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);

    for _ in 0..prop_cases() {
        let input = generate_wikitext(&mut rng, 8);
        let mut parser = IncrementalWikitextParser::new();
        let _ = parser.set_source(input.clone(), &page_info, &settings);
        let edit = TextEdit {
            start: 0,
            end: 0,
            replacement: "Updated.\n\n".to_owned(),
        };
        let _ = parser.apply_edit(&edit, &page_info, &settings);
        let html = render_html_with_source_map(
            &input,
            &page_info,
            &settings,
            SourceMapOptions {
                enable_utf16_columns: true,
            },
        );
        let _ = reverse_render_forum_html(&html, ReverseRenderOptions { strict: false });
    }
}
