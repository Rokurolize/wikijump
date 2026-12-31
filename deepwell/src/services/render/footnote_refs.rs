/*
 * services/render/footnote_refs.rs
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

use super::compat::CompatHtmlFragments;
use super::literal_regions::LiteralRegionIndex;
use crate::services::render::ascii_search::contains_ignore_ascii_case;
use ftml::layout::Layout;
use regex::Regex;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

static FOOTNOTE_DEF_OPEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[footnote\]\]").expect("footnote definition open regex is valid")
});

static FOOTNOTE_DEF_CLOSE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[/footnote\]\]")
        .expect("footnote definition close regex is valid")
});

static FOOTNOTE_REF_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[footnote[ \t]+(?P<num>[0-9]+)[ \t]*\]\]")
        .expect("footnote reference regex is valid")
});

/// Counts complete `[[footnote]]...[[/footnote]]` definitions outside literal regions.
pub(crate) fn count_footnote_definitions(
    wikitext: &str,
    literal_regions: &LiteralRegionIndex,
) -> usize {
    let opens: Vec<usize> = FOOTNOTE_DEF_OPEN_REGEX
        .find_iter(wikitext)
        .filter(|m| !literal_regions.contains(m.start()))
        .map(|m| m.start())
        .collect();
    if opens.is_empty() {
        return 0;
    }

    let closes: Vec<usize> = FOOTNOTE_DEF_CLOSE_REGEX
        .find_iter(wikitext)
        .filter(|m| !literal_regions.contains(m.start()))
        .map(|m| m.start())
        .collect();

    let mut count = 0usize;
    let mut close_idx = 0usize;
    for open_pos in opens {
        while close_idx < closes.len() && closes[close_idx] <= open_pos {
            close_idx += 1;
        }
        if close_idx < closes.len() {
            count += 1;
            close_idx += 1;
        }
    }
    count
}

/// Resolves numbered footnote references such as `[[footnote 1]]` into inline
/// superscript links pointing to the corresponding defined footnote (`#footnote-N`),
/// leaving out-of-range numbers and literal regions untouched.
pub(crate) fn resolve_footnote_references(
    wikitext: &mut String,
    layout: Layout,
    compat_html: &mut CompatHtmlFragments,
) {
    if !contains_ignore_ascii_case(wikitext, "[[footnote") {
        return;
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let total_footnotes = count_footnote_definitions(wikitext, &literal_regions);
    if total_footnotes == 0 {
        return;
    }

    let mut ref_ordinals: HashMap<usize, usize> = HashMap::new();
    let mut replacements: Vec<(Range<usize>, String)> = Vec::new();

    for captures in FOOTNOTE_REF_REGEX.captures_iter(wikitext) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let Some(num_str) = captures.name("num").map(|m| m.as_str()) else {
            continue;
        };
        let Ok(index) = num_str.parse::<usize>() else {
            continue;
        };
        if index == 0 || index > total_footnotes {
            continue;
        }

        let ordinal = ref_ordinals.entry(index).or_insert(0);
        *ordinal += 1;
        let html = render_footnote_reference_html(index, *ordinal, layout);
        let placeholder = compat_html.push_html(html);
        replacements.push((full.start()..full.end(), placeholder));
    }

    if replacements.is_empty() {
        return;
    }

    for (range, replacement) in replacements.into_iter().rev() {
        wikitext.replace_range(range, &replacement);
    }
}

fn render_footnote_reference_html(
    footnote_index: usize,
    ref_ordinal: usize,
    layout: Layout,
) -> String {
    match layout {
        Layout::Wikidot => format!(
            r#"<sup class="footnoteref"><a id="footnoteref-{footnote_index}-ref-{ref_ordinal}" href="javascript:;" class="footnoteref" onclick="WIKIDOT.page.utils.scrollToReference('footnote-{footnote_index}')">{footnote_index}</a></sup>"#
        ),
        Layout::Wikijump => format!(
            r##"<sup class="wj-footnote-ref"><a id="footnote-ref-{footnote_index}-dup-{ref_ordinal}" href="#footnote-{footnote_index}">{footnote_index}</a></sup>"##
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_valid_footnote_references_in_wikidot_layout() {
        let mut wikitext = concat!(
            "First[[footnote]]Alpha[[/footnote]] ",
            "Second[[footnote]]Beta[[/footnote]] ",
            "Again[[footnote 1]] and again[[footnote 1]] and [[footnote 2]]."
        )
        .to_owned();
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        resolve_footnote_references(&mut wikitext, Layout::Wikidot, &mut compat_html);

        assert!(!wikitext.contains("[[footnote 1]]"));
        assert!(!wikitext.contains("[[footnote 2]]"));
        assert!(wikitext.contains("[[footnote]]Alpha[[/footnote]]"));

        let restored = compat_html.restore(&wikitext);
        assert!(restored.contains("id=\"footnoteref-1-ref-1\""));
        assert!(restored.contains("id=\"footnoteref-1-ref-2\""));
        assert!(restored.contains("scrollToReference('footnote-1')\">1</a>"));
        assert!(restored.contains("id=\"footnoteref-2-ref-1\""));
        assert!(restored.contains("scrollToReference('footnote-2')\">2</a>"));
    }

    #[test]
    fn resolves_footnote_references_in_wikijump_layout() {
        let mut wikitext =
            "Note[[footnote]]Body[[/footnote]] Ref[[footnote 1]]".to_owned();
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        resolve_footnote_references(&mut wikitext, Layout::Wikijump, &mut compat_html);

        let restored = compat_html.restore(&wikitext);
        assert!(restored.contains(
            r##"<sup class="wj-footnote-ref"><a id="footnote-ref-1-dup-1" href="#footnote-1">1</a></sup>"##
        ));
    }

    #[test]
    fn leaves_out_of_range_and_literal_footnote_references_untouched() {
        let original = concat!(
            "Def[[footnote]]Only one[[/footnote]] ",
            "Zero[[footnote 0]] ",
            "Missing[[footnote 2]] ",
            "Code:\n[[code]]\n[[footnote 1]]\n[[/code]]\n",
            "Comment: [!-- [[footnote 1]] --]"
        );
        let mut wikitext = original.to_owned();
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        resolve_footnote_references(&mut wikitext, Layout::Wikidot, &mut compat_html);

        assert_eq!(wikitext, original);
    }

    #[test]
    fn supports_forward_references_to_later_footnotes() {
        let mut wikitext =
            "Early[[footnote 1]] later[[footnote]]Defined here[[/footnote]]".to_owned();
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        resolve_footnote_references(&mut wikitext, Layout::Wikidot, &mut compat_html);

        let restored = compat_html.restore(&wikitext);
        assert!(restored.contains("scrollToReference('footnote-1')\">1</a>"));
        assert!(restored.contains("[[footnote]]Defined here[[/footnote]]"));
    }
}
