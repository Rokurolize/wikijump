/*
 * services/render/wikidot_residual_markers.rs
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

use super::super::service::{RenderService, escape_list_pages_html_attr};

impl RenderService {
    pub(in crate::services::render) fn restore_residual_wikidot_alignment_markers(
        html: &str,
    ) -> String {
        let mut output = String::with_capacity(html.len());
        let mut alignment_stack: Vec<&'static str> = Vec::new();
        let mut raw_text_depth = 0usize;

        for line in html.split_inclusive('\n') {
            let (line_body, line_end) = line
                .strip_suffix('\n')
                .map_or((line, ""), |body| (body, "\n"));
            let trimmed = line_body.trim();
            let protected = raw_text_depth > 0;

            if !protected {
                if let Some((alignment, replacement)) =
                    Self::residual_wikidot_alignment_open_replacement(trimmed)
                {
                    alignment_stack.push(alignment);
                    Self::push_replaced_standalone_wikidot_marker_line(
                        &mut output,
                        line_body,
                        line_end,
                        replacement,
                    );
                    raw_text_depth = Self::update_residual_div_raw_text_depth(
                        raw_text_depth,
                        line_body,
                    );
                    continue;
                }

                if let Some(alignment) = Self::residual_wikidot_alignment_close(trimmed)
                    && alignment_stack.last().copied() == Some(alignment)
                {
                    alignment_stack.pop();
                    Self::push_replaced_standalone_wikidot_marker_line(
                        &mut output,
                        line_body,
                        line_end,
                        "</div>",
                    );
                    raw_text_depth = Self::update_residual_div_raw_text_depth(
                        raw_text_depth,
                        line_body,
                    );
                    continue;
                }
            }

            output.push_str(line_body);
            output.push_str(line_end);
            raw_text_depth =
                Self::update_residual_div_raw_text_depth(raw_text_depth, line_body);
        }

        Self::restore_residual_wikidot_alignment_html_markers(&output)
    }

    pub(in crate::services::render) fn restore_residual_wikidot_alignment_html_markers(
        html: &str,
    ) -> String {
        const MARKERS: &[(&str, &str, &str, bool)] = &[
            (
                "<p>[[=]]</p>",
                "center",
                r#"<div style="text-align: center;">"#,
                false,
            ),
            (
                "<p>[[<]]</p>",
                "left",
                r#"<div style="text-align: left;">"#,
                false,
            ),
            (
                "<p>[[&lt;]]</p>",
                "left",
                r#"<div style="text-align: left;">"#,
                false,
            ),
            (
                "<p>[[>]]</p>",
                "right",
                r#"<div style="text-align: right;">"#,
                false,
            ),
            (
                "<p>[[&gt;]]</p>",
                "right",
                r#"<div style="text-align: right;">"#,
                false,
            ),
            ("<p>[[/=]]</p>", "center", "</div>", true),
            ("<br>[[/=]]<br>", "center", "</div><br>", true),
            ("<br/>[[/=]]<br/>", "center", "</div><br/>", true),
            ("<br />[[/=]]<br />", "center", "</div><br />", true),
            ("<p>[[/<]]</p>", "left", "</div>", true),
            ("<p>[[/&lt;]]</p>", "left", "</div>", true),
            ("<br>[[/<]]<br>", "left", "</div><br>", true),
            ("<br>[[/&lt;]]<br>", "left", "</div><br>", true),
            ("<p>[[/>]]</p>", "right", "</div>", true),
            ("<p>[[/&gt;]]</p>", "right", "</div>", true),
            ("<br>[[/>]]<br>", "right", "</div><br>", true),
            ("<br>[[/&gt;]]<br>", "right", "</div><br>", true),
        ];

        let mut output = String::with_capacity(html.len());
        let mut rest = html;
        let mut alignment_stack: Vec<&'static str> = Vec::new();

        while let Some(position) = rest.find('<') {
            output.push_str(&rest[..position]);
            rest = &rest[position..];

            let Some((marker, alignment, replacement, is_close)) = MARKERS
                .iter()
                .find(|(marker, ..)| rest.starts_with(marker))
                .map(|(marker, alignment, replacement, is_close)| {
                    (*marker, *alignment, *replacement, *is_close)
                })
            else {
                output.push('<');
                rest = &rest['<'.len_utf8()..];
                continue;
            };

            if is_close {
                if alignment_stack.last().copied() == Some(alignment) {
                    alignment_stack.pop();
                    output.push_str(replacement);
                } else {
                    output.push_str(marker);
                }
            } else {
                alignment_stack.push(alignment);
                output.push_str(replacement);
            }
            rest = &rest[marker.len()..];
        }

        output.push_str(rest);
        output
    }
    pub(in crate::services::render) fn wikidot_residual_div_attributes(
        marker: &str,
    ) -> Option<String> {
        Self::wikidot_div_attributes(marker)
    }

    fn wikidot_div_attributes(marker: &str) -> Option<String> {
        if !marker.ends_with("]]") {
            return None;
        }

        let lower = marker.to_ascii_lowercase();
        if lower != "[[div]]"
            && lower != "[[div_]]"
            && !lower.starts_with("[[div ")
            && !lower.starts_with("[[div_ ")
        {
            return None;
        }

        let inner = marker
            .strip_prefix("[[div")
            .and_then(|value| value.strip_suffix("]]"))?
            .trim();

        if inner.is_empty() || inner == "_" {
            return Some(String::new());
        }

        let mut attributes = String::new();
        if let Some(class) = Self::wikidot_marker_attr(marker, "class") {
            if !class.chars().all(|character| {
                character.is_ascii_alphanumeric()
                    || matches!(character, ' ' | '-' | '_' | ':')
            }) {
                return None;
            }
            attributes.push_str(r#" class=""#);
            attributes.push_str(&escape_list_pages_html_attr(&class));
            attributes.push('"');
        }

        if let Some(id) = Self::wikidot_marker_attr(marker, "id") {
            if !id.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
            }) {
                return None;
            }
            attributes.push_str(r#" id=""#);
            attributes.push_str(&escape_list_pages_html_attr(&id));
            attributes.push('"');
        }

        if let Some(style) = Self::wikidot_marker_attr(marker, "style") {
            attributes.push_str(r#" style=""#);
            attributes.push_str(&escape_list_pages_html_attr(&style));
            attributes.push('"');
        }

        (!attributes.is_empty()).then_some(attributes)
    }

    fn wikidot_marker_attr(marker: &str, name: &str) -> Option<String> {
        let pattern = format!("{name}=\"");
        let start = marker.find(&pattern)? + pattern.len();
        let rest = &marker[start..];
        let end = rest.find('"')?;
        Some(rest[..end].to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::RenderService;

    #[test]
    fn residual_div_attributes_keep_only_supported_values() {
        assert_eq!(
            RenderService::wikidot_residual_div_attributes(
                r#"[[div class="safe class" id="box-1" style="color: red"]]"#,
            )
            .as_deref(),
            Some(r#" class="safe class" id="box-1" style="color: red""#),
        );
        assert_eq!(
            RenderService::wikidot_residual_div_attributes("[[div_]]").as_deref(),
            Some(""),
        );
        assert_eq!(
            RenderService::wikidot_residual_div_attributes(
                r#"[[div class="bad<value"]]"#,
            ),
            None,
        );
        assert_eq!(
            RenderService::wikidot_residual_div_attributes(r#"[[div id="bad value"]]"#),
            None,
        );
        assert_eq!(
            RenderService::wikidot_residual_div_attributes("[[html]]"),
            None,
        );
        assert_eq!(
            RenderService::wikidot_residual_div_attributes("[[div"),
            None,
        );
    }
}
