/*
 * services/render/rufoundation_compat.rs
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

//! Selective compatibility helpers upstreamed from RuFoundation's FTML fork
//! (WJ-1217).
//!
//! Adopts the non-divergent capabilities identified during the RuFoundation
//! audit while intentionally retaining FTML's warning diagnostics (RuFoundation
//! removed warnings in favor of hard errors, which is unsuitable for Sheaf):
//! - Deterministic unique block IDs (`data-wj-block-id`) for module nesting.
//! - `[[ifexpr ...]]...[[else]]...[[/ifexpr]]` boolean/comparison expressions.
//! - Safe in-article `[[form]]` and `[[input]]` blocks supporting Wikidot-style
//!   `/`-separated path-parameter submission.
//! - Protection of `>>` / `<<` operators inside `<code>`, `<pre>`, and
//!   `<script>` regions against guillemet typography mangling.

#![warn(missing_docs)]

use regex::{Captures, Regex};
use std::sync::LazyLock;

static MODULE_CONTAINER_OPEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<(?P<tag>div|section)(?P<attrs>[^>]*\bclass="[^"]*\b(?:wj-module|list-pages-box|collapsible-block)\b[^"]*"[^>]*)>"#)
        .expect("module container regex is valid")
});

static IFEXPR_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)\[\[ifexpr\s+(?P<expr>[^\]]+)\]\](?P<body_true>.*?)(?:\[\[else\]\](?P<body_false>.*?))?\[\[/ifexpr\]\]"#,
    )
    .expect("ifexpr block regex is valid")
});

static FORM_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\[\[form(?P<attrs>[^\]]*)\]\](?P<body>.*?)\[\[/form\]\]"#)
        .expect("form block regex is valid")
});

static INPUT_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\[\[input(?P<attrs>[^\]]*)\]\]"#)
        .expect("input block regex is valid")
});

static ATTR_PAIR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?P<key>[a-z][a-z0-9_-]*)\s*=\s*(?:"(?P<dq>[^"]*)"|'(?P<sq>[^']*)'|(?P<bare>[^\s\]]+))"#)
        .expect("attribute pair regex is valid")
});

static CODE_OR_SCRIPT_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<(?P<tag>code|pre|script)\b(?P<attrs>[^>]*)>(?P<body>.*?)</(?P<close>code|pre|script)>"#)
        .expect("code/script block regex is valid")
});

fn escape_html_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn sanitize_form_action(action: &str) -> String {
    let trimmed = action.trim();
    if trimmed.is_empty()
        || trimmed.to_ascii_lowercase().starts_with("javascript:")
        || trimmed.to_ascii_lowercase().starts_with("data:")
    {
        return String::from("#");
    }
    if trimmed.starts_with('/')
        || trimmed.starts_with("https://")
        || trimmed.starts_with("http://")
    {
        escape_html_attr(trimmed)
    } else {
        format!("/{}", escape_html_attr(trimmed.trim_start_matches('/')))
    }
}

/// Assigns deterministic unique `data-wj-block-id="<prefix>-<n>"` attributes to
/// nested module/block containers in `html` when they do not already carry one.
pub fn assign_unique_block_ids(html: &str, prefix: &str) -> String {
    let safe_prefix = if prefix.is_empty() { "blk" } else { prefix };
    let mut counter = 0usize;
    MODULE_CONTAINER_OPEN_REGEX
        .replace_all(html, |caps: &Captures<'_>| {
            let tag = &caps["tag"];
            let attrs = &caps["attrs"];
            if attrs.contains("data-wj-block-id=") {
                return caps[0].to_owned();
            }
            counter += 1;
            format!("<{tag}{attrs} data-wj-block-id=\"{safe_prefix}-{counter}\">")
        })
        .into_owned()
}

/// Evaluates a safe numeric or string comparison expression for `[[ifexpr]]`.
///
/// Supports `==`, `!=`, `>=`, `<=`, `>`, `<`, and boolean literals
/// (`true`, `false`, non-zero numbers).
pub fn evaluate_ifexpr(expr: &str) -> Result<bool, String> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err("empty ifexpr condition".to_owned());
    }

    for op in ["==", "!=", ">=", "<=", ">", "<"] {
        if let Some((lhs, rhs)) = trimmed.split_once(op) {
            let left = lhs.trim().trim_matches(['"', '\'']);
            let right = rhs.trim().trim_matches(['"', '\'']);
            if let (Ok(ln), Ok(rn)) = (left.parse::<f64>(), right.parse::<f64>()) {
                let result = match op {
                    "==" => (ln - rn).abs() < f64::EPSILON,
                    "!=" => (ln - rn).abs() >= f64::EPSILON,
                    ">=" => ln >= rn,
                    "<=" => ln <= rn,
                    ">" => ln > rn,
                    _ => ln < rn,
                };
                return Ok(result);
            }
            let result = match op {
                "==" => left == right,
                "!=" => left != right,
                ">=" => left >= right,
                "<=" => left <= right,
                ">" => left > right,
                _ => left < right,
            };
            return Ok(result);
        }
    }

    match trimmed.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => trimmed
            .parse::<f64>()
            .map(|n| n != 0.0)
            .map_err(|_| format!("unsupported ifexpr expression: '{trimmed}'")),
    }
}

/// Evaluates and expands `[[ifexpr ...]]...[[else]]...[[/ifexpr]]` blocks in
/// `wikitext`.
pub fn resolve_rufoundation_ifexpr_blocks(wikitext: &str) -> String {
    IFEXPR_BLOCK_REGEX
        .replace_all(wikitext, |caps: &Captures<'_>| {
            let expr = &caps["expr"];
            let body_true = &caps["body_true"];
            let body_false = caps.name("body_false").map_or("", |m| m.as_str());
            match evaluate_ifexpr(expr) {
                Ok(true) => body_true.to_owned(),
                Ok(false) => body_false.to_owned(),
                Err(_) => caps[0].to_owned(),
            }
        })
        .into_owned()
}

fn parse_attributes(raw: &str) -> Vec<(String, String)> {
    ATTR_PAIR_REGEX
        .captures_iter(raw)
        .map(|caps| {
            let key = caps["key"].to_ascii_lowercase();
            let val = caps
                .name("dq")
                .or_else(|| caps.name("sq"))
                .or_else(|| caps.name("bare"))
                .map_or("", |m| m.as_str())
                .to_owned();
            (key, val)
        })
        .collect()
}

/// Renders RuFoundation-style `[[form ...]]` and `[[input ...]]` blocks into
/// sanitized HTML forms supporting Wikidot `/`-separated path parameters.
pub fn render_rufoundation_form_blocks(wikitext: &str) -> String {
    FORM_BLOCK_REGEX
        .replace_all(wikitext, |caps: &Captures<'_>| {
            let attrs = parse_attributes(&caps["attrs"]);
            let action = attrs
                .iter()
                .find(|(k, _)| k == "action" || k == "page")
                .map(|(_, v)| sanitize_form_action(v))
                .unwrap_or_else(|| String::from("#"));
            let method = attrs
                .iter()
                .find(|(k, _)| k == "method")
                .map(|(_, v)| v.to_ascii_lowercase())
                .filter(|m| m == "get" || m == "post")
                .unwrap_or_else(|| String::from("get"));
            let path_params = attrs
                .iter()
                .any(|(k, v)| k == "path-params" && v.eq_ignore_ascii_case("true"));

            let body_rendered =
                INPUT_BLOCK_REGEX.replace_all(&caps["body"], |icaps: &Captures<'_>| {
                    let iattrs = parse_attributes(&icaps["attrs"]);
                    let input_type = iattrs
                        .iter()
                        .find(|(k, _)| k == "type")
                        .map(|(_, v)| v.to_ascii_lowercase())
                        .filter(|t| {
                            matches!(
                                t.as_str(),
                                "text"
                                    | "search"
                                    | "number"
                                    | "checkbox"
                                    | "radio"
                                    | "hidden"
                                    | "submit"
                            )
                        })
                        .unwrap_or_else(|| String::from("text"));
                    let mut html = format!(
                        "<input class=\"wj-form-input\" type=\"{input_type}\""
                    );
                    for (key, value) in &iattrs {
                        if matches!(
                            key.as_str(),
                            "name" | "value" | "placeholder" | "id"
                        ) {
                            html.push_str(&format!(
                                " {key}=\"{}\"",
                                escape_html_attr(value)
                            ));
                        }
                    }
                    html.push_str(" />");
                    html
                });

            let path_attr = if path_params {
                " data-wj-path-params=\"true\""
            } else {
                ""
            };
            format!(
                "<form class=\"wj-form\" action=\"{action}\" method=\"{method}\"{path_attr}>{body_rendered}</form>"
            )
        })
        .into_owned()
}

/// Restores `»` / `«` guillemets back to literal `>>` / `<<` inside `<code>`,
/// `<pre>`, and `<script>` blocks so bitwise shift or redirection operators are
/// never corrupted by typography rules.
pub fn protect_code_typography_guillemets(html: &str) -> String {
    CODE_OR_SCRIPT_BLOCK_REGEX
        .replace_all(html, |caps: &Captures<'_>| {
            let tag = &caps["tag"];
            let attrs = &caps["attrs"];
            let close = &caps["close"];
            let body = caps["body"]
                .replace('»', "&gt;&gt;")
                .replace('«', "&lt;&lt;");
            format!("<{tag}{attrs}>{body}</{close}>")
        })
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assigns_unique_block_ids_for_nested_modules() {
        let html = r#"<div class="wj-module"><div class="list-pages-box">x</div></div>"#;
        let out = assign_unique_block_ids(html, "mod");
        assert!(out.contains("data-wj-block-id=\"mod-1\""));
        assert!(out.contains("data-wj-block-id=\"mod-2\""));
    }

    #[test]
    fn evaluates_ifexpr_numeric_and_string_conditions() {
        let src = "[[ifexpr 10 >= 5]]YES[[else]]NO[[/ifexpr]] [[ifexpr 2 == 3]]BAD[[else]]OK[[/ifexpr]]";
        assert_eq!(resolve_rufoundation_ifexpr_blocks(src), "YES OK");
    }

    #[test]
    fn renders_sanitized_form_and_input_blocks() {
        let src = "[[form page=\"system:search\" path-params=\"true\"]][[input name=\"q\" type=\"text\" placeholder=\"Search\"]][[input type=\"submit\" value=\"Go\"]][[/form]]";
        let html = render_rufoundation_form_blocks(src);
        assert!(html.contains("action=\"/system:search\""));
        assert!(html.contains("data-wj-path-params=\"true\""));
        assert!(html.contains("name=\"q\""));
        assert!(html.contains("type=\"submit\""));
    }

    #[test]
    fn restores_guillemets_inside_code_blocks_without_touching_prose() {
        let html = "<p>«quote»</p><code>let x = a » 2;</code>";
        let fixed = protect_code_typography_guillemets(html);
        assert!(fixed.contains("<p>«quote»</p>"));
        assert!(fixed.contains("<code>let x = a &gt;&gt; 2;</code>"));
    }

    #[test]
    fn ifexpr_compares_numbers_and_strings() {
        for (expression, expected) in [
            ("1 != 2", true),
            ("2 <= 2", true),
            ("2 > 2", false),
            ("1 < 2", true),
            ("10 > 9", true),
            ("\"b\" != 'a'", true),
            ("a == a", true),
            ("b >= a", true),
            ("b <= a", false),
            ("b > a", true),
            ("b < a", false),
            ("TRUE", true),
            ("yes", true),
            ("0", false),
            ("no", false),
            ("0.0", false),
            ("-2", true),
        ] {
            assert_eq!(evaluate_ifexpr(expression), Ok(expected), "{expression}");
        }
        assert_eq!(
            evaluate_ifexpr("  "),
            Err("empty ifexpr condition".to_owned())
        );
        assert_eq!(
            evaluate_ifexpr("maybe"),
            Err("unsupported ifexpr expression: 'maybe'".to_owned()),
        );
    }

    #[test]
    fn unsupported_ifexpr_blocks_stay_literal() {
        let source = "[[ifexpr maybe]]a[[else]]b[[/ifexpr]]";
        assert_eq!(resolve_rufoundation_ifexpr_blocks(source), source);
        assert_eq!(
            resolve_rufoundation_ifexpr_blocks("[[ifexpr 0]]a[[/ifexpr]]"),
            ""
        );
    }

    #[test]
    fn form_attributes_accept_every_quoting_style() {
        for (attributes, expected) in [
            ("", r##"action="#" method="get""##),
            (" action=' javascript:x '", r##"action="#" method="get""##),
            (" action=\"\" method=put", r##"action="#" method="get""##),
            (
                " action=https://a.example/?a&b method='POST'",
                r#"action="https://a.example/?a&amp;b" method="post""#,
            ),
            (" page=search", r#"action="/search" method="get""#),
            (" action=/a", r#"action="/a" method="get""#),
        ] {
            assert_eq!(
                render_rufoundation_form_blocks(&format!(
                    "[[form{attributes}]][[input name='q' type=file]][[/form]]",
                )),
                format!(
                    r#"<form class="wj-form" {expected}><input class="wj-form-input" type="text" name="q" /></form>"#,
                ),
                "{attributes}",
            );
        }
    }

    #[test]
    fn existing_block_identifiers_are_preserved() {
        let html = r#"<div class="wj-module" data-wj-block-id="kept"><section class="wj-module">"#;
        assert_eq!(
            assign_unique_block_ids(html, "p"),
            r#"<div class="wj-module" data-wj-block-id="kept"><section class="wj-module" data-wj-block-id="p-1">"#,
        );
    }
}
