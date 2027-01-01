/*
 * services/render/wikidot_compat_restore.rs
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

use super::super::service::{
    RenderService, WIKIDOT_EMAIL_SPAN_REGEX, decode_wikidot_email_html_entities,
    escape_list_pages_html_attr, escape_list_pages_html_text,
};
use super::footnote_dom::enclose_list_pages_footnote_footer;
use crate::config::Config;
use crate::models::site::Model as SiteModel;
use std::borrow::Cow;

pub(in crate::services::render) fn find_matching_div_end(
    html: &str,
    root_start: usize,
) -> Option<usize> {
    let mut depth = 0usize;
    let mut cursor = root_start;
    while let Some(relative_start) = html[cursor..].find('<') {
        let start = cursor + relative_start;
        if html[start..].starts_with("<!--") {
            let end = html[start + 4..].find("-->")?;
            cursor = start + 4 + end + 3;
            continue;
        }
        let end = start + html[start..].find('>')?;
        let tag = &html[start..=end];
        let bytes = tag.as_bytes();
        if bytes.starts_with(b"<div")
            && matches!(
                bytes.get(4),
                Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
            )
        {
            depth += 1;
        } else if bytes.starts_with(b"</div")
            && matches!(bytes.get(5), Some(b'>') | Some(b' ') | Some(b'\t'))
        {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(end + 1);
            }
        }
        cursor = end + 1;
    }
    None
}

impl RenderService {
    pub(in crate::services::render) fn restore_wikidot_render_compatibility_for_context_with_resources(
        html: &str,
        current_site: Option<&SiteModel>,
        config: &Config,
    ) -> String {
        let mut html = html.to_owned();
        if html.contains("wiki-email") {
            if current_site.is_none_or(|site| site.mailto_enabled) {
                html = Self::restore_wikidot_email_obfuscation(&html);
                html = Self::remove_spurious_wikidot_email_classes(&html);
            } else {
                html = Self::replace_wikidot_email_spans_with_plain_text(&html);
            }
        }
        if html.contains(r#"<div class="list-pages-box">"#)
            && html.contains(r#"<div class="footnotes-footer">"#)
        {
            html = enclose_list_pages_footnote_footer(&html);
        }
        if html.contains("/local--") {
            Self::localize_wikidot_local_file_urls_in_place(
                &mut html,
                current_site,
                config,
            );
        }
        html
    }

    pub(in crate::services::render) fn restore_wikidot_code_block_compatibility<'a>(
        code: &'a str,
        current_site: Option<&SiteModel>,
        config: &Config,
    ) -> Cow<'a, str> {
        Self::localize_wikidot_local_file_urls(code, current_site, config)
    }

    pub(in crate::services::render) fn restore_wikidot_email_obfuscation(
        html: &str,
    ) -> String {
        WIKIDOT_EMAIL_SPAN_REGEX
            .replace_all(html, |captures: &regex::Captures<'_>| {
                let href_email = captures.get(1).map_or("", |m| m.as_str());
                let visible_email = captures.get(2).map_or("", |m| m.as_str());
                let href_email = decode_wikidot_email_html_entities(href_email);
                let visible_email =
                    decode_wikidot_email_html_entities(visible_email);

                if href_email != visible_email {
                    return captures.get(0).map_or("", |m| m.as_str()).to_string();
                }

                let (email, trailing) =
                    Self::split_trailing_email_punctuation(&visible_email);
                if Self::wikidot_obfuscated_email(email).is_none() {
                    return captures.get(0).map_or("", |m| m.as_str()).to_string();
                }

                format!(
                    r#"<span class="wiki-email" style="visibility: visible;"><a href="mailto:{email_attr}">{email_text}</a></span>{trailing}"#,
                    email_attr = escape_list_pages_html_attr(email),
                    email_text = escape_list_pages_html_text(email),
                )
            })
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_div_ends_at_its_own_closing_tag() {
        let html = r#"x<div>a<!-- </div> --><div class="b"></div><divider></divider></div >tail"#;
        assert_eq!(
            find_matching_div_end(html, 1),
            Some(html.len() - "tail".len()),
        );
        for unclosed in ["<div><p></p>", "<div><!-- </div>", "</div>", "<div></div"] {
            assert_eq!(find_matching_div_end(unclosed, 0), None, "{unclosed}");
        }
    }

    #[test]
    fn the_footnotes_of_a_page_list_stay_inside_its_box() {
        let restored =
            RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
                r#"<div class="list-pages-box"><p>row</p></div><div class="footnotes-footer">1</div>"#,
                None,
                &Config::integration_testing(),
            );
        assert_eq!(
            restored,
            r#"<div class="list-pages-box"><p>row</p><div class="footnotes-footer">1</div></div>"#,
        );
    }

    #[test]
    fn a_mail_link_is_rebuilt_only_when_it_shows_the_address_it_opens() {
        let span = |href: &str, text: &str| {
            format!(
                r#"<span class="wiki-email" style="visibility: visible;"><a href="mailto:{href}">{text}</a></span>"#
            )
        };
        let editor = "editor@example.com";
        assert_eq!(
            RenderService::restore_wikidot_email_obfuscation(&span(
                "editor@example.com.",
                "editor@example.com.",
            )),
            format!("{}.", span(editor, editor)),
        );
        for unchanged in [span(editor, "other@example.com"), span("editor", "editor")] {
            assert_eq!(
                RenderService::restore_wikidot_email_obfuscation(&unchanged),
                unchanged,
            );
        }
    }
}
