use std::ops::Range;

#[cfg(test)]
use crate::include_attachment_owners::{DirectiveEndScan, find_wikidot_directive_end};
#[cfg(test)]
use crate::literal_regions::LiteralRegionIndex;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentSectionSelector {
    Index(usize),
    Named(String),
}

impl ContentSectionSelector {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
            return trimmed.parse::<usize>().ok().map(Self::Index);
        }
        if trimmed
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        {
            return Some(Self::Named(trimmed.to_ascii_lowercase()));
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ContentSeparatorKind<'a> {
    Unnamed,
    Named(&'a str),
}

fn parse_wikidot_content_separator_line(line: &str) -> Option<ContentSeparatorKind<'_>> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.len() >= 4 && line.bytes().all(|character| character == b'=') {
        return Some(ContentSeparatorKind::Unnamed);
    }
    let eq_count = line.bytes().take_while(|byte| *byte == b'=').count();
    if matches!(eq_count, 4 | 5) {
        let rest = &line[eq_count..];
        if rest.starts_with([' ', '\t']) {
            let name = rest.trim();
            if !name.is_empty() {
                return Some(ContentSeparatorKind::Named(name));
            }
        }
    }
    None
}

fn wikidot_content_section_range(wikitext: &str, section: usize) -> Option<Range<usize>> {
    if section == 0 {
        return Some(0..0);
    }

    let mut current_section = 1usize;
    let mut section_start = 0usize;
    let mut line_start = 0usize;
    for line in wikitext.split_inclusive('\n') {
        let line_end = line_start + line.len();
        if parse_wikidot_content_separator_line(line).is_some() {
            if current_section == section {
                return Some(section_start..line_start);
            }
            current_section += 1;
            section_start = line_end;
        }
        line_start = line_end;
    }

    (current_section == section).then_some(section_start..wikitext.len())
}

fn wikidot_named_content_section_range(
    wikitext: &str,
    target_name: &str,
) -> Option<Range<usize>> {
    let mut active_start: Option<usize> = None;
    let mut line_start = 0usize;
    for line in wikitext.split_inclusive('\n') {
        let line_end = line_start + line.len();
        if let Some(kind) = parse_wikidot_content_separator_line(line) {
            if let Some(start) = active_start {
                return Some(start..line_start);
            }
            if let ContentSeparatorKind::Named(name) = kind
                && name.eq_ignore_ascii_case(target_name)
            {
                active_start = Some(line_end);
            }
        }
        line_start = line_end;
    }
    active_start.map(|start| start..wikitext.len())
}

pub fn wikidot_content_section_by_selector(
    wikitext: &str,
    selector: Option<&ContentSectionSelector>,
) -> String {
    match selector {
        None => wikitext.to_owned(),
        Some(ContentSectionSelector::Index(section)) => {
            wikidot_content_section_range(wikitext, *section)
                .map(|range| wikitext[range].trim_matches('\n').to_owned())
                .unwrap_or_default()
        }
        Some(ContentSectionSelector::Named(name)) => {
            wikidot_named_content_section_range(wikitext, name)
                .map(|range| wikitext[range].trim_matches('\n').to_owned())
                .unwrap_or_default()
        }
    }
}

pub fn wikidot_content_section(wikitext: &str, section: Option<usize>) -> String {
    let selector = section.map(ContentSectionSelector::Index);
    wikidot_content_section_by_selector(wikitext, selector.as_ref())
}

#[cfg(test)]
fn boundary_crosses_literal(
    literal_regions: &LiteralRegionIndex,
    boundary: usize,
    source_len: usize,
) -> bool {
    boundary > 0
        && boundary < source_len
        && literal_regions.contains(boundary - 1)
        && literal_regions.contains(boundary)
}

#[cfg(test)]
fn boundary_is_inside_wikidot_head(
    source: &str,
    literal_regions: &LiteralRegionIndex,
    boundary: usize,
) -> bool {
    let mut cursor = 0usize;
    while let Some(relative_start) = source[cursor..boundary].find("[[") {
        let start = cursor + relative_start;
        if literal_regions.contains(start) {
            cursor = start + 2;
            continue;
        }
        let DirectiveEndScan::Found(end) =
            find_wikidot_directive_end(source, start + 2, source.len())
        else {
            return true;
        };
        if boundary < end {
            return true;
        }
        cursor = end;
    }
    false
}

#[cfg(test)]
pub fn isolate_wikidot_content_section(wikitext: &str, section: usize) -> Option<String> {
    let range = wikidot_content_section_range(wikitext, section)?;
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    if boundary_crosses_literal(&literal_regions, range.start, wikitext.len())
        || boundary_crosses_literal(&literal_regions, range.end, wikitext.len())
    {
        return None;
    }

    let lowercase = wikitext.to_ascii_lowercase();
    if lowercase.contains("[[iftags")
        || lowercase.contains("[[/iftags")
        || wikitext.contains("[[#")
        || boundary_is_inside_wikidot_head(wikitext, &literal_regions, range.start)
        || boundary_is_inside_wikidot_head(wikitext, &literal_regions, range.end)
    {
        return None;
    }

    Some(wikitext[range].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolates_plain_sections() {
        let source = "first\n=====\nsecond\n=====\nthird\n";
        assert_eq!(
            isolate_wikidot_content_section(source, 2).as_deref(),
            Some("second\n"),
        );
        assert_eq!(wikidot_content_section(source, Some(3)), "third");
        assert_eq!(wikidot_content_section(source, Some(4)), "");
    }

    #[test]
    fn section_zero_is_empty_and_missing_section_is_passthrough() {
        let source = "first\n=====\nsecond\n";
        assert_eq!(wikidot_content_section(source, Some(0)), "");
        assert_eq!(wikidot_content_section("", Some(0)), "");
        assert_eq!(wikidot_content_section(source, None), source);
    }

    #[test]
    fn rejects_literal_context_crossing_a_section_boundary() {
        for source in [
            "[!--\n=====\n[[include component:cell]]\n--]\n",
            "[[code]]\n=====\n[[include component:cell]]\n[[/code]]\n",
        ] {
            assert_eq!(isolate_wikidot_content_section(source, 2), None, "{source}");
        }
    }

    #[test]
    fn raw_markers_on_separate_lines_do_not_make_a_section_boundary_literal() {
        // Wikidot never pairs `@@` across lines (`pair-across-lines-with-bold`
        // in wikidot-at-raw-preview-20261019.json), so these markers own nothing.
        assert_eq!(
            isolate_wikidot_content_section(
                "@@raw\n=====\n[[include component:cell]]\n@@\n",
                2
            )
            .as_deref(),
            Some("[[include component:cell]]\n@@\n"),
        );
    }

    #[test]
    fn rejects_conditionals_and_heads_crossing_a_section_boundary() {
        assert_eq!(
            isolate_wikidot_content_section(
                "[[iftags +scp]]\n=====\nbody\n[[/iftags]]\n",
                2,
            ),
            None,
        );
        assert_eq!(
            isolate_wikidot_content_section(
                "[[include component:cell | value=\"quoted ]] closer\" |\n=====\nother=x]]\n",
                2,
            ),
            None,
        );
        assert_eq!(
            isolate_wikidot_content_section(
                "[[#if 1 | [[iftags +scp]] | text ]]\n=====\nbody\n",
                2,
            ),
            None,
        );
    }

    #[test]
    fn recognizes_only_unescaped_exact_separator_lines() {
        let source = "one\n==== \ntwo\n ====\nthree\n@@====@@\nfour\n====\r\nfive\r\n";
        assert_eq!(
            wikidot_content_section(source, Some(1)),
            "one\n==== \ntwo\n ====\nthree\n@@====@@\nfour"
        );
        assert_eq!(wikidot_content_section(source, Some(2)), "five\r");
    }

    #[test]
    fn preserves_crlf_until_after_include_expansion() {
        let source = "before\r\n====\r\n[[include component:cell]]\r\n";
        assert_eq!(
            isolate_wikidot_content_section(source, 2).as_deref(),
            Some("[[include component:cell]]\r\n"),
        );
    }

    #[test]
    fn extracts_named_sections_case_insensitively() {
        let source =
            "prelude\n==== intro\nHello intro\n===== license\nCC BY-SA\n====\ntrailer\n";
        assert_eq!(
            wikidot_content_section_by_selector(
                source,
                ContentSectionSelector::parse("intro").as_ref(),
            ),
            "Hello intro"
        );
        assert_eq!(
            wikidot_content_section_by_selector(
                source,
                ContentSectionSelector::parse("LICENSE").as_ref(),
            ),
            "CC BY-SA"
        );
        assert_eq!(
            wikidot_content_section_by_selector(
                source,
                ContentSectionSelector::parse("missing").as_ref(),
            ),
            ""
        );
        assert_eq!(wikidot_content_section(source, Some(1)), "prelude");
        assert_eq!(wikidot_content_section(source, Some(2)), "Hello intro");
        assert_eq!(wikidot_content_section(source, Some(3)), "CC BY-SA");
        assert_eq!(wikidot_content_section(source, Some(4)), "trailer");
    }

    #[test]
    fn selectors_are_numbers_or_plain_names() {
        for (raw, expected) in [
            (" 2 ", Some(ContentSectionSelector::Index(2))),
            (
                "Intro-1_a",
                Some(ContentSectionSelector::Named("intro-1_a".to_owned())),
            ),
            ("", None),
            ("  ", None),
            ("a b", None),
            ("99999999999999999999999", None),
        ] {
            assert_eq!(ContentSectionSelector::parse(raw), expected, "{raw:?}");
        }
    }

    #[test]
    fn separators_need_a_space_and_a_text_to_carry_a_name() {
        for (line, expected) in [
            ("====\r\n", Some(ContentSeparatorKind::Unnamed)),
            ("==== intro ", Some(ContentSeparatorKind::Named("intro"))),
            ("=====\tintro", Some(ContentSeparatorKind::Named("intro"))),
            ("====  ", None),
            ("====intro", None),
            ("====== intro", None),
        ] {
            assert_eq!(
                parse_wikidot_content_separator_line(line),
                expected,
                "{line:?}"
            );
        }
    }

    #[test]
    fn boundaries_inside_or_after_an_unfinished_tag_are_rejected() {
        for (source, inside) in [
            ("a@@[[b@@|", false),
            ("[[div]]|", false),
            ("[[div |]]", true),
            ("[[div |", true),
        ] {
            let boundary = source.find('|').unwrap();
            let regions = LiteralRegionIndex::new_wikidot_syntax(source);
            assert_eq!(
                boundary_is_inside_wikidot_head(source, &regions, boundary),
                inside,
                "{source}",
            );
        }
    }
}
