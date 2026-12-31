/*
 * services/render/component_usage.rs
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

use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

static COMMENT_BLOCK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\[!--(.*?)--\]").unwrap());

static TEMPLATE_VAR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\$(?P<name>[A-Za-z0-9_-]+)(?:\|(?P<default>[^}]*))?\}").unwrap()
});

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ComponentArgument {
    pub name: String,
    pub required: bool,
    pub default_value: Option<String>,
    pub description: Option<String>,
    pub declared: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ComponentUsageInfo {
    pub component_slug: String,
    pub summary: Option<String>,
    pub arguments: Vec<ComponentArgument>,
    pub usage_wikitext: String,
    pub usage_html: String,
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn parse_param_directive(rest: &str) -> Option<ComponentArgument> {
    let (header, description) = match rest.split_once(':') {
        Some((lhs, rhs)) => {
            let desc = rhs.trim();
            (lhs.trim(), (!desc.is_empty()).then(|| desc.to_owned()))
        }
        None => (rest.trim(), None),
    };

    let mut tokens = header.split_whitespace();
    let name = tokens.next()?.trim().to_owned();
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return None;
    }

    let mut required = false;
    let mut explicit_optional = false;
    let mut default_value = None;

    for raw_token in tokens {
        let token =
            raw_token.trim_matches(|ch| matches!(ch, '(' | ')' | ',' | '[' | ']'));
        if token.eq_ignore_ascii_case("required") {
            required = true;
        } else if token.eq_ignore_ascii_case("optional") {
            explicit_optional = true;
        } else if let Some(val) = token
            .strip_prefix("default=")
            .or_else(|| token.strip_prefix("DEFAULT="))
        {
            let cleaned = val.trim_matches(|ch| matches!(ch, '"' | '\''));
            default_value = Some(cleaned.to_owned());
        }
    }

    if explicit_optional || default_value.is_some() {
        required = false;
    }

    Some(ComponentArgument {
        name,
        required,
        default_value,
        description,
        declared: true,
    })
}

pub fn extract_component_usage(
    component_slug: &str,
    wikitext: &str,
) -> ComponentUsageInfo {
    let mut summary_lines: Vec<String> = Vec::new();
    let mut arguments: Vec<ComponentArgument> = Vec::new();
    let mut arg_index: HashMap<String, usize> = HashMap::new();

    for comment in COMMENT_BLOCK_REGEX.captures_iter(wikitext) {
        let body = &comment[1];
        for raw_line in body.lines() {
            let line = raw_line.trim().trim_start_matches('*').trim();
            if let Some(rest) = line
                .strip_prefix("@component ")
                .or_else(|| line.strip_prefix("@description "))
            {
                summary_lines.push(rest.trim().to_owned());
            } else if let Some(rest) = line
                .strip_prefix("@param ")
                .or_else(|| line.strip_prefix("@arg "))
                && let Some(arg) = parse_param_directive(rest)
            {
                let key = arg.name.to_ascii_lowercase();
                if let Some(&idx) = arg_index.get(&key) {
                    arguments[idx] = arg;
                } else {
                    arg_index.insert(key, arguments.len());
                    arguments.push(arg);
                }
            }
        }
    }

    let without_comments = COMMENT_BLOCK_REGEX.replace_all(wikitext, "");
    for capture in TEMPLATE_VAR_REGEX.captures_iter(&without_comments) {
        let name = &capture["name"];
        let inferred_default = capture.name("default").map(|m| m.as_str().to_owned());
        let key = name.to_ascii_lowercase();

        if let Some(&idx) = arg_index.get(&key) {
            let existing = &mut arguments[idx];
            if existing.default_value.is_none()
                && let Some(default) = inferred_default
            {
                existing.default_value = Some(default);
                existing.required = false;
            }
        } else {
            let has_default = inferred_default.is_some();
            arg_index.insert(key, arguments.len());
            arguments.push(ComponentArgument {
                name: name.to_owned(),
                required: !has_default,
                default_value: inferred_default,
                description: None,
                declared: false,
            });
        }
    }

    let summary = if summary_lines.is_empty() {
        None
    } else {
        Some(summary_lines.join(" "))
    };

    let usage_wikitext = build_usage_wikitext(component_slug, &arguments);
    let usage_html = build_usage_html(
        component_slug,
        summary.as_deref(),
        &arguments,
        &usage_wikitext,
    );

    ComponentUsageInfo {
        component_slug: component_slug.to_owned(),
        summary,
        arguments,
        usage_wikitext,
        usage_html,
    }
}

fn build_usage_wikitext(component_slug: &str, arguments: &[ComponentArgument]) -> String {
    if arguments.is_empty() {
        return format!("[[include {component_slug}]]");
    }

    let mut out = format!("[[include {component_slug}\n");
    for arg in arguments {
        let placeholder = match arg.default_value.as_deref() {
            Some(val) if !val.is_empty() => val.to_owned(),
            _ => format!("<{}>", arg.name),
        };
        out.push_str(&format!("|{}={placeholder}\n", arg.name));
    }
    out.push_str("]]");
    out
}

fn build_usage_html(
    component_slug: &str,
    summary: Option<&str>,
    arguments: &[ComponentArgument],
    usage_wikitext: &str,
) -> String {
    let mut html = String::from("<div class=\"wj-component-usage\">");
    html.push_str("<h3 class=\"wj-component-usage-title\">");
    html.push_str(&escape_html(component_slug));
    html.push_str("</h3>");

    if let Some(summary) = summary {
        html.push_str("<p class=\"wj-component-usage-summary\">");
        html.push_str(&escape_html(summary));
        html.push_str("</p>");
    }

    html.push_str("<pre class=\"wj-component-usage-snippet\"><code>");
    html.push_str(&escape_html(usage_wikitext));
    html.push_str("</code></pre>");

    if !arguments.is_empty() {
        html.push_str("<table class=\"wj-component-usage-args\"><thead><tr><th>Argument</th><th>Status</th><th>Default</th><th>Description</th></tr></thead><tbody>");
        for arg in arguments {
            html.push_str("<tr><td><code>");
            html.push_str(&escape_html(&arg.name));
            html.push_str("</code></td><td>");
            html.push_str(if arg.required { "required" } else { "optional" });
            html.push_str("</td><td>");
            if let Some(default_value) = arg.default_value.as_deref() {
                html.push_str("<code>");
                html.push_str(&escape_html(default_value));
                html.push_str("</code>");
            } else {
                html.push_str("&mdash;");
            }
            html.push_str("</td><td>");
            if let Some(description) = arg.description.as_deref() {
                html.push_str(&escape_html(description));
            }
            html.push_str("</td></tr>");
        }
        html.push_str("</tbody></table>");
    }

    html.push_str("</div>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_declared_docs_and_inferred_variables() {
        let source = r#"
[!--
@component Displays a styled anomaly classification bar.
@param item (required) : The SCP item number.
@param clearance optional default=2 : Security clearance level.
--]
<div class="acs">
  <span>{$item}</span>
  <span>Level {$clearance}</span>
  <span>{$contain-class|Safe}</span>
</div>
"#;

        let info = extract_component_usage("component:anomaly-class-bar", source);
        assert_eq!(
            info.summary.as_deref(),
            Some("Displays a styled anomaly classification bar.")
        );
        assert_eq!(info.arguments.len(), 3);
        assert_eq!(
            info.arguments[0],
            ComponentArgument {
                name: "item".to_owned(),
                required: true,
                default_value: None,
                description: Some("The SCP item number.".to_owned()),
                declared: true,
            }
        );
        assert_eq!(
            info.arguments[1],
            ComponentArgument {
                name: "clearance".to_owned(),
                required: false,
                default_value: Some("2".to_owned()),
                description: Some("Security clearance level.".to_owned()),
                declared: true,
            }
        );
        assert_eq!(
            info.arguments[2],
            ComponentArgument {
                name: "contain-class".to_owned(),
                required: false,
                default_value: Some("Safe".to_owned()),
                description: None,
                declared: false,
            }
        );
        assert_eq!(
            info.usage_wikitext,
            "[[include component:anomaly-class-bar\n|item=<item>\n|clearance=2\n|contain-class=Safe\n]]"
        );
        assert!(info.usage_html.contains("wj-component-usage-args"));
        assert!(info.usage_html.contains("The SCP item number."));
    }

    #[test]
    fn generates_single_line_usage_for_zero_arg_component() {
        let info = extract_component_usage(
            "theme:black-highlighter",
            "[[module CSS]]body{}[[/module]]",
        );
        assert!(info.arguments.is_empty());
        assert_eq!(info.usage_wikitext, "[[include theme:black-highlighter]]");
        assert!(!info.usage_html.contains("wj-component-usage-args"));
    }

    #[test]
    fn escapes_html_in_component_usage_output() {
        let source = r#"
[!--
@component <script>alert(1)</script>
@param title (required) : Use <b>bold</b>
--]
{$title}
"#;
        let info = extract_component_usage("component:test<x>", source);
        assert!(!info.usage_html.contains("<script>"));
        assert!(
            info.usage_html
                .contains("&lt;script&gt;alert(1)&lt;/script&gt;")
        );
        assert!(info.usage_html.contains("component:test&lt;x&gt;"));
    }

    #[test]
    fn parameter_directives_merge_with_inferred_variables() {
        let usage = extract_component_usage(
            "component:x",
            concat!(
                "[!--\n",
                "@description\n@description  \n@description Shows x\n",
                "@param size\n",
                "@param size optional: The size\n",
                "@param color DEFAULT=\"red\": The color\n",
                "@param bad.name: ignored\n",
                "@param : ignored\n",
                "@param text required\n",
                "--]\n{$SIZE} {$other}",
            ),
        );

        assert_eq!(
            usage
                .arguments
                .iter()
                .map(|argument| (
                    argument.name.as_str(),
                    argument.required,
                    argument.default_value.as_deref(),
                    argument.description.as_deref(),
                    argument.declared,
                ))
                .collect::<Vec<_>>(),
            [
                ("size", false, None, Some("The size"), true),
                ("color", false, Some("red"), Some("The color"), true),
                ("text", true, None, None, true),
                ("other", true, None, None, false),
            ],
        );
    }

    #[test]
    fn html_escaping_covers_every_special_character() {
        assert_eq!(escape_html(r#"&<>"'x"#), "&amp;&lt;&gt;&quot;&#39;x");
    }

    #[test]
    fn an_inline_default_completes_a_declared_argument() {
        let info = extract_component_usage(
            "component:box",
            "[!--\n@param color required css-color : Border color.\n--]\n{$color|red}",
        );
        assert_eq!(
            info.arguments,
            [ComponentArgument {
                name: "color".to_owned(),
                required: false,
                default_value: Some("red".to_owned()),
                description: Some("Border color.".to_owned()),
                declared: true,
            }]
        );
    }
}
