/*
 * services/render/list_pages/substitution/runtime/tests.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::services::page_query::FoundPageRow;
use crate::services::render::compat::CompatHtmlFragments;
use crate::services::render::compat::text_fragments::CompatTextFragments;

use super::{
    BTreeMap, ListPagesContentGeometry, ListPagesDataFormDefinition,
    ListPagesSubstitutionArgs, ListPagesSubstitutionContext,
    list_pages_rendered_fragment_has_html_block, list_pages_rendered_inline_fragment,
    push_list_pages_rendered_fragment, push_list_pages_rendered_fragment_with_mode,
    substitute_list_pages_variables_inner,
};
use crate::services::render::ftml_render::WikidotCompatLinkTitleMap;

#[test]
fn rendered_inline_fragment_keeps_empty_paragraph_boundaries() {
    let source = "<p>before</p>\n<p>\n\n</p>\n<p>after</p>";

    assert_eq!(
        list_pages_rendered_inline_fragment(source),
        "before</p>\n\n\n\n<p>after",
    );
}

#[test]
fn rendered_inline_fragment_still_flattens_ordinary_paragraphs() {
    let source = "<p>before</p>\n<p>after</p>";

    assert_eq!(list_pages_rendered_inline_fragment(source), "before\nafter");
}

#[test]
fn rendered_block_fragment_drops_one_redundant_outer_paragraph() {
    let mut compat_html = CompatHtmlFragments::new("");
    let marker = push_list_pages_rendered_fragment(
        r#"<p><p><iframe src="/page/html/hash-1" class="html-block-iframe"></iframe></p></p>"#,
        &mut compat_html,
    );

    let restored = compat_html.restore(&format!("<div><p>{marker}</p></div>"));

    assert_eq!(
        restored,
        r#"<div><p><iframe src="/page/html/hash-1" class="html-block-iframe"></iframe></p></div>"#,
    );
}

#[test]
fn rendered_style_frame_fragment_escapes_the_outer_row_paragraph() {
    let mut compat_html = CompatHtmlFragments::new("");
    let marker = push_list_pages_rendered_fragment(
        r#"<p><p><iframe src="/-/wikidot-interwiki/styleFrame.html?priority=1"></iframe></p><p>body</p></p>"#,
        &mut compat_html,
    );

    let restored = compat_html.restore(&format!("<div><p>{marker}</p></div>"));

    assert_eq!(
        restored,
        r#"<div><p><iframe src="/-/wikidot-interwiki/styleFrame.html?priority=1"></iframe></p><p>body</p></div>"#,
    );
}

#[test]
fn empty_paragraph_restoration_does_not_rescan_the_output_per_marker() {
    let mut source = String::from("<p>before</p>\n");
    for _ in 0..1_024 {
        source.push_str("<p>\n</p>\n");
    }
    source.push_str("<p>after</p>");

    let rendered = list_pages_rendered_inline_fragment(&source);
    let scanned_bytes = super::take_empty_paragraph_restore_scanned_bytes();

    assert!(rendered.contains("before"), "{rendered:?}");
    assert!(rendered.contains("after"), "{rendered:?}");
    assert!(
        scanned_bytes <= source.len() * 4,
        "empty paragraph restoration rescanned {scanned_bytes} bytes for {} source bytes",
        source.len(),
    );
}

#[test]
fn rendered_fragment_recognizes_only_the_trusted_html_block_iframe() {
    assert!(list_pages_rendered_fragment_has_html_block(
        r#"<p>HTML_START</p><p><iframe src="/page/html/hash-1" class="html-block-iframe"></iframe></p>"#,
    ));
    assert!(!list_pages_rendered_fragment_has_html_block(
        r#"<p><iframe src="/user-content/frame"></iframe></p>"#,
    ));
    assert!(!list_pages_rendered_fragment_has_html_block(
        r#"<p><iframe src="/page/html/hash-1" class="other-iframe"></iframe></p>"#,
    ));
    assert!(list_pages_rendered_fragment_has_html_block(
        r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?priority=1"></iframe></p>"#,
    ));
}

#[test]
fn forced_block_rendered_fragment_escapes_the_outer_row_paragraph() {
    let mut compat_html = CompatHtmlFragments::new("");
    let marker = push_list_pages_rendered_fragment_with_mode(
        r#"<div style="text-align: right;"><div class="page-rate-widget-box"></div></div><p>body</p>"#,
        &mut compat_html,
        true,
    );

    let restored = compat_html.restore(&format!("<p>{marker}</p>"));
    assert_eq!(
        restored,
        r#"<div style="text-align: right;"><div class="page-rate-widget-box"></div></div><p>body</p>"#,
    );
}

#[test]
fn form_data_and_raw_wiki_fields_use_resolved_link_titles() {
    let definition: ListPagesDataFormDefinition =
        serde_json::from_value(serde_json::json!({
            "fields": [{
                "name": "body",
                "label": "Body",
                "hint": "",
                "field_type": "wiki",
                "values": [],
                "default_value": null,
                "width": 40,
                "height": 1,
                "match_pattern": null,
                "match_error": null,
            }],
        }))
        .expect("wiki data form definition");
    let form_values = BTreeMap::from([(
        "body".to_owned(),
        concat!(
            "##red|Alert## __required__ [[size 120%]]big[[/size]] a -- b ",
            "<span class=\"safe\">up</span> <script>alert(1)</script> ",
            "[[[target-page]]]",
        )
        .to_owned(),
    )]);
    let titles = {
        let mut titles = WikidotCompatLinkTitleMap::new();
        titles.insert("target-page".to_owned(), "Target title".to_owned());
        titles
    };
    let user_displays = BTreeMap::new();
    let snapshot_displays = BTreeMap::new();
    let runtime_displays = BTreeMap::new();
    let context = ListPagesSubstitutionContext {
        authored_limit: None,
        page_preview: false,
        site: "example",
        site_title: "Example",
        category: "",
        tag_target: None,
        user_displays: &user_displays,
        snapshot_displays: &snapshot_displays,
        runtime_displays: &runtime_displays,
        page_wikitext: None,
        content_geometry: ListPagesContentGeometry::default(),
        page_block_content: None,
        page_rendered_content: None,
        page_rendered_summary: None,
        page_rendered_summary_is_block: false,
        default_summary_first_paragraph: false,
        fallback_link_titles: Some(&titles),
        page_rendered_first_paragraph: None,
        page_compiled_body_html: None,
        page_stored_preview: None,
        page_wikitext_scalar_count: None,
        page_parent_fullname: None,
        page_parent_display: None,
        page_child_count: None,
        page_revision_count: None,
        data_form_values: &form_values,
        data_form_definition: Some(&definition),
        render_generated_html: false,
    };
    let page = FoundPageRow {
        page_id: 1,
        site_id: 1,
        title: Some("Page".to_owned()),
        alt_title: None,
        slug: Some("page".to_owned()),
        page_category_id: None,
        page_revision_id: None,
        tags: None,
        preview: None,
        override_title: None,
        override_description: None,
        created_at: None,
        created_by: None,
        updated_at: None,
        updated_by: None,
        score: None,
        revision_count: None,
    };
    let mut compat_html = CompatHtmlFragments::new("");
    let mut compat_text = CompatTextFragments::new("");
    let rendered = substitute_list_pages_variables_inner(ListPagesSubstitutionArgs {
        template: "%%form_data{body}%%\n%%form_raw{body}%%",
        page: &page,
        index: 0,
        total: 1,
        context: &context,
        compat_html: &mut compat_html,
        compat_text: &mut compat_text,
        tracked_content_fragments: None,
        generated_slots: None,
        runtime_text_ranges: None,
        runtime_title_is_delayed: false,
        raw_content_bytes: None,
    });

    assert_eq!(
        compat_html.restore(&rendered),
        concat!(
            "<span style=\"color: red\">Alert</span> ",
            "<span style=\"text-decoration: underline;\">required</span> ",
            "<span style=\"font-size:120%;\">big</span> a &#8212; b ",
            "<span class=\"safe\">up</span> &lt;script&gt;alert(1)&lt;/script&gt; ",
            "<a href=\"/target-page\">Target title</a>\n",
            "<span style=\"color: red\">Alert</span> ",
            "<span style=\"text-decoration: underline;\">required</span> ",
            "<span style=\"font-size:120%;\">big</span> a &#8212; b ",
            "<span class=\"safe\">up</span> &lt;script&gt;alert(1)&lt;/script&gt; ",
            "<a href=\"/target-page\">Target title</a>",
        ),
    );
}

#[test]
fn rendered_html_block_fragment_preserves_wikidot_paragraph_boundaries() {
    let mut compat_html = CompatHtmlFragments::new("");
    let marker = push_list_pages_rendered_fragment(
        concat!(
            "<p>DOC_HTML_BEGIN</p>\n",
            "<p><iframe src=\"/page/html/hash-1\" ",
            "class=\"html-block-iframe\"></iframe></p>",
        ),
        &mut compat_html,
    );

    let restored = compat_html.restore(&format!("<div><p>{marker}</p></div>"));

    assert_eq!(
        restored,
        concat!(
            "<div><p>DOC_HTML_BEGIN</p>\n",
            "<p><iframe src=\"/page/html/hash-1\" ",
            "class=\"html-block-iframe\"></iframe></p></div>",
        ),
    );
}
