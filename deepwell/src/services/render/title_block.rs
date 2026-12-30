/*
 * services/render/title_block.rs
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
use super::module_arguments::wikidot_module_arguments;
use regex::Regex;
use std::cell::LazyCell;
use std::sync::LazyLock;

const TITLE_BLOCK_PLACEHOLDER: &str = "WJTITLEBLOCKPLACEHOLDER9350";

static TITLE_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?im)^[ \t]*\[\[(?:titleblock|module[ \t]+titleblock)(?P<head>(?:"[^"]*"|'[^']*'|[^\]])*)\]\][ \t]*\r?$"#,
    )
    .expect("titleblock regex is valid")
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TitleBlockSpec {
    pub(crate) class_name: Option<String>,
    pub(crate) style: Option<String>,
    pub(crate) hide: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TitleBlockExtraction {
    pub(crate) wikitext: String,
    pub(crate) spec: Option<TitleBlockSpec>,
}

/// Extracts the first `[[titleblock ...]]` (or `[[module TitleBlock ...]]`)
/// outside literal regions, replacing it with a placeholder token so FTML
/// preserves its exact DOM position.
pub(crate) fn extract_title_block(wikitext: &str) -> TitleBlockExtraction {
    let literals =
        LazyCell::new(|| LiteralRegionIndex::new_wikidot_module_recognition(wikitext));
    let mut spec = None;
    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;

    for captures in TITLE_BLOCK_REGEX.captures_iter(wikitext) {
        let Some(matched) = captures.get(0) else {
            continue;
        };
        if literals.contains(matched.start()) {
            continue;
        }
        let head = captures.name("head").map(|m| m.as_str()).unwrap_or("");
        let parsed = parse_title_block_spec(head);
        output.push_str(&wikitext[cursor..matched.start()]);
        if spec.is_none() {
            spec = Some(parsed);
            output.push_str(TITLE_BLOCK_PLACEHOLDER);
        }
        cursor = matched.end();
    }

    if spec.is_none() {
        return TitleBlockExtraction {
            wikitext: wikitext.to_owned(),
            spec: None,
        };
    }

    output.push_str(&wikitext[cursor..]);
    TitleBlockExtraction {
        wikitext: output,
        spec,
    }
}

fn parse_title_block_spec(head: &str) -> TitleBlockSpec {
    let mut class_name = None;
    let mut style = None;
    let mut hide = false;

    if let Some(args) = wikidot_module_arguments(head) {
        for arg in args {
            let _ = arg.value_kind;
            let value = arg.value.trim();
            if arg.key.eq_ignore_ascii_case("class") && !value.is_empty() {
                class_name = Some(sanitize_class_list(value));
            } else if arg.key.eq_ignore_ascii_case("style") && !value.is_empty() {
                style = Some(sanitize_inline_style(value));
            } else if arg.key.eq_ignore_ascii_case("hide") {
                hide =
                    matches!(value.to_ascii_lowercase().as_str(), "true" | "1" | "yes");
            }
        }
    }

    TitleBlockSpec {
        class_name: class_name.filter(|s| !s.is_empty()),
        style: style.filter(|s| !s.is_empty()),
        hide,
    }
}

fn sanitize_class_list(raw: &str) -> String {
    raw.split_whitespace()
        .filter(|token| {
            token
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn sanitize_inline_style(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("expression(")
        || lower.contains("javascript:")
        || lower.contains("url(")
    {
        return String::new();
    }
    raw.replace('"', "'").replace(['<', '>'], "")
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub(crate) fn render_title_block_html(title: &str, spec: &TitleBlockSpec) -> String {
    let mut classes = String::from("page-title titleblock");
    if let Some(extra) = &spec.class_name {
        classes.push(' ');
        classes.push_str(extra);
    }

    let mut style_parts = Vec::new();
    if spec.hide {
        style_parts.push("display: none".to_owned());
    }
    if let Some(style) = &spec.style {
        style_parts.push(style.clone());
    }
    let style_attr = if style_parts.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", escape_html(&style_parts.join("; ")))
    };

    format!(
        "<div id=\"page-title\" class=\"{classes}\"{style_attr} data-wj-titleblock=\"true\">{}</div>",
        escape_html(title)
    )
}

pub(crate) fn apply_title_block_html(
    compiled_html: String,
    title: &str,
    spec: Option<&TitleBlockSpec>,
) -> String {
    let Some(spec) = spec else {
        return compiled_html;
    };
    let block_html = render_title_block_html(title, spec);
    let paragraph_wrapped = format!("<p>{TITLE_BLOCK_PLACEHOLDER}</p>");
    if compiled_html.contains(&paragraph_wrapped) {
        compiled_html.replacen(&paragraph_wrapped, &block_html, 1)
    } else if compiled_html.contains(TITLE_BLOCK_PLACEHOLDER) {
        compiled_html.replacen(TITLE_BLOCK_PLACEHOLDER, &block_html, 1)
    } else {
        compiled_html
    }
}

pub fn body_has_inline_title_block(compiled_body_html: &str) -> bool {
    compiled_body_html.contains("data-wj-titleblock=\"true\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_pages_without_titleblock_unchanged() {
        let src = "Hello world\n\nSecond paragraph.";
        let extracted = extract_title_block(src);
        assert_eq!(extracted.wikitext, src);
        assert!(extracted.spec.is_none());
    }

    #[test]
    fn moves_titleblock_and_applies_class_style_and_escaping() {
        let src = "Banner above\n\n[[titleblock class=\"custom-title\" style=\"text-align: center\"]]\n\nBody below";
        let extracted = extract_title_block(src);
        assert!(extracted.wikitext.contains(TITLE_BLOCK_PLACEHOLDER));
        let spec = extracted.spec.expect("titleblock should be extracted");
        assert_eq!(spec.class_name.as_deref(), Some("custom-title"));
        assert_eq!(spec.style.as_deref(), Some("text-align: center"));

        let rendered = apply_title_block_html(
            format!(
                "<p>Banner above</p>\n<p>{TITLE_BLOCK_PLACEHOLDER}</p>\n<p>Body below</p>"
            ),
            "SCP-001 <Redacted>",
            Some(&spec),
        );
        assert!(body_has_inline_title_block(&rendered));
        assert!(rendered.contains("id=\"page-title\""));
        assert!(rendered.contains("class=\"page-title titleblock custom-title\""));
        assert!(rendered.contains("SCP-001 &lt;Redacted&gt;"));
        assert!(
            rendered.find("Banner above").unwrap()
                < rendered.find("id=\"page-title\"").unwrap()
        );
        assert!(
            rendered.find("id=\"page-title\"").unwrap()
                < rendered.find("Body below").unwrap()
        );
    }

    #[test]
    fn ignores_titleblock_inside_code_and_supports_module_alias() {
        let src =
            "[[code]]\n[[titleblock]]\n[[/code]]\n\n[[module TitleBlock hide=\"true\"]]";
        let extracted = extract_title_block(src);
        let spec = extracted
            .spec
            .expect("module TitleBlock should be extracted");
        assert!(spec.hide);
        assert!(
            extracted
                .wikitext
                .contains("[[code]]\n[[titleblock]]\n[[/code]]")
        );

        let html = render_title_block_html("Hidden Title", &spec);
        assert!(html.contains("display: none"));
    }
}
