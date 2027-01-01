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
//!
//! A `srcdoc` document inherits the page's CSP, whose `script-src` admits
//! [`AUTORESIZE_SCRIPT`] by hash. Inline scripts, inline event handlers and
//! third-party scripts written by page authors stay blocked in the embedded
//! frame. They run only in the block's own document, `/<slug>/html/<n>`, which is
//! served from the site's files origin.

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

/// The one inline script the page's CSP admits. Its text must stay free of
/// per-frame data and match `EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH` in
/// `framerail/src/lib/wikidot/wikidot-iframe-autoresize.ts`.
///
/// `own` marks a layout change caused by the height just applied to this frame.
/// Reporting it would grow blocks sized with `100%` or `100vh` without end.
const AUTORESIZE_SCRIPT: &str = concat!(
    "(function(){",
    "var id=document.currentScript.getAttribute('data-frame-id'),w=window.innerWidth,own=false;",
    "function post(){",
    "var d=document.documentElement,b=document.body;",
    "var h=Math.max(d?d.scrollHeight:0,b?b.scrollHeight:0);",
    "if(window.parent&&window.parent!==window){",
    "window.parent.postMessage({type:'wj-iframe-resize',id:id,height:h},'*');",
    "}}",
    "window.addEventListener('load',post);",
    "window.addEventListener('resize',function(){",
    "own=window.innerWidth===w;w=window.innerWidth;",
    "setTimeout(function(){own=false;},0);",
    "});",
    "if(typeof ResizeObserver!=='undefined'&&document.documentElement){",
    "new ResizeObserver(function(){if(!own)post();}).observe(document.documentElement);",
    "}",
    "if(typeof MutationObserver!=='undefined'&&document.documentElement){",
    "new MutationObserver(post).observe(document.documentElement,{childList:true,subtree:true,attributes:true});",
    "}",
    "window.addEventListener('message',function(e){if(e.source===window.parent)post();});",
    "post();",
    "})();",
);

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
    let script = format!(
        r#"<script data-frame-id="{}">{AUTORESIZE_SCRIPT}</script>"#,
        escape_srcdoc_attr(frame_id),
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

    #[test]
    fn autoresize_script_matches_the_hash_the_page_csp_admits() {
        assert_eq!(
            hex::encode(Sha256::digest(AUTORESIZE_SCRIPT)),
            "476409eb8a7ba1c12a66b3c42c6f84d93d7bb92063f658a9e95d63839d78b352",
            "update EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH in Framerail with the script",
        );
    }

    #[test]
    fn every_frame_carries_the_same_script_text_and_its_own_id() {
        let open_for = |id: &str| format!(r#"<script data-frame-id="{id}">"#);
        for (id, raw_html) in [
            ("wj-html-iframe-1-deadbeef", "<p>fragment</p>"),
            (
                "wj-html-iframe-2-cafebabe",
                "<html><body><p>document</p></BODY></html>",
            ),
            ("wj-html-iframe-3-0badf00d", "<html><p>no body</p></html>"),
        ] {
            let document = inject_autoresize_script(id, raw_html);
            let (before, rest) = document
                .split_once(&open_for(id))
                .expect("script tag with frame ID");
            let (script, after) = rest.split_once("</script>").expect("script end tag");
            assert_eq!(script, AUTORESIZE_SCRIPT);
            assert_eq!(format!("{before}{after}"), raw_html);
        }
    }

    #[test]
    fn frame_id_cannot_leave_its_attribute() {
        let document = inject_autoresize_script(r#""><script>alert(1)</script>"#, "");
        assert!(
            document.starts_with(
                r#"<script data-frame-id="&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;">"#
            ),
            "{document}"
        );
        assert_eq!(document.matches("<script").count(), 1, "{document}");
    }

    #[test]
    fn each_placeholder_becomes_the_frame_of_its_own_block() {
        let page_info = |page: &'static str, category: Option<&'static str>| PageInfo {
            page: page.into(),
            category: category.map(Into::into),
            site: "sample-site".into(),
            title: "Sample".into(),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: vec![],
            language: "en".into(),
        };
        let placeholder =
            r#"<iframe src="/sample/html/1" class="html-block-iframe"></iframe>"#;
        let prefixed = r#"<iframe class="wj-html-block-iframe" src="x"></iframe>"#;
        let blocks = ["<b>one</b>", "<b>two</b>"].map(str::to_owned);
        let frame = |slug: &str, index: usize| {
            let html = &blocks[index - 1];
            render_embedded_html_iframe(&embedded_html_iframe_id(slug, index, html), html)
        };
        let page = page_info("sample", None);

        for (body, blocks, expected) in [
            (
                format!("<p>a</p>{placeholder}<p>b</p>{prefixed}"),
                &blocks[..],
                format!(
                    "<p>a</p>{}<p>b</p>{}",
                    frame("sample", 1),
                    frame("sample", 2)
                ),
            ),
            (
                format!("{placeholder}{placeholder}"),
                &blocks[..1],
                format!("{}{placeholder}", frame("sample", 1)),
            ),
            (placeholder.to_owned(), &blocks[..], frame("sample", 1)),
            (placeholder.to_owned(), &[], placeholder.to_owned()),
            (
                "<iframe src=\"x\"></iframe>".to_owned(),
                &blocks[..],
                "<iframe src=\"x\"></iframe>".to_owned(),
            ),
        ] {
            assert_eq!(
                rewrite_html_blocks_to_srcdoc_iframes(body, &page, blocks),
                expected
            );
        }

        for (category, slug) in [(Some(""), "sample"), (Some("log"), "log:sample")] {
            assert_eq!(
                rewrite_html_blocks_to_srcdoc_iframes(
                    placeholder.to_owned(),
                    &page_info("sample", category),
                    &blocks,
                ),
                frame(slug, 1)
            );
        }
    }
}
