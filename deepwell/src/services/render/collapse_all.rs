/*
 * services/render/collapse_all.rs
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

//! Wikitext syntax for "collapse all" / "expand all" / "toggle all" buttons
//! scoped to the enclosing `<wj-body>` / page / forum-post context (#3244 / WJ-927).

use super::compat::CompatHtmlFragments;
use super::literal_regions::LiteralRegionIndex;
use super::service::escape_list_pages_html_attr;
use crate::services::render::ascii_search::contains_any_ignore_ascii_case;
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

static COLLAPSE_ALL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\[\[(?:button[ \t]+)?(?P<action>collapse-all|expand-all|toggle-all)(?P<args>(?:[ \t]+[^\r\n\]]*)?)\]\]",
    )
    .expect("collapse-all regex is valid")
});

static ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(?P<key>[a-z][a-z0-9_-]*)\s*=\s*(?:"(?P<dq>[^"]*)"|'(?P<sq>[^']*)'|(?P<bare>[^\s\]]+))"#,
    )
    .expect("collapse-all attribute regex is valid")
});

/// Expands `[[button collapse-all ...]]`, `[[button expand-all ...]]`,
/// `[[button toggle-all ...]]`, and shorthand `[[collapse-all ...]]` blocks
/// (outside literal regions) into accessible `<button>` controls handled by
/// Framerail's scoped collapsible runtime (#3244).
pub(in crate::services::render) fn expand_collapse_all_buttons(
    wikitext: &mut String,
    fragments: &mut CompatHtmlFragments,
) {
    if !contains_any_ignore_ascii_case(
        wikitext,
        &["collapse-all", "expand-all", "toggle-all"],
    ) {
        return;
    }

    let source = wikitext.as_str();
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut changed = false;

    for caps in COLLAPSE_ALL_REGEX.captures_iter(source) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let action_raw = caps
            .name("action")
            .map_or("collapse-all", |m| m.as_str())
            .to_ascii_lowercase();
        let args = caps.name("args").map_or("", |m| m.as_str());
        let attrs = parse_attrs(args);

        let (data_action, default_label) = match action_raw.as_str() {
            "expand-all" => ("expand", "Expand All"),
            "toggle-all" => ("toggle", "Collapse All"),
            _ => ("collapse", "Collapse All"),
        };

        let label = attrs
            .get("text")
            .or_else(|| attrs.get("label"))
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default_label);

        let mut classes = vec!["wj-collapse-all-button".to_owned()];
        if let Some(extra) = attrs.get("class") {
            for cls in extra.split_whitespace() {
                if cls
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    classes.push(cls.to_owned());
                }
            }
        }

        let mut button_html = format!(
            r#"<button type="button" class="{}" data-wj-collapse-action="{}""#,
            escape_list_pages_html_attr(&classes.join(" ")),
            data_action,
        );
        if let Some(collapse_text) = attrs.get("collapse-text") {
            button_html.push_str(&format!(
                r#" data-wj-collapse-text="{}""#,
                escape_list_pages_html_attr(collapse_text)
            ));
        }
        if let Some(expand_text) = attrs.get("expand-text") {
            button_html.push_str(&format!(
                r#" data-wj-expand-text="{}""#,
                escape_list_pages_html_attr(expand_text)
            ));
        }
        if let Some(style) = attrs.get("style")
            && !style.trim().is_empty()
        {
            button_html.push_str(&format!(
                r#" style="{}""#,
                escape_list_pages_html_attr(style.trim())
            ));
        }
        button_html.push('>');
        button_html.push_str(&escape_html_text(label));
        button_html.push_str("</button>");

        output.push_str(&source[cursor..full.start()]);
        output.push_str(&fragments.push_html(button_html));
        cursor = full.end();
        changed = true;
    }

    if changed {
        output.push_str(&source[cursor..]);
        *wikitext = output;
    }
}

fn parse_attrs(args: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for cap in ATTR_REGEX.captures_iter(args) {
        let key = cap
            .name("key")
            .map_or("", |m| m.as_str())
            .to_ascii_lowercase();
        let val = cap
            .name("dq")
            .or_else(|| cap.name("sq"))
            .or_else(|| cap.name("bare"))
            .map_or("", |m| m.as_str())
            .to_owned();
        map.insert(key, val);
    }
    map
}

fn escape_html_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_collapse_expand_and_toggle_all_button_variants() {
        let mut source = concat!(
            "[[button collapse-all text=\"Close All\" class=\"btn\"]]\n",
            "[[button expand-all]]\n",
            "[[button toggle-all collapse-text=\"Hide all\" expand-text=\"Show all\"]]\n",
            "[[collapse-all]]\n",
            "[[code]]\n[[button collapse-all]]\n[[/code]]",
        )
        .to_owned();
        let mut fragments = CompatHtmlFragments::new(&source);
        expand_collapse_all_buttons(&mut source, &mut fragments);
        let restored = fragments.restore(&source);

        assert!(
            restored.contains(
                r#"<button type="button" class="wj-collapse-all-button btn" data-wj-collapse-action="collapse">Close All</button>"#
            ),
            "{restored}"
        );
        assert!(
            restored.contains(
                r#"<button type="button" class="wj-collapse-all-button" data-wj-collapse-action="expand">Expand All</button>"#
            ),
            "{restored}"
        );
        assert!(
            restored.contains(
                r#"data-wj-collapse-action="toggle" data-wj-collapse-text="Hide all" data-wj-expand-text="Show all""#
            ),
            "{restored}"
        );
        assert!(
            restored.contains("[[code]]\n[[button collapse-all]]\n[[/code]]"),
            "{restored}"
        );
    }
}
