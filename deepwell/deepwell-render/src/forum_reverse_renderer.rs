/*
 * services/render/forum_reverse_renderer.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * License & Attribution Notice (WJ-1075):
 * Inspired by and ported in clean-room Rust from the forum archive reverse
 * renderer design in SCPru/RuFoundation
 * (`web/seeds/forum_from_archive.py`, AGPL-3.0 / MIT-compatible community
 * migration tooling authored by ZZYZX and RuFoundation contributors).
 * Distributed here under the GNU Affero General Public License v3.0 or later.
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

//! Wikidot forum HTML-to-wikitext reverse renderer (WJ-1075).
//!
//! Converts archived Wikidot forum post HTML back into Wikidot/FTML wikitext
//! source for forum migration. Supports strict mode (returning an error on
//! unexpected HTML elements) as well as permissive best-effort mode.

#![warn(missing_docs)]

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::LazyLock;

static CODE_DIV_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div[^>]*\bclass="[^"]*\bcode\b[^"]*"[^>]*>\s*<pre[^>]*>(?P<body>.*?)</pre>\s*</div>"#)
        .expect("code div regex is valid")
});

static COLLAPSIBLE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<div[^>]*\bclass="[^"]*\bcollapsible-block\b[^"]*"[^>]*>.*?<a[^>]*\bclass="[^"]*\bcollapsible-block-link\b[^"]*"[^>]*>(?P<show>.*?)</a>.*?<div[^>]*\bclass="[^"]*\bcollapsible-block-content\b[^"]*"[^>]*>(?P<body>.*?)</div>\s*</div>\s*</div>"#,
    )
    .expect("collapsible regex is valid")
});

static HEADING_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<h(?P<level>[1-6])\b[^>]*>(?P<body>.*?)</h[1-6]>"#)
        .expect("heading regex is valid")
});

static LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<a\b[^>]*\bhref="(?P<href>[^"]+)"[^>]*>(?P<label>.*?)</a>"#)
        .expect("link regex is valid")
});

static IMG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<img\b[^>]*\bsrc="(?P<src>[^"]+)"[^>]*/?>"#)
        .expect("img regex is valid")
});

static COLOR_SPAN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<span\b[^>]*\bstyle="[^"]*\bcolor\s*:\s*(?P<color>[^;"']+)[^"]*"[^>]*>(?P<body>.*?)</span>"#)
        .expect("color span regex is valid")
});

static UNDERLINE_SPAN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<span\b[^>]*\bstyle="[^"]*text-decoration\s*:\s*underline[^"]*"[^>]*>(?P<body>.*?)</span>"#)
        .expect("underline span regex is valid")
});

static BLOCKQUOTE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<blockquote\b[^>]*>(?P<body>.*?)</blockquote>"#)
        .expect("blockquote regex is valid")
});

static UL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<ul\b[^>]*>(?P<body>.*?)</ul>"#).expect("ul regex is valid")
});

static OL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<ol\b[^>]*>(?P<body>.*?)</ol>"#).expect("ol regex is valid")
});

static LI_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<li\b[^>]*>(?P<body>.*?)</li>"#).expect("li regex is valid")
});

static TABLE_ROW_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<tr\b[^>]*>(?P<body>.*?)</tr>"#).expect("tr regex is valid")
});

static TABLE_CELL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<(?P<tag>th|td)\b[^>]*>(?P<body>.*?)</(?:th|td)>"#)
        .expect("td/th regex is valid")
});

static PARAGRAPH_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<p\b[^>]*>(?P<body>.*?)</p>"#).expect("p regex is valid")
});

static REMAINING_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)</?(?P<tag>[a-z][a-z0-9:-]*)\b[^>]*>"#)
        .expect("remaining tag regex is valid")
});

/// Configuration options for [`reverse_render_forum_html`].
#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct ReverseRenderOptions {
    /// When `true`, returns an error if an unrecognized HTML tag remains after
    /// conversion (matching RuFoundation's strict migration mode).
    #[serde(default)]
    pub strict: bool,
}

/// Error returned when strict reverse rendering encounters unsupported HTML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReverseRenderError {
    /// First unsupported HTML tag name encountered.
    pub unexpected_tag: String,
}

impl fmt::Display for ReverseRenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unsupported HTML tag in strict reverse-render mode: <{}>",
            self.unexpected_tag
        )
    }
}

impl std::error::Error for ReverseRenderError {}

fn decode_html_entities(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&amp;", "&")
}

fn replace_simple_tag(
    input: &str,
    tag: &str,
    open_wiki: &str,
    close_wiki: &str,
) -> String {
    let pattern = format!(r#"(?is)<{tag}\b[^>]*>(?P<body>.*?)</{tag}>"#);
    let re = Regex::new(&pattern).expect("simple tag regex is valid");
    re.replace_all(input, |caps: &Captures<'_>| {
        format!("{open_wiki}{}{close_wiki}", &caps["body"])
    })
    .into_owned()
}

/// Converts rendered Wikidot forum HTML back into Wikidot wikitext source.
pub fn reverse_render_forum_html(
    html: &str,
    options: ReverseRenderOptions,
) -> Result<String, ReverseRenderError> {
    let mut out = html.replace("\r\n", "\n");

    // Code blocks first so inner tags/entities are preserved cleanly.
    out = CODE_DIV_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            let body = decode_html_entities(caps["body"].trim_matches('\n'));
            format!("\n[[code]]\n{body}\n[[/code]]\n")
        })
        .into_owned();

    // Collapsible blocks.
    out = COLLAPSIBLE_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            let show = caps["show"].trim();
            let body = caps["body"].trim();
            format!("\n[[collapsible show=\"{show}\"]]\n{body}\n[[/collapsible]]\n")
        })
        .into_owned();

    // Horizontal rules and line breaks.
    let hr_re = Regex::new(r#"(?i)<hr\b[^>]*/?>"#).expect("hr regex is valid");
    out = hr_re.replace_all(&out, "\n----\n").into_owned();
    let br_re = Regex::new(r#"(?i)<br\b[^>]*/?>"#).expect("br regex is valid");
    out = br_re.replace_all(&out, "\n").into_owned();

    // Headings.
    out = HEADING_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            let level: usize = caps["level"].parse().unwrap_or(1);
            let pluses = "+".repeat(level);
            format!("\n{pluses} {}\n", caps["body"].trim())
        })
        .into_owned();

    // Lists.
    out = UL_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            let mut buf = String::from("\n");
            for li in LI_REGEX.captures_iter(&caps["body"]) {
                buf.push_str("* ");
                buf.push_str(li["body"].trim());
                buf.push('\n');
            }
            buf
        })
        .into_owned();

    out = OL_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            let mut buf = String::from("\n");
            for li in LI_REGEX.captures_iter(&caps["body"]) {
                buf.push_str("# ");
                buf.push_str(li["body"].trim());
                buf.push('\n');
            }
            buf
        })
        .into_owned();

    // Tables.
    let table_re = Regex::new(r#"(?is)</?(?:table|thead|tbody|tfoot)\b[^>]*>"#)
        .expect("table wrapper regex is valid");
    out = TABLE_ROW_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            let mut row = String::new();
            for cell in TABLE_CELL_REGEX.captures_iter(&caps["body"]) {
                if cell["tag"].eq_ignore_ascii_case("th") {
                    row.push_str("||~ ");
                } else {
                    row.push_str("|| ");
                }
                row.push_str(cell["body"].trim());
                row.push(' ');
            }
            if !row.is_empty() {
                row.push_str("||\n");
            }
            row
        })
        .into_owned();
    out = table_re.replace_all(&out, "").into_owned();

    // Blockquotes.
    out = BLOCKQUOTE_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            let inner = PARAGRAPH_REGEX
                .replace_all(&caps["body"], |p: &Captures<'_>| {
                    format!("{}\n", p["body"].trim())
                })
                .into_owned();
            let mut quoted = String::from("\n");
            for line in inner.trim().lines() {
                quoted.push_str("> ");
                quoted.push_str(line.trim());
                quoted.push('\n');
            }
            quoted
        })
        .into_owned();

    // Inline formatting.
    out = replace_simple_tag(&out, "strong", "**", "**");
    out = replace_simple_tag(&out, "b", "**", "**");
    out = replace_simple_tag(&out, "em", "//", "//");
    out = replace_simple_tag(&out, "i", "//", "//");
    out = replace_simple_tag(&out, "u", "__", "__");
    out = replace_simple_tag(&out, "del", "--", "--");
    out = replace_simple_tag(&out, "s", "--", "--");
    out = replace_simple_tag(&out, "sup", "^^", "^^");
    out = replace_simple_tag(&out, "sub", ",,", ",,");
    out = replace_simple_tag(&out, "tt", "{{", "}}");
    out = replace_simple_tag(&out, "code", "{{", "}}");

    // Underline & color spans.
    out = UNDERLINE_SPAN_REGEX
        .replace_all(&out, |caps: &Captures<'_>| format!("__{}__", &caps["body"]))
        .into_owned();
    out = COLOR_SPAN_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            format!("##{}|{}##", caps["color"].trim(), &caps["body"])
        })
        .into_owned();

    // Images & links.
    out = IMG_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            format!("[[image {}]]", caps["src"].trim())
        })
        .into_owned();
    out = LINK_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            let href = caps["href"].trim();
            let label = caps["label"].trim();
            if label.is_empty() || label == href {
                href.to_owned()
            } else if let Some(slug) = href.strip_prefix('/')
                && !slug.contains('/')
            {
                format!("[[[{slug}|{label}]]]")
            } else {
                format!("[{href} {label}]")
            }
        })
        .into_owned();

    // Paragraphs.
    out = PARAGRAPH_REGEX
        .replace_all(&out, |caps: &Captures<'_>| {
            format!("{}\n\n", caps["body"].trim())
        })
        .into_owned();

    if options.strict
        && let Some(caps) = REMAINING_TAG_REGEX.captures(&out)
    {
        return Err(ReverseRenderError {
            unexpected_tag: caps["tag"].to_ascii_lowercase(),
        });
    }

    // Strip any remaining benign wrapper tags in permissive mode.
    out = REMAINING_TAG_REGEX.replace_all(&out, "").into_owned();
    out = decode_html_entities(&out);

    // Collapse 3+ consecutive newlines cleanly.
    let multi_nl = Regex::new(r"\n{3,}").expect("newline regex is valid");
    out = multi_nl.replace_all(out.trim(), "\n\n").into_owned();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_renders_common_wikidot_forum_html_constructs() {
        let html = r#"
            <h1>Forum Notice</h1>
            <p>Hello <strong>world</strong> and <em>friends</em>! Visit <a href="/scp-173">SCP-173</a> or <a href="https://example.com">Example</a>.</p>
            <blockquote><p>Quoted text</p></blockquote>
            <ul><li>Alpha</li><li>Beta</li></ul>
            <div class="code"><pre>let x = 1 &lt; 2;</pre></div>
        "#;
        let wiki = reverse_render_forum_html(html, ReverseRenderOptions { strict: true })
            .expect("strict reverse render should succeed");
        assert!(wiki.contains("+ Forum Notice"));
        assert!(wiki.contains("**world**"));
        assert!(wiki.contains("//friends//"));
        assert!(wiki.contains("[[[scp-173|SCP-173]]]"));
        assert!(wiki.contains("[https://example.com Example]"));
        assert!(wiki.contains("> Quoted text"));
        assert!(wiki.contains("* Alpha\n* Beta"));
        assert!(wiki.contains("[[code]]\nlet x = 1 < 2;\n[[/code]]"));
    }

    #[test]
    fn strict_mode_flags_unexpected_html_tags() {
        let html = "<p>Hi <marquee>blink</marquee></p>";
        let err = reverse_render_forum_html(html, ReverseRenderOptions { strict: true })
            .expect_err("marquee should fail strict mode");
        assert_eq!(err.unexpected_tag, "marquee");
    }

    #[test]
    fn remaining_constructs_have_wikidot_forms() {
        let reverse = |html: &str| {
            reverse_render_forum_html(html, ReverseRenderOptions { strict: true })
                .unwrap()
        };

        for (html, expected) in [
            ("<ol><li>a</li><li> b </li></ol>", "# a\n# b"),
            (
                "<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr><tr></tr></table>",
                "||~ A ||~ B ||\n|| 1 || 2 ||",
            ),
            (r#"<span style="color: red">x</span>"#, "##red|x##"),
            (r#"<img src="/a.png" alt="x"/>"#, "[[image /a.png]]"),
            (r#"<a href="https://a.example/"></a>"#, "https://a.example/"),
            (
                r#"<a href="https://a.example/x">https://a.example/x</a>"#,
                "https://a.example/x",
            ),
            (
                concat!(
                    r#"<div class="collapsible-block"><div class="collapsible-block-folded">"#,
                    r##"<a class="collapsible-block-link" href="#">Show</a></div>"##,
                    r#"<div class="collapsible-block-unfolded">"#,
                    r#"<div class="collapsible-block-content">Body</div></div></div>"#,
                ),
                "[[collapsible show=\"Show\"]]\nBody\n[[/collapsible]]",
            ),
        ] {
            assert_eq!(reverse(html).trim(), expected, "{html}");
        }
    }

    #[test]
    fn strict_errors_name_the_unsupported_tag() {
        assert_eq!(
            reverse_render_forum_html("<VIDEO>", ReverseRenderOptions { strict: true })
                .unwrap_err()
                .to_string(),
            "unsupported HTML tag in strict reverse-render mode: <video>",
        );
    }
}
