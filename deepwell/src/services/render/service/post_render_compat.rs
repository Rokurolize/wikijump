use super::{
    RenderProtectionBundle, RenderService, WIKIDOT_EMAIL_CLASS_SPAN_REGEX,
    WIKIDOT_EMAIL_SPAN_REGEX, WIKIDOT_OBFUSCATED_EMAIL_BODY_REGEX,
    WIKIDOT_RECOVERABLE_REVERSED_EMAIL_BODY_REGEX, decode_wikidot_email_html_entities,
};
use crate::services::render::ascii_search::starts_with_ignore_ascii_case;

impl RenderProtectionBundle {
    pub(in crate::services::render) fn restore_nested_compatibility_markers(
        &self,
        text: &str,
    ) -> String {
        self.wikidot_compat_html.restore(text)
    }
}

impl RenderService {
    pub(in crate::services::render) fn remove_spurious_wikidot_email_classes(
        html: &str,
    ) -> String {
        WIKIDOT_EMAIL_CLASS_SPAN_REGEX
            .replace_all(html, |captures: &regex::Captures<'_>| {
                let body = captures.name("body").map_or("", |mtch| mtch.as_str());
                if WIKIDOT_OBFUSCATED_EMAIL_BODY_REGEX.is_match(body) {
                    captures[0].to_owned()
                } else if let Some(body) = Self::recover_reversed_wikidot_email_body(body)
                {
                    format!(r#"<span class="wiki-email">{body}</span>"#)
                } else {
                    format!("<span>{body}</span>")
                }
            })
            .into_owned()
    }

    fn recover_reversed_wikidot_email_body(body: &str) -> Option<String> {
        let captures = WIKIDOT_RECOVERABLE_REVERSED_EMAIL_BODY_REGEX.captures(body)?;
        let domain1 = captures.name("domain1")?.as_str();
        let user1 = captures.name("user1")?.as_str();
        let domain2 = captures.name("domain2")?.as_str();
        let user2 = captures.name("user2")?.as_str();

        if domain1 == domain2 && user1 == user2 {
            Some(format!("{domain1}|{user1}#{domain2}|{user2}"))
        } else {
            None
        }
    }

    fn decode_wikidot_email_obfuscated_body(body: &str) -> Option<String> {
        let body = decode_wikidot_email_html_entities(body);
        let separator = body.find('#')?;
        if separator == 0 || separator + 1 >= body.len() {
            return None;
        }

        let encoded_address = &body[..separator];
        let mut parts = encoded_address.split('|');
        let reversed_domain = parts.next()?;
        let reversed_local = parts.next()?;
        if parts.next().is_some()
            || reversed_domain.is_empty()
            || reversed_local.is_empty()
        {
            return None;
        }

        let local: String = reversed_local.chars().rev().collect();
        let domain: String = reversed_domain.chars().rev().collect();
        let address = format!("{local}@{domain}");
        if !address.contains('@') {
            return None;
        }

        let encoded_label = &body[separator + 1..];
        let label = if encoded_label == encoded_address {
            address
        } else {
            encoded_label.chars().rev().collect()
        };

        Some(label)
    }

    pub(in crate::services::render) fn replace_wikidot_email_spans_with_plain_text(
        html: &str,
    ) -> String {
        let html = WIKIDOT_EMAIL_SPAN_REGEX
            .replace_all(html, |captures: &regex::Captures<'_>| {
                let visible_email = captures.get(2).map_or("", |m| m.as_str());
                let visible_email = decode_wikidot_email_html_entities(visible_email);
                let (email, trailing) =
                    Self::split_trailing_email_punctuation(&visible_email);
                format!(
                    "{}{}",
                    super::escape_list_pages_html_text(email),
                    super::escape_list_pages_html_text(trailing),
                )
            })
            .into_owned();

        WIKIDOT_EMAIL_CLASS_SPAN_REGEX
            .replace_all(&html, |captures: &regex::Captures<'_>| {
                let body = captures.name("body").map_or("", |mtch| mtch.as_str());
                if let Some(label) = Self::decode_wikidot_email_obfuscated_body(body) {
                    super::escape_list_pages_html_text(&label)
                } else if let Some(recovered) =
                    Self::recover_reversed_wikidot_email_body(body)
                {
                    if let Some(label) =
                        Self::decode_wikidot_email_obfuscated_body(&recovered)
                    {
                        super::escape_list_pages_html_text(&label)
                    } else {
                        format!("<span>{body}</span>")
                    }
                } else {
                    format!("<span>{body}</span>")
                }
            })
            .into_owned()
    }

    pub(in crate::services::render) fn push_replaced_standalone_wikidot_marker_line(
        output: &mut String,
        line_body: &str,
        line_end: &str,
        replacement: &str,
    ) {
        let prefix_len = line_body.len() - line_body.trim_start().len();
        let suffix_len = line_body.len() - line_body.trim_end().len();
        output.push_str(&line_body[..prefix_len]);
        output.push_str(replacement);
        output.push_str(&line_body[line_body.len() - suffix_len..]);
        output.push_str(line_end);
    }

    pub(in crate::services::render) fn update_residual_div_raw_text_depth(
        mut depth: usize,
        line: &str,
    ) -> usize {
        const TAGS: [&str; 6] = ["pre", "code", "textarea", "style", "script", "tt"];
        let mut tag_counts = [(0usize, 0usize); TAGS.len()];
        for (start, _) in line.match_indices('<') {
            let name = &line[start + 1..];
            let (closing, name) = name
                .strip_prefix('/')
                .map_or((false, name), |name| (true, name));
            for (tag, (opened, closed)) in TAGS.iter().zip(&mut tag_counts) {
                if !starts_with_ignore_ascii_case(name, tag) {
                    continue;
                }
                if !closing {
                    *opened += 1;
                } else if name.as_bytes().get(tag.len()) == Some(&b'>') {
                    *closed += 1;
                }
            }
        }
        for (opened, closed) in tag_counts {
            depth = (depth + opened).saturating_sub(closed);
        }
        depth
    }

    pub(in crate::services::render) fn decode_residual_wikidot_marker_quotes(
        marker: &str,
    ) -> String {
        marker
            .replace("&quot;", "\"")
            .replace("&#34;", "\"")
            .replace("&#x22;", "\"")
            .replace("&#X22;", "\"")
    }

    pub(in crate::services::render) fn residual_wikidot_alignment_open_replacement(
        marker: &str,
    ) -> Option<(&'static str, &'static str)> {
        match marker.to_ascii_lowercase().as_str() {
            "[[=]]" => Some(("center", r#"<div style="text-align: center;">"#)),
            "[[<]]" | "[[&lt;]]" => Some(("left", r#"<div style="text-align: left;">"#)),
            "[[>]]" | "[[&gt;]]" => {
                Some(("right", r#"<div style="text-align: right;">"#))
            }
            _ => None,
        }
    }

    pub(in crate::services::render) fn residual_wikidot_alignment_close(
        marker: &str,
    ) -> Option<&'static str> {
        match marker.to_ascii_lowercase().as_str() {
            "[[/=]]" => Some("center"),
            "[[/<]]" | "[[/&lt;]]" => Some("left"),
            "[[/>]]" | "[[/&gt;]]" => Some("right"),
            _ => None,
        }
    }
}
