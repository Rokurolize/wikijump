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

use super::module_arguments::{WikidotModuleArgumentValueKind, wikidot_module_arguments};
use super::module_tokens::{literals_for_source_modules, scan_source_modules};
use super::preview_module::{
    extract_preview_module_metadata, metadata_body_has_forbidden_construct,
    render_metadata_body_plain_text,
};
use std::borrow::Cow;

const OVERRIDE_MODULE_NAMES: &[&str] = &[
    "Overrides",
    "Description",
    "Header",
    "NoIndex",
    "PrimaryImage",
];
const MAX_OVERRIDE_VALUE_CHARS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MetadataOverridesExtraction<'a> {
    pub(crate) wikitext: Cow<'a, str>,
    pub(crate) override_title: Option<String>,
    pub(crate) override_description: Option<String>,
    pub(crate) override_header_main: Option<String>,
    pub(crate) override_header_sub: Option<String>,
    pub(crate) override_noindex: bool,
    pub(crate) override_primary_image: Option<String>,
}

/// Removes the metadata-only modules, whose values are read separately.
pub(super) fn strip_page_metadata_modules(wikitext: &mut String) {
    let preview = extract_preview_module_metadata(wikitext).wikitext;
    let stripped = match extract_metadata_override_modules(&preview).wikitext {
        Cow::Owned(stripped) => Some(stripped),
        Cow::Borrowed(_) => None,
    };
    let stripped = match (stripped, preview) {
        (Some(stripped), _) | (None, Cow::Owned(stripped)) => stripped,
        (None, Cow::Borrowed(_)) => return,
    };
    *wikitext = stripped;
}

pub(crate) fn extract_metadata_override_modules(
    wikitext: &str,
) -> MetadataOverridesExtraction<'_> {
    let modules = literals_for_source_modules(wikitext, OVERRIDE_MODULE_NAMES)
        .map(|literals| scan_source_modules(wikitext, &literals, OVERRIDE_MODULE_NAMES))
        .unwrap_or_default();
    if modules.is_empty() {
        return MetadataOverridesExtraction {
            wikitext: Cow::Borrowed(wikitext),
            override_title: None,
            override_description: None,
            override_header_main: None,
            override_header_sub: None,
            override_noindex: false,
            override_primary_image: None,
        };
    }

    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    let mut override_title = None;
    let mut override_description = None;
    let mut override_header_main = None;
    let mut override_header_sub = None;
    let mut override_noindex = false;
    let mut override_primary_image = None;
    let mut title_claimed = false;
    let mut description_claimed = false;
    let mut header_main_claimed = false;
    let mut header_sub_claimed = false;
    let mut primary_image_claimed = false;
    for module in modules {
        let (
            module_title,
            module_description,
            module_header_main,
            module_header_sub,
            module_noindex,
            module_primary_image,
            remove_end,
        ) = if module.name.eq_ignore_ascii_case("overrides") {
            if module.body.is_some() || module.blank_body_close_end.is_some() {
                continue;
            }
            let Some((title, description, image)) =
                parse_overrides_arguments(module.head)
            else {
                continue;
            };
            (title, description, None, None, false, image, module.end)
        } else if module.name.eq_ignore_ascii_case("header") {
            if module.body.is_some() || module.blank_body_close_end.is_some() {
                continue;
            }
            let Some((main, sub)) = parse_header_arguments(module.head) else {
                continue;
            };
            (None, None, main, sub, false, None, module.end)
        } else if module.name.eq_ignore_ascii_case("noindex") {
            if !module.head.trim().is_empty()
                || module.body.is_some()
                || module.blank_body_close_end.is_some()
            {
                continue;
            }
            (None, None, None, None, true, None, module.end)
        } else if module.name.eq_ignore_ascii_case("primaryimage") {
            if !module.head.trim().is_empty() {
                if module.body.is_some() || module.blank_body_close_end.is_some() {
                    continue;
                }
                let Some(image) = parse_primary_image_arguments(module.head) else {
                    continue;
                };
                (None, None, None, None, false, Some(image), module.end)
            } else if let Some(body) = module.body {
                let Some(image) =
                    normalize_override_value(body).filter(|value| !value.is_empty())
                else {
                    continue;
                };
                (None, None, None, None, false, Some(image), module.end)
            } else {
                continue;
            }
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
                (None, Some(description), None, None, false, None, module.end)
            } else if let Some(close_end) = module.blank_body_close_end {
                (
                    None,
                    Some(String::new()),
                    None,
                    None,
                    false,
                    None,
                    close_end,
                )
            } else {
                continue;
            }
        };

        if module_title.is_none()
            && module_description.is_none()
            && module_header_main.is_none()
            && module_header_sub.is_none()
            && !module_noindex
            && module_primary_image.is_none()
        {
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
        if !header_main_claimed && let Some(main) = module_header_main {
            header_main_claimed = true;
            override_header_main = Some(main);
        }
        if !header_sub_claimed && let Some(sub) = module_header_sub {
            header_sub_claimed = true;
            override_header_sub = Some(sub);
        }
        if module_noindex {
            override_noindex = true;
        }
        if !primary_image_claimed && let Some(image) = module_primary_image {
            primary_image_claimed = true;
            override_primary_image = Some(image);
        }
    }
    if cursor == 0 {
        return MetadataOverridesExtraction {
            wikitext: Cow::Borrowed(wikitext),
            override_title: None,
            override_description: None,
            override_header_main: None,
            override_header_sub: None,
            override_noindex: false,
            override_primary_image: None,
        };
    }
    output.push_str(&wikitext[cursor..]);

    MetadataOverridesExtraction {
        wikitext: Cow::Owned(output),
        override_title,
        override_description,
        override_header_main,
        override_header_sub,
        override_noindex,
        override_primary_image,
    }
}

fn parse_overrides_arguments(
    head: &str,
) -> Option<(Option<String>, Option<String>, Option<String>)> {
    let arguments = wikidot_module_arguments(head)?;
    if arguments.is_empty() {
        return None;
    }
    let mut title = None;
    let mut description = None;
    let mut image = None;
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
        } else if argument.key.eq_ignore_ascii_case("image")
            || argument.key.eq_ignore_ascii_case("primaryImage")
            || argument.key.eq_ignore_ascii_case("primary_image")
        {
            if image.is_some() || value.is_empty() {
                return None;
            }
            image = Some(value);
        } else {
            return None;
        }
    }
    if title.is_none() && description.is_none() && image.is_none() {
        return None;
    }
    Some((title, description, image))
}

fn parse_primary_image_arguments(head: &str) -> Option<String> {
    let arguments = wikidot_module_arguments(head)?;
    if arguments.len() != 1 {
        return None;
    }
    let argument = &arguments[0];
    if argument.op != "="
        || matches!(argument.value_kind, WikidotModuleArgumentValueKind::Bare)
    {
        return None;
    }
    if !argument.key.eq_ignore_ascii_case("src")
        && !argument.key.eq_ignore_ascii_case("image")
        && !argument.key.eq_ignore_ascii_case("url")
    {
        return None;
    }
    let value = normalize_override_value(argument.value)?;
    (!value.is_empty()).then_some(value)
}

fn parse_header_arguments(head: &str) -> Option<(Option<String>, Option<String>)> {
    let arguments = wikidot_module_arguments(head)?;
    if arguments.is_empty() {
        return None;
    }
    let mut main = None;
    let mut sub = None;
    for argument in arguments {
        if argument.op != "="
            || matches!(argument.value_kind, WikidotModuleArgumentValueKind::Bare)
        {
            return None;
        }
        let value = normalize_override_value(argument.value)?;
        if argument.key.eq_ignore_ascii_case("main") {
            if main.is_some() || value.is_empty() {
                return None;
            }
            main = Some(value);
        } else if argument.key.eq_ignore_ascii_case("sub") {
            if sub.is_some() {
                return None;
            }
            sub = Some(value);
        } else {
            return None;
        }
    }
    if main.is_none() && sub.is_none() {
        return None;
    }
    Some((main, sub))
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
    use super::{extract_metadata_override_modules, strip_page_metadata_modules};
    use std::borrow::Cow;

    #[test]
    fn metadata_modules_are_stripped_and_other_text_is_not_copied() {
        for (source, expected) in [
            ("[[module Preview]]\nP\n[[/module]]\nBody", "\nBody"),
            ("[[module NoIndex]]\nBody", "\nBody"),
            (
                "[[module Preview]]\nP\n[[/module]]\n[[module NoIndex]]\nBody",
                "\n\nBody",
            ),
        ] {
            let mut text = source.to_owned();
            strip_page_metadata_modules(&mut text);
            assert_eq!(text, expected);
        }
        for source in [
            "Body",
            "[[module Preview x=\"y\"]]\nBody",
            "[[module Overrides]]\nBody",
            "[[code]]\n[[module NoIndex]]\n[[/code]]",
        ] {
            let mut text = source.to_owned();
            let address = text.as_ptr();
            strip_page_metadata_modules(&mut text);
            assert_eq!(text, source);
            assert_eq!(text.as_ptr(), address);
            assert!(matches!(
                extract_metadata_override_modules(source).wikitext,
                Cow::Borrowed(_),
            ));
        }
    }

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
            "[[module Header]]",
            "[[module Header main=bare]]",
            "[[module Header main!=\"No\"]]",
            "[[module Header unknown=\"value\"]]",
            "[[module Header main=\"One\" main=\"Two\"]]",
            "[[module Header main=\"One\"]]\nbody\n[[/module]]",
            "[[code]]\n[[module Header main=\"Literal\"]]\n[[/code]]",
            "x [[module Header main=\"Inline\"]]",
        ] {
            let extraction = extract_metadata_override_modules(source);
            assert_eq!(extraction.wikitext, source, "{source}");
            assert_eq!(extraction.override_title, None, "{source}");
            assert_eq!(extraction.override_description, None, "{source}");
            assert_eq!(extraction.override_header_main, None, "{source}");
            assert_eq!(extraction.override_header_sub, None, "{source}");
            assert!(!extraction.override_noindex, "{source}");
        }
    }

    #[test]
    fn standalone_overrides_before_quoted_close_keeps_content() {
        let extraction = extract_metadata_override_modules(
            "[[module Overrides title=\"Standalone Title\"]]\nVisible paragraph.\n> [[/module]]\nTrailing text.",
        );

        assert_eq!(
            extraction.override_title.as_deref(),
            Some("Standalone Title")
        );
        assert_eq!(
            extraction.wikitext,
            "\nVisible paragraph.\n> [[/module]]\nTrailing text.",
        );
    }

    #[test]
    fn header_module_extracts_and_is_hidden() {
        let extraction = extract_metadata_override_modules(
            "before\n[[module Header main=\"SCP Foundation\" sub=\"Secure, Contain, Protect\"]]\nafter",
        );
        assert_eq!(extraction.wikitext, "before\n\nafter");
        assert_eq!(
            extraction.override_header_main.as_deref(),
            Some("SCP Foundation"),
        );
        assert_eq!(
            extraction.override_header_sub.as_deref(),
            Some("Secure, Contain, Protect"),
        );
        assert_eq!(extraction.override_title, None);
        assert_eq!(extraction.override_description, None);
    }

    #[test]
    fn header_module_attributes_are_independent_and_case_insensitive() {
        let extraction =
            extract_metadata_override_modules("[[module hEaDeR MAIN='Main Only']]");
        assert_eq!(extraction.wikitext, "");
        assert_eq!(
            extraction.override_header_main.as_deref(),
            Some("Main Only")
        );
        assert_eq!(extraction.override_header_sub, None);

        let extraction =
            extract_metadata_override_modules("[[module Header sub=\"Sub Only\"]]");
        assert_eq!(extraction.wikitext, "");
        assert_eq!(extraction.override_header_main, None);
        assert_eq!(extraction.override_header_sub.as_deref(), Some("Sub Only"));
    }

    #[test]
    fn header_module_first_valid_wins_and_empty_main_invalid() {
        let extraction = extract_metadata_override_modules(
            "[[module Header main=\"First\" sub=\"First sub\"]]\n[[module Header main=\"Second\" sub=\"Second sub\"]]",
        );
        assert_eq!(extraction.wikitext, "\n");
        assert_eq!(extraction.override_header_main.as_deref(), Some("First"));
        assert_eq!(extraction.override_header_sub.as_deref(), Some("First sub"));

        let extraction = extract_metadata_override_modules("[[module Header main=\"\"]]");
        assert_eq!(extraction.wikitext, "[[module Header main=\"\"]]");
        assert_eq!(extraction.override_header_main, None);

        let extraction = extract_metadata_override_modules("[[module Header sub=\"\"]]");
        assert_eq!(extraction.wikitext, "");
        assert_eq!(extraction.override_header_sub.as_deref(), Some(""));
    }

    #[test]
    fn noindex_module_extracts_case_insensitively_and_strips_all_occurrences() {
        let extraction = extract_metadata_override_modules(
            "before\n[[module NoIndex]]\nmiddle\n[[module noindex   ]]\n[[module nOiNdEx]]\nafter",
        );

        assert!(extraction.override_noindex);
        assert_eq!(extraction.wikitext, "before\n\nmiddle\n\n\nafter");
        assert_eq!(extraction.override_title, None);
        assert_eq!(extraction.override_description, None);
        assert_eq!(extraction.override_header_main, None);
        assert_eq!(extraction.override_header_sub, None);
    }

    #[test]
    fn noindex_module_coexists_with_other_metadata_overrides() {
        let extraction = extract_metadata_override_modules(
            "[[module Overrides title=\"Hidden Title\"]]\n[[module NoIndex]]\n[[module Header main=\"Site\"]]\nbody",
        );

        assert!(extraction.override_noindex);
        assert_eq!(extraction.override_title.as_deref(), Some("Hidden Title"));
        assert_eq!(extraction.override_header_main.as_deref(), Some("Site"));
        assert_eq!(extraction.wikitext, "\n\n\nbody");
    }

    #[test]
    fn bodiless_noindex_leaves_following_text_and_stray_closer_intact() {
        let extraction =
            extract_metadata_override_modules("[[module NoIndex]]\nbody\n[[/module]]");

        assert!(extraction.override_noindex);
        assert_eq!(extraction.wikitext, "\nbody\n[[/module]]");
    }

    #[test]
    fn noindex_inside_layout_block_is_extracted_while_literal_and_nested_module_bodies_are_shielded()
     {
        let inside_div =
            extract_metadata_override_modules("[[div]]\n[[module NoIndex]]\n[[/div]]");
        assert!(inside_div.override_noindex);
        assert_eq!(inside_div.wikitext, "[[div]]\n\n[[/div]]");

        for shielded in [
            "x [[module NoIndex]]",
            "[[module NoIndex yes=\"true\"]]",
            "[[module NoIndex nofollow=\"true\"]]",
            "[[code]]\n[[module NoIndex]]\n[[/code]]",
            "[[html]]\n[[module NoIndex]]\n[[/html]]",
            "@@[[module NoIndex]]@@",
            "[!--\n[[module NoIndex]]\n--]",
            "<!--\n[[module NoIndex]]\n-->",
            "[[module CSS]]\n[[module NoIndex]]\n[[/module]]",
            "[[module Description]]\n[[module NoIndex]]\n[[/module]]",
        ] {
            let extraction = extract_metadata_override_modules(shielded);
            assert!(!extraction.override_noindex, "{shielded}");
            assert_eq!(extraction.wikitext, shielded, "{shielded}");
        }
    }

    #[test]
    fn extracts_primary_image_from_overrides_and_primary_image_module() {
        let from_overrides = extract_metadata_override_modules(
            "[[module Overrides image=\"/local--files/scp-173/hero.jpg\"]]\nBody",
        );
        assert_eq!(
            from_overrides.override_primary_image.as_deref(),
            Some("/local--files/scp-173/hero.jpg")
        );
        assert_eq!(from_overrides.wikitext, "\nBody");

        let from_attr = extract_metadata_override_modules(
            "[[module PrimaryImage src=\"https://example.com/cover.png\"]]\nBody",
        );
        assert_eq!(
            from_attr.override_primary_image.as_deref(),
            Some("https://example.com/cover.png")
        );
        assert_eq!(from_attr.wikitext, "\nBody");

        let from_body = extract_metadata_override_modules(
            "[[module PrimaryImage]]\n/local--files/tale/thumb.webp\n[[/module]]\nBody",
        );
        assert_eq!(
            from_body.override_primary_image.as_deref(),
            Some("/local--files/tale/thumb.webp")
        );
        assert_eq!(from_body.wikitext, "\nBody");
    }
}
