/*
 * services/render/overrides_module.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::literal_regions::LiteralRegionIndex;
use super::module_arguments::{WikidotModuleArgumentValueKind, wikidot_module_arguments};
use super::module_tokens::scan_source_modules;
use super::preview_module::{
    metadata_body_has_forbidden_construct, render_metadata_body_plain_text,
};

const MAX_OVERRIDE_VALUE_CHARS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MetadataOverridesExtraction {
    pub(crate) wikitext: String,
    pub(crate) override_title: Option<String>,
    pub(crate) override_description: Option<String>,
}

pub(crate) fn extract_metadata_override_modules(
    wikitext: &str,
) -> MetadataOverridesExtraction {
    let literals = LiteralRegionIndex::new_wikidot_module_recognition(wikitext);
    let modules = scan_source_modules(wikitext, &literals, &["Overrides", "Description"]);
    if modules.is_empty() {
        return MetadataOverridesExtraction {
            wikitext: wikitext.to_owned(),
            override_title: None,
            override_description: None,
        };
    }

    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    let mut override_title = None;
    let mut override_description = None;
    let mut title_claimed = false;
    let mut description_claimed = false;
    for module in modules {
        let (module_title, module_description, remove_end) =
            if module.name.eq_ignore_ascii_case("overrides") {
                if module.body.is_some() || module.blank_body_close_end.is_some() {
                    continue;
                }
                let Some((title, description)) = parse_overrides_arguments(module.head)
                else {
                    continue;
                };
                (title, description, module.end)
            } else {
                if !module.head.trim().is_empty() {
                    continue;
                }
                if let Some(body) = module.body {
                    if metadata_body_has_forbidden_construct(body) {
                        continue;
                    }
                    let description = render_metadata_body_plain_text(body)
                        .and_then(|description| normalize_override_value(&description));
                    let Some(description) = description else {
                        continue;
                    };
                    (None, Some(description), module.end)
                } else if let Some(close_end) = module.blank_body_close_end {
                    (None, Some(String::new()), close_end)
                } else {
                    continue;
                }
            };

        if module_title.is_none() && module_description.is_none() {
            continue;
        }
        output.push_str(&wikitext[cursor..module.start]);
        cursor = remove_end;
        if !title_claimed && let Some(title) = module_title {
            title_claimed = true;
            override_title = Some(title);
        }
        if !description_claimed && let Some(description) = module_description {
            description_claimed = true;
            override_description = Some(description);
        }
    }
    if cursor == 0 {
        return MetadataOverridesExtraction {
            wikitext: wikitext.to_owned(),
            override_title: None,
            override_description: None,
        };
    }
    output.push_str(&wikitext[cursor..]);

    MetadataOverridesExtraction {
        wikitext: output,
        override_title,
        override_description,
    }
}

fn parse_overrides_arguments(head: &str) -> Option<(Option<String>, Option<String>)> {
    let arguments = wikidot_module_arguments(head)?;
    if arguments.is_empty() {
        return None;
    }
    let mut title = None;
    let mut description = None;
    for argument in arguments {
        if argument.op != "="
            || matches!(argument.value_kind, WikidotModuleArgumentValueKind::Bare)
        {
            return None;
        }
        let value = normalize_override_value(argument.value)?;
        if argument.key.eq_ignore_ascii_case("title") {
            if title.is_some() || value.is_empty() {
                return None;
            }
            title = Some(value);
        } else if argument.key.eq_ignore_ascii_case("description") {
            if description.is_some() {
                return None;
            }
            description = Some(value);
        } else {
            return None;
        }
    }
    if title.is_none() && description.is_none() {
        return None;
    }
    Some((title, description))
}

fn normalize_override_value(value: &str) -> Option<String> {
    let mut normalized = String::new();
    let mut pending_space = false;
    for character in value.chars() {
        if character.is_whitespace() {
            if !normalized.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if character.is_control() {
            return None;
        }
        if pending_space {
            normalized.push(' ');
            pending_space = false;
        }
        normalized.push(character);
    }
    if normalized.chars().count() > MAX_OVERRIDE_VALUE_CHARS {
        return None;
    }
    Some(normalized)
}

#[cfg(test)]
mod tests {
    use super::extract_metadata_override_modules;

    #[test]
    fn overrides_module_extracts_normalized_plaintext_and_is_hidden() {
        let extraction = extract_metadata_override_modules(
            "before\n[[module Overrides title=\"  Display   Title  \" description='A  plain description']]\nafter",
        );

        assert_eq!(extraction.wikitext, "before\n\nafter");
        assert_eq!(extraction.override_title.as_deref(), Some("Display Title"));
        assert_eq!(
            extraction.override_description.as_deref(),
            Some("A plain description"),
        );

        let extraction = extract_metadata_override_modules(
            "[[module oVeRrIdEs TiTlE = 'Case Title']]",
        );
        assert_eq!(extraction.wikitext, "");
        assert_eq!(extraction.override_title.as_deref(), Some("Case Title"));
    }

    #[test]
    fn description_body_uses_plaintext_extraction_and_is_hidden() {
        let extraction = extract_metadata_override_modules(
            "before\n[[module Description]]\nAlpha **beta** & gamma.\nsecond line\n[[/module]]\nafter",
        );

        assert_eq!(extraction.wikitext, "before\n\nafter");
        assert_eq!(extraction.override_title, None);
        assert_eq!(
            extraction.override_description.as_deref(),
            Some("Alpha beta & gamma. second line"),
        );
    }

    #[test]
    fn first_valid_assignment_per_field_wins_and_later_valid_modules_are_hidden() {
        let extraction = extract_metadata_override_modules(
            "[[module Overrides title=\"First title\"]]\n[[module Description]]\nFirst description\n[[/module]]\n[[module Overrides title=\"Second title\" description=\"Second description\"]]\n[[module Description]]\nReplacement description\n[[/module]]",
        );

        assert_eq!(extraction.wikitext, "\n\n\n");
        assert_eq!(extraction.override_title.as_deref(), Some("First title"));
        assert_eq!(
            extraction.override_description.as_deref(),
            Some("First description"),
        );
    }

    #[test]
    fn empty_description_is_explicit_and_empty_title_is_invalid() {
        let extraction = extract_metadata_override_modules(
            "[[module Overrides description=\"\"]]\n[[module Overrides title=\"\"]]",
        );

        assert_eq!(extraction.wikitext, "\n[[module Overrides title=\"\"]]");
        assert_eq!(extraction.override_title, None);
        assert_eq!(extraction.override_description.as_deref(), Some(""));
    }

    #[test]
    fn description_body_is_normalized_and_control_or_oversized_values_are_invalid() {
        let extraction = extract_metadata_override_modules(
            "[[module Description]]\n  Alpha   beta\n\ngamma  \n[[/module]]",
        );
        assert_eq!(
            extraction.override_description.as_deref(),
            Some("Alpha beta gamma"),
        );

        let oversized = format!("[[module Overrides title=\"{}\"]]", "x".repeat(4097),);
        let extraction = extract_metadata_override_modules(&oversized);
        assert_eq!(extraction.wikitext, oversized);
        assert_eq!(extraction.override_title, None);

        let control = "[[module Overrides title=\"bad\u{7}value\"]]";
        let extraction = extract_metadata_override_modules(control);
        assert_eq!(extraction.wikitext, control);
        assert_eq!(extraction.override_title, None);
    }

    #[test]
    fn malformed_or_literal_modules_are_not_owned() {
        for source in [
            "[[module Overrides]]",
            "[[module Overrides title=bare]]",
            "[[module Overrides title!=\"No\"]]",
            "[[module Overrides unknown=\"value\"]]",
            "[[module Overrides title=\"One\" title=\"Two\"]]",
            "[[module Overrides title=\"One\"]]\nbody\n[[/module]]",
            "[[module Description unexpected=\"yes\"]]\nBody\n[[/module]]",
            "[[module Description]]\n[[include component:x]]\n[[/module]]",
            "[[code]]\n[[module Overrides title=\"Literal\"]]\n[[/code]]",
            "x [[module Overrides title=\"Inline\"]]",
        ] {
            let extraction = extract_metadata_override_modules(source);
            assert_eq!(extraction.wikitext, source, "{source}");
            assert_eq!(extraction.override_title, None, "{source}");
            assert_eq!(extraction.override_description, None, "{source}");
        }
    }
}
