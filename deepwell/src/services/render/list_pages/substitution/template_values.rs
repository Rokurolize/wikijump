/*
 * services/render/list_pages/substitution/template_values.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::services::page_query::FoundPageRow;
use crate::services::render::compat::text_fragments::CompatTextFragments;
use crate::services::render::service::{
    RenderService, format_list_pages_rating, native_list_page_link_slug,
};
use std::collections::BTreeSet;

use super::super::content_sections::ContentSectionSelector;
use super::super::template::{
    LISTPAGES_VARIABLE_REGEX, list_pages_variable_capture_has_unknown_name,
    list_pages_variable_capture_is_valid,
};

pub(in crate::services::render) fn substitute_list_pages_rating_only(
    template: &str,
    page: &FoundPageRow,
) -> String {
    let rating = format_list_pages_rating(page.score);
    let substituted = LISTPAGES_VARIABLE_REGEX
        .replace_all(template, |captures: &regex::Captures<'_>| {
            if captures["name"].eq_ignore_ascii_case("rating") {
                rating.clone()
            } else {
                captures[0].to_owned()
            }
        })
        .into_owned();
    RenderService::resolve_wikidot_parser_functions(&substituted)
}

pub(in crate::services::render) fn list_pages_first_paragraph(wikitext: &str) -> &str {
    wikitext
        .split_once("\r\n\r\n")
        .map(|(paragraph, _)| paragraph)
        .or_else(|| wikitext.split_once("\n\n").map(|(paragraph, _)| paragraph))
        .unwrap_or(wikitext)
        .trim()
}

pub(in crate::services::render) fn list_pages_source_has_module_opening(
    source: &str,
) -> bool {
    let bytes = source.as_bytes();
    let mut search = 0usize;
    while search + 1 < bytes.len() {
        let Some(relative) = bytes[search..].windows(2).position(|pair| pair == b"[[")
        else {
            return false;
        };
        let start = search + relative;
        let mut cursor = start + 2;
        while bytes
            .get(cursor)
            .is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
        {
            cursor += 1;
        }
        for name in [b"module".as_slice(), b"social".as_slice()] {
            if bytes.len() - cursor >= name.len()
                && bytes[cursor..cursor + name.len()].eq_ignore_ascii_case(name)
                && bytes.get(cursor + name.len()).is_none_or(|byte| {
                    byte.is_ascii_whitespace() || *byte == b']' || *byte == b'_'
                })
            {
                return true;
            }
        }
        search = start + 2;
    }
    false
}

pub(super) fn protect_list_pages_content_insertion(
    content: &str,
    compat_text: &mut CompatTextFragments,
    mut tracked_fragments: Option<&mut BTreeSet<usize>>,
) -> String {
    let mut protected = String::with_capacity(content.len());
    let mut cursor = 0;
    while let Some(relative_start) = content[cursor..].find("[[") {
        let start = cursor + relative_start;
        protected.push_str(&content[cursor..start]);
        let Some(relative_end) = content[start + 2..].find("]]") else {
            let (marker, index) =
                compat_text.push_tracked_escaped_html_text(&content[start..]);
            if let Some(tracked) = tracked_fragments.as_deref_mut() {
                tracked.insert(index);
            }
            protected.push_str(&marker);
            return protected;
        };
        let end = start + 2 + relative_end + 2;
        let (marker, index) =
            compat_text.push_tracked_escaped_html_text(&content[start..end]);
        if let Some(tracked) = tracked_fragments.as_deref_mut() {
            tracked.insert(index);
        }
        protected.push_str(&marker);
        cursor = end;
    }
    protected.push_str(&content[cursor..]);
    protected
}

/// Selection and body context for the `%%content%%` geometry rules in
/// [`list_pages_content_occurrence_is_block`].
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::services::render) struct ListPagesContentGeometry {
    /// An exact `fullname=` selector is present.
    pub fullname_selection: bool,
    /// An exact `name=` or `fullname=` selector is present.
    pub exact_selection: bool,
    /// A `category=` selector is present.
    pub category_selector_present: bool,
    /// The body contains a valid `%%content{n}%%` section occurrence.
    pub body_has_section_variable: bool,
    /// The body contains a valid variable outside the content family.
    pub body_has_non_content_variable: bool,
}

/// The body traits of [`ListPagesContentGeometry`] that depend only on
/// the body text: whether it contains a numbered content section
/// occurrence, and whether it contains a variable outside the content
/// family (`content` / `text` / `long` / `body`).
pub(in crate::services::render) fn list_pages_content_body_traits(
    body: &str,
) -> (bool, bool) {
    let mut has_section_variable = false;
    let mut has_non_content_variable = false;
    for captures in LISTPAGES_VARIABLE_REGEX.captures_iter(body) {
        if !list_pages_variable_capture_is_valid(&captures) {
            continue;
        }
        if matches!(
            captures["name"].to_ascii_lowercase().as_str(),
            "content" | "text" | "long" | "body"
        ) {
            if captures
                .name("argument")
                .and_then(|argument| argument.as_str().parse::<usize>().ok())
                .is_some()
            {
                has_section_variable = true;
            }
        } else {
            has_non_content_variable = true;
        }
    }
    (has_section_variable, has_non_content_variable)
}

/// Whether a content-family occurrence at `start` in a ListPages body
/// sits in the geometry where live Wikidot inserts the selected page's
/// content as a rendered block instead of raw source text.
///
/// Measured on sandbox-for-codex across probe rounds 1-11 (pages
/// `muse-probe-lpfail-*`, captures1-11 in the lane record). The alias
/// variables `%%text%%` / `%%long%%` / `%%body%%` never render as a
/// block. For `%%content%%`:
///
/// - At the start of its body line it renders as a block, except that
///   section `%%content{1}%%` does so only under an exact `fullname=`
///   selection (under `name=` it is left unsubstituted on live; the
///   raw fallback here is the recorded residual).
/// - On a dedicated line (other text before it, no other variable
///   before it on the line) a numbered section stays raw, and the
///   whole-content form renders as a block only for exact name/fullname
///   selections when the body also references a numbered section or a
///   non-content variable, or when the selection is `fullname=` with
///   no `category=` selector and the line does not start with the
///   literal prefix `content=`. In the remaining dedicated-line cases
///   live leaves the variable unsubstituted when no sibling variable
///   exists (recorded residual; raw substitution is used here).
/// - With another variable before it on the line, or under a plain
///   category selection on a dedicated line, the substitution is raw
///   source text (LISTPAGES-DEEP D7, #3774/#3803).
pub(in crate::services::render) fn list_pages_content_occurrence_is_block(
    template: &str,
    start: usize,
    name: &str,
    section: Option<&ContentSectionSelector>,
    geometry: &ListPagesContentGeometry,
) -> bool {
    if name != "content" {
        return false;
    }
    if list_pages_variable_inside_include_directive(template, start)
        || list_pages_variable_inside_quoted_attribute(template, start)
    {
        return false;
    }
    let line_prefix = template[..start].rsplit('\n').next().unwrap_or_default();
    if line_prefix.trim().is_empty() {
        return match section {
            Some(ContentSectionSelector::Index(1)) => geometry.fullname_selection,
            _ => true,
        };
    }
    if line_prefix.contains("%%") || section.is_some() {
        return false;
    }
    if !geometry.exact_selection {
        return false;
    }
    if geometry.body_has_section_variable || geometry.body_has_non_content_variable {
        return true;
    }
    line_prefix != "content="
        && geometry.fullname_selection
        && !geometry.category_selector_present
}

/// The content sections a ListPages body needs rendered as blocks for
/// one row, under the geometry rules of
/// [`list_pages_content_occurrence_is_block`]. `None` is the
/// whole-content form; `Some(n)` is `%%content{n}%%`. The body's trait
/// fields of `geometry` are recomputed from `body` so the scan and the
/// substitution of the same body always agree.
pub(in crate::services::render) fn list_pages_content_block_sections(
    body: &str,
    mut geometry: ListPagesContentGeometry,
) -> BTreeSet<Option<ContentSectionSelector>> {
    let (has_section_variable, has_non_content_variable) =
        list_pages_content_body_traits(body);
    geometry.body_has_section_variable = has_section_variable;
    geometry.body_has_non_content_variable = has_non_content_variable;
    let mut sections = BTreeSet::new();
    for captures in LISTPAGES_VARIABLE_REGEX.captures_iter(body) {
        if !list_pages_variable_capture_is_valid(&captures) {
            continue;
        }
        let name = captures["name"].to_ascii_lowercase();
        let Some(matched) = captures.get(0) else {
            continue;
        };
        let section = captures
            .name("argument")
            .and_then(|argument| ContentSectionSelector::parse(argument.as_str()));
        if list_pages_content_occurrence_is_block(
            body,
            matched.start(),
            &name,
            section.as_ref(),
            &geometry,
        ) {
            sections.insert(section);
        }
    }
    sections
}

pub(super) fn list_pages_variable_starts_triple_link_target(
    template: &str,
    start: usize,
) -> bool {
    template[..start]
        .rfind("[[[")
        .is_some_and(|opening| template[opening + 3..start].trim().is_empty())
}

pub(super) fn list_pages_quoted_attribute_scanner(
    template: &str,
) -> impl FnMut(usize) -> bool {
    let bytes = template.as_bytes();
    let mut cursor = 0;
    let mut quoted = None;
    move |start| {
        debug_assert!(start >= cursor);
        for i in cursor..start {
            match bytes[i] {
                b'[' if i > 0 && bytes[i - 1] == b'[' => {
                    quoted = (bytes.get(i + 1) != Some(&b'/')).then_some(false);
                }
                b']' if i > 0 && bytes[i - 1] == b']' => quoted = None,
                b'"' => quoted = quoted.map(|inside| !inside),
                _ => {}
            }
        }
        cursor = start;
        quoted == Some(true)
    }
}

fn list_pages_variable_inside_quoted_attribute(template: &str, start: usize) -> bool {
    let Some(opening) = template[..start].rfind("[[") else {
        return false;
    };
    let head = &template[opening + 2..start];
    !head.contains("]]")
        && !head.starts_with('/')
        && head.bytes().filter(|byte| *byte == b'"').count() % 2 == 1
}

pub(super) fn list_pages_variable_inside_delayed_image_attribute(
    template: &str,
    start: usize,
) -> bool {
    let Some(opening) = template[..start].rfind("[[") else {
        return false;
    };
    let head = &template[opening + 2..start];
    if head.contains("]]") || head.starts_with('/') {
        return false;
    }
    let name = head
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(
        name.as_str(),
        "image" | "=image" | "<image" | ">image" | "f<image" | "f=image" | "f>image"
    ) {
        return false;
    }
    let Some(equals) = head.rfind('=') else {
        return false;
    };
    if !head[equals + 1..]
        .chars()
        .all(|character| matches!(character, '"' | '\''))
    {
        return false;
    }
    let key_start = head[..equals]
        .rfind(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
        })
        .map_or(0, |position| position + 1);
    if !matches!(&head[key_start..equals], "alt" | "link") {
        return false;
    }
    start > 0
        && template
            .as_bytes()
            .get(start - 1)
            .is_some_and(|byte| matches!(byte, b'"' | b'\''))
}

/// Include parameters receive substituted content as argument text on live
/// Wikidot, the same textual position the `%%content{n}%%` and `%%body%%`
/// forms already occupy, rather than a rendered block in the row body.
fn list_pages_variable_inside_include_directive(template: &str, start: usize) -> bool {
    crate::services::render::include_attachment_owners::wikidot_include_directive_ranges(
        template,
    )
    .iter()
    .any(|range| range.start <= start && start < range.end)
}

pub(in crate::services::render) fn list_pages_unknown_link_target_slugs(
    template: &str,
) -> BTreeSet<String> {
    const MAX_UNKNOWN_LINK_TARGETS: usize = 128;

    let mut slugs = BTreeSet::new();
    for captures in LISTPAGES_VARIABLE_REGEX.captures_iter(template) {
        if !(list_pages_variable_capture_has_unknown_name(&captures)
            && captures.name("argument").is_none()
            && captures.name("length").is_none()
            && captures.name("format").is_none())
        {
            continue;
        }
        let Some(matched) = captures.get(0) else {
            continue;
        };
        if !list_pages_variable_starts_triple_link_target(template, matched.start()) {
            continue;
        }
        let tail = &template[matched.end()..];
        let Some(delimiter) = [tail.find('|'), tail.find("]]]")]
            .into_iter()
            .flatten()
            .min()
        else {
            continue;
        };
        if !tail[..delimiter].trim().is_empty() {
            continue;
        }
        if let Some(slug) = native_list_page_link_slug(&captures["name"]) {
            slugs.insert(slug);
            if slugs.len() >= MAX_UNKNOWN_LINK_TARGETS {
                break;
            }
        }
    }
    slugs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_insertion_tracks_only_escaped_directive_fragments() {
        let content = "before [[<unsafe>&]] after";
        let mut fragments = CompatTextFragments::new(content);
        let mut tracked = BTreeSet::new();
        let protected = protect_list_pages_content_insertion(
            content,
            &mut fragments,
            Some(&mut tracked),
        );

        assert_eq!(tracked.len(), 1);
        assert_eq!(
            fragments.logical_len_for_tracked_fragments(&protected, &tracked),
            Some("before ".len() + " after".len() + "[[&lt;unsafe&gt;&amp;]]".len()),
        );
        assert_eq!(
            fragments.restore(&protected),
            "before [[&lt;unsafe&gt;&amp;]] after",
        );
    }

    #[test]
    fn module_openings_are_detected_conservatively() {
        for source in [
            "plain text without markup",
            "a [[[some-page]]] link",
            "[[div]]not a module[[/div]]",
            "[[modulex]] is not the module tag",
            "[[ modules ]] has a plural name",
            "[[module-list]] is a different tag",
        ] {
            assert!(
                !list_pages_source_has_module_opening(source),
                "unexpected module opening in {source:?}",
            );
        }
        for source in [
            "[[module CSS]]",
            "[[ module ListPages category=\"x\"]]",
            "[[MODULE Rate]]",
            "[[\nmodule CSS]]",
            "before [[module]] after",
            "[[social]]",
            "text [[module",
        ] {
            assert!(
                list_pages_source_has_module_opening(source),
                "missed module opening in {source:?}",
            );
        }
    }

    #[test]
    fn unknown_link_targets_are_collected_only_for_the_complete_target() {
        assert_eq!(
            list_pages_unknown_link_target_slugs(concat!(
                "[[[%%unknown%%|LABEL]]] ",
                "[[[ %%OTHER%% |LABEL]]] ",
                "[[[prefix-%%ignored%%|LABEL]]] ",
                "[[[%%formatted|x%%|LABEL]]] ",
                "%%outside%%",
            )),
            BTreeSet::from(["other".to_owned(), "unknown".to_owned()]),
        );
    }

    #[test]
    fn ordered_attribute_scan_matches_independent_prefix_queries() {
        for template in [
            r#"plain %%title%% [[a href="%%name%%/%%title%%"]]%%title%%[[/a]]"#,
            r#"[[[a "x[[/b "%%title%%[[c "%%name%%]]]"#,
            r#"[[image src="α%%title%%" alt="β%%name%%"]] [[x "]]%%title%%"#,
            r#"[[x "[[[[y "%%name%%[[/z "%%title%%"#,
        ] {
            let mut scan = list_pages_quoted_attribute_scanner(template);
            for (start, _) in template.char_indices().chain([(template.len(), ' ')]) {
                assert_eq!(
                    scan(start),
                    list_pages_variable_inside_quoted_attribute(template, start),
                    "{template:?} at {start}",
                );
            }
        }
    }

    #[test]
    fn variables_inside_unclosed_quoted_attributes_are_detected() {
        let template = "[[div class=\"%%title%%\"]]";
        let start = template.find("%%title%%").expect("variable");
        assert!(list_pages_variable_inside_quoted_attribute(template, start));

        let template = "[[module ListPages\n  category=\"%%title%%\"]]";
        let start = template.find("%%title%%").expect("variable");
        assert!(list_pages_variable_inside_quoted_attribute(template, start));
    }

    #[test]
    fn variables_outside_quoted_attributes_are_not_detected() {
        for template in [
            "TITLE=%%title%%",
            "[[div class=\"closed\"]] %%title%%",
            "[[div class='%%title%%']]",
            "[[/div]] %%title%%",
            "%%title%% \"quoted prose\"",
        ] {
            let start = template.find("%%title%%").expect("variable");
            assert!(
                !list_pages_variable_inside_quoted_attribute(template, start),
                "{template:?}",
            );
        }
    }

    #[test]
    fn delayed_image_attributes_are_distinguished_from_other_quoted_attributes() {
        for template in [
            "[[image example.jpg alt=\"%%tags_linked%%\"]]",
            "[[image example.jpg link='%%tags_linked%%']]",
        ] {
            let start = template.find("%%tags_linked%%").expect("variable");
            assert!(
                list_pages_variable_inside_delayed_image_attribute(template, start),
                "{template:?}",
            );
        }

        for template in [
            "[[div class=\"%%tags_linked%%\"]]",
            "[[image example.jpg title=\"%%tags_linked%%\"]]",
            "[[image example.jpg alt=\"prefix%%tags_linked%%\"]]",
        ] {
            let start = template.find("%%tags_linked%%").expect("variable");
            assert!(
                !list_pages_variable_inside_delayed_image_attribute(template, start),
                "{template:?}",
            );
        }
    }

    #[test]
    fn variables_inside_multiline_include_parameters_are_detected() {
        let template = concat!(
            "[[include component:carrier\n",
            "|plain=%%content%%\n",
            "|body=%%body%%\n",
            "]]",
        );
        let start = template.find("%%content%%").expect("variable");
        assert!(list_pages_variable_inside_include_directive(
            template, start
        ));
    }

    #[test]
    fn variables_after_a_closed_include_are_not_detected() {
        let template = "[[include component:carrier]]\nPLAIN=%%content%%";
        let start = template.find("%%content%%").expect("variable");
        assert!(!list_pages_variable_inside_include_directive(
            template, start
        ));
    }

    #[test]
    fn include_parameter_detection_skips_quoted_closers() {
        let template =
            "[[include component:carrier |a=\"quoted ]] closer\" |plain=%%content%%]]";
        let start = template.find("%%content%%").expect("variable");
        assert!(list_pages_variable_inside_include_directive(
            template, start
        ));
    }

    #[test]
    fn plain_content_in_an_include_parameter_is_not_a_block() {
        let geometry = ListPagesContentGeometry {
            fullname_selection: true,
            exact_selection: true,
            category_selector_present: false,
            body_has_section_variable: true,
            body_has_non_content_variable: false,
        };
        let include_template = concat!(
            "[[include component:carrier\n",
            "|plain=%%content%%\n",
            "|section=%%content{1}%%\n",
            "]]",
        );
        let start = include_template.find("%%content%%").expect("variable");
        assert!(!list_pages_content_occurrence_is_block(
            include_template,
            start,
            "content",
            None,
            &geometry,
        ));

        let attribute_template = "[[div style=\"color: %%content%%;\"]]CARRIER[[/div]]";
        let start = attribute_template.find("%%content%%").expect("variable");
        assert!(!list_pages_content_occurrence_is_block(
            attribute_template,
            start,
            "content",
            None,
            &geometry,
        ));

        let body_template = "PLAIN-BEGIN|%%content%%|PLAIN-END";
        let start = body_template.find("%%content%%").expect("variable");
        assert!(list_pages_content_occurrence_is_block(
            body_template,
            start,
            "content",
            None,
            &geometry,
        ));
    }
}
