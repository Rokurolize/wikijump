use super::compat::CompatHtmlFragments;
use super::literal_regions::LiteralRegionIndex;
use super::module_tokens::{literals_for_source_modules, scan_source_modules};
use regex::Regex;
use std::sync::LazyLock;

static SVG_BLOCK_OPENER_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i-u)\[\[svg").expect("svg block opener regex is valid")
});

static SVG_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[svg(?P<attrs>[^\]]*)\]\](?P<body>.*?)\[\[/svg\]\]")
        .expect("svg block regex is valid")
});

const FORBIDDEN_SVG_TAGS: &[&str] = &[
    "script",
    "foreignobject",
    "iframe",
    "object",
    "embed",
    "style",
    "animate",
    "animatemotion",
    "animatetransform",
    "set",
    "handler",
    "listener",
    "meta",
    "link",
];

static FORBIDDEN_TAG_BLOCK_REGEXES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    FORBIDDEN_SVG_TAGS
        .iter()
        .map(|tag| {
            Regex::new(&format!(r"(?is)<{tag}\b[^>]*>.*?</{tag}\s*>"))
                .expect("forbidden tag block regex is valid")
        })
        .collect()
});

static FORBIDDEN_SELF_CLOSING_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?is)<(script|foreignobject|iframe|object|embed|style|animate|animatemotion|animatetransform|set|handler|listener|meta|link)\b[^>]*/?>",
    )
    .expect("forbidden self-closing tag regex is valid")
});

static HTML_COMMENT_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->").expect("html comment regex is valid"));

static XML_DECL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<\?(?:xml|xml-stylesheet)[^>]*\?>|<!DOCTYPE[^>]*>")
        .expect("xml decl regex is valid")
});

static TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<(/?)([a-zA-Z][a-zA-Z0-9:_-]*)([^>]*)>").expect("tag regex")
});

static ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)([a-zA-Z_:][a-zA-Z0-9:._-]*)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>/]+))"#,
    )
    .expect("attr regex")
});

const ALLOWED_SVG_TAGS: &[&str] = &[
    "svg",
    "g",
    "path",
    "circle",
    "ellipse",
    "rect",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "defs",
    "lineargradient",
    "radialgradient",
    "stop",
    "clippath",
    "mask",
    "pattern",
    "title",
    "desc",
    "symbol",
    "use",
    "marker",
];

const ALLOWED_SVG_ATTRS: &[&str] = &[
    "xmlns",
    "viewbox",
    "width",
    "height",
    "x",
    "y",
    "x1",
    "y1",
    "x2",
    "y2",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "d",
    "points",
    "fill",
    "fill-opacity",
    "fill-rule",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-opacity",
    "opacity",
    "transform",
    "class",
    "id",
    "role",
    "aria-label",
    "aria-hidden",
    "preserveaspectratio",
    "offset",
    "stop-color",
    "stop-opacity",
    "gradientunits",
    "gradienttransform",
    "clip-path",
    "clip-rule",
    "mask",
    "font-size",
    "font-family",
    "font-weight",
    "text-anchor",
    "dominant-baseline",
    "dx",
    "dy",
    "marker-start",
    "marker-mid",
    "marker-end",
    "markerwidth",
    "markerheight",
    "refx",
    "refy",
    "orient",
    "href",
    "xlink:href",
];

fn escape_attr_value(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn is_safe_svg_attr_value(attr_lower: &str, value: &str) -> bool {
    let trimmed = value.trim();
    let lower = trimmed.to_ascii_lowercase();

    if lower.contains("javascript:")
        || lower.contains("vbscript:")
        || lower.contains("data:text/html")
        || lower.contains("expression(")
    {
        return false;
    }

    if matches!(attr_lower, "href" | "xlink:href") {
        return trimmed.starts_with('#')
            && trimmed.len() > 1
            && trimmed[1..]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':'));
    }

    if lower.contains("url(") {
        return lower.contains("url(#")
            && !lower.contains("http:")
            && !lower.contains("https:");
    }

    true
}

pub fn sanitize_inline_svg(raw: &str) -> Option<String> {
    let stripped = XML_DECL_REGEX.replace_all(raw, "");
    let stripped = HTML_COMMENT_REGEX.replace_all(&stripped, "");
    let mut stripped = stripped.into_owned();
    for re in FORBIDDEN_TAG_BLOCK_REGEXES.iter() {
        stripped = re.replace_all(&stripped, "").into_owned();
    }
    let stripped = FORBIDDEN_SELF_CLOSING_TAG_REGEX.replace_all(&stripped, "");
    let trimmed = stripped.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut has_root_svg = false;
    let mut sanitized = String::with_capacity(trimmed.len() + 64);
    let mut last_end = 0usize;

    for caps in TAG_REGEX.captures_iter(trimmed) {
        let full = caps.get(0)?;
        let is_closing = !caps.get(1)?.as_str().is_empty();
        let tag_name = caps.get(2)?.as_str();
        let tag_lower = tag_name.to_ascii_lowercase();
        let raw_attrs = caps.get(3)?.as_str();

        sanitized.push_str(&trimmed[last_end..full.start()]);
        last_end = full.end();

        if !ALLOWED_SVG_TAGS.contains(&tag_lower.as_str()) {
            continue;
        }

        if is_closing {
            sanitized.push_str("</");
            sanitized.push_str(tag_name);
            sanitized.push('>');
            continue;
        }

        let self_closing = raw_attrs.trim_end().ends_with('/');
        let attr_slice = raw_attrs.trim_end().trim_end_matches('/');

        let mut kept_attrs = Vec::new();
        let mut has_xmlns = false;
        for attr_cap in ATTR_REGEX.captures_iter(attr_slice) {
            let attr_name = attr_cap.get(1).map(|m| m.as_str()).unwrap_or("");
            let attr_lower = attr_name.to_ascii_lowercase();
            if attr_lower.starts_with("on")
                || !ALLOWED_SVG_ATTRS.contains(&attr_lower.as_str())
            {
                continue;
            }
            let val = attr_cap
                .get(2)
                .or_else(|| attr_cap.get(3))
                .or_else(|| attr_cap.get(4))
                .map(|m| m.as_str())
                .unwrap_or("");
            if !is_safe_svg_attr_value(&attr_lower, val) {
                continue;
            }
            if attr_lower == "xmlns" {
                has_xmlns = true;
            }
            kept_attrs.push(format!(r#"{attr_name}="{}""#, escape_attr_value(val)));
        }

        if tag_lower == "svg" {
            has_root_svg = true;
            if !has_xmlns {
                kept_attrs.insert(0, r#"xmlns="http://www.w3.org/2000/svg""#.to_owned());
            }
        }

        sanitized.push('<');
        sanitized.push_str(tag_name);
        for attr in kept_attrs {
            sanitized.push(' ');
            sanitized.push_str(&attr);
        }
        if self_closing {
            sanitized.push_str(" />");
        } else {
            sanitized.push('>');
        }
    }

    sanitized.push_str(&trimmed[last_end..]);
    let result = sanitized.trim();
    if result.is_empty() {
        return None;
    }

    if has_root_svg {
        Some(format!(r#"<div class="wj-svg-block">{result}</div>"#))
    } else {
        Some(format!(
            r#"<div class="wj-svg-block"><svg xmlns="http://www.w3.org/2000/svg">{result}</svg></div>"#
        ))
    }
}

pub(super) fn expand_svg_blocks(
    wikitext: String,
    compat_html: &mut CompatHtmlFragments,
) -> String {
    const MODULE_NAMES: &[&str] = &["SVG"];
    let mut working = wikitext;

    // 1. Expand [[module SVG]]...[[/module]]
    if let Some(literals) = literals_for_source_modules(&working, MODULE_NAMES) {
        let modules = scan_source_modules(&working, &literals, MODULE_NAMES);
        let mut output = String::with_capacity(working.len());
        let mut cursor = 0usize;
        for module in modules {
            let Some(body) = module.body else {
                continue;
            };
            let Some(rendered) = sanitize_inline_svg(body) else {
                continue;
            };
            output.push_str(&working[cursor..module.start]);
            output.push_str(&compat_html.push_block_html(rendered));
            cursor = module.end;
        }
        if cursor > 0 {
            output.push_str(&working[cursor..]);
            working = output;
        }
    }

    // 2. Expand [[svg]]...[[/svg]]
    if !SVG_BLOCK_OPENER_REGEX.is_match(&working) {
        return working;
    }
    let literals = LiteralRegionIndex::new_wikidot_module_recognition(&working);
    let mut output = String::with_capacity(working.len());
    let mut cursor = 0usize;
    for caps in SVG_BLOCK_REGEX.captures_iter(&working) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        if literals.contains(full.start()) {
            continue;
        }
        let body = caps.name("body").map(|m| m.as_str()).unwrap_or("");
        let Some(rendered) = sanitize_inline_svg(body) else {
            continue;
        };
        output.push_str(&working[cursor..full.start()]);
        output.push_str(&compat_html.push_block_html(rendered));
        cursor = full.end();
    }
    if cursor == 0 {
        return working;
    }
    output.push_str(&working[cursor..]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_valid_svg_and_strips_scripts_and_event_handlers() {
        let input = r#"<svg viewBox="0 0 100 100" onload="alert(1)"><script>alert(2)</script><circle cx="50" cy="50" r="40" fill="red" onclick="evil()" /><foreignObject><div>bad</div></foreignObject></svg>"#;
        let out = sanitize_inline_svg(input).expect("valid svg");
        assert!(out.contains(r#"xmlns="http://www.w3.org/2000/svg""#));
        assert!(out.contains("<circle"));
        assert!(!out.contains("script"));
        assert!(!out.contains("onload"));
        assert!(!out.contains("onclick"));
        assert!(!out.contains("foreignObject"));
    }

    #[test]
    fn strips_javascript_hrefs_but_allows_internal_fragment_refs() {
        let input =
            r##"<svg><use href="javascript:alert(1)" /><use href="#icon-star" /></svg>"##;
        let out = sanitize_inline_svg(input).expect("valid svg");
        assert!(!out.contains("javascript:"));
        assert!(out.contains(r##"href="#icon-star""##));
    }

    #[test]
    fn svg_block_opener_check_ignores_ascii_case_only() {
        for source in ["[[svg]]", "[[[SvG x=\"1\"]]", "日本[[SVG"] {
            assert!(SVG_BLOCK_OPENER_REGEX.is_match(source), "{source}");
        }
        for source in ["", "[svg]", "[[ svg]]", "[[\u{17f}vg]]", "<svg>"] {
            assert!(!SVG_BLOCK_OPENER_REGEX.is_match(source), "{source}");
        }
    }

    #[test]
    fn expands_both_svg_block_and_module_svg_while_respecting_code_literals() {
        let source = concat!(
            "[[code]]\n[[svg]]<circle cx=\"1\" cy=\"1\" r=\"1\"/>[[/svg]]\n[[/code]]\n",
            "[[svg]]\n<svg viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\"/></svg>\n[[/svg]]\n",
            "[[module SVG]]\n<svg viewBox=\"0 0 20 20\"><circle cx=\"10\" cy=\"10\" r=\"5\"/></svg>\n[[/module]]"
        );
        let mut compat = CompatHtmlFragments::new(source);
        let expanded = expand_svg_blocks(source.to_owned(), &mut compat);
        assert!(expanded.contains("[[code]]\n[[svg]]"));
        assert!(!expanded.contains("[[module SVG]]"));
    }
}
