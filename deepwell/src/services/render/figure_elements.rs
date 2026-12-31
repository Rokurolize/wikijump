/*
 * services/render/figure_elements.rs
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

//! Semantic HTML5 `<figure>` / `<figcaption>` support for:
//! - `#3103` ([WJ-494] Use figure HTML5 element for images in Wikijump layout)
//! - `#3226` ([WJ-881] Top-level `[[figure]]` block with caption slot)

use super::compat::CompatHtmlFragments;
use super::literal_regions::LiteralRegionIndex;
use super::service::escape_list_pages_html_attr;
use crate::services::render::ascii_search::contains_ignore_ascii_case;
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

static FIGURE_OPEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[figure(?P<head>(?:[ \t]+[^\r\n\]]*)?)\]\]")
        .expect("figure open regex is valid")
});

static FIGURE_CLOSE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[/figure\]\]").expect("figure close regex is valid")
});

static CAPTION_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?is)\[\[(?:caption|slot[ \t]+caption)[ \t]*\]\](?P<body>.*?)\[\[/(?:caption|slot)\]\]",
    )
    .expect("caption block regex is valid")
});

static IMAGE_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[(?P<prefix>[f=<>]*image)[ \t]+(?P<args>[^\r\n\]]+)\]\]")
        .expect("image tag regex is valid")
});

static ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(?P<key>[a-z][a-z0-9_-]*)\s*=\s*(?:"(?P<dq>[^"]*)"|'(?P<sq>[^']*)'|(?P<bare>[^\s\]]+))"#,
    )
    .expect("attribute regex is valid")
});

/// Caption extracted from an `[[image ... caption="..."]]` block before FTML
/// parsing so it can be attached as a `<figcaption>` inside `<figure>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::services::render) struct ImageCaptionBinding {
    pub(in crate::services::render) marker_class: String,
    pub(in crate::services::render) caption: String,
}

/// Extracts `caption="..."` attributes from `[[image ...]]` blocks (outside
/// literal regions) so FTML parses the image cleanly and post-processing can
/// emit `<figcaption>` inside `<figure>` (#3103).
pub(in crate::services::render) fn extract_image_caption_attributes(
    wikitext: &mut String,
) -> Vec<ImageCaptionBinding> {
    if !contains_ignore_ascii_case(wikitext, "caption=") {
        return Vec::new();
    }

    let source = wikitext.as_str();
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let mut bindings = Vec::new();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;

    for caps in IMAGE_TAG_REGEX.captures_iter(source) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let prefix = caps.name("prefix").map_or("image", |m| m.as_str());
        let args = caps.name("args").map_or("", |m| m.as_str());

        let mut caption_value = None;
        let mut caption_span = None;
        let mut existing_class_span = None;
        let mut existing_class_val = None;

        for attr in ATTR_REGEX.captures_iter(args) {
            let Some(m) = attr.get(0) else {
                continue;
            };
            let key = attr
                .name("key")
                .map_or("", |k| k.as_str())
                .to_ascii_lowercase();
            let val = attr
                .name("dq")
                .or_else(|| attr.name("sq"))
                .or_else(|| attr.name("bare"))
                .map_or("", |v| v.as_str());
            if key == "caption" {
                caption_value = Some(val.to_owned());
                caption_span = Some(m.range());
            } else if key == "class" {
                existing_class_span = Some(m.range());
                existing_class_val = Some(val.to_owned());
            }
        }

        let (Some(caption), Some(cap_range)) = (caption_value, caption_span) else {
            continue;
        };

        let marker_class = format!("wj-imgcap-{}", bindings.len());
        bindings.push(ImageCaptionBinding {
            marker_class: marker_class.clone(),
            caption,
        });

        let mut new_args = String::with_capacity(args.len() + marker_class.len() + 12);
        if let Some(class_range) = existing_class_span {
            let merged_class = format!(
                "{} {}",
                existing_class_val.as_deref().unwrap_or(""),
                marker_class
            );
            let merged_attr = format!("class=\"{}\"", merged_class.trim());
            if class_range.start < cap_range.start {
                new_args.push_str(&args[..class_range.start]);
                new_args.push_str(&merged_attr);
                new_args.push_str(&args[class_range.end..cap_range.start]);
                new_args.push_str(&args[cap_range.end..]);
            } else {
                new_args.push_str(&args[..cap_range.start]);
                new_args.push_str(&args[cap_range.end..class_range.start]);
                new_args.push_str(&merged_attr);
                new_args.push_str(&args[class_range.end..]);
            }
        } else {
            new_args.push_str(&args[..cap_range.start]);
            new_args.push_str(&args[cap_range.end..]);
            if !new_args.ends_with(' ') {
                new_args.push(' ');
            }
            new_args.push_str(&format!("class=\"{marker_class}\""));
        }

        output.push_str(&source[cursor..full.start()]);
        output.push_str("[[");
        output.push_str(prefix);
        output.push(' ');
        output.push_str(new_args.trim());
        output.push_str("]]");
        cursor = full.end();
    }

    if !bindings.is_empty() {
        output.push_str(&source[cursor..]);
        *wikitext = output;
    }
    bindings
}

/// Upgrades Wikijump image containers (`<div class="wj-image-container ...">...</div>`)
/// to semantic HTML5 `<figure>` elements and attaches any bound `<figcaption>` (#3103).
pub(in crate::services::render) fn upgrade_wikijump_images_to_figure(
    html: String,
    captions: &[ImageCaptionBinding],
) -> String {
    if !html.contains("wj-image-container") && captions.is_empty() {
        return html;
    }

    let mut out = String::with_capacity(html.len() + captions.len() * 48);
    let mut cursor = 0usize;

    while let Some(rel) = html[cursor..].find("<div") {
        let div_start = cursor + rel;
        let Some(tag_end_rel) = html[div_start..].find('>') else {
            break;
        };
        let open_end = div_start + tag_end_rel + 1;
        let open_tag = &html[div_start..open_end];

        if !open_tag.contains("wj-image-container") {
            out.push_str(&html[cursor..open_end]);
            cursor = open_end;
            continue;
        }

        let Some((close_start, close_end)) = find_matching_div_close(&html, open_end)
        else {
            out.push_str(&html[cursor..open_end]);
            cursor = open_end;
            continue;
        };

        out.push_str(&html[cursor..div_start]);
        out.push_str("<figure");
        out.push_str(&open_tag[4..]);

        let mut inner = html[open_end..close_start].to_owned();
        let mut attached_caption = None;
        for binding in captions {
            if inner.contains(&binding.marker_class) {
                inner = strip_marker_class(&inner, &binding.marker_class);
                attached_caption = Some(binding.caption.as_str());
                break;
            }
        }
        out.push_str(&inner);
        if let Some(caption) = attached_caption {
            out.push_str(r#"<figcaption class="wj-image-caption">"#);
            out.push_str(&escape_html_text(caption));
            out.push_str("</figcaption>");
        }
        out.push_str("</figure>");
        cursor = close_end;
    }

    out.push_str(&html[cursor..]);
    out
}

/// Expands top-level `[[figure ...]]...[[/figure]]` blocks into semantic HTML5
/// `<figure>` and `<figcaption>` elements while preserving full FTML rendering
/// of both the figure body and caption contents (#3226 / WJ-881).
pub(in crate::services::render) fn expand_figure_blocks(
    wikitext: &mut String,
    fragments: &mut CompatHtmlFragments,
) {
    if !contains_ignore_ascii_case(wikitext, "[[figure") {
        return;
    }

    let source = wikitext.as_str();
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut changed = false;

    let mut search_from = 0usize;
    while let Some(open_caps) = FIGURE_OPEN_REGEX.captures_at(source, search_from) {
        let Some(open_match) = open_caps.get(0) else {
            break;
        };
        search_from = open_match.end();
        if open_match.start() < cursor || literal_regions.contains(open_match.start()) {
            continue;
        }
        let Some((body_slice, close_end)) =
            find_matching_figure_close(source, open_match.end(), &literal_regions)
        else {
            continue;
        };

        let head = open_caps.name("head").map_or("", |m| m.as_str());
        let attrs = parse_figure_attributes(head);

        let mut classes = vec!["wj-figure".to_owned()];
        if let Some(align) = attrs.get("align") {
            match align.to_ascii_lowercase().as_str() {
                "left" => classes.push("wj-figure-align-left".to_owned()),
                "right" => classes.push("wj-figure-align-right".to_owned()),
                "center" | "centre" => classes.push("wj-figure-align-center".to_owned()),
                _ => {}
            }
        }
        if let Some(extra_class) = attrs.get("class") {
            for cls in extra_class.split_whitespace() {
                if cls
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    classes.push(cls.to_owned());
                }
            }
        }

        let mut open_html = format!(
            r#"<figure class="{}""#,
            escape_list_pages_html_attr(&classes.join(" "))
        );
        if let Some(style) = attrs.get("style")
            && !style.trim().is_empty()
        {
            open_html.push_str(&format!(
                r#" style="{}""#,
                escape_list_pages_html_attr(style.trim())
            ));
        }
        open_html.push('>');

        let (figure_body, caption_wikitext) = extract_figure_caption_slot(
            body_slice,
            attrs.get("caption").map(String::as_str),
        );

        output.push_str(&source[cursor..open_match.start()]);
        output.push_str(&fragments.push_html(open_html));
        output.push('\n');
        output.push_str(figure_body.trim());
        output.push('\n');
        if let Some(caption) = caption_wikitext
            && !caption.trim().is_empty()
        {
            output.push_str(
                &fragments
                    .push_html(r#"<figcaption class="wj-figure-caption">"#.to_owned()),
            );
            output.push_str(caption.trim());
            output.push_str(&fragments.push_html("</figcaption>".to_owned()));
            output.push('\n');
        }
        output.push_str(&fragments.push_html("</figure>".to_owned()));

        cursor = close_end;
        search_from = close_end;
        changed = true;
    }

    if changed {
        output.push_str(&source[cursor..]);
        *wikitext = output;
    }
}

fn find_matching_figure_close<'a>(
    source: &'a str,
    after_open: usize,
    literal_regions: &LiteralRegionIndex,
) -> Option<(&'a str, usize)> {
    let mut depth = 1usize;
    let mut pos = after_open;
    while pos < source.len() {
        let next_open = FIGURE_OPEN_REGEX
            .find_at(source, pos)
            .filter(|m| !literal_regions.contains(m.start()));
        let next_close = FIGURE_CLOSE_REGEX
            .find_at(source, pos)
            .filter(|m| !literal_regions.contains(m.start()));
        match (next_open, next_close) {
            (_, None) => return None,
            (Some(o), Some(c)) if o.start() < c.start() => {
                depth += 1;
                pos = o.end();
            }
            (_, Some(c)) => {
                depth -= 1;
                if depth == 0 {
                    return Some((&source[after_open..c.start()], c.end()));
                }
                pos = c.end();
            }
        }
    }
    None
}

fn extract_figure_caption_slot(
    body: &str,
    attr_caption: Option<&str>,
) -> (String, Option<String>) {
    if let Some(caps) = CAPTION_BLOCK_REGEX.captures(body)
        && let Some(full) = caps.get(0)
    {
        let caption = caps.name("body").map_or("", |m| m.as_str()).to_owned();
        let mut stripped = String::with_capacity(body.len());
        stripped.push_str(&body[..full.start()]);
        stripped.push_str(&body[full.end()..]);
        return (stripped, Some(caption));
    }
    (body.to_owned(), attr_caption.map(str::to_owned))
}

fn parse_figure_attributes(head: &str) -> BTreeMap<String, String> {
    let mut attrs = BTreeMap::new();
    for caps in ATTR_REGEX.captures_iter(head) {
        let key = caps
            .name("key")
            .map_or("", |m| m.as_str())
            .to_ascii_lowercase();
        let value = caps
            .name("dq")
            .or_else(|| caps.name("sq"))
            .or_else(|| caps.name("bare"))
            .map_or("", |m| m.as_str())
            .to_owned();
        attrs.insert(key, value);
    }
    attrs
}

fn find_matching_div_close(html: &str, after_open: usize) -> Option<(usize, usize)> {
    let mut depth = 1usize;
    let mut pos = after_open;
    while pos < html.len() {
        let next_open = html[pos..].find("<div").map(|r| pos + r);
        let next_close = html[pos..].find("</div>").map(|r| pos + r);
        match (next_open, next_close) {
            (_, None) => return None,
            (Some(o), Some(c)) if o < c => {
                let boundary = html
                    .as_bytes()
                    .get(o + 4)
                    .is_some_and(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'));
                if boundary {
                    depth += 1;
                }
                pos = o + 4;
            }
            (_, Some(c)) => {
                depth -= 1;
                if depth == 0 {
                    return Some((c, c + 6));
                }
                pos = c + 6;
            }
        }
    }
    None
}

fn strip_marker_class(html: &str, marker: &str) -> String {
    html.replace(&format!(" {marker}"), "")
        .replace(&format!("{marker} "), "")
        .replace(&format!(r#" class="{marker}""#), "")
        .replace(marker, "")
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
    use ftml::data::PageInfo;
    use ftml::layout::Layout;
    use ftml::render::{Render, html::HtmlRender};
    use ftml::settings::{WikitextMode, WikitextSettings};
    use std::borrow::Cow;

    fn render_wikijump_with_figures(source: &str) -> String {
        let page_info = PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("test-site"),
            title: Cow::Borrowed("Test page"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let mut wikitext = source.to_owned();
        let mut fragments = CompatHtmlFragments::new(&wikitext);
        expand_figure_blocks(&mut wikitext, &mut fragments);
        let captions = extract_image_caption_attributes(&mut wikitext);
        ftml::preprocess_for_layout(&mut wikitext, settings.layout);
        let tokens = ftml::tokenize(&wikitext);
        let (tree, _errors) = ftml::parse(&tokens, &page_info, &settings).into();
        let html = HtmlRender.render(&tree, &page_info, &settings).body;
        let html = fragments.restore(&html);
        upgrade_wikijump_images_to_figure(html, &captions)
    }

    #[test]
    fn issue_3103_wikijump_image_renders_inside_html5_figure_with_optional_caption() {
        let html = render_wikijump_with_figures(
            r#"[[=image https://example.com/photo.png caption="SCP-173 in containment"]]"#,
        );
        assert!(
            html.contains("<figure class=\"wj-image-container"),
            "{html}"
        );
        assert!(html.contains("</figure>"), "{html}");
        assert!(
            html.contains(
                r#"<figcaption class="wj-image-caption">SCP-173 in containment</figcaption>"#
            ),
            "{html}"
        );
        assert!(!html.contains("wj-imgcap-"), "{html}");
    }

    #[test]
    fn issue_3226_figure_block_renders_contents_and_caption_slot() {
        let html = render_wikijump_with_figures(concat!(
            "[[figure align=\"right\" class=\"scp-image\"]]\n",
            "[[image https://example.com/a.jpg]]\n",
            "[[caption]]**Figure 1:** Containment cell[[/caption]]\n",
            "[[/figure]]",
        ));
        assert!(
            html.contains(
                r#"<figure class="wj-figure wj-figure-align-right scp-image">"#
            ),
            "{html}"
        );
        assert!(
            html.contains("<figcaption class=\"wj-figure-caption\">"),
            "{html}"
        );
        assert!(
            html.contains("<strong>Figure 1:</strong> Containment cell"),
            "{html}"
        );
        assert!(html.contains("</figure>"), "{html}");
    }

    #[test]
    fn issue_3226_figure_block_supports_slot_caption_and_non_image_content() {
        let html = render_wikijump_with_figures(concat!(
            "[[figure]]\n",
            "||~ Header ||~ Value ||\n",
            "|| Alpha || 42 ||\n",
            "[[slot caption]]Table caption[[/slot]]\n",
            "[[/figure]]",
        ));
        assert!(html.contains("<figure class=\"wj-figure\">"), "{html}");
        assert!(html.contains("<table"), "{html}");
        assert!(
            html.contains(
                "<figcaption class=\"wj-figure-caption\">Table caption</figcaption>"
            ),
            "{html}"
        );
    }
}
