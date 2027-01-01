use super::super::super::ftml_render::ParsedFtmlRender;
use super::*;
use crate::services::render::service::UserInfoSnapshot;
use std::borrow::Cow;

fn render_page(source: &str, tags: &[&'static str]) -> (String, Vec<String>) {
    let page_info = ftml::data::PageInfo {
        page: Cow::Borrowed("iftags-gate-boundary"),
        category: None,
        site: Cow::Borrowed("scp-wiki"),
        title: Cow::Borrowed("Iftags Gate Boundary"),
        alt_title: None,
        score: ftml::data::ScoreValue::Integer(0),
        tags: tags.iter().map(|tag| Cow::Borrowed(*tag)).collect(),
        language: Cow::Borrowed("en"),
    };
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let outer = RenderService::prepare_outer_render_wikitext(
        super::super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(source),
            wikidot_compat_text: CompatTextFragments::new(source),
            wikitext: source.to_owned(),
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        &page_info,
        &settings,
    );
    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let parsed = ParsedFtmlRender::parse(inner, &page_info, &settings, None);
    let users = UserInfoSnapshot::from_observed(Vec::new());
    let handle = crate::services::render::resource_handle::DeepwellRenderHandle::new(
        None,
        Some(&users),
        None,
        None,
        true,
        false,
        None,
        &[],
    );
    let output = parsed.render(&page_info, &settings, &handle, None, None);
    let mut styles = parsed
        .prepared
        .protection
        .restore(|protection| protection.take_css_modules(str::to_owned));
    styles.extend(output.styles);
    (output.body.replace('\n', ""), styles)
}

// Live blanks whitespace-only lines before it resolves iftags, so the
// space after a removed [[/iftags]] still forms a content line and the
// break it carries survives. Expectations are the PHP reference's
// renders of these shapes (reference harness, 2026-12-29).
#[test]
fn iftags_closer_trailing_space_keeps_its_line_break() {
    let module_source = concat!(
        "[[iftags +scp]]\n[[div]]\na\n[[/div]]\n[[/iftags]] \n",
        "[[module css]]\na{}\n[[/module]]\n",
    );
    let (body, styles) = render_page(module_source, &["scp"]);
    assert_eq!(body, "<div><p>a</p></div><br />");
    assert_eq!(styles, ["a{}"]);

    let (body, _) = render_page("[[iftags +scp]]\nx\n[[/iftags]] \ny\n", &["scp"]);
    assert_eq!(body, "<p>x<br /><br />y</p>");

    // The gate drops for an untagged page; the closer's line still
    // counts, so the break leads the following paragraph.
    let (body, _) = render_page("[[iftags +scp]]\nx\n[[/iftags]] \ny\n", &["other"]);
    assert_eq!(body, "<p><br />y</p>");

    // Without the trailing space there is no extra break.
    let (body, styles) = render_page(
        &module_source.replace("[[/iftags]] \n", "[[/iftags]]\n"),
        &["scp"],
    );
    assert_eq!(body, "<div><p>a</p></div>");
    assert_eq!(styles, ["a{}"]);
}

// The boundary hold must not cost an enclosing span its styling: an
// explicit span pair on the held line resets FTML span continuation, so
// the holder is an empty bold pair instead. Expectations are the PHP
// reference renders of this shape (reference harness, 2026-12-30),
// which is the minimized form of the span loss the closing E2E recheck
// found on the pages including component:image-features-source.
#[test]
fn iftags_boundary_hold_keeps_enclosing_span_styling() {
    let source = concat!(
        "[[span class=\"q\"]]aa\n\n",
        "[[iftags +zz]]\nx\n[[/iftags]] \n",
        "[[div]]\nd\n[[/div]]\n",
        "bb[[/span]]\n\ncc\n",
    );
    // The gate drops: the span still reopens inside the div and around
    // the break before bb.
    let (body, _) = render_page(source, &["scp"]);
    assert_eq!(
        body,
        "<p><span class=\"q\">aa</span></p>\
         <div><p><span class=\"q\">d</span></p></div>\
         <span class=\"q\"><br />bb</span><p>cc</p>",
    );
    // The gate is kept: its body renders inside the span, with the
    // break from the closer's trailing space.
    let (body, _) = render_page(source, &["zz"]);
    assert_eq!(
        body,
        "<p><span class=\"q\">aa</span></p>\
         <p><span class=\"q\">x<br /></span></p>\
         <div><p><span class=\"q\">d</span></p></div>\
         <span class=\"q\"><br />bb</span><p>cc</p>",
    );
}
