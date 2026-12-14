/*
 * services/render/service/tests/postprocess.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::*;

#[test]
fn restores_typed_wikidot_tabview_resource_requirements() {
    let id = "wiki-tabview-0123456789abcdef0123456789abcdef".to_owned();
    let html = format!(
        r#"<p>Before</p><div id="{id}" class="yui-navset"><ul class="yui-nav"><li class="selected"><a href="javascript:;"><em>One</em></a></li><li><a href="javascript:;"><em>Two</em></a></li></ul><div class="yui-content"><div id="wiki-tab-0-0"><p>First</p></div><div id="wiki-tab-0-1" style="display:none"><p>Second</p></div></div></div><p>After</p>"#
    );

    let restored =
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            &html,
            None,
            &Config::integration_testing(),
            true,
            std::slice::from_ref(&id),
        );

    assert!(restored.starts_with(
        r#"<p>Before</p><div id="wiki-tabview-0123456789abcdef0123456789abcdef" class="yui-navset">"#
    ));
    assert!(restored.contains(r#"<li class="selected">"#));
    assert!(restored.contains(r#"<div id="wiki-tab-0-0"><p>First</p></div>"#));
    assert!(
        restored.contains(
            r#"<div id="wiki-tab-0-1" style="display:none"><p>Second</p></div>"#
        )
    );
    assert!(restored.contains(
        r#"<script type="text/javascript" src="/wikidot/scripts/tabview-compat.js"></script>"#
    ));
    assert!(restored.ends_with(
        r#"<script type="text/javascript" src="/wikidot/scripts/tabview-compat.js"></script><p>After</p>"#
    ));
    assert_eq!(restored.matches("tabview-min.js").count(), 0, "{restored}");
}

#[test]
fn preserves_document_global_panel_ids_in_typed_tabview_resources() {
    let first = "wiki-tabview-0123456789abcdef0123456789abcdef".to_owned();
    let second = "wiki-tabview-fedcba9876543210fedcba9876543210".to_owned();
    let html = format!(
        r#"<div id="{first}" class="yui-navset"><ul class="yui-nav"><li class="selected"><a href="javascript:;"><em>One</em></a></li><li><a href="javascript:;"><em>Two</em></a></li></ul><div class="yui-content"><div id="wiki-tab-0-0"><p>First</p></div><div id="wiki-tab-0-1" style="display:none"><p>Second</p></div></div></div><div id="{second}" class="yui-navset"><ul class="yui-nav"><li class="selected"><a href="javascript:;"><em>Three</em></a></li></ul><div class="yui-content"><div id="wiki-tab-1-0"><p>Third</p></div></div></div>"#
    );

    let restored =
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            &html,
            None,
            &Config::integration_testing(),
            true,
            &[first.clone(), second.clone()],
        );

    assert!(restored.contains(r#"<div id="wiki-tab-0-0"><p>First</p></div>"#));
    assert!(
        restored.contains(
            r#"<div id="wiki-tab-0-1" style="display:none"><p>Second</p></div>"#
        )
    );
    assert!(restored.contains(r#"<div id="wiki-tab-1-0"><p>Third</p></div>"#));
    assert_eq!(
        restored.matches("tabview-compat.js").count(),
        2,
        "{restored}"
    );
}

#[test]
fn ignores_untrusted_or_unmatched_wikidot_tabview_resource_requirements() {
    let html = r#"<div id="wiki-tabview-0123456789abcdef0123456789abcdef" class="yui-navset"></div>"#;
    assert_eq!(
        RenderService::restore_wikidot_tabview_resource_compatibility(
            html,
            &[
                "wiki-tabview-x');alert(1)//".to_owned(),
                "wiki-tabview-fedcba9876543210fedcba9876543210".to_owned(),
            ],
        ),
        html,
    );
}

#[test]
fn restores_standalone_residual_wikidot_alignment_lines() {
    let html = concat!(
        "<div>\n",
        "[[=]]\n",
        "**Centered**\n",
        "[[/=]]\n",
        "[[&lt;]]\n",
        "Left\n",
        "[[/&lt;]]\n",
        "[[&gt;]]\n",
        "Right\n",
        "[[/&gt;]]\n",
        "</div>\n",
    );

    let restored = RenderService::restore_residual_wikidot_alignment_markers(html);

    assert!(restored.contains(r#"<div style="text-align: center;">"#,));
    assert!(restored.contains(r#"<div style="text-align: left;">"#));
    assert!(restored.contains(r#"<div style="text-align: right;">"#));
    assert!(!restored.contains("[[=]]"));
    assert!(!restored.contains("[[/=]]"));
    assert!(!restored.contains("[[&lt;]]"));
    assert!(!restored.contains("[[/&lt;]]"));
    assert!(!restored.contains("[[&gt;]]"));
    assert!(!restored.contains("[[/&gt;]]"));
}

#[test]
fn compatibility_pipeline_restores_escaped_right_alignment_around_rate_output() {
    let html = concat!(
        "<p>[[&gt;]]</p>",
        r#"<div class="page-rate-widget-box">rating</div>"#,
        "<p>[[/&gt;]]</p>",
    );

    let restored =
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            html,
            None,
            &Config::integration_testing(),
            true,
            &[],
        );

    assert_eq!(
        restored,
        concat!(
            r#"<div style="text-align: right;">"#,
            r#"<div class="page-rate-widget-box">rating</div>"#,
            "</div>",
        ),
    );
}

#[test]
fn restores_residual_wikidot_alignment_html_markers_around_collapsible() {
    let html = concat!(
        "<hr><p>[[=]]</p>",
        r#"<span style="font-size: 150%;">"#,
        r#"<details class="collapsible-block">"#,
        r#"<summary class="collapsible-block-link">"#,
        r#"<span class="collapsible-block-link">Show</span>"#,
        "</summary></details></span>",
        "<br>[[/=]]<br>",
        "<span>after</span>",
    );

    let restored = RenderService::restore_residual_wikidot_alignment_markers(html);

    assert!(restored.contains(
        r#"<hr><div style="text-align: center;"><span style="font-size: 150%;">"#
    ));
    assert!(restored.contains(r#"</details></span></div><br><span>after</span>"#));
    assert!(!restored.contains("[[=]]"));
    assert!(!restored.contains("[[/=]]"));
}

#[test]
fn restores_repeated_residual_wikidot_alignment_html_markers() {
    let html = "<p>[[=]]</p>".repeat(1024);

    let restored = RenderService::restore_residual_wikidot_alignment_markers(&html);

    assert_eq!(
        restored,
        r#"<div style="text-align: center;">"#.repeat(1024)
    );
}

#[test]
fn restores_every_residual_wikidot_alignment_html_marker() {
    let open_cases = [
        ("<p>[[=]]</p>", r#"<div style="text-align: center;">"#),
        ("<p>[[<]]</p>", r#"<div style="text-align: left;">"#),
        ("<p>[[&lt;]]</p>", r#"<div style="text-align: left;">"#),
        ("<p>[[>]]</p>", r#"<div style="text-align: right;">"#),
        ("<p>[[&gt;]]</p>", r#"<div style="text-align: right;">"#),
    ];
    for (marker, replacement) in open_cases {
        assert_eq!(
            RenderService::restore_residual_wikidot_alignment_html_markers(marker),
            replacement,
            "open marker {marker}",
        );
    }

    let close_cases = [
        ("<p>[[=]]</p>", "<p>[[/=]]</p>", "</div>"),
        ("<p>[[=]]</p>", "<br>[[/=]]<br>", "</div><br>"),
        ("<p>[[=]]</p>", "<br/>[[/=]]<br/>", "</div><br/>"),
        ("<p>[[=]]</p>", "<br />[[/=]]<br />", "</div><br />"),
        ("<p>[[<]]</p>", "<p>[[/<]]</p>", "</div>"),
        ("<p>[[<]]</p>", "<p>[[/&lt;]]</p>", "</div>"),
        ("<p>[[<]]</p>", "<br>[[/<]]<br>", "</div><br>"),
        ("<p>[[<]]</p>", "<br>[[/&lt;]]<br>", "</div><br>"),
        ("<p>[[>]]</p>", "<p>[[/>]]</p>", "</div>"),
        ("<p>[[>]]</p>", "<p>[[/&gt;]]</p>", "</div>"),
        ("<p>[[>]]</p>", "<br>[[/>]]<br>", "</div><br>"),
        ("<p>[[>]]</p>", "<br>[[/&gt;]]<br>", "</div><br>"),
    ];
    for (open, close, close_replacement) in close_cases {
        let input = format!("{open}body{close}");
        let output =
            RenderService::restore_residual_wikidot_alignment_html_markers(&input);
        assert!(output.ends_with(close_replacement), "close marker {close}");
        assert!(!output.contains(close), "close marker leaked: {close}");
    }
}

#[test]
fn alignment_html_marker_scan_preserves_mismatches_and_partial_prefixes() {
    let html = concat!(
        "prefix<<<<<<",
        "<p>[[=]]</p>",
        "<p>[[/<]]</p>",
        "<p>[[/=]]</p>",
        "<p>[[=]</p>",
        "<p>[[=]]</p",
        "suffix",
    );

    let restored = RenderService::restore_residual_wikidot_alignment_html_markers(html);

    assert!(restored.starts_with("prefix<<<<<<"));
    assert!(restored.contains("<p>[[/<]]</p>"));
    assert!(restored.contains("<p>[[=]</p>"));
    assert!(restored.contains("<p>[[=]]</p"));
    assert!(restored.ends_with("suffix"));
}

#[test]
fn alignment_html_marker_scan_handles_dense_adversarial_input() {
    const COUNT: usize = 4_096;
    let mut html = String::new();
    for index in 0..COUNT {
        html.push_str("<not-a-marker data-index=\"");
        html.push_str(&index.to_string());
        html.push_str("\"><p>[[=]</p>");
    }
    html.push_str("<p>[[=]]</p>body<p>[[/=]]</p>");

    let restored = RenderService::restore_residual_wikidot_alignment_html_markers(&html);

    assert_eq!(restored.matches("<not-a-marker").count(), COUNT);
    assert_eq!(restored.matches("<p>[[=]</p>").count(), COUNT);
    assert!(restored.ends_with(r#"<div style="text-align: center;">body</div>"#));
}

#[test]
fn leaves_standalone_residual_wikidot_alignment_lines_inside_pre() {
    let html = concat!("<pre>\n", "[[=]]\n", "literal\n", "[[/=]]\n", "</pre>\n");

    let restored = RenderService::restore_residual_wikidot_alignment_markers(html);

    assert_eq!(restored, html);
}

#[test]
fn leaves_standalone_residual_wikidot_alignment_closer_without_opener() {
    let html = "Before\n[[/=]]\nAfter\n";

    let restored = RenderService::restore_residual_wikidot_alignment_markers(html);

    assert_eq!(restored, html);
}

#[test]
fn preserves_paired_alignment_markers_for_native_alignment_blocks() {
    let mut source = concat!(
        "[[=]]\n",
        "[[<]]\n",
        "body\n",
        "[[/<]]\n",
        "[[/=]]\n",
        "[[code]]\n",
        "[[=]]\n",
        "[[/code]]\n",
    )
    .to_owned();
    let mut preserved = CompatTextFragments::new(&source);

    RenderService::normalize_wikidot_alignment_markers(&mut source, &mut preserved);

    assert!(source.contains("[[=]]\n"));
    assert!(source.contains("[[<]]\n"));
    assert!(source.contains("[[/<]]\n[[/=]]\n"));
    assert!(source.contains("[[code]]\n[[=]]\n[[/code]]"));
}

fn render_wikidot_alignment_body(wikitext: &str) -> String {
    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = wikitext.to_owned();
    let mut preserved = CompatTextFragments::new(&wikitext);

    RenderService::normalize_wikidot_alignment_markers(&mut wikitext, &mut preserved);
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{wikitext:?}: {errors:#?}");
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;

    let site = wikidot_site("scp-wiki", None);
    let config = Config::integration_testing();
    let restored =
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            &rendered,
            Some(&site),
            &config,
            true,
            &[],
        );

    preserved.restore(&restored)
}

#[test]
fn keeps_alignment_markers_with_trailing_whitespace_literal() {
    for source in [
        "[[=]] \nA\n[[/=]]\n\nz",
        "[[=]]\t\nA\n[[/=]]\n\nz",
        "[[=]]  \nA\n[[/=]]\n\nz",
        "[[=]]\nA\n[[/=]] \n\nz",
        "[[=]]\nA\n[[/=]]\t\n\nz",
    ] {
        let body = render_wikidot_alignment_body(source);

        assert_eq!(
            body, "<p>[[=]]<br />\nA<br />\n[[/=]]</p><p>z</p>",
            "poisoned markers print as one literal paragraph: {source:?}",
        );
        assert!(
            !body.contains("text-align"),
            "no alignment block may be rendered: {body}",
        );
    }
}

#[test]
fn keeps_blank_line_separated_poisoned_markers_literal() {
    let body = render_wikidot_alignment_body("[[=]] \n\nA\n\n[[/=]]");

    assert_eq!(
        body, "<p>[[=]]</p><p>A</p><p>[[/=]]</p>",
        "blank-line separated markers print as three paragraphs: {body}",
    );
    assert!(
        !body.contains("text-align"),
        "no alignment block may be rendered: {body}",
    );
}

#[test]
fn keeps_left_and_right_alignment_markers_with_trailing_whitespace_literal() {
    for (source, expected) in [
        (
            "[[<]] \nA\n[[/<]]\n\nz",
            "<p>[[&lt;]]<br />\nA<br />\n[[/&lt;]]</p><p>z</p>",
        ),
        (
            "[[>]] \nA\n[[/>]]\n\nz",
            "<p>[[&gt;]]<br />\nA<br />\n[[/&gt;]]</p><p>z</p>",
        ),
    ] {
        let body = render_wikidot_alignment_body(source);

        assert_eq!(
            body, expected,
            "the markers must print as one literal paragraph: {source:?}",
        );
        assert!(
            !body.contains("text-align"),
            "no alignment block may be rendered: {body}",
        );
    }
}

#[test]
fn keeps_unpaired_alignment_markers_literal() {
    let body = render_wikidot_alignment_body("[[=]]\nA\n");

    assert!(
        body.contains("[[=]]"),
        "the opener must print as text: {body}"
    );
    assert!(
        !body.contains("text-align"),
        "no alignment block may be rendered: {body}",
    );

    let body = render_wikidot_alignment_body("[[/=]]\n\nz");

    assert!(
        body.contains("[[/=]]"),
        "the closer must print as text: {body}",
    );
    assert!(
        !body.contains("text-align"),
        "no alignment block may be rendered: {body}",
    );
}

#[test]
fn renders_paired_alignment_markers_as_a_block() {
    let body = render_wikidot_alignment_body("[[=]]\nA\n[[/=]]\n\nz");

    assert!(
        body.contains("<div style=\"text-align: center;\">"),
        "the alignment block must be rendered: {body}",
    );
    assert!(
        !body.contains("[[=]]") && !body.contains("[[/=]]"),
        "the markers must not print as text: {body}",
    );
}

#[test]
fn prints_indented_paired_alignment_markers_as_text() {
    let body = render_wikidot_alignment_body(" [[=]]\nA\n[[/=]]\n\nz");

    assert!(
        body.contains("[[=]]"),
        "the indented opener must print as text: {body}",
    );
    assert!(
        !body.contains("text-align"),
        "no alignment block may be rendered: {body}",
    );
}

fn render_wikidot_expanded_alignment_body(top: &str, fragment: &str) -> String {
    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

    let preserved = CompatTextFragments::new(top);
    let (expanded, _) = ftml::include(
        top,
        &settings,
        PreparedIncluder {
            pages: vec![Some(fragment.to_owned())],
            missing_replacements: Default::default(),
            language: "en".to_owned(),
        },
        include_error,
    )
    .expect("prepared include should expand");

    let outer = RenderService::prepare_outer_render_wikitext(
        super::super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(&expanded),
            wikidot_compat_text: preserved,
            wikitext: expanded,
            included_pages: Vec::new(),
            expanded_include_count: 1,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        &page_info,
        &settings,
    );

    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let tokens = ftml::tokenize(&inner.wikitext);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{top:?} / {fragment:?}: {errors:#?}");
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;

    let site = wikidot_site("scp-wiki", None);
    let config = Config::integration_testing();
    let restored =
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            &rendered,
            Some(&site),
            &config,
            true,
            &[],
        );

    inner
        .protection
        .restore(|protection| protection.compat_text().restore(&restored))
}

#[test]
fn pairs_alignment_markers_split_across_include_boundaries() {
    let body = render_wikidot_expanded_alignment_body(
        "[[=]]\nA\n[[include fragment:pair-close]]\n",
        "[[/=]]\n",
    );

    assert!(
        body.contains("<div style=\"text-align: center;\">"),
        "the split pair must own an alignment block: {body}",
    );
    assert!(
        !body.contains("[[=]]") && !body.contains("[[/=]]"),
        "split markers must not print as text: {body}",
    );
}

#[test]
fn leaves_unpaired_opener_in_unexpanded_source_unclaimed() {
    let mut source = "[[=]]\nA\n[[include fragment:pair-close]]\n".to_owned();
    let mut preserved = CompatTextFragments::new(&source);

    RenderService::normalize_wikidot_alignment_markers(&mut source, &mut preserved);

    assert!(
        !source.contains("[[div style="),
        "the lone opener must not be rewritten: {source}",
    );
    assert!(
        preserved.restore(&source).contains("[[=]]"),
        "the lone opener must survive as authored text",
    );
}

#[test]
fn keeps_comment_split_alignment_pair_raw_for_ftml() {
    let body = render_wikidot_alignment_body(concat!(
        "[[>]]\n",
        "Rate module here\n",
        "@@[!--@@\n",
        "[[/>]]\n",
        "--]\n",
        "\n",
        "article content here\n",
    ));

    assert!(
        !body.contains("[[>]]")
            && !body.contains("[[/>]]")
            && !body.contains("[[&gt;]]")
            && !body.contains("[[/&gt;]]"),
        "no alignment marker may print as text: {body}",
    );
    assert!(
        body.contains("text-align: right"),
        "the comment-split pair must still own an alignment block: {body}",
    );
    for witness in ["Rate module here", "article content here"] {
        assert!(
            body.contains(witness),
            "shaped content must survive: {body}",
        );
    }
}

#[test]
fn keeps_trailing_whitespace_poisoned_split_pair_literal() {
    let body = render_wikidot_expanded_alignment_body(
        "[[=]]\nA\n[[include fragment:pair-close]]\n",
        "[[/=]] \n",
    );

    assert!(
        body.contains("[[=]]") && body.contains("[[/=]]"),
        "the poisoned split markers must print as text: {body}",
    );
    assert!(
        !body.contains("text-align"),
        "no alignment block may be rendered: {body}",
    );
}
