/*
 * services/render/module_tokens.rs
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

//! Wikidot source-level module tokens.
//!
//! Wikidot's text parser recognizes a module only when its opener starts a
//! line and the opener's `]]` is followed by the end of that line. A module
//! written inline, or a bare opener followed by same-line text, stays literal
//! text instead of executing. An optional body between the opener line and a
//! `[[/module]]` closing line belongs to the module; our host-side expanders
//! must consume it so it does not leak into the rendered page.
//!
//! This scanner reproduces those boundaries for the modules the host expands
//! itself, and it also reproduces Wikidot's argument-absorption quirk: an
//! opener that already carries arguments may swallow a same-line body and its
//! closing tag into its argument text, which live discards as unparsed trailing
//! junk.

use super::literal_regions::LiteralRegionIndex;

const MODULE_OPENER: &str = "[[module";
const MODULE_CLOSER: &str = "[[/module]]";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WikidotSourceModule<'a> {
    /// The module name exactly as authored.
    pub(super) name: &'a str,
    /// The authored argument text between the name and the opener's `]]`.
    pub(super) head: &'a str,
    /// The authored body between the opener line and the closing tag.
    pub(super) body: Option<&'a str>,
    /// Byte offset of the opener.
    pub(super) start: usize,
    /// Byte offset one past everything the module owns in the source.
    pub(super) end: usize,
    /// Byte offset after the closer when a whitespace-only body has one.
    pub(super) blank_body_close_end: Option<usize>,
}

pub(super) fn scan_source_modules<'a>(
    source: &'a str,
    literals: &LiteralRegionIndex,
    names: &[&str],
) -> Vec<WikidotSourceModule<'a>> {
    let bytes = source.as_bytes();
    let mut modules = Vec::new();
    let mut line_start = 0usize;
    while line_start < bytes.len() {
        let next_line = source[line_start..]
            .find('\n')
            .map_or(bytes.len(), |offset| line_start + offset + 1);
        if source[line_start..].starts_with(MODULE_OPENER)
            && !literals.contains(line_start)
            && let Some(module) = parse_module_at(source, bytes, literals, line_start)
        {
            let end = module.end;
            if names
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(module.name))
            {
                modules.push(module);
            }
            line_start = end.max(next_line);
            continue;
        }
        line_start = next_line;
    }
    modules
}

/// Builds the literal regions for a `names` scan, or returns `None` without
/// building them when `scan_source_modules` could not find any of `names`.
pub(super) fn literals_for_source_modules(
    source: &str,
    names: &[&str],
) -> Option<LiteralRegionIndex> {
    if !wikitext_may_have_source_module(source, names) {
        return None;
    }
    #[cfg(test)]
    tests::LITERAL_INDEX_BUILDS.set(tests::LITERAL_INDEX_BUILDS.get() + 1);
    Some(LiteralRegionIndex::new_wikidot_module_recognition(source))
}

/// Whether an opener naming one of `names` sits where `scan_source_modules`
/// looks: at a line start, or directly after a `[[/module]]` that ended the
/// previous module, because the scan resumes there.
fn wikitext_may_have_source_module(source: &str, names: &[&str]) -> bool {
    let bytes = source.as_bytes();
    source.match_indices(MODULE_OPENER).any(|(start, opener)| {
        let before = &bytes[..start];
        let scanned = matches!(before.last(), None | Some(b'\n'))
            || before
                .last_chunk::<{ MODULE_CLOSER.len() }>()
                .is_some_and(|closer| {
                    closer.eq_ignore_ascii_case(MODULE_CLOSER.as_bytes())
                });
        scanned
            && module_name_after_opener(source, bytes, start + opener.len()).is_some_and(
                |name| {
                    names
                        .iter()
                        .any(|candidate| candidate.eq_ignore_ascii_case(name))
                },
            )
    })
}

pub(super) fn wikitext_has_source_module(source: &str, names: &[&str]) -> bool {
    literals_for_source_modules(source, names)
        .is_some_and(|literals| !scan_source_modules(source, &literals, names).is_empty())
}

/// Whether the module opener at `opener_start` owns the `[[/module]]` that
/// starts at `close_start`. A module owns a close only when its kind reads a
/// body and that body is non-empty, which is the same pairing `module_body`
/// applies to the host-expanded modules.
pub(super) fn module_owns_close(
    source: &str,
    literals: &LiteralRegionIndex,
    opener_start: usize,
    close_start: usize,
) -> bool {
    parse_module_at(source, source.as_bytes(), literals, opener_start)
        .is_some_and(|module| module.end > close_start)
}

fn parse_module_at<'a>(
    source: &'a str,
    bytes: &[u8],
    literals: &LiteralRegionIndex,
    start: usize,
) -> Option<WikidotSourceModule<'a>> {
    let mut cursor = start + MODULE_OPENER.len();
    if !matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        return None;
    }
    while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        cursor += 1;
    }

    let name_start = cursor;
    while bytes.get(cursor).is_some_and(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'/')
    }) {
        cursor += 1;
    }
    if cursor == name_start {
        return None;
    }
    let name = &source[name_start..cursor];

    let (head, terminator, body_start) = if bytes.get(cursor) == Some(&b']') {
        if !source[cursor..].starts_with("]]") {
            return None;
        }
        let terminator = cursor + 2;
        let body_start = line_end_after(source, bytes, terminator)?;
        ("", terminator, body_start)
    } else if matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        let terminator_start = find_opener_terminator(source, bytes, cursor)?;
        let terminator = terminator_start + 2;
        let head_source = &source[cursor..terminator_start];
        let head = match head_source.find("]]") {
            Some(index) => &head_source[..index],
            None => head_source,
        };
        let body_start = line_end_after(source, bytes, terminator)?;
        (head, terminator, body_start)
    } else {
        return None;
    };

    let (body, end, blank_body_close_end) = if module_owns_body(name) {
        module_body(source, literals, body_start, terminator)
    } else {
        (None, terminator, None)
    };
    Some(WikidotSourceModule {
        name,
        head,
        body,
        start,
        end,
        blank_body_close_end,
    })
}

/// Whether a module kind's live grammar owns a body and therefore a later
/// `[[/module]]`. Members renders its list immediately and its opener stands
/// alone (LV-05-C live capture: the intervening text, the nested ListPages
/// module and the tail all stay outside it), so it must never pair with a
/// later unrelated closer.
fn module_owns_body(name: &str) -> bool {
    !name.eq_ignore_ascii_case("Members") && !name.eq_ignore_ascii_case("NoIndex")
}

/// Finds the first `]]` after an argument-bearing module name whose remaining
/// line consists only of horizontal whitespace, mirroring Wikidot's opener
/// expression (which lets `.*?` absorb a same-line body into the arguments).
fn find_opener_terminator(_source: &str, bytes: &[u8], from: usize) -> Option<usize> {
    let mut cursor = from;
    while cursor + 1 < bytes.len() {
        if bytes[cursor] == b']' && bytes[cursor + 1] == b']' {
            let mut after = cursor + 2;
            while matches!(bytes.get(after), Some(b' ' | b'\t')) {
                after += 1;
            }
            if after == bytes.len()
                || bytes[after] == b'\n'
                || (bytes[after] == b'\r' && bytes.get(after + 1) == Some(&b'\n'))
            {
                return Some(cursor);
            }
        }
        cursor += 1;
    }
    None
}

/// Returns the offset of the first byte after the opener line, or `None` when
/// the opener is not followed by the end of its line.
fn line_end_after(_source: &str, bytes: &[u8], after: usize) -> Option<usize> {
    let mut cursor = after;
    while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        cursor += 1;
    }
    if cursor == bytes.len() {
        return Some(cursor);
    }
    match bytes[cursor] {
        b'\n' => Some(cursor + 1),
        b'\r' if bytes.get(cursor + 1) == Some(&b'\n') => Some(cursor + 2),
        _ => None,
    }
}

fn module_body<'a>(
    source: &'a str,
    literals: &LiteralRegionIndex,
    body_start: usize,
    terminator: usize,
) -> (Option<&'a str>, usize, Option<usize>) {
    if body_start >= source.len() {
        return (None, terminator, None);
    }
    let Some((close_start, close_end)) = find_module_close(source, literals, body_start)
    else {
        return (None, terminator, None);
    };
    let body = &source[body_start..close_start];
    if body.trim().is_empty() {
        return (None, terminator, Some(close_end));
    }
    if contains_nested_module_opener(source, literals, body_start, close_start) {
        return (None, terminator, None);
    }
    (Some(body), close_end, None)
}

fn find_module_close(
    source: &str,
    literals: &LiteralRegionIndex,
    from: usize,
) -> Option<(usize, usize)> {
    let bytes = source.as_bytes();
    let mut cursor = from;
    while let Some(offset) = source[cursor..].find("[[") {
        let position = cursor + offset;
        let end = position + MODULE_CLOSER.len();
        if end <= bytes.len()
            && (position == 0 || bytes[position - 1] == b'\n')
            && source
                .get(position..end)
                .is_some_and(|closer| closer.eq_ignore_ascii_case(MODULE_CLOSER))
            && !literals.contains(position)
        {
            return Some((position, end));
        }
        cursor = position + 2;
    }
    None
}

fn module_name_after_opener<'a>(
    source: &'a str,
    bytes: &[u8],
    after_opener: usize,
) -> Option<&'a str> {
    let mut cursor = after_opener;
    if !matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        return None;
    }
    while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        cursor += 1;
    }
    let name_start = cursor;
    while bytes.get(cursor).is_some_and(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'/')
    }) {
        cursor += 1;
    }
    (cursor > name_start).then_some(&source[name_start..cursor])
}

fn contains_nested_module_opener(
    source: &str,
    literals: &LiteralRegionIndex,
    body_start: usize,
    body_end: usize,
) -> bool {
    let bytes = source.as_bytes();
    let mut cursor = body_start;
    while let Some(offset) = source[cursor..body_end].find(MODULE_OPENER) {
        let position = cursor + offset;
        let after = position + MODULE_OPENER.len();
        if !literals.contains(position)
            && module_name_after_opener(source, bytes, after)
                .is_some_and(module_owns_body)
        {
            return true;
        }
        cursor = after;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::super::compat::CompatHtmlFragments;
    use super::super::overrides_module::extract_metadata_override_modules;
    use super::super::preview_module::{
        extract_preview_module_html, extract_preview_module_metadata,
    };
    use super::super::reading_time::expand_reading_time_modules;
    use super::super::svg_block::expand_svg_blocks;
    use super::super::timer_module::expand_timer_modules;
    use super::*;
    use std::cell::Cell;

    thread_local! {
        pub(super) static LITERAL_INDEX_BUILDS: Cell<usize> = const { Cell::new(0) };
    }

    fn literal_index_builds(run: impl FnOnce()) -> usize {
        let before = LITERAL_INDEX_BUILDS.get();
        run();
        LITERAL_INDEX_BUILDS.get() - before
    }

    fn expand_all(source: &str) {
        let mut compat = CompatHtmlFragments::new(source);
        for output in [
            expand_timer_modules(source.to_owned(), &mut compat),
            expand_reading_time_modules(source.to_owned(), &mut compat),
            expand_svg_blocks(source.to_owned(), &mut compat),
            extract_preview_module_metadata(source)
                .wikitext
                .into_owned(),
            extract_metadata_override_modules(source)
                .wikitext
                .into_owned(),
        ] {
            assert_eq!(output, source);
        }
        assert_eq!(extract_preview_module_html(source), None);
        assert!(!wikitext_has_source_module(source, &["Members"]));
    }

    #[test]
    fn expanders_build_no_literal_regions_without_their_module() {
        let source = concat!(
            "[[module ListPages]]\n%%title%%\n[[/module]]\n",
            "[[module Timers]]\n[[MODULE Timer]]\n[[module]]\n",
            "inline [[module SVG]] and Preview\n",
        );
        assert_eq!(literal_index_builds(|| expand_all(source)), 0);
    }

    #[test]
    fn expanders_build_literal_regions_for_a_module_in_a_literal_block() {
        let source = concat!(
            "[[code]]\n",
            "[[module timer]]\n[[module READINGTIME]]\n[[module svg]]\n",
            "[[module preview]]\n[[module noindex]]\n",
            "[[/code]]\n",
        );
        assert_eq!(literal_index_builds(|| expand_all(source)), 6);
    }

    #[test]
    fn module_check_never_hides_a_module_the_scan_finds() {
        const PIECES: &[&str] = &[
            "[[module Timer]]",
            "[[module \t tImEr a=\"b\"]]",
            "[[module Preview]]",
            "[[MODULE Timer]]",
            "[[module Timers]]",
            "[[/module]]",
            "[[/MODULE]]",
            "[[code]]",
            "[[/code]]",
            "[",
            "日本",
            " ",
            "\r\n",
            "\n",
        ];
        let mut found = 0;
        for index in 0..PIECES.len().pow(4) {
            let source: String = (0..4)
                .map(|place| PIECES[index / PIECES.len().pow(place) % PIECES.len()])
                .collect();
            if !tokens(&source, &["Timer"]).is_empty() {
                found += 1;
                assert!(
                    wikitext_may_have_source_module(&source, &["Timer"]),
                    "{source:?}"
                );
            }
        }
        assert!(found > 0);
    }

    #[test]
    fn module_check_accepts_an_opener_directly_after_a_module_close() {
        let source = "[[module CSS]]\nbody\n[[/Module]][[module Timer]]";
        assert_eq!(tokens(source, &["Timer"]).len(), 1);
        assert!(wikitext_may_have_source_module(source, &["Timer"]));
    }

    fn tokens(
        source: &str,
        names: &[&str],
    ) -> Vec<(String, String, Option<String>, usize, usize)> {
        let literals = LiteralRegionIndex::new_wikidot_module_recognition(source);
        scan_source_modules(source, &literals, names)
            .into_iter()
            .map(|module| {
                (
                    module.name.to_owned(),
                    module.head.to_owned(),
                    module.body.map(str::to_owned),
                    module.start,
                    module.end,
                )
            })
            .collect()
    }

    #[test]
    fn own_line_openers_execute_with_arguments() {
        let found = tokens(
            "before\n[[module Members group=\"admins\"]]\nafter",
            &["Members"],
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "Members");
        assert_eq!(found[0].1, " group=\"admins\"");
        assert_eq!(found[0].2, None);

        let bare = tokens("[[module Members]]", &["Members"]);
        assert_eq!(bare.len(), 1);
        assert_eq!(bare[0].1, "");
    }

    #[test]
    fn inline_and_indented_openers_stay_literal() {
        for source in [
            "[[module Members]]x",
            "[[module Members]]x[[/module]]",
            " [[module Members]]",
            "text [[module Members]]",
        ] {
            assert!(
                tokens(source, &["Members"]).is_empty(),
                "must stay literal: {source:?}",
            );
        }
    }

    #[test]
    fn block_bodies_are_owned_and_consumed() {
        let found = tokens(
            "[[module MailForm]]\nBODY\n[[/module]]\nafter",
            &["MailForm"],
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].2.as_deref(), Some("BODY\n"));
        assert_eq!(found[0].4, 36);

        let blank = tokens("[[module MailForm]]\n\n[[/module]]", &["MailForm"]);
        assert_eq!(blank.len(), 1);
        assert_eq!(blank[0].2, None, "a blank body leaves the closer literal");
    }

    #[test]
    fn module_closers_must_start_a_line() {
        for closer in [
            "> [[/module]]",
            "quoted example: [[/module]]",
            "  [[/module]]",
        ] {
            let source = format!("[[module MailForm]]\nBODY\n{closer}\nTAIL");
            let found = tokens(&source, &["MailForm"]);
            assert_eq!(found.len(), 1, "{source}");
            assert_eq!(found[0].2, None, "{source}");
            assert_eq!(
                found[0].4,
                "[[module MailForm]]".len(),
                "the opener must not own a non-line-start closer: {source}",
            );
        }
    }

    #[test]
    fn quoted_closer_does_not_swallow_intervening_content() {
        // Issue #4536 exact reproducer (REFCORR29): the quoted closer must
        // not pair with the standalone opener and swallow the paragraph.
        for name in ["MailForm", "EmailListSubscribe"] {
            let source = format!(
                "[[module {name}]]\nImportant paragraph that must remain visible.\n> [[/module]]\nTrailing text.",
            );
            let found = tokens(&source, &[name]);
            assert_eq!(found.len(), 1, "{source}");
            assert_eq!(found[0].2, None, "{source}");
            assert_eq!(
                found[0].4,
                format!("[[module {name}]]").len(),
                "opener must stay standalone: {source}",
            );
            assert!(
                !source[found[0].3..found[0].4].contains("Important paragraph"),
                "{source}",
            );
        }
    }

    #[test]
    fn line_start_closers_are_owned_after_crlf() {
        let found = tokens(
            "[[module MailForm]]\r\nBODY\r\n[[/module]]\r\nTAIL",
            &["MailForm"],
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].2.as_deref(), Some("BODY\r\n"));
        assert_eq!(
            found[0].4,
            "[[module MailForm]]\r\nBODY\r\n[[/module]]".len(),
        );
    }

    #[test]
    fn argument_absorption_matches_wikidot() {
        let found = tokens(
            "[[module Members group=\"admins\"]]x[[/module]]\nafter",
            &["Members"],
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, " group=\"admins\"");
        assert_eq!(found[0].2, None);
        assert_eq!(found[0].4, 45);
    }

    #[test]
    fn nested_openers_are_left_to_their_own_token() {
        let found = tokens(
            "[[module Members]]\n[[module Members group=\"admins\"]]x[[/module]]",
            &["Members"],
        );
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].2, None);
        assert_eq!(found[1].1, " group=\"admins\"");
    }

    #[test]
    fn members_never_owns_a_later_unrelated_close() {
        // LV-05-C live capture: the unclosed Members list renders first and
        // the intervening text, licensebox/collapsible and the nested
        // ListPages module (with its own closer) stay independent.
        let source = concat!(
            "LV05C_BEFORE\n",
            "[[module Members]]\n",
            "LV05C_MEMBER_INTERVENING\n",
            "[[div class=\"licensebox\"]]\n",
            "[[collapsible show=\"open\" hide=\"close\"]]\n",
            "LV05C_COLLAPSIBLE_BODY\n",
            "[[module ListPages range=\".\"]]\n",
            "LV05C_LISTPAGES_BODY\n",
            "[[/module]]\n",
            "LV05C_AFTER_MODULE_CLOSE\n",
            "[[/collapsible]]\n",
            "[[/div]]\n",
            "LV05C_TAIL\n",
        );
        let found = tokens(source, &["Members"]);
        let members = source.find("[[module Members]]").unwrap();

        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "Members");
        assert_eq!(found[0].2, None);
        assert_eq!(found[0].3, members);
        assert_eq!(found[0].4, members + "[[module Members]]".len());
    }

    #[test]
    fn members_stays_standalone_before_a_plain_module_close() {
        let source = "[[module Members]]\nintervening\n[[/module]]\ntail";
        let found = tokens(source, &["Members"]);
        let members = source.find("[[module Members]]").unwrap();

        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].2, None);
        assert_eq!(found[0].4, members + "[[module Members]]".len());
        assert!(found[0].4 < source.find("[[/module]]").unwrap());
    }

    #[test]
    fn body_ownership_is_module_kind_specific() {
        let source = "[[module MailForm]]\nBODY\n[[/module]]\ntail";
        let found = tokens(source, &["MailForm"]);

        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].2.as_deref(), Some("BODY\n"));
        assert_eq!(
            found[0].4,
            source.find("[[/module]]").unwrap() + "[[/module]]".len(),
        );
        assert!(found[0].4 < source.find("tail").unwrap());
    }

    #[test]
    fn literal_regions_and_other_module_names_are_ignored() {
        assert!(
            tokens("[[code]]\n[[module Members]]\n[[/code]]", &["Members"]).is_empty()
        );
        assert!(tokens("[[module EmailListSubscribe]]", &["Members"]).is_empty());
        assert!(tokens("[!-- [[module Members]] --]", &["Members"]).is_empty());
    }

    #[test]
    fn module_names_match_case_insensitively() {
        let found = tokens(
            "[[module MEMBERSHIPEMAILINVITATION]]",
            &["MembershipEmailInvitation"],
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "MEMBERSHIPEMAILINVITATION");
    }

    #[test]
    fn module_owns_close_only_for_a_read_kind_with_a_nonempty_body() {
        let literals =
            |source: &str| LiteralRegionIndex::new_wikidot_module_recognition(source);
        let owns = |source: &str, opener: &str| {
            module_owns_close(
                source,
                &literals(source),
                source.find(opener).unwrap(),
                source.find("[[/module]]").unwrap(),
            )
        };

        assert!(owns(
            "[[module MailForm]]\nBODY\n[[/module]]",
            "[[module MailForm]]",
        ));
        assert!(!owns(
            "[[module ListPages name=\"x\"]]\n\n[[/module]]",
            "[[module ListPages",
        ));
        assert!(!owns(
            "[[module Members]]\nBODY\n[[/module]]",
            "[[module Members]]",
        ));
    }

    #[test]
    fn close_scan_handles_multibyte_text_after_brackets() {
        let found = tokens(
            "[[module MailForm]]\n[[は日本語のテキスト\n[[/module]]",
            &["MailForm"],
        );

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].2.as_deref(), Some("[[は日本語のテキスト\n"));
    }
}
