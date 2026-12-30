/*
 * services/render/preview_module.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::list_pages::list_pages_plain_text;
use super::literal_regions::LiteralRegionIndex;
use super::module_tokens::{literals_for_source_modules, scan_source_modules};
use ftml::data::PageInfo;
use ftml::layout::Layout;
use ftml::render::Render;
use ftml::render::html::HtmlRender;
use ftml::settings::{WikitextMode, WikitextSettings};
use std::borrow::Cow;

const PREVIEW_MODULE_NAMES: &[&str] = &["Preview"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PreviewModuleExtraction<'a> {
    pub(crate) wikitext: Cow<'a, str>,
    pub(crate) preview: Option<String>,
}

pub fn extract_preview_module_html(wikitext: &str) -> Option<String> {
    let literals = literals_for_source_modules(wikitext, PREVIEW_MODULE_NAMES)?;
    let modules = scan_source_modules(wikitext, &literals, PREVIEW_MODULE_NAMES);
    for module in modules {
        let valid = module.head.trim().is_empty()
            && (module
                .body
                .is_some_and(|body| !metadata_body_has_forbidden_construct(body))
                || module.blank_body_close_end.is_some());
        if !valid {
            continue;
        }
        return module.body.and_then(render_metadata_body_rich_html);
    }
    None
}

pub(super) fn render_metadata_body_rich_html(body: &str) -> Option<String> {
    let mut source = body.trim().to_owned();
    if source.is_empty() {
        return None;
    }
    ftml::preprocess_for_layout_with_html_blocks(&mut source, Layout::Wikidot, false);
    let mut settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    settings.enable_html_blocks = false;
    settings.enable_page_syntax = false;
    let page_info = PageInfo {
        page: Cow::Borrowed("preview"),
        category: None,
        site: Cow::Borrowed("preview"),
        title: Cow::Borrowed("Preview"),
        alt_title: None,
        score: ftml::data::ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("en"),
    };
    let tokens = ftml::tokenize(&source);
    let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    let html = HtmlRender.render(&tree, &page_info, &settings).body;
    let trimmed = html.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(crate) fn extract_preview_module_metadata(
    wikitext: &str,
) -> PreviewModuleExtraction<'_> {
    let modules = literals_for_source_modules(wikitext, PREVIEW_MODULE_NAMES)
        .map(|literals| scan_source_modules(wikitext, &literals, PREVIEW_MODULE_NAMES))
        .unwrap_or_default();
    if modules.is_empty() {
        return PreviewModuleExtraction {
            wikitext: Cow::Borrowed(wikitext),
            preview: None,
        };
    }

    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    let mut preview = None;
    let mut ownership_claimed = false;
    for module in modules {
        let valid = module.head.trim().is_empty()
            && (module
                .body
                .is_some_and(|body| !metadata_body_has_forbidden_construct(body))
                || module.blank_body_close_end.is_some());
        if !valid {
            continue;
        }
        output.push_str(&wikitext[cursor..module.start]);
        cursor = if module.body.is_some() {
            module.end
        } else {
            module
                .blank_body_close_end
                .expect("valid blank Preview module")
        };
        if !ownership_claimed {
            ownership_claimed = true;
            if let Some(body) = module.body {
                preview = render_metadata_body_plain_text(body);
            }
        }
    }
    if cursor == 0 {
        return PreviewModuleExtraction {
            wikitext: Cow::Borrowed(wikitext),
            preview: None,
        };
    }
    output.push_str(&wikitext[cursor..]);

    PreviewModuleExtraction {
        wikitext: Cow::Owned(output),
        preview,
    }
}

pub(super) fn metadata_body_has_forbidden_construct(body: &str) -> bool {
    let literals = LiteralRegionIndex::new_wikidot_module_recognition(body);
    let lower = body.to_ascii_lowercase();
    for token in ["[[module", "[[include"] {
        let mut cursor = 0usize;
        while let Some(relative) = lower[cursor..].find(token) {
            let position = cursor + relative;
            if !literals.contains(position) {
                return true;
            }
            cursor = position + token.len();
        }
    }
    false
}

pub(super) fn render_metadata_body_plain_text(body: &str) -> Option<String> {
    let mut source = body.trim().to_owned();
    if source.is_empty() {
        return None;
    }
    ftml::preprocess_for_layout(&mut source, Layout::Wikidot);
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let page_info = PageInfo {
        page: Cow::Borrowed("preview"),
        category: None,
        site: Cow::Borrowed("preview"),
        title: Cow::Borrowed("Preview"),
        alt_title: None,
        score: ftml::data::ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("en"),
    };
    let tokens = ftml::tokenize(&source);
    let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    let html = HtmlRender.render(&tree, &page_info, &settings).body;
    let text = list_pages_plain_text(&html);
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::extract_preview_module_metadata;

    #[test]
    fn preview_module_is_removed_and_rendered_as_plain_text() {
        let extraction = extract_preview_module_metadata(
            "before\n[[module Preview]]\nAlpha **beta** [[*user someone]].\nsecond line\n[[/module]]\nafter",
        );

        assert_eq!(extraction.wikitext, "before\n\nafter");
        assert_eq!(
            extraction.preview.as_deref(),
            Some("Alpha beta someone . second line")
        );
    }

    #[test]
    fn invalid_or_literal_preview_modules_are_not_owned() {
        for source in [
            "[[module Preview unexpected=\"yes\"]]\nAlpha\n[[/module]]",
            "[[module Preview]]\n[[include component:x]]\n[[/module]]",
            "[[module Preview]]\n[[module Rate]]\n[[/module]]",
            "[[code]]\n[[module Preview]]\nAlpha\n[[/module]]\n[[/code]]",
            "x [[module Preview]]\nAlpha\n[[/module]]",
        ] {
            let extraction = extract_preview_module_metadata(source);
            assert_eq!(extraction.wikitext, source, "{source}");
            assert_eq!(extraction.preview, None, "{source}");
        }
    }

    #[test]
    fn first_valid_preview_supplies_metadata_and_later_valid_modules_are_hidden() {
        let extraction = extract_preview_module_metadata(
            "[[module Preview]]\nFirst\n[[/module]]\nmiddle\n[[module Preview]]\nSecond\n[[/module]]",
        );

        assert_eq!(extraction.wikitext, "\nmiddle\n");
        assert_eq!(extraction.preview.as_deref(), Some("First"));
    }

    #[test]
    fn empty_first_valid_preview_claims_ownership_without_fallback_replacement() {
        let extraction = extract_preview_module_metadata(
            "[[module Preview]]\n[[/module]]\nmiddle\n[[module Preview]]\nSecond\n[[/module]]",
        );

        assert_eq!(extraction.wikitext, "\nmiddle\n");
        assert_eq!(extraction.preview, None);
    }

    #[test]
    fn preview_module_html_renders_rich_text_without_modules() {
        let html = super::extract_preview_module_html(
            "[[module Preview]]\nA **bold** and //italic// summary.\n[[/module]]\nBody text.",
        )
        .expect("rich html preview");
        assert!(html.contains("<strong>bold</strong>"));
        assert!(html.contains("<em>italic</em>"));
        assert!(!html.contains("Body text."));

        assert!(
            super::extract_preview_module_html(
                "[[module Preview]]\n[[module Rate]]\n[[/module]]"
            )
            .is_none()
        );
    }

    #[test]
    fn preview_module_html_keeps_adjacent_html_blocks_in_one_paragraph() {
        let html = super::extract_preview_module_html(
            "[[module Preview]]\n[[html]]\na\n[[/html]]\n[[html]]\nb\n[[/html]]\n[[/module]]",
        )
        .expect("rich html preview");
        assert_eq!(html.matches("<p>").count(), 1, "{html}");
        assert!(html.contains("[[/html]]<br />"), "{html}");
    }
}
