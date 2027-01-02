use super::{CompatHtmlFragments, Range, WikidotCompatLinkTitleMap};
use crate::services::render::compat::color_and_inline_protection::sanitize_wikidot_compat_inline_tag;
use crate::services::render::service::{
    MAX_FTML_PARSE_BYTES, escape_list_pages_html_text,
};
use ftml::data::PageInfo;
use ftml::layout::Layout;
use ftml::render::Render;
use ftml::render::html::HtmlRender;
use ftml::settings::{WikitextMode, WikitextSettings};
use std::borrow::Cow;

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    static EMPTY_PARAGRAPH_RESTORE_SCANNED_BYTES: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
pub(super) fn take_empty_paragraph_restore_scanned_bytes() -> usize {
    EMPTY_PARAGRAPH_RESTORE_SCANNED_BYTES.with(|total| total.replace(0))
}

pub(super) fn render_list_pages_form_wiki_value(
    value: &str,
    page: &crate::services::page_query::FoundPageRow,
    site_slug: &str,
    fallback_link_titles: Option<&WikidotCompatLinkTitleMap>,
    compat_html: &mut CompatHtmlFragments,
) -> String {
    let full_slug = page.slug.as_deref().unwrap_or_default();
    let (category, page_slug) = full_slug
        .rsplit_once(':')
        .map_or((None, full_slug), |(category, page)| (Some(category), page));
    let page_info = PageInfo {
        page: Cow::Owned(page_slug.to_owned()),
        category: category.map(|category| Cow::Owned(category.to_owned())),
        site: Cow::Owned(site_slug.to_owned()),
        title: Cow::Owned(page.title.as_deref().unwrap_or(full_slug).to_owned()),
        alt_title: page
            .alt_title
            .as_deref()
            .map(|title| Cow::Owned(title.to_owned())),
        score: ftml::data::ScoreValue::Float(page.score.unwrap_or(0.0).into()),
        tags: page
            .tags
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|tag| Cow::Owned(tag.clone()))
            .collect(),
        language: Cow::Borrowed("en"),
    };
    let mut settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    settings.enable_html_blocks = false;
    settings.max_parse_bytes = Some(MAX_FTML_PARSE_BYTES);
    settings.max_work_units = Some((MAX_FTML_PARSE_BYTES as u64).saturating_mul(64));
    let mut inline_html = CompatHtmlFragments::new(value);
    let mut source = protect_list_pages_inline_html(value, &mut inline_html);
    if let Some(titles) = fallback_link_titles {
        for (slug, title) in titles.entries() {
            let title_marker = inline_html.push_html(escape_list_pages_html_text(title));
            let unlabeled = format!("[[[{slug}]]]");
            let empty_labeled = format!("[[[{slug}|]]]");
            let labeled = format!("[[[{slug}|{title_marker}]]]");
            source = source
                .replace(&unlabeled, &labeled)
                .replace(&empty_labeled, &labeled);
        }
    }
    ftml::preprocess_for_layout_with_html_blocks(
        &mut source,
        settings.layout,
        settings.enable_html_blocks,
    );
    let tokens = ftml::tokenize(&source);
    let (tree, _) = ftml::parse_owned(tokens, &page_info, &settings).into();
    let rendered = list_pages_rendered_inline_fragment(
        &HtmlRender.render(&tree, &page_info, &settings).body,
    );
    compat_html.push_html(inline_html.restore(&rendered))
}

fn protect_list_pages_inline_html(
    value: &str,
    compat_html: &mut CompatHtmlFragments,
) -> String {
    let mut output = String::with_capacity(value.len());
    let mut cursor = 0;
    while let Some(relative_start) = value[cursor..].find('<') {
        let start = cursor + relative_start;
        let Some(relative_end) = value[start..].find('>') else {
            break;
        };
        let end = start + relative_end + 1;
        output.push_str(&value[cursor..start]);
        let tag = &value[start..end];
        if let Some(safe_tag) = sanitize_wikidot_compat_inline_tag(tag) {
            output.push_str(&compat_html.push_html(safe_tag));
        } else {
            output.push_str(tag);
        }
        cursor = end;
    }
    output.push_str(&value[cursor..]);
    output
}

pub(super) fn list_pages_rendered_inline_fragment(html: &str) -> String {
    let trimmed = html.trim();
    let Some(inner) = trimmed
        .strip_prefix("<p>")
        .and_then(|value| value.strip_suffix("</p>"))
    else {
        return html.to_owned();
    };
    let (inner, empty_paragraphs) = protect_empty_rendered_paragraphs(inner);
    let joined = inner
        .replace("</p>\n<p>", "\n")
        .replace("</p>\r\n<p>", "\n")
        .replace("</p><p>", "\n");
    restore_empty_paragraphs(joined, &empty_paragraphs)
}

fn restore_empty_paragraphs(joined: String, replacements: &[(String, String)]) -> String {
    if replacements.is_empty() {
        return joined;
    }
    #[cfg(test)]
    EMPTY_PARAGRAPH_RESTORE_SCANNED_BYTES
        .with(|total| total.set(total.get().saturating_add(joined.len())));

    let mut restored = String::with_capacity(joined.len());
    let mut cursor = 0usize;
    for (marker, whitespace) in replacements {
        let Some(relative_start) = joined[cursor..].find(marker) else {
            continue;
        };
        let marker_start = cursor + relative_start;
        restored.push_str(&joined[cursor..marker_start]);
        restored.push_str(whitespace);
        cursor = marker_start + marker.len();
    }
    restored.push_str(&joined[cursor..]);
    restored
}

fn protect_empty_rendered_paragraphs(value: &str) -> (String, Vec<(String, String)>) {
    let mut marker_prefix = '\u{e000}'.to_string();
    while value.contains(&marker_prefix) {
        marker_prefix.push('\u{e001}');
    }
    let mut output = String::with_capacity(value.len());
    let mut replacements = Vec::new();
    let mut cursor = 0;
    while let Some(relative_start) = value[cursor..].find("<p>") {
        let start = cursor + relative_start;
        let body_start = start + "<p>".len();
        let Some(relative_end) = value[body_start..].find("</p>") else {
            break;
        };
        let end = body_start + relative_end;
        let body = &value[body_start..end];
        if body.trim().is_empty() {
            let marker = format!("{marker_prefix}{}\u{e002}", replacements.len());
            output.push_str(&value[cursor..start]);
            output.push_str(&marker);
            replacements.push((marker, body.to_owned()));
            cursor = end + "</p>".len();
        } else {
            output.push_str(&value[cursor..end + "</p>".len()]);
            cursor = end + "</p>".len();
        }
    }
    output.push_str(&value[cursor..]);
    (output, replacements)
}

pub(super) fn push_list_pages_rendered_fragment(
    html: &str,
    compat_html: &mut CompatHtmlFragments,
) -> String {
    push_list_pages_rendered_fragment_with_mode(html, compat_html, false)
}

pub(super) fn push_list_pages_rendered_fragment_with_mode(
    html: &str,
    compat_html: &mut CompatHtmlFragments,
    force_block: bool,
) -> String {
    let html = html
        .strip_prefix("<p><p>")
        .and_then(|value| value.strip_suffix("</p></p>"))
        .map(|value| format!("<p>{value}</p>"))
        .unwrap_or_else(|| html.to_owned());
    let html = html.replace("<p>\n\n</p>", "\n\n");
    let has_html_block = list_pages_rendered_fragment_has_html_block(&html);
    let rendered = if has_html_block {
        html
    } else {
        list_pages_rendered_inline_fragment(&html)
    };
    if force_block
        || (list_pages_rendered_fragment_has_block_root(&rendered)
            && rendered.contains(
                r#"<div class="error-block">Sorry, no match for the embedded content.</div>"#,
            ))
        || has_html_block
    {
        compat_html.push_block_html(rendered)
    } else {
        compat_html.push_html(rendered)
    }
}

pub(super) fn list_pages_rendered_fragment_has_html_block(html: &str) -> bool {
    html.contains(r#"<iframe "#)
        && (html.contains(r#"class="html-block-iframe""#)
            || html.contains("styleFrame.html"))
}

fn list_pages_rendered_fragment_has_block_root(html: &str) -> bool {
    let trimmed = html.trim_start();
    let Some(paragraph_end) = trimmed.find("</p>") else {
        return false;
    };
    let remainder = trimmed[paragraph_end + "</p>".len()..].trim_start();
    const BLOCK_TAGS: &[&str] = &[
        "address",
        "article",
        "aside",
        "blockquote",
        "div",
        "dl",
        "fieldset",
        "figure",
        "footer",
        "form",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "header",
        "hr",
        "main",
        "nav",
        "ol",
        "pre",
        "section",
        "table",
        "ul",
    ];
    BLOCK_TAGS.iter().any(|tag| {
        remainder
            .strip_prefix('<')
            .and_then(|value| value.strip_prefix(tag))
            .is_some_and(|value| value.starts_with([' ', '>', '/']))
    })
}

pub(super) fn collect_list_pages_html_body_ranges(source: &str) -> Vec<Range<usize>> {
    collect_html_body_ranges(source, true)
}

pub(super) fn collect_list_pages_html_escape_ranges(source: &str) -> Vec<Range<usize>> {
    collect_html_body_ranges(source, false)
}

fn collect_html_body_ranges(
    source: &str,
    complete_lines_only: bool,
) -> Vec<Range<usize>> {
    const OPEN: &[u8] = b"[[";
    const HEAD_CLOSE: &[u8] = b"]]";
    const CLOSE: &[u8] = b"[[/html]]";

    fn find_ascii_case_insensitive(
        source: &[u8],
        start: usize,
        needle: &[u8],
    ) -> Option<usize> {
        source
            .get(start..)?
            .windows(needle.len())
            .position(|candidate| candidate.eq_ignore_ascii_case(needle))
            .map(|offset| start + offset)
    }

    fn is_complete_block_line(source: &str, start: usize, end: usize) -> bool {
        let line_start = source[..start].rfind('\n').map_or(0, |index| index + 1);
        let line_end = source[end..]
            .find('\n')
            .map_or(source.len(), |offset| end + offset);
        source[line_start..start]
            .chars()
            .all(|character| matches!(character, ' ' | '\t' | '>'))
            && source[end..line_end].chars().all(char::is_whitespace)
    }

    fn is_supported_html_head(head: &str) -> bool {
        if head.eq_ignore_ascii_case("html") {
            return true;
        }
        let Some(variable) = head
            .strip_prefix("%%")
            .and_then(|head| head.strip_suffix("%%html"))
        else {
            return false;
        };
        let variable = variable.to_ascii_lowercase();
        variable == "content"
            || variable
                .strip_prefix("content{")
                .and_then(|value| value.strip_suffix('}'))
                .is_some_and(|section| {
                    super::super::content_sections::ContentSectionSelector::parse(section)
                        .is_some()
                })
    }

    let bytes = source.as_bytes();
    let mut ranges = Vec::new();
    let mut cursor = 0usize;
    while let Some(open) = find_ascii_case_insensitive(bytes, cursor, OPEN) {
        let Some(head_close) =
            find_ascii_case_insensitive(bytes, open + OPEN.len(), HEAD_CLOSE)
        else {
            break;
        };
        let opener_end = head_close + HEAD_CLOSE.len();
        let head = &source[open + OPEN.len()..head_close];
        if !is_supported_html_head(head)
            || (complete_lines_only && !is_complete_block_line(source, open, opener_end))
        {
            cursor = open + OPEN.len();
            continue;
        }
        let body_start = opener_end;
        let mut close_cursor = body_start;
        let close = loop {
            let Some(close) = find_ascii_case_insensitive(bytes, close_cursor, CLOSE)
            else {
                return ranges;
            };
            let close_end = close + CLOSE.len();
            if !complete_lines_only || is_complete_block_line(source, close, close_end) {
                break close;
            }
            close_cursor = close + OPEN.len();
        };
        ranges.push(body_start..close);
        cursor = close + CLOSE.len();
    }
    ranges
}

#[cfg(test)]
mod html_body_range_tests {
    use super::{
        collect_list_pages_html_body_ranges, collect_list_pages_html_escape_ranges,
    };

    #[test]
    fn strict_ranges_keep_only_complete_line_blocks() {
        assert_eq!(
            collect_list_pages_html_body_ranges("[[html]]\n<b>x</b>\n[[/html]]").len(),
            1,
        );
        assert!(
            collect_list_pages_html_body_ranges("Summary [[html]]<b>x</b>[[/html]]")
                .is_empty(),
        );
    }

    #[test]
    fn escape_ranges_cover_mid_line_and_closer_blocks() {
        let source = "Summary [[html]]<b>x</b>[[/html]]";
        let ranges = collect_list_pages_html_escape_ranges(source);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&source[ranges[0].clone()], "<b>x</b>");

        let source = "[[html]]\n<b>x</b>[[/html]]";
        let ranges = collect_list_pages_html_escape_ranges(source);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&source[ranges[0].clone()], "\n<b>x</b>");
    }

    #[test]
    fn escape_ranges_ignore_closers_and_unrelated_heads() {
        assert!(
            collect_list_pages_html_escape_ranges("[[/html]] [[div]]x[[/div]]")
                .is_empty()
        );
        assert!(
            collect_list_pages_html_escape_ranges("[[htmlx]]<b>x</b>[[/html]]")
                .is_empty(),
        );
    }
}

#[cfg(test)]
mod form_wiki_value_tests {
    use super::{
        CompatHtmlFragments, WikidotCompatLinkTitleMap, render_list_pages_form_wiki_value,
    };

    #[test]
    fn renders_wiki_value_with_the_native_ftml_pipeline_and_resolved_page_titles() {
        let mut titles = WikidotCompatLinkTitleMap::new();
        titles.insert("target-page".to_owned(), "Target title".to_owned());
        let mut compat_html = CompatHtmlFragments::new("");
        let marker = render_list_pages_form_wiki_value(
            "**Bold text**\n[[[target-page]]]",
            &test_page(),
            "example",
            Some(&titles),
            &mut compat_html,
        );

        assert_eq!(
            compat_html.restore(&marker),
            "<strong>Bold text</strong><br />\n<a href=\"/target-page\">Target title</a>",
        );
    }

    #[test]
    fn renders_wikidot_inline_markup_and_sanitizes_inline_html() {
        let mut compat_html = CompatHtmlFragments::new("");
        let marker = render_list_pages_form_wiki_value(
            concat!(
                "##red|Alert## __required__ [[size 120%]]big[[/size]] ",
                "a -- b <span class=\"safe\">up</span> ",
                "<script>alert(1)</script> ",
                "<iframe src=\"https://evil.example\"></iframe> ",
                " unfinished <"
            ),
            &test_page(),
            "example",
            None,
            &mut compat_html,
        );

        let rendered = compat_html.restore(&marker);
        assert!(rendered.contains("<span style=\"color: red\">Alert</span>"));
        assert!(rendered.contains("text-decoration: underline"));
        assert!(rendered.contains("font-size:120%"));
        assert!(rendered.contains("a &#8212; b"));
        assert!(rendered.contains("<span class=\"safe\">up</span>"));
        assert!(rendered.contains("&lt;script&gt;"), "{rendered}");
        assert!(rendered.contains("&lt;iframe"), "{rendered}");
        assert!(rendered.contains("unfinished &lt;"), "{rendered}");
        assert!(!rendered.contains("<script>"));
        assert!(!rendered.contains("<iframe"));
    }

    #[test]
    fn renders_labeled_internal_links_through_ftml() {
        let mut compat_html = CompatHtmlFragments::new("");
        let marker = render_list_pages_form_wiki_value(
            "[[[target-page|Target title]]]",
            &test_page(),
            "example",
            None,
            &mut compat_html,
        );

        assert_eq!(
            compat_html.restore(&marker),
            "<a href=\"/target-page\">Target title</a>",
        );
    }

    #[test]
    fn keeps_html_blocks_in_wiki_values_literal_and_escaped() {
        let value = "[[html]]<script>alert(1)</script>[[/html]]";
        let mut compat_html = CompatHtmlFragments::new("");
        let marker = render_list_pages_form_wiki_value(
            value,
            &test_page(),
            "example",
            None,
            &mut compat_html,
        );

        let rendered = compat_html.restore(&marker);
        assert!(rendered.contains("[[html]]"), "{rendered}");
        assert!(rendered.contains("[[/html]]"), "{rendered}");
        assert!(
            rendered.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
            "{rendered}"
        );
        assert!(!rendered.contains("<script>"), "{rendered}");
        assert!(!rendered.contains("<iframe"), "{rendered}");
        assert!(!rendered.contains("html-block-iframe"), "{rendered}");
    }

    fn test_page() -> crate::services::page_query::FoundPageRow {
        crate::services::page_query::FoundPageRow {
            page_id: 1,
            site_id: 1,
            title: Some("Page".to_owned()),
            alt_title: Some("Alternate".to_owned()),
            slug: Some("page".to_owned()),
            page_category_id: None,
            page_revision_id: None,
            tags: Some(vec!["tag".to_owned()]),
            preview: None,
            override_title: None,
            override_description: None,
            created_at: None,
            created_by: None,
            updated_at: None,
            updated_by: None,
            score: None,
            revision_count: None,
        }
    }
}
