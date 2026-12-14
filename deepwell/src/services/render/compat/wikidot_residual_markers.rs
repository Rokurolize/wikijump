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

use super::super::service::RenderService;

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
}
