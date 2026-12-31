/*
 * services/render/embedded_html_iframe.rs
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

//! Embedded `srcdoc` `[[html]]` iframes with strict sandboxing and postMessage
//! auto-resizing (#3294 / WJ-1057).

use super::service::escape_list_pages_html_attr;
use crate::services::render::ascii_search::rfind_ignore_ascii_case;
use ftml::data::PageInfo;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

static HTML_BLOCK_PLACEHOLDER_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<iframe\b[^>]*class="(?:wj-)?html-block-iframe"[^>]*></iframe>"#)
        .expect("HTML block placeholder regex is valid")
});

/// Critical sandbox policy for embedded `srcdoc` `[[html]]` iframes:
/// deliberately omits `allow-same-origin` so embedded scripts cannot access
/// the parent window, cookies, or localStorage.
pub const EMBEDDED_HTML_IFRAME_SANDBOX: &str =
    "allow-scripts allow-top-navigation allow-popups";

/// Builds a deterministic unique frame ID for an embedded `[[html]]` iframe.
pub fn embedded_html_iframe_id(page_slug: &str, index: usize, raw_html: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(page_slug.as_bytes());
    hasher.update(b"\0");
    hasher.update(index.to_string().as_bytes());
    hasher.update(b"\0");
    hasher.update(raw_html.as_bytes());
    let digest = hasher.finalize();
    let short_hex = hex::encode(&digest[..4]);
    format!("wj-html-iframe-{index}-{short_hex}")
}

/// Renders a single `[[html]]` block as a self-contained sandboxed `srcdoc`
/// `<iframe>` with an injected resize-reporting script (#3294).
pub fn render_embedded_html_iframe(frame_id: &str, raw_html: &str) -> String {
    let srcdoc_document = inject_autoresize_script(frame_id, raw_html);
    format!(
        concat!(
            r#"<iframe id="{}" srcdoc="{}" sandbox="{}" "#,
            r#"style="width: 100%; height: 0" class="w-iframe-autoresize" "#,
            r#"frameborder="0" allowtransparency="true"></iframe>"#,
        ),
        escape_list_pages_html_attr(frame_id),
        escape_srcdoc_attr(&srcdoc_document),
        EMBEDDED_HTML_IFRAME_SANDBOX,
    )
}

/// Rewrites FTML `[[html]]` placeholder iframes in rendered Wikijump HTML into
/// embedded `srcdoc` iframes (#3294).
pub(in crate::services::render) fn rewrite_html_blocks_to_srcdoc_iframes(
    mut body: String,
    page_info: &PageInfo<'_>,
    html_blocks: &[String],
) -> String {
    if html_blocks.is_empty() || !HTML_BLOCK_PLACEHOLDER_REGEX.is_match(&body) {
        return body;
    }

    let full_slug = match page_info.category.as_deref() {
        Some(cat) if !cat.is_empty() => format!("{cat}:{}", page_info.page),
        _ => page_info.page.to_string(),
    };

    let mut search_start = 0usize;
    for (idx, raw_html) in html_blocks.iter().enumerate() {
        let Some(matched) = HTML_BLOCK_PLACEHOLDER_REGEX.find(&body[search_start..])
        else {
            break;
        };
        let start = search_start + matched.start();
        let end = search_start + matched.end();
        let frame_id = embedded_html_iframe_id(&full_slug, idx + 1, raw_html);
        let iframe = render_embedded_html_iframe(&frame_id, raw_html);
        body.replace_range(start..end, &iframe);
        search_start = start + iframe.len();
    }

    body
}

fn inject_autoresize_script(frame_id: &str, raw_html: &str) -> String {
    let escaped_id =
        serde_json::to_string(frame_id).unwrap_or_else(|_| "\"\"".to_owned());
    let script = format!(
        concat!(
            "<script>(function(){{",
            "var id={escaped_id};",
            "function post(){{",
            "var d=document.documentElement,b=document.body;",
            "var h=Math.max(d?d.scrollHeight:0,b?b.scrollHeight:0);",
            "if(window.parent&&window.parent!==window){{",
            "window.parent.postMessage({{type:'wj-iframe-resize',id:id,height:h}},'*');",
            "}}}}",
            "window.addEventListener('load',post);",
            "if(typeof ResizeObserver!=='undefined'&&document.documentElement){{",
            "new ResizeObserver(post).observe(document.documentElement);",
            "}}",
            "if(typeof MutationObserver!=='undefined'&&document.documentElement){{",
            "new MutationObserver(post).observe(document.documentElement,{{childList:true,subtree:true,attributes:true}});",
            "}}",
            "post();",
            "}})();</script>"
        ),
        escaped_id = escaped_id,
    );

    if let Some(close_body) = rfind_ignore_ascii_case(raw_html, "</body>") {
        let mut out = String::with_capacity(raw_html.len() + script.len());
        out.push_str(&raw_html[..close_body]);
        out.push_str(&script);
        out.push_str(&raw_html[close_body..]);
        return out;
    }
    if let Some(close_html) = rfind_ignore_ascii_case(raw_html, "</html>") {
        let mut out = String::with_capacity(raw_html.len() + script.len());
        out.push_str(&raw_html[..close_html]);
        out.push_str(&script);
        out.push_str(&raw_html[close_html..]);
        return out;
    }

    format!("{raw_html}{script}")
}

fn escape_srcdoc_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 32);
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_sandboxed_srcdoc_iframe_without_allow_same_origin() {
        let id = embedded_html_iframe_id("scp-173", 1, "<p>Hello \"world\"</p>");
        let iframe = render_embedded_html_iframe(&id, "<p>Hello \"world\"</p>");

        assert!(
            iframe.starts_with(&format!(r#"<iframe id="{id}" srcdoc=""#)),
            "{iframe}"
        );
        assert!(
            iframe
                .contains(r#"sandbox="allow-scripts allow-top-navigation allow-popups""#),
            "{iframe}"
        );
        assert!(!iframe.contains("allow-same-origin"), "{iframe}");
        assert!(
            iframe.contains(r#"class="w-iframe-autoresize""#),
            "{iframe}"
        );
        assert!(
            iframe.contains(r#"style="width: 100%; height: 0""#),
            "{iframe}"
        );
        assert!(iframe.contains("wj-iframe-resize"), "{iframe}");
        assert!(
            iframe.contains("&lt;p&gt;Hello &quot;world&quot;&lt;/p&gt;"),
            "{iframe}"
        );
    }
}
