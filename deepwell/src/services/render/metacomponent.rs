/*
 * services/render/metacomponent.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::iftags::wikidot_tag_conditions_match;
use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

const BEGIN_MARKER: &str = "[!-- Begin metacomponent context detection --]";
const END_MARKER: &str = "[!-- End metacomponent context detection --]";

static REVEAL_START_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[\[iftags[ \t]+(?P<spec>[^\]\r\n]+)\]\]-\]\[\[/iftags\]\]")
        .expect("metacomponent reveal start regex is valid")
});

static REVEAL_END_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[\[iftags[ \t]+(?P<spec>[^\]\r\n]+)\]\]\[!-\[\[/iftags\]\]- --\]")
        .expect("metacomponent reveal end regex is valid")
});

#[derive(Clone, Copy, Debug)]
pub(super) struct RootMetacomponentContext<'a> {
    tags: &'a [Cow<'a, str>],
}

impl<'a> RootMetacomponentContext<'a> {
    pub(super) fn from_root_tags(tags: &'a [Cow<'a, str>]) -> Self {
        Self { tags }
    }
}

struct GatedDocumentation<'a> {
    spec: &'a str,
    body: &'a str,
}

pub(super) fn select_root_metacomponent_documentation(
    source: &mut String,
    context: RootMetacomponentContext<'_>,
) {
    replace_complete_regions(source, |region| match gated_documentation(region) {
        Some(gated) if wikidot_tag_conditions_match(gated.spec, context.tags) => {
            Cow::Owned(format!("{}\n", gated.body))
        }
        Some(_) => Cow::Borrowed(""),
        None => Cow::Borrowed(region),
    });
}

pub(super) fn select_included_metacomponent_documentation(source: &mut String) {
    replace_complete_regions(source, |_| Cow::Borrowed(""));
}

fn replace_complete_regions(
    source: &mut String,
    replacement: impl Fn(&str) -> Cow<'_, str>,
) {
    if !source.contains(BEGIN_MARKER) {
        return;
    }
    let regions = complete_regions(source);
    if regions.is_empty() {
        return;
    }

    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    for (region_start, region_end) in regions {
        output.push_str(&source[cursor..region_start]);
        output.push_str(&replacement(&source[region_start..region_end]));
        cursor = region_end;
    }
    output.push_str(&source[cursor..]);
    *source = output;
}

fn complete_regions(source: &str) -> Vec<(usize, usize)> {
    let mut regions = Vec::new();
    let mut pending_begin = None;
    let mut in_code = false;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim();
        let lowercase = trimmed.to_ascii_lowercase();
        if !in_code && (lowercase == "[[code]]" || lowercase.starts_with("[[code ")) {
            in_code = true;
        } else if in_code && lowercase == "[[/code]]" {
            in_code = false;
        } else if !in_code && trimmed == BEGIN_MARKER {
            pending_begin = Some(offset);
        } else if !in_code
            && trimmed == END_MARKER
            && let Some(begin) = pending_begin.take()
        {
            regions.push((begin, offset + line.len()));
        }
        offset += line.len();
    }
    regions
}

fn gated_documentation(region: &str) -> Option<GatedDocumentation<'_>> {
    let mut starts = REVEAL_START_REGEX.captures_iter(region);
    let start = starts.next()?;
    let search_start = start.get_match().end();
    let content_start = search_start + region[search_start..].find('\n')? + 1;
    let content = &region[content_start..];
    let mut ends = REVEAL_END_REGEX.captures_iter(content);
    let end = ends.next()?;
    let spec = start.name("spec")?.as_str();
    let unambiguous = starts.next().is_none()
        && ends.next().is_none()
        && end.name("spec")?.as_str() == spec;
    unambiguous.then(|| GatedDocumentation {
        spec,
        body: content[..end.get_match().start()].trim_end_matches('\n'),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        BEGIN_MARKER, END_MARKER, RootMetacomponentContext,
        select_included_metacomponent_documentation,
        select_root_metacomponent_documentation,
    };
    use std::borrow::Cow;

    fn select_root_component(source: &mut String) {
        select_root_metacomponent_documentation(
            source,
            RootMetacomponentContext::from_root_tags(&[Cow::Borrowed("component")]),
        );
    }

    fn select_root_non_component(source: &mut String) {
        select_root_metacomponent_documentation(
            source,
            RootMetacomponentContext::from_root_tags(&[]),
        );
    }

    const REGION: &str = concat!(
        "[!-- Begin metacomponent context detection --]\n",
        "[!-- explanation --]\n",
        "[!-- -[[iftags +component]]-][[/iftags]]\n",
        "documentation\n",
        "[[code type=\"css\"]]\n",
        ".component { display: block; }\n",
        "[[/code]]\n",
        "[[iftags +component]][!-[[/iftags]]- --]\n",
        "[!-- End metacomponent context detection --]\n",
    );

    #[test]
    fn reveals_every_complete_root_component_region() {
        let mut source = format!("before\n{REGION}middle\n{REGION}after\n");
        select_root_component(&mut source);
        assert_eq!(
            source,
            concat!(
                "before\n",
                "documentation\n[[code type=\"css\"]]\n.component { display: block; }\n[[/code]]\n",
                "middle\n",
                "documentation\n[[code type=\"css\"]]\n.component { display: block; }\n[[/code]]\n",
                "after\n",
            ),
        );
    }

    #[test]
    fn removes_complete_regions_from_non_component_roots_and_includes() {
        for select in [
            select_root_non_component,
            select_included_metacomponent_documentation,
        ] {
            let mut source = format!("before\n{REGION}after\n");
            select(&mut source);
            assert_eq!(source, "before\nafter\n");
        }
    }

    #[test]
    fn removes_many_separated_regions_without_changing_retained_text() {
        const REGION_COUNT: usize = 4_096;

        let mut original = String::new();
        let mut expected = String::new();
        for index in 0..REGION_COUNT {
            original.push_str(BEGIN_MARKER);
            original.push('\n');
            original.push_str(END_MARKER);
            original.push('\n');
            let retained = format!("retained-{index}\n");
            original.push_str(&retained);
            expected.push_str(&retained);
        }

        let mut included = original.clone();
        select_included_metacomponent_documentation(&mut included);
        assert_eq!(included, expected);

        let mut root = original.clone();
        select_root_non_component(&mut root);
        assert_eq!(root, original);
    }

    #[test]
    fn root_documentation_follows_the_tag_condition_in_the_region() {
        let localized = REGION.replace("+component", "+コンポーネント");
        for (tags, expected) in [
            (
                vec![Cow::Borrowed("コンポーネント")],
                "before\ndocumentation\n[[code type=\"css\"]]\n.component { display: block; }\n[[/code]]\nafter\n",
            ),
            (vec![Cow::Borrowed("component")], "before\nafter\n"),
        ] {
            let mut source = format!("before\n{localized}after\n");
            select_root_metacomponent_documentation(
                &mut source,
                RootMetacomponentContext::from_root_tags(&tags),
            );
            assert_eq!(source, expected);
        }
    }

    #[test]
    fn preserves_root_regions_without_one_matching_pair_of_gates() {
        let mismatched =
            REGION.replace("[[iftags +component]][!-", "[[iftags +コンポーネント]][!-");
        let repeated_end = REGION.replace(
            "[!-- End",
            "[[iftags +component]][!-[[/iftags]]- --]\n[!-- End",
        );
        let ungated = format!("{BEGIN_MARKER}\nplain text\n{END_MARKER}\n");
        for original in [mismatched, repeated_end, ungated] {
            for select in [select_root_component, select_root_non_component] {
                let mut source = original.clone();
                select(&mut source);
                assert_eq!(source, original);
            }
        }
    }

    #[test]
    fn preserves_malformed_regions_and_continues_after_them() {
        let malformed = REGION.replace(
            "[[iftags +component]][!-[[/iftags]]- --]",
            "missing reveal end",
        );
        let mut source = format!("{malformed}{REGION}");
        select_root_component(&mut source);
        assert_eq!(
            source,
            format!(
                "{malformed}documentation\n[[code type=\"css\"]]\n.component {{ display: block; }}\n[[/code]]\n"
            ),
        );
    }

    #[test]
    fn skips_an_unterminated_begin_before_a_later_complete_region() {
        let mut source = format!(
            "[!-- Begin metacomponent context detection --]\nunterminated\n{REGION}"
        );
        select_root_component(&mut source);
        assert!(source.starts_with(
            "[!-- Begin metacomponent context detection --]\nunterminated\n"
        ));
        assert!(source.ends_with(
            "documentation\n[[code type=\"css\"]]\n.component { display: block; }\n[[/code]]\n",
        ));
    }

    #[test]
    fn preserves_ambiguous_reveal_sentinels() {
        let mut source = REGION.replace(
            "documentation\n",
            "documentation\n[[iftags +component]]-][[/iftags]]\n",
        );
        let original = source.clone();
        select_root_component(&mut source);
        assert_eq!(source, original);
    }

    #[test]
    fn does_not_recognize_markers_in_code_or_inline_literals() {
        let mut source = format!(
            "[[code]]\n{REGION}[[/code]]\n@@[!-- Begin metacomponent context detection --]@@\n"
        );
        let original = source.clone();
        select_root_non_component(&mut source);
        assert_eq!(source, original);
    }
}
