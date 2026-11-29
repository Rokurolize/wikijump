/*
 * services/render/runtime_modules/logged_out.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use super::{CompatHtmlFragments, LiteralRegionIndex, render_unavailable_page_module};
use ftml::settings::WikitextSettings;
use regex::Regex;
use std::sync::LazyLock;

const MAX_LOGGED_OUT_MODULES_PER_RENDER: usize = 64;
const MAX_LOGGED_OUT_MODULE_DEPTH: usize = 8;
const MODULE_OPENER: &str = "[[module";
const MODULE_CLOSER: &str = "[[/module]]";

static MODULE_LINE_CANDIDATE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^\[\[module[ \t]+")
        .expect("module line candidate expression is valid")
});
static LOGGED_OUT_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[module[ \t]+loggedout\b")
        .expect("LoggedOut module expression is valid")
});

#[derive(Clone, Copy, Debug)]
struct ModuleOpener {
    head_start: usize,
    head_end: usize,
    body_start: usize,
}

pub(crate) fn wikitext_may_have_logged_out_module(wikitext: &str) -> bool {
    LOGGED_OUT_MODULE_REGEX.is_match(wikitext)
}

pub(crate) fn expand_logged_out_modules(
    wikitext: String,
    settings: &WikitextSettings,
    viewer_user_id: Option<i64>,
    viewer_identity_is_actual: bool,
    view_independent_compiled: bool,
    compat_html: &mut CompatHtmlFragments,
) -> String {
    if !settings.enable_page_syntax || !wikitext_may_have_logged_out_module(&wikitext) {
        return wikitext;
    }

    let mut modules = 0usize;
    expand_logged_out_scope(
        &wikitext,
        viewer_user_id,
        viewer_identity_is_actual,
        view_independent_compiled,
        compat_html,
        0,
        &mut modules,
    )
}

fn expand_logged_out_scope(
    source: &str,
    viewer_user_id: Option<i64>,
    viewer_identity_is_actual: bool,
    view_independent_compiled: bool,
    compat_html: &mut CompatHtmlFragments,
    depth: usize,
    modules: &mut usize,
) -> String {
    let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(source);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut scan_pos = 0usize;

    while let Some(candidate) = MODULE_LINE_CANDIDATE_REGEX.find_at(source, scan_pos) {
        let start = candidate.start();
        scan_pos = start + 1;
        if start < cursor || literal_regions.contains(start) {
            continue;
        }
        let Some(opener) = parse_module_opener(source, start, true) else {
            continue;
        };

        *modules += 1;
        let close = find_module_close(source, &literal_regions, opener.body_start);
        let (complete, end) = match close {
            Some((_, close_end)) => (true, close_end),
            None => (false, source.len()),
        };
        let malformed = *modules > MAX_LOGGED_OUT_MODULES_PER_RENDER
            || !complete
            || !source[opener.head_start..opener.head_end].trim().is_empty();

        output.push_str(&source[cursor..start]);
        if malformed {
            output.push_str(
                &compat_html.push_block_html(render_unavailable_page_module("LoggedOut")),
            );
        } else if viewer_identity_is_actual
            && viewer_user_id.is_none()
            && !view_independent_compiled
        {
            let body_start = opener.body_start;
            let body_end = close
                .map(|(close_start, _)| close_start)
                .unwrap_or(source.len());
            let body = &source[body_start..body_end];
            if depth >= MAX_LOGGED_OUT_MODULE_DEPTH {
                output.push_str(
                    &compat_html
                        .push_block_html(render_unavailable_page_module("LoggedOut")),
                );
            } else {
                output.push_str(&expand_logged_out_scope(
                    body,
                    viewer_user_id,
                    viewer_identity_is_actual,
                    view_independent_compiled,
                    compat_html,
                    depth + 1,
                    modules,
                ));
            }
        }
        cursor = end;
        scan_pos = end;
    }

    if cursor == 0 {
        return source.to_owned();
    }
    output.push_str(&source[cursor..]);
    output
}

fn parse_module_opener(
    source: &str,
    start: usize,
    logged_out: bool,
) -> Option<ModuleOpener> {
    let bytes = source.as_bytes();
    if !starts_with_ascii_case_insensitive(&source[start..], MODULE_OPENER) {
        return None;
    }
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
    if logged_out && !source[name_start..cursor].eq_ignore_ascii_case("LoggedOut") {
        return None;
    }

    let (head_start, terminator) = if source[cursor..].starts_with("]]") {
        (cursor, cursor)
    } else if matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        let head_start = cursor;
        let mut search = cursor;
        let mut terminator = None;
        while search + 1 < bytes.len() {
            if bytes[search] == b'\n' || bytes[search] == b'\r' {
                break;
            }
            if bytes[search] == b']' && bytes[search + 1] == b']' {
                let mut after = search + 2;
                while matches!(bytes.get(after), Some(b' ' | b'\t')) {
                    after += 1;
                }
                if after == bytes.len()
                    || bytes[after] == b'\n'
                    || (bytes[after] == b'\r' && bytes.get(after + 1) == Some(&b'\n'))
                {
                    terminator = Some(search);
                    break;
                }
            }
            search += 1;
        }
        (head_start, terminator?)
    } else {
        return None;
    };

    let after_terminator = terminator + 2;
    let mut body_start = after_terminator;
    while matches!(bytes.get(body_start), Some(b' ' | b'\t')) {
        body_start += 1;
    }
    if body_start == bytes.len() {
        return Some(ModuleOpener {
            head_start,
            head_end: terminator,
            body_start,
        });
    }
    body_start = match bytes[body_start] {
        b'\n' => body_start + 1,
        b'\r' if bytes.get(body_start + 1) == Some(&b'\n') => body_start + 2,
        _ => return None,
    };

    Some(ModuleOpener {
        head_start,
        head_end: terminator,
        body_start,
    })
}

fn find_module_close(
    source: &str,
    literal_regions: &LiteralRegionIndex,
    body_start: usize,
) -> Option<(usize, usize)> {
    let mut cursor = body_start;
    let mut nested = 0usize;
    while let Some(offset) = source[cursor..].find("[[") {
        let position = cursor + offset;
        if literal_regions.contains(position) {
            cursor = position + 2;
            continue;
        }
        let end = position + MODULE_CLOSER.len();
        if end <= source.len()
            && source[position..end].eq_ignore_ascii_case(MODULE_CLOSER)
        {
            if nested == 0 {
                return Some((position, end));
            }
            nested -= 1;
            cursor = end;
            continue;
        }
        if line_start(source, position)
            && parse_module_opener(source, position, false).is_some()
        {
            nested += 1;
        }
        cursor = position + 2;
    }
    None
}

fn line_start(source: &str, position: usize) -> bool {
    position == 0 || source.as_bytes().get(position - 1) == Some(&b'\n')
}

fn starts_with_ascii_case_insensitive(source: &str, prefix: &str) -> bool {
    source
        .get(..prefix.len())
        .is_some_and(|head| head.as_bytes().eq_ignore_ascii_case(prefix.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::{expand_logged_out_modules, wikitext_may_have_logged_out_module};
    use crate::services::render::compat::CompatHtmlFragments;
    use ftml::layout::Layout;
    use ftml::settings::{WikitextMode, WikitextSettings};

    fn expand(source: &str, viewer: Option<i64>, compiled: bool) -> String {
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut html = CompatHtmlFragments::new(source);
        expand_logged_out_modules(
            source.to_owned(),
            &settings,
            viewer,
            true,
            compiled,
            &mut html,
        )
    }

    #[test]
    fn valid_body_follows_the_viewer() {
        let source = "before\n[[module LoggedOut]]\nsecret **body**\n[[/module]]\nafter";
        assert_eq!(
            expand(source, None, false),
            "before\nsecret **body**\n\nafter",
        );
        assert_eq!(expand(source, Some(10), false), "before\n\nafter");
        assert_eq!(expand(source, None, true), "before\n\nafter");
    }

    #[test]
    fn nested_logged_out_modules_resolve_inside_an_anonymous_body() {
        let source = concat!(
            "[[module LoggedOut]]\nouter\n",
            "[[module LoggedOut]]\ninner\n[[/module]]\n",
            "tail\n[[/module]]",
        );
        assert_eq!(expand(source, None, false), "outer\ninner\n\ntail\n");
        assert_eq!(expand(source, Some(10), false), "");
    }

    #[test]
    fn malformed_uses_fail_closed_without_body_output() {
        for source in [
            "[[module LoggedOut]]\nsecret\n",
            "[[module LoggedOut unexpected=\"yes\"]]\nsecret\n[[/module]]",
        ] {
            let expanded = expand(source, None, false);
            assert!(!expanded.contains("secret"), "{expanded}");
            assert!(expanded.contains("WIKIJUMPWIKIDOTCOMPATHTML"), "{expanded}");
        }
    }

    #[test]
    fn literal_and_inline_occurrences_are_not_executed() {
        assert!(wikitext_may_have_logged_out_module("[[module LoggedOut]]"));
        let literal = "[[code]]\n[[module LoggedOut]]\nsecret\n[[/module]]\n[[/code]]";
        assert_eq!(expand(literal, None, false), literal);
        let inline = "x [[module LoggedOut]]\nsecret\n[[/module]]";
        assert_eq!(expand(inline, None, false), inline);
    }
}
