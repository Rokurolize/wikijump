/*
 * services/render/incremental_parser.rs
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

//! Incremental chunk-based wikitext parser for interactive editing (WJ-597).
//!
//! Partitions wikitext into top-level structural chunks (preserving balanced
//! `[[block]]...[[/block]]` pairs and `[!-- ... --]` comments) and caches
//! parsed HTML and warning counts per chunk hash so localized edits only
//! re-tokenize and re-parse modified regions.

#![warn(missing_docs)]

use ftml::data::PageInfo;
use ftml::layout::Layout;
use ftml::render::Render;
use ftml::render::html::HtmlRender;
use ftml::settings::WikitextSettings;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// Single UTF-8 byte-range replacement applied to an incremental document.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct TextEdit {
    /// Start UTF-8 byte offset in the current document.
    pub start: usize,
    /// Exclusive end UTF-8 byte offset in the current document.
    pub end: usize,
    /// Replacement text inserted at `start..end`.
    pub replacement: String,
}

/// Cache statistics reported after an incremental parse or edit.
#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct IncrementalParseStats {
    /// Total top-level chunks in the document.
    pub total_chunks: usize,
    /// Chunks served directly from the cached previous parse.
    pub reused_chunks: usize,
    /// Chunks newly tokenized and parsed during this update.
    pub reparsed_chunks: usize,
}

#[derive(Debug, Clone)]
struct CachedChunk {
    hash: u64,
    html: String,
    warning_count: usize,
}

/// Stateful incremental FTML wikitext parser and renderer.
#[derive(Debug, Default, Clone)]
pub struct IncrementalWikitextParser {
    source: String,
    chunks: Vec<CachedChunk>,
}

fn hash_chunk(text: &str, layout: Layout) -> u64 {
    let mut hasher = DefaultHasher::new();
    layout.value().hash(&mut hasher);
    text.hash(&mut hasher);
    hasher.finish()
}

/// Splits `wikitext` into top-level structural chunks separated by blank lines
/// outside open `[[...]]` container blocks and `[!-- ... --]` comments.
pub fn partition_wikitext_chunks(wikitext: &str) -> Vec<&str> {
    if wikitext.is_empty() {
        return Vec::new();
    }

    let mut chunks = Vec::new();
    let mut chunk_start = 0usize;
    let mut offset = 0usize;
    let mut block_depth: usize = 0;
    let mut in_comment = false;

    for line in wikitext.split_inclusive('\n') {
        let trimmed = line.trim();

        if in_comment {
            if trimmed.contains("--]") {
                in_comment = false;
            }
            offset += line.len();
            continue;
        }

        if trimmed.contains("[!--") && !trimmed.contains("--]") {
            in_comment = true;
            offset += line.len();
            continue;
        }

        if trimmed.starts_with("[[/") && trimmed.ends_with("]]") {
            block_depth = block_depth.saturating_sub(1);
            offset += line.len();
            continue;
        }

        if trimmed.starts_with("[[")
            && !trimmed.starts_with("[[[")
            && !trimmed.starts_with("[[/")
            && trimmed.ends_with("]]")
        {
            let inner = &trimmed[2..trimmed.len() - 2];
            let name = inner
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let self_contained = matches!(
                name.as_str(),
                "include" | "image" | "toc" | "footnoteblock" | "bibliography" | "date"
            ) || name.starts_with('=')
                || name.starts_with('<')
                || name.starts_with('>')
                || name.starts_with("f<")
                || name.starts_with("f>")
                || name.starts_with("f=");
            if !self_contained {
                block_depth += 1;
            }
            offset += line.len();
            continue;
        }

        if trimmed.is_empty() && block_depth == 0 {
            let slice = &wikitext[chunk_start..offset];
            if !slice.trim().is_empty() {
                chunks.push(slice);
            }
            chunk_start = offset + line.len();
        }

        offset += line.len();
    }

    let tail = &wikitext[chunk_start..];
    if !tail.trim().is_empty() {
        chunks.push(tail);
    }

    chunks
}

impl IncrementalWikitextParser {
    /// Creates a new empty incremental parser.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the current wikitext source buffer.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Replaces the entire source buffer and parses incrementally against any
    /// previously cached chunks.
    pub fn set_source(
        &mut self,
        new_source: impl Into<String>,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> IncrementalParseStats {
        self.source = new_source.into();
        self.reparse(page_info, settings)
    }

    /// Applies a [`TextEdit`] to the source buffer and re-parses only chunks
    /// whose content changed.
    pub fn apply_edit(
        &mut self,
        edit: &TextEdit,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> IncrementalParseStats {
        let start = self
            .source
            .floor_char_boundary(edit.start.min(self.source.len()));
        let end = self
            .source
            .floor_char_boundary(edit.end.clamp(start, self.source.len()));
        self.source.replace_range(start..end, &edit.replacement);
        self.reparse(page_info, settings)
    }

    fn reparse(
        &mut self,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> IncrementalParseStats {
        let raw_chunks = partition_wikitext_chunks(&self.source);
        let mut next_chunks = Vec::with_capacity(raw_chunks.len());
        let mut reused_chunks = 0usize;
        let mut reparsed_chunks = 0usize;

        for chunk in raw_chunks {
            let hash = hash_chunk(chunk, settings.layout);
            if let Some(existing) = self.chunks.iter().find(|entry| entry.hash == hash) {
                next_chunks.push(existing.clone());
                reused_chunks += 1;
            } else {
                let mut preprocessed = chunk.to_owned();
                ftml::preprocess_for_layout_with_html_blocks(
                    &mut preprocessed,
                    settings.layout,
                    settings.enable_html_blocks,
                );
                let tokens = ftml::tokenize(&preprocessed);
                let (tree, errors) =
                    ftml::parse_owned(tokens, page_info, settings).into();
                let html = HtmlRender.render(&tree, page_info, settings).body;
                next_chunks.push(CachedChunk {
                    hash,
                    html,
                    warning_count: errors.len(),
                });
                reparsed_chunks += 1;
            }
        }

        let total_chunks = next_chunks.len();
        self.chunks = next_chunks;
        IncrementalParseStats {
            total_chunks,
            reused_chunks,
            reparsed_chunks,
        }
    }

    /// Returns the combined HTML body rendered from all cached chunks.
    pub fn rendered_html(&self) -> String {
        let mut out = String::new();
        for chunk in &self.chunks {
            out.push_str(&chunk.html);
        }
        out
    }

    /// Returns the total number of parse warnings across all cached chunks.
    pub fn warning_count(&self) -> usize {
        self.chunks.iter().map(|chunk| chunk.warning_count).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftml::data::ScoreValue;
    use ftml::settings::WikitextMode;
    use std::borrow::Cow;

    fn page_info() -> PageInfo<'static> {
        PageInfo {
            page: Cow::Borrowed("inc"),
            category: None,
            site: Cow::Borrowed("default"),
            title: Cow::Borrowed("Inc"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        }
    }

    #[test]
    fn reuses_unchanged_chunks_across_localized_edits() {
        let mut parser = IncrementalWikitextParser::new();
        let info = page_info();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);

        let initial = "First paragraph.\n\nSecond paragraph.\n\nThird paragraph.";
        let stats1 = parser.set_source(initial, &info, &settings);
        assert_eq!(stats1.total_chunks, 3);
        assert_eq!(stats1.reparsed_chunks, 3);
        assert_eq!(stats1.reused_chunks, 0);

        let target_start = initial.find("Second").unwrap();
        let edit = TextEdit {
            start: target_start,
            end: target_start + "Second".len(),
            replacement: "**Updated**".to_owned(),
        };
        let stats2 = parser.apply_edit(&edit, &info, &settings);
        assert_eq!(stats2.total_chunks, 3);
        assert_eq!(stats2.reused_chunks, 2);
        assert_eq!(stats2.reparsed_chunks, 1);
        assert!(parser.rendered_html().contains("<strong>Updated</strong>"));
        assert!(parser.rendered_html().contains("First paragraph."));
        assert!(parser.rendered_html().contains("Third paragraph."));
    }

    #[test]
    fn keeps_multiline_blocks_together_as_a_single_chunk() {
        let src = "[[div]]\nLine one.\n\nLine two.\n[[/div]]\n\nOutside.";
        let chunks = partition_wikitext_chunks(src);
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].contains("[[div]]"));
        assert!(chunks[0].contains("[[/div]]"));
        assert_eq!(chunks[1].trim(), "Outside.");
    }

    fn full_render(
        source: &str,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> String {
        let mut preprocessed = source.to_owned();
        ftml::preprocess_for_layout(&mut preprocessed, settings.layout);
        let tokens = ftml::tokenize(&preprocessed);
        let (tree, _) = ftml::parse(&tokens, page_info, settings).into();
        HtmlRender.render(&tree, page_info, settings).body
    }

    #[test]
    fn wikidot_layout_preprocesses_chunks_to_match_full_render() {
        let mut parser = IncrementalWikitextParser::new();
        let info = page_info();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

        let initial = "Intro [!-- hidden comment --] -- still here...

[!-- standalone comment --]

Second paragraph.";
        let stats1 = parser.set_source(initial, &info, &settings);
        assert_eq!(stats1.total_chunks, 3);
        assert_eq!(stats1.reparsed_chunks, 3);
        assert_eq!(stats1.reused_chunks, 0);
        assert_eq!(
            parser.rendered_html(),
            full_render(initial, &info, &settings)
        );
        assert!(!parser.rendered_html().contains("hidden comment"));
        assert!(!parser.rendered_html().contains("standalone comment"));

        let target_start = initial.find("Second").unwrap();
        let edit = TextEdit {
            start: target_start,
            end: target_start + "Second".len(),
            replacement: "Updated -- final".to_owned(),
        };
        let stats2 = parser.apply_edit(&edit, &info, &settings);
        assert_eq!(stats2.total_chunks, 3);
        assert_eq!(stats2.reused_chunks, 2);
        assert_eq!(stats2.reparsed_chunks, 1);
        assert_eq!(
            parser.rendered_html(),
            full_render(parser.source(), &info, &settings)
        );
    }

    #[test]
    fn switching_layout_invalidates_cached_chunks() {
        let mut parser = IncrementalWikitextParser::new();
        let info = page_info();
        let wikijump = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let wikidot = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

        let source = "Alpha [!-- note --]

Beta -- gamma.";
        let stats1 = parser.set_source(source, &info, &wikijump);
        assert_eq!(stats1.total_chunks, 2);
        assert_eq!(stats1.reparsed_chunks, 2);

        let stats2 = parser.set_source(source, &info, &wikidot);
        assert_eq!(stats2.total_chunks, 2);
        assert_eq!(stats2.reused_chunks, 0);
        assert_eq!(stats2.reparsed_chunks, 2);
        assert_eq!(parser.rendered_html(), full_render(source, &info, &wikidot));
    }

    #[test]
    fn apply_edit_clamps_non_char_boundary_offsets_without_panicking() {
        let mut parser = IncrementalWikitextParser::new();
        let info = page_info();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        parser.set_source("é", &info, &settings);

        let edit = TextEdit {
            start: 1,
            end: 1,
            replacement: "x".to_owned(),
        };
        parser.apply_edit(&edit, &info, &settings);
        assert_eq!(parser.source(), "xé");

        let inverted = TextEdit {
            start: 99,
            end: 2,
            replacement: "y".to_owned(),
        };
        parser.apply_edit(&inverted, &info, &settings);
        assert_eq!(parser.source(), "xéy");
    }

    #[test]
    fn chunks_split_only_outside_comments_and_blocks() {
        for (source, expected) in [
            ("", vec![]),
            ("\n \n", vec![]),
            ("a\n\n\nb\n\n", vec!["a\n", "b\n"]),
            ("[!-- x\n\ny --]\n\nz", vec!["[!-- x\n\ny --]\n", "z"]),
            (
                "[[div]]\na\n\nb\n[[/div]]\n\nc",
                vec!["[[div]]\na\n\nb\n[[/div]]\n", "c"],
            ),
            ("[[image a.png]]\n\nb", vec!["[[image a.png]]\n", "b"]),
            ("[[>toc]]\n\nb", vec!["[[>toc]]\n", "b"]),
            ("[[/div]]\n\nb", vec!["[[/div]]\n", "b"]),
        ] {
            assert_eq!(partition_wikitext_chunks(source), expected, "{source:?}");
        }
    }

    #[test]
    fn warnings_are_summed_over_cached_chunks() {
        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            Layout::Wikijump,
        );
        let warnings = |source: &str| {
            let mut parser = IncrementalWikitextParser::new();
            parser.set_source(source, &page_info, &settings);
            parser.warning_count()
        };
        let (first, second) = (warnings("[[unknown]] a"), warnings("[[/other]]"));
        assert!(first > 0 && second > 0);

        let mut parser = IncrementalWikitextParser::new();
        parser.set_source("[[unknown]] a\n\nfine\n\n[[/other]]", &page_info, &settings);
        assert_eq!(parser.warning_count(), first + second);

        parser.set_source("fine", &page_info, &settings);
        assert_eq!(parser.warning_count(), 0);
    }

    #[test]
    fn trailing_blank_text_is_not_a_chunk() {
        assert_eq!(partition_wikitext_chunks("a\n\n   "), ["a\n"]);
    }
}
