/*
 * services/render/ftml_ast_testing.rs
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

//! Flexible v2 FTML AST and HTML partial-matching test harness (WJ-1088).
//!
//! Addresses the brittleness of full-JSON AST and full-HTML equality fixtures:
//! - Accepts readable, unescaped multi-line wikitext fixtures (`=== INPUT ===`
//!   sections) instead of squashed JSON strings.
//! - Supports targeted partial AST assertions (e.g., verifying a `Style` or
//!   `Container` node exists without failing when unrelated fields change).
//! - Supports partial HTML fragment checks without forcing brittle plain-text
//!   render comparisons.

#![warn(missing_docs)]

use ftml::data::{PageInfo, ScoreValue};
use ftml::layout::Layout;
use ftml::render::Render;
use ftml::render::html::HtmlRender;
use ftml::settings::{WikitextMode, WikitextSettings};
use ftml::tree::{ContainerType, Element, Module, SyntaxTree};
use std::borrow::Cow;

/// Partial AST assertion evaluated recursively over an FTML [`SyntaxTree`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AstAssertion {
    /// Tree contains at least one [`Element::Container`] with the given type.
    HasContainer(ContainerType),
    /// Tree contains at least one style or CSS module node.
    HasAnyStyle,
    /// Tree contains at least one [`Element::Link`] node.
    HasAnyLink,
    /// Tree contains at least one [`Element::List`] node.
    HasAnyList,
    /// Tree contains at least one [`Element::Code`] node.
    HasAnyCode,
    /// Tree contains at least one [`Element::Table`] node.
    HasAnyTable,
    /// Tree contains a text/raw leaf containing the given substring.
    HasTextContaining(String),
}

/// Partial or exact HTML assertion evaluated against rendered HTML body output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HtmlAssertion {
    /// Rendered HTML contains the given substring.
    Contains(String),
    /// Rendered HTML does not contain the given substring.
    NotContains(String),
}

/// Declarative v2 FTML test case combining raw multi-line wikitext with
/// targeted partial AST, HTML, and warning assertions.
#[derive(Debug, Clone)]
pub struct FtmlTestCase {
    /// Human-readable test case name.
    pub name: String,
    /// Raw, unescaped multi-line wikitext input.
    pub wikitext: String,
    /// Wikitext parsing mode.
    pub mode: WikitextMode,
    /// Target layout (`Wikijump` or `Wikidot`).
    pub layout: Layout,
    /// Partial AST assertions to verify.
    pub ast_assertions: Vec<AstAssertion>,
    /// Partial HTML fragment assertions to verify.
    pub html_assertions: Vec<HtmlAssertion>,
    /// Optional expected maximum parse warning count.
    pub max_warnings: Option<usize>,
}

/// Outcome of running an [`FtmlTestCase`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtmlTestOutcome {
    /// Rendered HTML body.
    pub html: String,
    /// Number of FTML parse warnings/errors emitted.
    pub warning_count: usize,
    /// List of failed assertion messages (empty on pass).
    pub failures: Vec<String>,
}

impl FtmlTestOutcome {
    /// Returns `true` if every assertion passed.
    pub fn passed(&self) -> bool {
        self.failures.is_empty()
    }
}

fn default_test_page_info() -> PageInfo<'static> {
    PageInfo {
        page: Cow::Borrowed("test-page"),
        category: None,
        site: Cow::Borrowed("test-site"),
        title: Cow::Borrowed("Test Page"),
        alt_title: None,
        score: ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("en"),
    }
}

fn element_matches_assertion(element: &Element<'_>, assertion: &AstAssertion) -> bool {
    let direct = match (assertion, element) {
        (AstAssertion::HasContainer(expected), Element::Container(c)) => {
            c.ctype() == *expected
        }
        (AstAssertion::HasAnyStyle, Element::Style(_)) => true,
        (AstAssertion::HasAnyStyle, Element::Module(module)) => {
            matches!(module.as_ref(), Module::Css { .. })
        }
        (AstAssertion::HasAnyLink, Element::Link { .. }) => true,
        (AstAssertion::HasAnyList, Element::List { .. }) => true,
        (AstAssertion::HasAnyCode, Element::Code(_)) => true,
        (AstAssertion::HasAnyTable, Element::Table(_)) => true,
        (AstAssertion::HasTextContaining(needle), Element::Text(text))
        | (AstAssertion::HasTextContaining(needle), Element::Raw(text)) => {
            text.contains(needle.as_str())
        }
        _ => false,
    };
    if direct {
        return true;
    }

    match element {
        Element::Container(c) => c
            .elements()
            .iter()
            .any(|child| element_matches_assertion(child, assertion)),
        Element::Collapsible(collapsible) => collapsible
            .elements
            .iter()
            .any(|child| element_matches_assertion(child, assertion)),
        Element::List { items, .. } => items.iter().any(|item| match item {
            ftml::tree::ListItem::Elements { elements, .. } => elements
                .iter()
                .any(|child| element_matches_assertion(child, assertion)),
            ftml::tree::ListItem::SubList { element, .. } => {
                element_matches_assertion(element, assertion)
            }
        }),
        Element::Table(table) => table.rows.iter().any(|row| {
            row.cells.iter().any(|cell| {
                cell.elements
                    .iter()
                    .any(|child| element_matches_assertion(child, assertion))
            })
        }),
        _ => false,
    }
}

fn tree_matches_assertion(tree: &SyntaxTree<'_>, assertion: &AstAssertion) -> bool {
    tree.elements
        .iter()
        .any(|el| element_matches_assertion(el, assertion))
}

/// Executes `case` against FTML's tokenizer, parser, and HTML renderer and
/// returns all partial AST, HTML, and warning assertion results.
pub fn run_ftml_test_case(case: &FtmlTestCase) -> FtmlTestOutcome {
    let page_info = default_test_page_info();
    let settings = WikitextSettings::from_mode(case.mode, case.layout);
    let tokens = ftml::tokenize(&case.wikitext);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings);
    let mut failures = Vec::new();

    for ast_assert in &case.ast_assertions {
        if !tree_matches_assertion(&tree, ast_assert) {
            failures.push(format!(
                "[{}] AST assertion failed: {ast_assert:?}",
                case.name
            ));
        }
    }

    for html_assert in &case.html_assertions {
        match html_assert {
            HtmlAssertion::Contains(fragment) => {
                if !rendered.body.contains(fragment.as_str()) {
                    failures.push(format!(
                        "[{}] HTML missing expected fragment `{fragment}` in: {}",
                        case.name, rendered.body
                    ));
                }
            }
            HtmlAssertion::NotContains(fragment) => {
                if rendered.body.contains(fragment.as_str()) {
                    failures.push(format!(
                        "[{}] HTML unexpectedly contained `{fragment}`",
                        case.name
                    ));
                }
            }
        }
    }

    if let Some(max) = case.max_warnings
        && errors.len() > max
    {
        failures.push(format!(
            "[{}] expected at most {max} warnings, got {}",
            case.name,
            errors.len()
        ));
    }

    FtmlTestOutcome {
        html: rendered.body,
        warning_count: errors.len(),
        failures,
    }
}

/// Parses a readable multi-line fixture document into an [`FtmlTestCase`].
///
/// Supported section headers:
/// - `=== INPUT ===`
/// - `=== EXPECT_HTML_CONTAINS ===` (one fragment per non-empty line)
/// - `=== EXPECT_HTML_NOT_CONTAINS ===` (one fragment per non-empty line)
/// - `=== MAX_WARNINGS ===` (single integer)
pub fn parse_multiline_fixture(name: impl Into<String>, raw: &str) -> FtmlTestCase {
    let mut section = "";
    let mut input_lines = Vec::new();
    let mut html_assertions = Vec::new();
    let mut max_warnings = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("=== ") && trimmed.ends_with(" ===") {
            section = trimmed;
            continue;
        }
        match section {
            "=== INPUT ===" => input_lines.push(line),
            "=== EXPECT_HTML_CONTAINS ===" if !trimmed.is_empty() => {
                html_assertions.push(HtmlAssertion::Contains(trimmed.to_owned()));
            }
            "=== EXPECT_HTML_NOT_CONTAINS ===" if !trimmed.is_empty() => {
                html_assertions.push(HtmlAssertion::NotContains(trimmed.to_owned()));
            }
            "=== MAX_WARNINGS ===" if !trimmed.is_empty() => {
                max_warnings = trimmed.parse::<usize>().ok();
            }
            _ => {}
        }
    }

    FtmlTestCase {
        name: name.into(),
        wikitext: input_lines.join("\n"),
        mode: WikitextMode::Page,
        layout: Layout::Wikijump,
        ast_assertions: Vec::new(),
        html_assertions,
        max_warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v2_partial_matcher_verifies_bold_and_multiline_fixture() {
        let fixture = "\
=== INPUT ===
**abc**

* item one
* item two
=== EXPECT_HTML_CONTAINS ===
<strong>abc</strong>
<ul>
<li>item one</li>
=== EXPECT_HTML_NOT_CONTAINS ===
<script>
=== MAX_WARNINGS ===
0
";
        let mut case = parse_multiline_fixture("bold-and-list", fixture);
        case.ast_assertions
            .push(AstAssertion::HasContainer(ContainerType::Bold));
        case.ast_assertions.push(AstAssertion::HasAnyList);
        case.ast_assertions
            .push(AstAssertion::HasTextContaining("abc".to_owned()));

        let outcome = run_ftml_test_case(&case);
        assert!(outcome.passed(), "failures: {:?}", outcome.failures);
    }

    fn case(wikitext: &str, ast_assertions: Vec<AstAssertion>) -> FtmlTestCase {
        FtmlTestCase {
            ast_assertions,
            ..parse_multiline_fixture("case", &format!("=== INPUT ===\n{wikitext}"))
        }
    }

    #[test]
    fn ast_assertions_find_nested_elements() {
        let text = || AstAssertion::HasTextContaining("needle".to_owned());
        for (wikitext, assertion) in [
            (
                "[[module CSS]]\na{}\n[[/module]]",
                AstAssertion::HasAnyStyle,
            ),
            ("**[https://a.example x]**", AstAssertion::HasAnyLink),
            ("[[code]]\nx\n[[/code]]", AstAssertion::HasAnyCode),
            ("|| a ||", AstAssertion::HasAnyTable),
            ("|| needle ||", text()),
            ("* a\n * needle", text()),
            ("[[collapsible]]\nneedle\n[[/collapsible]]", text()),
            ("@@needle@@", text()),
        ] {
            let outcome = run_ftml_test_case(&case(wikitext, vec![assertion]));
            assert_eq!(outcome.failures, Vec::<String>::new(), "{wikitext}");
        }
    }

    #[test]
    fn failed_assertions_are_reported_with_the_case_name() {
        let mut case = parse_multiline_fixture(
            "broken",
            concat!(
                "ignored before the first section\n",
                "=== INPUT ===\n**bold** [[unknown]]\n",
                "=== EXPECT_HTML_CONTAINS ===\n\n<em>\n",
                "=== EXPECT_HTML_NOT_CONTAINS ===\n<strong>\n",
                "=== MAX_WARNINGS ===\n0\n",
            ),
        );
        case.ast_assertions.push(AstAssertion::HasAnyTable);

        let outcome = run_ftml_test_case(&case);
        assert!(!outcome.passed());
        assert!(outcome.warning_count > 0);
        assert_eq!(
            outcome.failures,
            [
                "[broken] AST assertion failed: HasAnyTable".to_owned(),
                format!(
                    "[broken] HTML missing expected fragment `<em>` in: {}",
                    outcome.html,
                ),
                "[broken] HTML unexpectedly contained `<strong>`".to_owned(),
                format!(
                    "[broken] expected at most 0 warnings, got {}",
                    outcome.warning_count,
                ),
            ],
        );
    }

    #[test]
    fn assertions_look_inside_directly_nested_lists() {
        let list = |items| Element::List {
            ltype: ftml::tree::ListType::Bullet,
            attributes: ftml::tree::AttributeMap::default(),
            items: Box::new(items),
            wikidot_explicit_block: false,
            wikidot_unclosed: false,
            wikidot_marker_head_spawn: false,
        };
        let inner = list(vec![ftml::tree::ListItem::Elements {
            attributes: ftml::tree::AttributeMap::default(),
            elements: Box::new(vec![Element::Text(Cow::Borrowed("two"))]),
        }]);
        let outer = list(vec![ftml::tree::ListItem::SubList {
            element: Box::new(inner),
        }]);
        for (needle, found) in [("two", true), ("three", false)] {
            let assertion = AstAssertion::HasTextContaining(needle.to_owned());
            assert_eq!(
                element_matches_assertion(&outer, &assertion),
                found,
                "{needle}"
            );
        }
    }
}
