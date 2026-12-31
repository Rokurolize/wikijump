/*
 * services/blueprint/template.rs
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

use crate::services::render::component_system::{
    parse_component_definition, render_component_definition,
};
use crate::services::render::literal_regions::LiteralRegionIndex;
use crate::services::render::page_context::{
    PageContextSnapshot, protected_module_body_ranges,
};
use regex::Regex;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// Composition strategy for a category `_template` page (#3205 / WJ-849).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateCompositionMode {
    /// Classic Wikidot search-and-replace of `%%content%%`.
    LegacyPlaceholder,
    /// Component-based `_template` wrapper that receives the page body via
    /// hygienic slots (`[[slot]]` / `[[slot content]]` / `{{$content}}` /
    /// `{{$body}}`) and supports typed `[[param ...]]` declarations.
    ComponentWrapper,
}

pub(super) fn exact_template_slug<'a>(
    category: Option<&'a str>,
    page: &str,
    template_page: &'a str,
) -> Option<Cow<'a, str>> {
    if page == template_page || page.starts_with('_') {
        return None;
    }

    Some(match category {
        Some(category) => Cow::Owned(format!("{category}:{template_page}")),
        None => Cow::Borrowed(template_page),
    })
}

/// Detects whether a `_template` page uses the component-based wrapper model
/// (#3205) or classic Wikidot `%%content%%` placeholder substitution.
pub fn detect_template_mode(template: &str) -> TemplateCompositionMode {
    let lower = template.to_ascii_lowercase();
    if lower.contains("[[param ")
        || lower.contains("[[param\t")
        || lower.contains("[[slot")
        || lower.contains("{{$content}}")
        || lower.contains("{{$body}}")
    {
        TemplateCompositionMode::ComponentWrapper
    } else {
        TemplateCompositionMode::LegacyPlaceholder
    }
}

pub(crate) const TEMPLATE_PLACEHOLDER_REGEX: &str = r"(?i)%%(?:(?P<chain>(?:parent|root|context\[[0-9]+\])::|\^+))?(?P<var>[a-z0-9_][a-z0-9_]*)(?:\{(?P<arg>[^}\r\n]*)\})?(?:\|(?P<format>[^\r\n]*?))?%%";

static TEMPLATE_PLACEHOLDER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(TEMPLATE_PLACEHOLDER_REGEX).expect("template placeholder regex is valid")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SplitTemplateSource<'a> {
    pub template: &'a str,
    pub default_content: Option<&'a str>,
}

fn is_template_separator_line(line: &str) -> bool {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    line.len() >= 4 && line.bytes().all(|byte| byte == b'=')
}

pub(crate) fn split_template_source(template: &str) -> SplitTemplateSource<'_> {
    let mut line_start = 0usize;
    for line in template.split_inclusive('\n') {
        let line_end = line_start + line.len();
        if is_template_separator_line(line) {
            return SplitTemplateSource {
                template: &template[..line_start],
                default_content: Some(&template[line_end..]),
            };
        }
        line_start = line_end;
    }
    SplitTemplateSource {
        template,
        default_content: None,
    }
}

pub(crate) fn template_default_content(template: &str) -> Option<&str> {
    split_template_source(template).default_content
}

fn trim_section_newlines(section: &str) -> &str {
    section.trim_matches(|character| matches!(character, '\n' | '\r'))
}

pub(crate) fn template_content_sections(content: &str) -> Vec<&str> {
    let mut sections = Vec::new();
    let mut section_start = 0usize;
    let mut line_start = 0usize;
    for line in content.split_inclusive('\n') {
        let line_end = line_start + line.len();
        if is_template_separator_line(line) {
            sections.push(trim_section_newlines(&content[section_start..line_start]));
            section_start = line_end;
        }
        line_start = line_end;
    }
    sections.push(trim_section_newlines(&content[section_start..]));
    sections
}

fn resolve_content_section(sections: &[&str], argument: Option<&str>) -> Option<String> {
    let argument = argument?;
    let Ok(section) = argument.trim().parse::<usize>() else {
        return Some(String::new());
    };
    if section == 0 {
        return Some(String::new());
    }
    Some(
        sections
            .get(section - 1)
            .copied()
            .unwrap_or_default()
            .to_owned(),
    )
}

pub(crate) fn compose_template(template: &str, content: &str) -> String {
    compose_template_with_params("_template", template, content, &BTreeMap::new())
}

/// Composes a `_template` page around `content`. Component-style templates are
/// evaluated through the typed component system with `content` bound as the
/// page body slot; classic templates substitute every `%%content%%` and
/// `%%content{n}%%` token with the page body or its numbered sections.
pub fn compose_template_with_params(
    template_name: &str,
    template: &str,
    content: &str,
    params: &BTreeMap<String, String>,
) -> String {
    compose_template_with_snapshot(template_name, template, content, params, None)
}

pub(crate) fn compose_template_with_snapshot(
    template_name: &str,
    template: &str,
    content: &str,
    params: &BTreeMap<String, String>,
    snapshot: Option<&PageContextSnapshot>,
) -> String {
    let split = split_template_source(template);
    let template_part = split.template;
    match detect_template_mode(template_part) {
        TemplateCompositionMode::ComponentWrapper => {
            let def = parse_component_definition(template_name, template_part);
            let mut slots = BTreeMap::new();
            if !content.is_empty() {
                slots.insert("default".to_owned(), content.to_owned());
                slots.insert("content".to_owned(), content.to_owned());
                slots.insert("body".to_owned(), content.to_owned());
            }
            render_component_definition(&def, params, &slots)
        }
        TemplateCompositionMode::LegacyPlaceholder => {
            compose_legacy_template(template_part, content, snapshot)
        }
    }
}

const PAGE_INFO_TEMPLATE_VARIABLES: &[&str] = &[
    "fullname",
    "name",
    "category",
    "title",
    "title_linked",
    "alt_title",
    "site",
    "tags",
    "_tags",
    "tags_linked",
    "tagslinked",
    "_tags_linked",
    "rating",
    "language",
];

pub(crate) fn template_requires_page_snapshot(template: &str) -> bool {
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(template);
    let module_ranges = protected_module_body_ranges(template, &literal_regions);
    for captures in TEMPLATE_PLACEHOLDER_RE.captures_iter(template) {
        let full = captures.get(0).expect("placeholder regex has a full match");
        if literal_regions.contains(full.start())
            || module_ranges
                .iter()
                .any(|range| full.start() >= range.start && full.start() < range.end)
        {
            continue;
        }
        if captures.name("chain").is_some() {
            return true;
        }
        let var_name = captures
            .name("var")
            .map_or("", |matched| matched.as_str())
            .to_ascii_lowercase();
        if var_name == "content" || var_name.starts_with("form_") {
            continue;
        }
        if !PAGE_INFO_TEMPLATE_VARIABLES.contains(&var_name.as_str()) {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TemplatePlaceholder<'a> {
    pub chain: Option<&'a str>,
    pub var_name: &'a str,
    pub argument: Option<&'a str>,
    pub format: Option<&'a str>,
}

#[derive(Debug)]
pub(crate) struct TemplateReplacement {
    pub text: String,
    pub strip_preceding_star: bool,
}

impl TemplateReplacement {
    pub(crate) fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            strip_preceding_star: false,
        }
    }
}

pub(crate) fn compose_legacy_template_with_resolver(
    template: &str,
    mut resolve: impl FnMut(TemplatePlaceholder<'_>, &str) -> Option<TemplateReplacement>,
) -> String {
    if !template.contains("%%") {
        return template.to_owned();
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(template);
    let module_ranges = protected_module_body_ranges(template, &literal_regions);
    let mut output = String::with_capacity(template.len());
    let mut cursor = 0usize;
    for captures in TEMPLATE_PLACEHOLDER_RE.captures_iter(template) {
        let full = captures.get(0).expect("placeholder regex has a full match");
        if literal_regions.contains(full.start())
            || module_ranges
                .iter()
                .any(|range| full.start() >= range.start && full.start() < range.end)
        {
            continue;
        }
        let placeholder = TemplatePlaceholder {
            chain: captures.name("chain").map(|matched| matched.as_str()),
            var_name: captures.name("var").map_or("", |matched| matched.as_str()),
            argument: captures.name("arg").map(|matched| matched.as_str()),
            format: captures.name("format").map(|matched| matched.as_str()),
        };
        output.push_str(&template[cursor..full.start()]);
        let Some(replacement) = resolve(placeholder, &output) else {
            output.push_str(&template[full.start()..full.end()]);
            cursor = full.end();
            continue;
        };
        if replacement.strip_preceding_star {
            output.pop();
        }
        output.push_str(&replacement.text);
        cursor = full.end();
    }
    output.push_str(&template[cursor..]);
    output
}

fn compose_legacy_template(
    template: &str,
    content: &str,
    snapshot: Option<&PageContextSnapshot>,
) -> String {
    let sections = template_content_sections(content);
    compose_legacy_template_with_resolver(template, |placeholder, _| {
        let TemplatePlaceholder {
            chain,
            var_name,
            argument,
            format,
        } = placeholder;
        let text = if var_name.eq_ignore_ascii_case("content") {
            if argument.is_none() {
                Some(content.to_owned())
            } else {
                resolve_content_section(&sections, argument)
            }
        } else if chain.is_some() {
            None
        } else {
            snapshot.and_then(|snapshot| {
                snapshot.resolve_variable_with(var_name, argument, format)
            })
        };
        text.map(TemplateReplacement::plain)
    })
}

#[cfg(test)]
mod tests {
    use super::{
        TemplateCompositionMode, compose_template, compose_template_with_params,
        detect_template_mode, exact_template_slug, template_content_sections,
        template_default_content, template_requires_page_snapshot,
    };
    use std::collections::BTreeMap;

    #[test]
    fn selects_only_the_exact_category_template_and_excludes_hidden_pages() {
        assert_eq!(
            exact_template_slug(None, "article", "_template").as_deref(),
            Some("_template"),
        );
        assert_eq!(
            exact_template_slug(Some("scp"), "article", "_template").as_deref(),
            Some("scp:_template"),
        );
        assert_eq!(exact_template_slug(None, "_template", "_template"), None);
        assert_eq!(
            exact_template_slug(Some("scp"), "_template", "_template"),
            None,
        );
        assert_eq!(exact_template_slug(None, "_header", "_template"), None);
        assert_eq!(
            exact_template_slug(Some("scp"), "_start", "_template"),
            None,
        );
        assert_eq!(
            exact_template_slug(Some("scp"), "page_under_score", "_template").as_deref(),
            Some("scp:_template"),
        );
    }

    #[test]
    fn detects_db_backed_variables_outside_literal_and_module_regions() {
        assert!(!template_requires_page_snapshot(
            "%%name%%|%%form_raw{x}%%|%%content%%"
        ));
        assert!(!template_requires_page_snapshot(
            "@@%%created_at%%@@\n[[module css]]\n%%created_by%%\n[[/module]]\n%%title%%"
        ));
        assert!(template_requires_page_snapshot("%%created_at%%"));
        assert!(template_requires_page_snapshot("%%parent::name%%"));
    }

    #[test]
    fn composes_all_plain_and_numbered_content_placeholders() {
        assert_eq!(
            compose_template("BEFORE\n%%content%%\nAFTER", "BODY"),
            "BEFORE\nBODY\nAFTER",
        );
        assert_eq!(compose_template("NO PLACEHOLDER", "BODY"), "NO PLACEHOLDER");
        assert_eq!(
            compose_template("%%content%%|%%content%%", "BODY"),
            "BODY|BODY",
        );
        assert_eq!(
            compose_template(
                "ONE=[%%content{1}%%] TWO=[%%content{2}%%] THREE=[%%content{3}%%]",
                "AAA\n====\nBBB",
            ),
            "ONE=[AAA] TWO=[BBB] THREE=[]",
        );
        assert_eq!(
            compose_template(
                "ONE=[%%content{1}%%] ONE_AGAIN=[%%content{1}%%] RAW=[%%content%%]",
                "AAA\n=====\nBBB",
            ),
            "ONE=[AAA] ONE_AGAIN=[AAA] RAW=[AAA\n=====\nBBB]",
        );
        assert_eq!(
            compose_template(
                "WHOLE=[%%content{1}%%] EMPTY=[%%content{2}%%]",
                "ONLY_LINE",
            ),
            "WHOLE=[ONLY_LINE] EMPTY=[]",
        );
        assert_eq!(
            compose_template("%%content{0}%%|%%content{99}%%", "AAA\n====\nBBB"),
            "|",
        );
    }

    #[test]
    fn escaped_and_named_separator_lines_do_not_split_content() {
        let source = "AAA\n@@====@@\n==== \n ====\n==== named\nBBB\n====\nCCC";
        assert_eq!(
            template_content_sections(source),
            vec!["AAA\n@@====@@\n==== \n ====\n==== named\nBBB", "CCC",],
        );
        assert_eq!(
            compose_template(
                "PLAIN=[%%content%%] ONE=[%%content{1}%%] TWO=[%%content{2}%%]",
                source,
            ),
            "PLAIN=[AAA\n@@====@@\n==== \n ====\n==== named\nBBB\n====\nCCC] ONE=[AAA\n@@====@@\n==== \n ====\n==== named\nBBB] TWO=[CCC]",
        );
    }

    #[test]
    fn splits_default_content_from_template_source() {
        assert_eq!(template_default_content("BEFORE\n%%content%%\nAFTER"), None);
        assert_eq!(
            template_default_content(
                "BEFORE\n%%content%%\nAFTER\n====\nDEFAULT\n====\nMORE"
            ),
            Some("DEFAULT\n====\nMORE"),
        );
        assert_eq!(
            template_default_content("BEFORE\n==== \nNOT_DEFAULT\n====\nDEFAULT"),
            Some("DEFAULT"),
        );
        assert_eq!(
            template_default_content("BEFORE\n@@====@@\nNOT_DEFAULT\n=====\nDEFAULT"),
            Some("DEFAULT"),
        );
        assert_eq!(
            compose_template("BEFORE\n%%content%%\nAFTER\n====\nDEFAULT", "BODY"),
            "BEFORE\nBODY\nAFTER\n",
        );
    }

    #[test]
    fn issue_3205_composes_component_based_template_with_slots_and_typed_params() {
        let template = concat!(
            "[[param name=\"banner\" type=\"string\" default=\"SCP Archive\"]]\n",
            "[[div class=\"template-shell\"]]\n",
            "== {{$banner}} ==\n",
            "[[slot content]]Empty article body[[/slot]]\n",
            "[[/div]]",
        );
        assert_eq!(
            detect_template_mode(template),
            TemplateCompositionMode::ComponentWrapper
        );

        let rendered = compose_template(template, "Item #: SCP-173");
        assert!(rendered.contains("== SCP Archive =="), "{rendered}");
        assert!(rendered.contains("Item #: SCP-173"), "{rendered}");
        assert!(!rendered.contains("Empty article body"), "{rendered}");

        let empty_rendered = compose_template(template, "");
        assert!(
            empty_rendered.contains("Empty article body"),
            "{empty_rendered}"
        );

        let mut params = BTreeMap::new();
        params.insert("banner".to_owned(), "Tale Hub".to_owned());
        let custom = compose_template_with_params(
            "tale:_template",
            template,
            "Once upon a time",
            &params,
        );
        assert!(custom.contains("== Tale Hub =="), "{custom}");
        assert!(custom.contains("Once upon a time"), "{custom}");
        assert_eq!(
            detect_template_mode("BEFORE\n%%content%%\nAFTER"),
            TemplateCompositionMode::LegacyPlaceholder
        );
    }
}
