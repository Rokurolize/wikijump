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
use std::borrow::Cow;
use std::collections::BTreeMap;

const CONTENT_PLACEHOLDER: &str = "%%content%%";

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
    if page == template_page {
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

pub(crate) fn compose_template(template: &str, content: &str) -> String {
    compose_template_with_params("_template", template, content, &BTreeMap::new())
}

/// Composes a `_template` page around `content`. Component-style templates are
/// evaluated through the typed component system with `content` bound as the
/// page body slot; classic templates fall back to single `%%content%%`
/// placeholder substitution.
pub fn compose_template_with_params(
    template_name: &str,
    template: &str,
    content: &str,
    params: &BTreeMap<String, String>,
) -> String {
    match detect_template_mode(template) {
        TemplateCompositionMode::ComponentWrapper => {
            let def = parse_component_definition(template_name, template);
            let mut slots = BTreeMap::new();
            if !content.is_empty() {
                slots.insert("default".to_owned(), content.to_owned());
                slots.insert("content".to_owned(), content.to_owned());
                slots.insert("body".to_owned(), content.to_owned());
            }
            render_component_definition(&def, params, &slots)
        }
        TemplateCompositionMode::LegacyPlaceholder => {
            template.replacen(CONTENT_PLACEHOLDER, content, 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        TemplateCompositionMode, compose_template, compose_template_with_params,
        detect_template_mode, exact_template_slug,
    };
    use std::collections::BTreeMap;

    #[test]
    fn selects_only_the_exact_category_template() {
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
    }

    #[test]
    fn composes_the_observed_single_placeholder_without_inference() {
        assert_eq!(
            compose_template("BEFORE\n%%content%%\nAFTER", "BODY"),
            "BEFORE\nBODY\nAFTER",
        );
        assert_eq!(compose_template("NO PLACEHOLDER", "BODY"), "NO PLACEHOLDER");
        assert_eq!(
            compose_template("%%content%%|%%content%%", "BODY"),
            "BODY|%%content%%",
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
