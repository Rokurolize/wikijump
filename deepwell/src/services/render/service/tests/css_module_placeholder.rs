use super::super::super::ftml_render::ParsedFtmlRender;
use super::*;
use crate::services::render::service::UserInfoSnapshot;

fn render_page(source: &str) -> (String, Vec<String>) {
    let page_info = fallback_test_page_info("css-module", "CSS Module");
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

#[test]
fn css_modules_leave_only_their_block_boundary_in_the_rendered_page() {
    let table = |cell: &str| {
        format!(r#"<table class="wiki-content-table"><tr><td>{cell}</td></tr></table>"#)
    };
    for (before, after, expected) in [
        ("A\n", "\nB", "<p>A</p><p>B</p>".to_owned()),
        ("A\n", "B", "<p>A</p><p>B</p>".to_owned()),
        ("[[div]]\n", "\n[[/div]]", "<div></div>".to_owned()),
        (
            "* a\n",
            "\n* b",
            "<ul><li>a</li></ul><ul><li>b</li></ul>".to_owned(),
        ),
        (
            "> a\n",
            "\n> b",
            "<blockquote><p>a</p></blockquote><blockquote><p>b</p></blockquote>"
                .to_owned(),
        ),
        ("||a||\n", "\n||b||", table("a") + &table("b")),
    ] {
        let source = format!("{before}[[module CSS]]\na{{}}\n[[/module]]{after}");
        assert_eq!(
            render_page(&source),
            (expected, vec!["a{}".to_owned()]),
            "{source:?}",
        );
    }
}

#[test]
fn trailing_css_module_after_an_explicit_list_suppresses_the_stray_break() {
    for source in [
        "[[ul]]\n[[li]]x[[/li]]\n[[/ul]]\n\n[[module CSS]]\na{}\n[[/module]]",
        "[[ul]]\n[[li]]x[[/li]]\n[[/ul]]\n\n[!-- CSS below. You have been warned. --]\n\n[[module CSS]]\na{}\n[[/module]]",
    ] {
        let (body, styles) = render_page(source);
        assert_eq!(body, "<ul><li>x</li></ul>", "{source:?}");
        assert_eq!(styles, vec!["a{}".to_owned()], "{source:?}");
    }
}

#[test]
fn trailing_css_module_placeholder_edge_cases() {
    // A stray comment close is not a comment: the placeholder stays dropped
    // and the stray text renders as ordinary text after the list.
    let (body, styles) = render_page(
        "[[ul]]\n[[li]]x[[/li]]\n[[/ul]]\nstray --]\n\n[[module CSS]]\na{}\n[[/module]]",
    );
    assert_eq!(body, "<ul><li>x</li></ul>stray &#8212;]");
    assert_eq!(styles, vec!["a{}".to_owned()]);
    // A page that is only a CSS module needs no placeholder either.
    let (body, styles) = render_page("[[module CSS]]\na{}\n[[/module]]");
    assert_eq!(body, "");
    assert_eq!(styles, vec!["a{}".to_owned()]);
}

#[test]
fn bodyless_css_modules_follow_the_php_reference() {
    assert_eq!(
        render_page("A\n[[module CSS]]\nB"),
        ("<p>A</p><p>B</p>".to_owned(), Vec::new()),
    );
    assert_eq!(
        render_page("A\n[[module CSS]]\n\n[[/module]]\nB").0,
        "<p>A</p><p>[[/module]]<br />B</p>",
    );
}
