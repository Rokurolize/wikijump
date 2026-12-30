use super::super::super::cross_site_files::{CrossSiteFileGate, CrossSiteImportedFiles};
use super::*;

#[test]
fn defaults_empty_scp_style_page_link_labels_to_canonical_slug_text() {
    assert_eq!(native_list_page_link_default_label("scp-8066"), "SCP-8066");
    assert_eq!(native_list_page_link_default_label("SCP-8091"), "SCP-8091");
    assert_eq!(
        native_list_page_link_default_label("scp-2408-jp"),
        "SCP-2408-JP"
    );
    assert_eq!(
        native_list_page_link_default_label("ordinary-page-name"),
        "Ordinary Page Name"
    );
    assert_eq!(
        native_list_page_link_default_label("scp-foundation"),
        "Scp Foundation"
    );

    assert_eq!(
        render_native_list_page_link("scp-8066", None, None),
        r#"<a href="/scp-8066">SCP-8066</a>"#
    );
    assert_eq!(
        render_native_list_page_link(
            "*http://sandbox-for-codex.wikidot.com/example",
            None,
            None,
        ),
        concat!(
            r#"<a target="_blank" href="http://sandbox-for-codex.wikidot.com/example">"#,
            "http://sandbox-for-codex.wikidot.com/example</a>",
        ),
        "Wikidot removes only the leading new-window marker from an unlabeled \
         absolute link; the displayed default label retains the scheme",
    );
    assert_eq!(
        render_native_list_page_link("scp-8066", Some("the article"), None),
        r#"<a href="/scp-8066">the article</a>"#
    );
    assert_eq!(
        render_native_list_page_link("scp-8596", Some(""), None),
        r#"<a href="/scp-8596">SCP-8596</a>"#
    );
}

#[test]
fn defaults_empty_page_link_labels_to_known_target_titles() {
    let mut titles = WikidotCompatLinkTitleMap::new();
    titles.insert(
        "dr-frueh-s-proposal".to_owned(),
        "DarkStuff's Proposal".to_owned(),
    );

    assert_eq!(
        render_native_list_page_link("dr-frueh-s-proposal", None, Some(&titles)),
        r#"<a href="/dr-frueh-s-proposal">DarkStuff's Proposal</a>"#
    );
    assert_eq!(
        render_native_list_page_link(
            "dr-frueh-s-proposal",
            Some("Family Life"),
            Some(&titles),
        ),
        r#"<a href="/dr-frueh-s-proposal">Family Life</a>"#
    );
    assert_eq!(
        render_native_list_page_link("missing-target", None, Some(&titles)),
        r#"<a href="/missing-target">Missing Target</a>"#
    );
    assert_eq!(
        render_native_list_page_link("scp-8066", None, Some(&titles)),
        r#"<a href="/scp-8066">SCP-8066</a>"#
    );
}

#[test]
fn fallback_page_links_mark_only_resolved_missing_targets_as_newpage() {
    let mut titles = WikidotCompatLinkTitleMap::new();
    titles.set_page_existence(
        "scp-wiki".to_owned(),
        PageExistenceSnapshot::from_pages([
            (("scp-wiki".to_owned(), "present".to_owned()), true),
            (("scp-wiki".to_owned(), "missing".to_owned()), false),
            (
                ("scp-wiki".to_owned(), "missing-empty-label".to_owned()),
                false,
            ),
            (("remote".to_owned(), "missing".to_owned()), false),
        ]),
    );

    assert_eq!(
        render_native_list_page_link("present", None, Some(&titles)),
        r#"<a href="/present">Present</a>"#
    );
    assert_eq!(
        render_native_list_page_link("missing", None, Some(&titles)),
        r#"<a class="newpage" href="/missing">Missing</a>"#
    );
    assert_eq!(
        render_native_list_page_link("missing-empty-label", Some(""), Some(&titles)),
        r#"<a class="newpage" href="/missing-empty-label">missing-empty-label</a>"#
    );
    assert_eq!(
        render_native_list_page_link("unresolved", None, Some(&titles)),
        r#"<a href="/unresolved">Unresolved</a>"#
    );
    assert_eq!(
        render_native_list_page_link(":remote:missing", None, Some(&titles)),
        r#"<a class="newpage" href="/:remote:missing">:remote:missing</a>"#
    );
}

#[test]
fn escapes_known_target_titles_used_for_empty_page_link_labels() {
    let mut titles = WikidotCompatLinkTitleMap::new();
    titles.insert(
        "target-page".to_owned(),
        r#"<img src=x onerror=alert(1)>"#.to_owned(),
    );

    assert_eq!(
        render_native_list_page_link("target-page", None, Some(&titles)),
        r#"<a href="/target-page">&lt;img src=x onerror=alert(1)&gt;</a>"#
    );
}

#[test]
fn wikidot_compatibility_fallback_uses_known_target_titles_for_empty_links() {
    let mut titles = WikidotCompatLinkTitleMap::new();
    titles.insert(
        "dr-frueh-s-proposal".to_owned(),
        "DarkStuff's Proposal".to_owned(),
    );

    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        "[[[dr-frueh-s-proposal|]]]\n[[[scp-8066|]]]\n[[[missing-target|]]]",
        Some("scp-anthology-2024"),
        Some("scp-wiki"),
        Some(&titles),
    );

    assert!(
        output
            .body
            .contains(r#"<a href="/dr-frueh-s-proposal">DarkStuff's Proposal</a>"#),
        "{}",
        output.body,
    );
    assert!(output.body.contains(r#"<a href="/scp-8066">SCP-8066</a>"#));
    assert!(
        output
            .body
            .contains(r#"<a href="/missing-target">Missing Target</a>"#)
    );
}

#[test]
fn finds_balanced_ul_end_for_deep_lists_in_one_forward_pass() {
    let mut html = String::from(
        r#"<ul data-wikijump-compat-list="1">
"#,
    );
    for _ in 0..192 {
        html.push_str("<ul>\n");
    }
    for _ in 0..192 {
        html.push_str("</ul>\n");
    }
    html.push_str("</ul>after");

    let end = find_balanced_ul_end(&html).expect("deep generated list should balance");

    assert_eq!(&html[end..], "after");
}

#[test]
fn extracts_css_modules_before_ftml_parsing() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut source = concat!(
        "before\n",
        "[[module css]]\n",
        "#u-change{\n",
        "    display:none;\n",
        "}\n",
        "[[/module]]\n",
        "after\n",
    )
    .to_owned();

    let styles = extract_wikidot_css_modules(&mut source, &settings);

    assert_eq!(styles, ["#u-change{\n    display:none;\n}"]);
    assert!(!source.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
    assert!(!source.contains("[[module css]]"));
    assert!(!source.contains("#u-change"));
}

#[test]
fn protects_css_before_list_pages_and_rejoins_the_outer_pipeline() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut source = concat!(
        "before\n",
        "[[module css]]\n.early { content: \"##\"; }\n[[/module]]\n",
        "[[module ListPages range=\".\"]]%%title%%[[/module]]\n",
        "[[module css]]\n.late { content: \"##\"; }\n[[/module]]\n",
        "after\n",
    )
    .to_owned();

    let protected = RenderService::protect_wikidot_css_modules_before_first_list_pages(
        &mut source,
        &settings,
    )
    .expect("complete prefix CSS should be protected");

    assert!(!source.contains(".early"));
    assert!(source.contains(COMPAT_TEXT_MARKER_PREFIX));
    assert!(source.contains("[[module ListPages"));
    assert!(source.contains(".late"));

    let list_pages_start = source.find("[[module ListPages").unwrap();
    let list_pages_end = list_pages_start
        + source[list_pages_start..].find("[[/module]]").unwrap()
        + "[[/module]]".len();
    source.replace_range(
        list_pages_start..list_pages_end,
        "[[module css]]\n.generated { content: \"##\"; }\n[[/module]]",
    );
    source = protected.restore(&source);
    assert!(source.find(".early").unwrap() < source.find(".generated").unwrap());
    assert!(source.find(".generated").unwrap() < source.find(".late").unwrap());

    let page_info = fallback_test_page_info("css-list-pages", "CSS ListPages");
    let outer = RenderService::prepare_outer_render_wikitext(
        super::super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(&source),
            wikidot_compat_text: CompatTextFragments::new(&source),
            wikitext: source,
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        &page_info,
        &settings,
    );

    let css_modules = outer
        .protection
        .restore(|protection| protection.take_css_modules(|text| text.to_owned()));
    assert_eq!(
        css_modules,
        [
            ".early { content: \"##\"; }",
            ".generated { content: \"##\"; }",
            ".late { content: \"##\"; }",
        ]
    );
}

#[test]
fn unclosed_css_before_list_pages_does_not_claim_the_list_pages_close() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let original = concat!(
        "[[module css]]\n",
        ".unclosed { color: red; }\n",
        "[[module css]]\n",
        ".valid { color: blue; }\n",
        "[[/module]]\n",
        "[[module ListPages range=\".\"]]%%title%%[[/module]]\n",
    );
    let mut source = original.to_owned();

    let protected = RenderService::protect_wikidot_css_modules_before_first_list_pages(
        &mut source,
        &settings,
    )
    .expect("the later complete CSS module remains independently protected");

    assert!(source.contains(".unclosed"));
    assert!(!source.contains(".valid"));
    assert!(source.contains("[[module ListPages"));
    assert_eq!(protected.restore(&source), original);
}

#[test]
fn css_spanning_a_raw_list_pages_candidate_stays_for_the_full_scanner() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let original = concat!(
        "[[module css]]\n",
        ".literal::after { content: \"[[module ListPages range='.' ]]\"; }\n",
        "[[/module]]\n",
        "[[module ListPages range=\".\"]]%%title%%[[/module]]\n",
    );
    let mut source = original.to_owned();

    let protected = RenderService::protect_wikidot_css_modules_before_first_list_pages(
        &mut source,
        &settings,
    );

    assert!(protected.is_none());
    assert_eq!(source, original);
}

#[test]
fn literal_candidate_boundaries_keep_owned_css_unchanged() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    for original in [
        "[!-- [[module css]]\n.comment {}\n[[/module]] [[module ListPages]] --]\n[[module ListPages]]live[[/module]]",
        "[[code]]\n[[module css]]\n.code {}\n[[/module]] [[module ListPages]]\n[[/code]]\n[[module ListPages]]live[[/module]]",
    ] {
        let mut source = original.to_owned();

        let protected =
            RenderService::protect_wikidot_css_modules_before_first_list_pages(
                &mut source,
                &settings,
            );

        assert!(protected.is_none(), "{original}");
        assert_eq!(source, original);
    }
}

#[test]
fn leaves_quote_prefixed_css_modules_for_ftml_literal_rendering() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    for original in [
        "> [[module CSS]]\n> .one { color: red; }\n> [[/module]]",
        ">> [[module CSS]]\n>> .two { color: red; }\n>> [[/module]]",
        "> > [[module CSS]]\n> > .inner { color: red; }\n> > [[/module]]",
    ] {
        let mut source = original.to_owned();
        let styles = extract_wikidot_css_modules(&mut source, &settings);

        assert_eq!(source, original);
        assert!(styles.is_empty());
    }
}

#[test]
fn css_module_openers_are_recognized_only_at_the_start_of_a_line() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

    for original in [
        "text {{[[module CSS]]}} more",
        "text [[module CSS]] more\n.x { color: red; }\n[[/module]]",
        "a [[module CSS]].x{color:red}[[/module]] b",
    ] {
        let mut source = original.to_owned();
        let styles = extract_wikidot_css_modules(&mut source, &settings);

        assert_eq!(source, original);
        assert!(styles.is_empty(), "{original}");
    }

    let mut source = concat!(
        "docs: {{[[module CSS]]}}\n\n",
        "[[code type=\"CSS\"]]\n.kept { color: red; }\n[[/code]]\n\n",
        "[[module CSS]]\n.real { color: blue; }\n[[/module]]\n",
    )
    .to_owned();
    let styles = extract_wikidot_css_modules(&mut source, &settings);

    assert_eq!(styles.len(), 1);
    assert!(styles[0].contains(".real"));
    assert!(!styles[0].contains(".kept"));
    assert!(source.contains("docs: {{[[module CSS]]}}"));
    assert!(source.contains(".kept { color: red; }"));

    // An indented opener does not form a module on live Wikidot
    // (probe muse-probe-lpres-indented; the same one-space shape is
    // pinned literal in ftml's CSS scope matrix), so it is not
    // extracted either. This corrects the earlier expectation here,
    // which had the indented module extracting.
    let mut source =
        " [[module CSS]]\n.indented { color: blue; }\n[[/module]]\n".to_owned();
    let styles = extract_wikidot_css_modules(&mut source, &settings);
    assert_eq!(
        source,
        " [[module CSS]]\n.indented { color: blue; }\n[[/module]]\n"
    );
    assert!(styles.is_empty());
}

#[test]
fn escapes_css_module_style_end_tags() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut source = concat!(
        "[[module css]]\n",
        "</style><img src=x onerror=alert(1)><style>\n",
        "[[/module]]\n",
    )
    .to_owned();

    let styles = extract_wikidot_css_modules(&mut source, &settings);

    assert_eq!(styles.len(), 1);
    assert!(!styles[0].contains("</style><img"));
    assert!(styles[0].contains(r"\3C /style>\3C img"));
}

#[test]
fn css_registry_handles_multiple_literal_and_malformed_boundaries() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let source = concat!(
        "[[module css]]\n.first { color: red; }\n[[/module]]\n",
        "[!-- comment starts\n[[module css]]\n.comment { color: bad; }\n",
        "[[/module]]\n--]\n",
        "[[module css]]\n.second { color: blue; }\n[[/module]]\n",
        "[[module css]]\n.spanning { color: black; }\n",
        "[!-- [[/module]] --]\n.end { color: white; }\n[[/module]]\n",
        "[[html]]\n[[module css]]\n.html { color: green; }\n[[/module]]\n[[/html]]\n",
        "[[module css]]\n.unclosed { display: none; }\n",
    );
    let mut protected = source.to_owned();
    let styles = extract_wikidot_css_modules(&mut protected, &settings);

    assert_eq!(styles.len(), 3);
    assert!(styles[0].contains(".first { color: red; }"));
    assert!(styles[1].contains(".second { color: blue; }"));
    assert!(styles[2].contains(".spanning { color: black; }"));
    assert!(styles[2].contains(".end { color: white; }"));
    assert!(protected.contains(".comment { color: bad; }"));
    assert!(protected.contains("[[html]]\n[[module css]]\n.html"));
    // #4531: the trailing unclosed opener is a body-less token, so only
    // its opener line is stripped; the would-be body stays as wikitext.
    assert!(!protected.contains("[[module css]]\n.unclosed"));
    assert!(protected.contains(".unclosed { display: none; }"));
    assert!(!protected.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
}

#[test]
fn css_extraction_keeps_normal_and_fallback_outputs_free_of_style_wrappers() {
    let source = concat!(
        "before\n",
        "[[module css]]\n.a { color: red; }\n[[/module]]\n",
        "[[module css]]\n.b::after { content: \"</style>\"; }\n[[/module]]\n",
        "after\n",
    );

    for fallback in [false, true] {
        let (html, styles) = render_wikidot_css_after_extraction(source, fallback);
        assert_eq!(styles.len(), 2);
        assert!(styles[0].contains(".a { color: red; }"));
        assert!(styles[1].contains(r#".b::after { content: "\3C /style>"; }"#));
        assert!(!html.contains("<style"));
        assert!(!html.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
        assert!(!html.contains("[[module css]]"));
    }
}

#[test]
fn crossed_bold_color_and_underline_closers_render_through_ftml() {
    let html = render_wikidot_page_body_with_compat_restore(
        "**##C5000B|That might be the reason.**##\n**__10 October 2022**__\n**In which the finale is foreshadowed**\n",
    );
    assert!(html.contains(r##"<strong><span style="color: #c5000b">That might be the reason.</span></strong>"##), "{html}");
    assert!(html.contains(r##"<strong><span style="text-decoration: underline;">10 October 2022</span></strong>"##), "{html}");
    assert!(
        html.contains(r##"<strong>In which the finale is foreshadowed</strong>"##),
        "{html}"
    );
    assert!(!html.contains("<u>"), "{html}");
}

#[test]
fn bold_underline_protection_does_not_swallow_anchor_closers() {
    // theme:darkcode shape: one table line carrying two [[a]] anchors whose
    // bodies end in the crossed sequence __**//--{{X}}--//**__ . The first
    // anchor's closing **__ is a crossed closer, not a bold-underline
    // opener; the protection must not fabricate a span across the [[/a]] and
    // [[a]] boundary, which leaks the first anchor's closer as literal text.
    let html = render_wikidot_page_body_with_compat_restore(
        "| [[a href=\"https://scp-jp.wikidot.com/\"]]__**//--{{\u{30ea}\u{30f3}\u{30af}}}--//**__[[/a]] | [[a href=\"https://scp-jp.wikidot.com/\"]]__**//--{{\u{30ea}\u{30f3}\u{30af}}}--//**__[[/a]]\n",
    );

    assert!(!html.contains("[[/a]]"), "{html}");
    assert_eq!(
        html.matches("<a href=\"https://scp-jp.wikidot.com/\">")
            .count(),
        2,
        "{html}",
    );
    assert!(
        !html.contains(WIKIDOT_INLINE_HTML_SENTINEL_PREFIX),
        "{html}",
    );
}

#[test]
fn nested_bold_underline_closers_do_not_cross_table_cells() {
    const ROW_COUNT: usize = 128;

    let page_info = fallback_test_page_info("nested-inline-table", "Nested inline table");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let row = concat!(
        "||= 1 || [[span style=\"font-family: 'Handlee' ;\"]]",
        "##000080|**__B-Roll:__** body##[[/span]] || ",
        "**__V.O.:__** narration ||\n",
    );
    let mut source = row.repeat(ROW_COUNT);

    ftml::reset_work();
    ftml::preprocess_for_layout(&mut source, settings.layout);
    let tokens = ftml::tokenize(&source);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, errors) = result.into();

    assert!(
        ftml::work_within_linear_bound(256, 4096),
        "work {} exceeded linear bound for {} input bytes",
        ftml::work_units(),
        ftml::input_bytes(),
    );
    assert!(errors.is_empty(), "{errors:#?}");
    let html = HtmlRender.render(&tree, &page_info, &settings).body;
    for label in ["B-Roll:", "V.O.:"] {
        assert_eq!(
            html.matches(&format!(
                r#"<strong><span style="text-decoration: underline;">{label}</span></strong>"#
            ))
            .count(),
            ROW_COUNT,
            "{label}",
        );
    }
}

#[test]
fn escaped_nbsp_keeps_its_pre_wrap_span() {
    const NBSP: &str = r#"<span style="white-space: pre-wrap;">&nbsp;</span>"#;

    for (source, expected) in [
        ("Icon @<&nbsp;>@ label", format!("<p>Icon {NBSP} label</p>")),
        (
            "a\n\n@<&nbsp;>@\n\nb",
            format!("<p>a</p><p>{NBSP}</p><p>b</p>"),
        ),
        ("@<&nbsp;>@@<&nbsp;>@", format!("<p>{NBSP}{NBSP}</p>")),
        ("**@<&nbsp;>@**", format!("<p><strong>{NBSP}</strong></p>")),
        (
            "+ @<&nbsp;>@ h",
            format!(r#"<h1 id="toc0"><span>{NBSP} h</span></h1>"#),
        ),
        (
            "[http://e.com @<&nbsp;>@]",
            format!(r#"<p>[<a href="http://e.com">http://e.com</a> {NBSP}]</p>"#),
        ),
        (
            "http://e.com/@<&nbsp;>@",
            format!(r#"<p><a href="http://e.com/">http://e.com/</a>{NBSP}</p>"#),
        ),
    ] {
        assert_eq!(
            render_wikidot_page_body_with_compat_restore(source),
            expected,
            "{source:?}",
        );
    }
}

#[test]
fn escaped_nbsp_prints_as_source_inside_code() {
    let html =
        render_wikidot_page_body_with_compat_restore("[[code]]\n@<&nbsp;>@\n[[/code]]");
    assert!(html.contains("@&lt;&amp;nbsp;&gt;@"), "{html}");
}

#[test]
fn escaped_nbsp_in_a_table_of_contents_entry_has_no_span() {
    let html = render_wikidot_page_body_with_compat_restore("[[toc]]\n+ a@<&nbsp;>@b");
    assert!(html.contains(r##"<a href="#toc0">a&nbsp;b</a>"##), "{html}");
}

#[test]
fn bold_color_spans_pair_within_their_line() {
    let html = render_wikidot_page_body_with_compat_restore(concat!(
        "//<Dr. Lillihammer and Thilo Zwist are walking through **##green|a dense and mysterious forest##**. ",
        "As they move down **##sienna|a gently arcing path##**, **##ce005c|enigmatic figures##** can be glimpsed ",
        "in **##green|the distant underbrush##**.>//\n",
        "**##orange|Giftschreiber/Guard##:** **##orange|You're/we're##** not **##red|[SAFEGUARDS ENGAGED]##**.\n",
        "**##ce005c|What## ##blue|the ghost of long-drowned sorrow## ##ce005c|says is true.##**\n",
        "protected from **##ce005c |the fae the fae the fae##** work\n",
        "**##C5000B|That might be the reason.**##\n",
    ));
    assert!(html.contains(r##"<strong><span style="color: green">a dense and mysterious forest</span></strong>"##), "{html}");
    assert!(html.contains(r##"<strong><span style="color: sienna">a gently arcing path</span></strong>"##), "{html}");
    assert!(
        html.contains(
            r##"<strong><span style="color: #ce005c">enigmatic figures</span></strong>"##
        ),
        "{html}"
    );
    assert!(html.contains(r##"<strong><span style="color: #ce005c">the fae the fae the fae</span></strong>"##), "{html}");
    assert!(html.contains(r##"<strong><span style="color: #c5000b">That might be the reason.</span></strong>"##), "{html}");
    assert!(
        html.contains(
            r##"<span style="color: blue">the ghost of long-drowned sorrow</span>"##
        ),
        "{html}"
    );
    assert!(!html.contains("##"), "{html}");
}

#[test]
fn color_span_keeps_unclosed_include_text_and_literal_hashes() {
    let html = render_wikidot_page_body_with_compat_restore(
        "##blue|**[[include :scp-wiki:component:coltop**##\n",
    );
    assert!(html.contains(r##"<span style="color: blue"><strong>[[include :scp-wiki:component:coltop</strong></span>"##), "{html}");
}

#[test]
fn colors_render_only_outside_literal_regions() {
    let html = render_wikidot_page_body_with_compat_restore(
        "##red|ordinary##\n@@##red|escaped##@@\n[!-- ##red|comment## --]\n[[code]]\n##red|code##\n[[/code]]\n",
    );
    assert!(
        html.contains(r##"<span style="color: red">ordinary</span>"##),
        "{html}"
    );
    assert!(html.contains("##red|escaped##"), "{html}");
    assert!(html.contains("##red|code##"), "{html}");
    assert!(
        !html.contains(r##"<span style="color: red">escaped"##),
        "{html}"
    );
    assert!(
        !html.contains(r##"<span style="color: red">code"##),
        "{html}"
    );
    assert!(!html.contains("comment"), "{html}");
}

#[test]
fn color_renders_inside_inline_monospace() {
    let html = render_wikidot_page_body_with_compat_restore(
        "//**{{##f24|the fun never ends.##}}**//",
    );
    assert!(html.contains(r##"<em><strong><tt><span style="color: #f24">the fun never ends.</span></tt></strong></em>"##), "{html}");
}

#[test]
fn color_renders_inside_authored_code_div() {
    let html = render_wikidot_page_body_with_compat_restore(
        "[[div class=\"code\"]]\n##blue|**bold**##\n[[/div]]\n[[code]]\n##blue|literal##\n[[/code]]\n",
    );
    assert!(html.contains(r##"<div class="code">"##), "{html}");
    assert!(
        html.contains(r##"<span style="color: blue"><strong>bold</strong></span>"##),
        "{html}"
    );
    assert!(html.contains("##blue|literal##"), "{html}");
}

#[test]
fn hash_prefixed_hex_colors_render_without_shifted_matches() {
    let html = render_wikidot_page_body_with_compat_restore(
        "###880808|plain##\n**###880808|bold outer##**\n**###880808|bold inner**##\n###880808;background:red|bad css##\n",
    );
    assert!(
        html.contains(r##"<span style="color: #880808">plain</span>"##),
        "{html}"
    );
    assert!(
        html.contains(
            r##"<strong><span style="color: #880808">bold outer</span></strong>"##
        ),
        "{html}"
    );
    assert!(
        html.contains(
            r##"<strong><span style="color: #880808">bold inner</span></strong>"##
        ),
        "{html}"
    );
    assert!(!html.contains(r##"color: 880808"##), "{html}");
    assert!(!html.contains("background:red\""), "{html}");
}

#[test]
fn color_spans_render_in_headings_and_with_typography() {
    let html = render_wikidot_page_body_with_compat_restore(concat!(
        "+ ##8E2C4D|Lillian S. Lillihammer##\n\n",
        "**##8E2C4D|Memetics and Countermemetics##**\n",
        "**##ce005c|I am... I //should// be...##**\n",
        "**##C5000B|PATH uses North -- heading for the arctic -- red.##**\n",
        "##C5000B|**That might be the reason.**##\n",
    ));
    assert!(html.contains(r##"<h1 id="toc0"><span><span style="color: #8e2c4d">Lillian S. Lillihammer</span></span></h1>"##), "{html}");
    assert!(html.contains(r##"<strong><span style="color: #8e2c4d">Memetics and Countermemetics</span></strong>"##), "{html}");
    assert!(html.contains(r##"<strong><span style="color: #ce005c">I am&#8230; I <em>should</em> be&#8230;</span></strong>"##), "{html}");
    assert!(
        html.contains(r##"PATH uses North &#8212; heading for the arctic &#8212; red."##),
        "{html}"
    );
    assert!(html.contains(r##"<span style="color: #c5000b"><strong>That might be the reason.</strong></span>"##), "{html}");
}

#[test]
fn protected_inline_dash_substitution_preserves_only_closed_comments() {
    let rendered = super::super::substitute_wikidot_protected_inline_dashes(
        "before -- [!-- keep -- unchanged --] after -- [!-- open -- tail",
    );

    assert_eq!(
        rendered,
        "before — [!-- keep -- unchanged --] after — [!— open — tail",
    );
}

#[test]
fn protected_inline_dash_substitution_handles_adjacent_and_empty_comments() {
    let rendered = super::super::substitute_wikidot_protected_inline_dashes(
        "[!----][!-- a -- b --]--[!----]",
    );

    assert_eq!(rendered, "[!----][!-- a -- b --]—[!----]");
}

#[test]
fn malformed_comment_dash_substitution_has_deterministic_linear_scan_growth() {
    fn exercise(marker_count: usize) -> (usize, usize) {
        let input = format!("{}--tail", "[!--".repeat(marker_count));
        let (rendered, scanned_bytes) =
            super::super::substitute_wikidot_protected_inline_dashes_with_scan_count(
                &input,
            );

        assert_eq!(scanned_bytes, input.len());
        assert!(rendered.ends_with("—tail"));
        assert_eq!(rendered.matches("[!—").count(), marker_count);
        (input.len(), scanned_bytes)
    }

    let (small_len, small_scanned) = exercise(10_000);
    let (large_len, large_scanned) = exercise(20_000);

    assert_eq!(large_len - "--tail".len(), 2 * (small_len - "--tail".len()));
    assert_eq!(
        large_scanned - "--tail".len(),
        2 * (small_scanned - "--tail".len())
    );
}

#[test]
fn moves_sentence_punctuation_outside_wikidot_email_anchor() {
    let html = concat!(
        r#"<p>For more information, contact "#,
        r#"<span class="wiki-email" style="visibility: visible;">"#,
        r#"<a href="mailto:training@nfsi.gov.">training@nfsi.gov.</a></span></p>"#,
    );

    assert_eq!(
        RenderService::restore_wikidot_email_obfuscation(html),
        concat!(
            r#"<p>For more information, contact "#,
            r#"<span class="wiki-email" style="visibility: visible;">"#,
            r#"<a href="mailto:training@nfsi.gov">training@nfsi.gov</a></span>."#,
            r#"</p>"#,
        ),
    );
}

#[test]
fn decodes_escaped_wikidot_email_before_rendering_visible_anchor() {
    let html = concat!(
        r#"<span class="wiki-email" style="visibility: visible;">"#,
        r#"<a href="mailto:o&#39;hara@example.com">o&#39;hara@example.com</a></span>"#,
    );

    assert_eq!(
        RenderService::restore_wikidot_email_obfuscation(html),
        concat!(
            r#"<span class="wiki-email" style="visibility: visible;">"#,
            r#"<a href="mailto:o'hara@example.com">o'hara@example.com</a></span>"#,
        ),
    );
}

#[test]
fn leaves_non_matching_email_spans_unchanged() {
    let html = concat!(
        r#"<span class="wiki-email" style="visibility: visible;">"#,
        r#"<a href="mailto:info@nfsi.gov">different@nfsi.gov</a></span>"#,
    );

    assert_eq!(RenderService::restore_wikidot_email_obfuscation(html), html);
}

#[test]
fn removes_spurious_wikidot_email_classes_after_render() {
    let html = concat!(
        r#"<p><span class="wiki-email">]]etontoof/[[.}}@@]]@|{{#]]etontoof/[[.}}@@]]@|{{</span></p>"#,
        r#"<p><span class="wiki-email">vog.ibf|320sggirb.j#vog.ibf|320sggirb.j</span></p>"#,
    );

    assert_eq!(
        RenderService::remove_spurious_wikidot_email_classes(html),
        concat!(
            r#"<p><span>]]etontoof/[[.}}@@]]@|{{#]]etontoof/[[.}}@@]]@|{{</span></p>"#,
            r#"<p><span class="wiki-email">vog.ibf|320sggirb.j#vog.ibf|320sggirb.j</span></p>"#,
        ),
    );
}

#[test]
fn preserves_recoverable_wikidot_email_classes_after_render() {
    let html = concat!(
        r#"<p>Jim Briggs <span class="wiki-email">"#,
        r#"]]naps/[[;tg&vog.ibf|320sggirb.j;tl&#]]naps/[[;tg&vog.ibf|320sggirb.j;tl&"#,
        r#"</span></p>"#,
    );

    assert_eq!(
        RenderService::remove_spurious_wikidot_email_classes(html),
        concat!(
            r#"<p>Jim Briggs <span class="wiki-email">"#,
            r#"vog.ibf|320sggirb.j#vog.ibf|320sggirb.j"#,
            r#"</span></p>"#,
        ),
    );
}

#[test]
fn mailto_enabled_setting_controls_detected_email_links() {
    let page_info = fallback_test_page_info("email-test", "Email Test");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = "Contact test@example.com for help.".to_owned();
    let fragments =
        RenderService::protect_generated_wikidot_compat_html(&mut wikitext, &settings);
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    let rendered = RenderService::restore_protected_generated_wikidot_compat_html(
        rendered, &fragments,
    );

    let site = wikidot_site("email-test-site", Some("email-test.wikidot.com"));
    let config = Config::integration_testing();

    let mailto_on =
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            &rendered,
            Some(&site),
            &config,
            false,
            &[],
        );
    assert!(mailto_on.contains(r#"class="wiki-email""#), "{mailto_on}");
    assert!(
        !mailto_on.contains(r#">test@example.com</a>"#),
        "{mailto_on}"
    );

    let mut site_off = site.clone();
    site_off.mailto_enabled = false;
    let mailto_off =
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            &rendered,
            Some(&site_off),
            &config,
            false,
            &[],
        );
    assert!(!mailto_off.contains("mailto:"), "{mailto_off}");
    assert!(!mailto_off.contains("wiki-email"), "{mailto_off}");
    assert!(mailto_off.contains("test@example.com"), "{mailto_off}");
}

#[test]
fn mailto_disabled_preserves_explicit_mailto_links() {
    let page_info = fallback_test_page_info("email-test", "Email Test");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = r#"[[[mailto:test@example.com|Email me]]]"#.to_owned();
    let fragments =
        RenderService::protect_generated_wikidot_compat_html(&mut wikitext, &settings);
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    let rendered = RenderService::restore_protected_generated_wikidot_compat_html(
        rendered, &fragments,
    );

    let mut site = wikidot_site("email-test-site", Some("email-test.wikidot.com"));
    site.mailto_enabled = false;
    let config = Config::integration_testing();

    let output =
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            &rendered,
            Some(&site),
            &config,
            false,
            &[],
        );
    assert!(
        output.contains(r#"href="mailto:test@example.com""#),
        "{output}"
    );
}

#[test]
fn localizes_matching_wikidot_local_file_urls() {
    let site = wikidot_site(
        "scp-wiki-en-corpus-scp9506-slice-v2",
        Some("scp-wiki.wikidot.com"),
    );
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<p><img src="http://scp-wiki.wikidot.com/local--files/scp-9506/NFSI.png?download=true#frag">"#,
        r#"<a href='https://scp-wiki.wdfiles.com:443/local--files/scp-9506/NAME%20HERE.png'>"#,
        r#"file</a>"#,
        r#"<img class="image crom-thumbnail" src="https://scp-wiki-en-corpus-scp9506-slice-v2.wjfiles.com/local--files/scp-9506/NFSI.png">"#,
        r#"<img src="https://scp-wiki.wjfiles.com/local--resized-images/scp-9506/NFSI.png/medium.jpg">"#,
        r#"<style>:root{--logo:url(http://scp-wiki.wikidot.com/local--files/scp-9506/NFSI.png)}</style>"#,
        r#"<style>.quoted{background:url('http://scp-wiki.wikidot.com/local--files/scp-9506/BG.png')}</style>"#,
        r#"<style>@import "https://scp-wiki.wdfiles.com/local--code/theme%3Abasalt/1";</style>"#,
        r#"<style>@import url(https://scp-wiki.wdfiles.com/local--code/component:betterfootnotes/1)</style>"#,
        r#"</p>"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config,),
        concat!(
            r#"<p><img src="https://scp-wiki-en-corpus-scp9506-slice-v2.wjfiles.localhost/local--files/scp-9506/NFSI.png?download=true#frag">"#,
            r#"<a href='https://scp-wiki-en-corpus-scp9506-slice-v2.wjfiles.localhost/local--files/scp-9506/NAME%20HERE.png'>"#,
            r#"file</a>"#,
            r#"<img class="image crom-thumbnail" src="https://scp-wiki-en-corpus-scp9506-slice-v2.wjfiles.localhost/local--files/scp-9506/NFSI.png">"#,
            r#"<img src="https://scp-wiki-en-corpus-scp9506-slice-v2.wjfiles.localhost/local--resized-images/scp-9506/NFSI.png/medium.jpg">"#,
            r#"<style>:root{--logo:url(https://scp-wiki-en-corpus-scp9506-slice-v2.wjfiles.localhost/local--files/scp-9506/NFSI.png)}</style>"#,
            r#"<style>.quoted{background:url('https://scp-wiki-en-corpus-scp9506-slice-v2.wjfiles.localhost/local--files/scp-9506/BG.png')}</style>"#,
            r#"<style>@import "https://scp-wiki-en-corpus-scp9506-slice-v2.wjfiles.localhost/local--code/theme%3Abasalt/1";</style>"#,
            r#"<style>@import url(https://scp-wiki-en-corpus-scp9506-slice-v2.wjfiles.localhost/local--code/component:betterfootnotes/1)</style>"#,
            r#"</p>"#,
        ),
    );
}

#[test]
fn localizes_wikidot_page_code_routes_and_double_slash_code_urls_in_stylesheets() {
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<style>@import url(https://scp-wiki.wikidot.com/theme:al-slop/code/1);</style>"#,
        r#"<style>@import url("http://scp-wiki.wikidot.com/component:wide-image-sizer/code/12?x=1");</style>"#,
        r#"<style>@import url(https://scp-wiki.wikidot.com//local--code/theme:much-cool/1);</style>"#,
        r#"<link href="https://scp-wiki.wikidot.com//local--code/theme%3Amuch-cool/2">"#,
        r#"<style>@import url(https://scp-wiki.wikidot.com/theme%3Abasalt/code/3);</style>"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        concat!(
            r#"<style>@import url(https://scp-wiki-en-corpus.wjfiles.localhost/local--code/theme%3Aal-slop/1);</style>"#,
            r#"<style>@import url("https://scp-wiki-en-corpus.wjfiles.localhost/local--code/component%3Awide-image-sizer/12?x=1");</style>"#,
            r#"<style>@import url(https://scp-wiki-en-corpus.wjfiles.localhost//local--code/theme:much-cool/1);</style>"#,
            r#"<link href="https://scp-wiki-en-corpus.wjfiles.localhost//local--code/theme%3Amuch-cool/2">"#,
            r#"<style>@import url(https://scp-wiki-en-corpus.wjfiles.localhost/local--code/theme%3Abasalt/3);</style>"#,
        ),
    );
}

#[test]
fn localization_keeps_authored_double_slash_in_image_file_urls() {
    // cn/ow1-first and en/re-kto-0001-bellfather author image-block
    // names as `https://<site>.wikidot.com//local--files/...`; live
    // Wikidot emits the double slash as written, so localization
    // changes only the host.
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<img src="https://scp-wiki.wikidot.com//local--files/re-kto-0001-bellfather/ambrose.jpg" alt="ambrose.jpg" class="image">"#,
        r#"<img src="https://scp-wiki.wikidot.com/local--files/scp-173/a.png" alt="a.png" class="image">"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        concat!(
            r#"<img src="https://scp-wiki-en-corpus.wjfiles.localhost//local--files/re-kto-0001-bellfather/ambrose.jpg" alt="ambrose.jpg" class="image">"#,
            r#"<img src="https://scp-wiki-en-corpus.wjfiles.localhost/local--files/scp-173/a.png" alt="a.png" class="image">"#,
        ),
    );
}

#[test]
fn localizes_underscore_local_code_urls_like_local_code_in_all_url_shapes() {
    // #4529: `/local--code_/` is the spelling real themes use in @imports.
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<style>@import url("https://scp-wiki.wdfiles.com/local--code_/theme%3Apataphysics/1");</style>"#,
        r#"<link href="https://scp-wiki.wikidot.com/local--code_/credit%3Astyle/1">"#,
        r#"<div style="--x: url(&#39;https://scp-wiki.wdfiles.com/local--code_/theme%3Apataphysics/1&#39;)">"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        concat!(
            r#"<style>@import url("https://scp-wiki-en-corpus.wjfiles.localhost/local--code_/theme%3Apataphysics/1");</style>"#,
            r#"<link href="https://scp-wiki-en-corpus.wjfiles.localhost/local--code_/credit%3Astyle/1">"#,
            r#"<div style="--x: url(&#39;https://scp-wiki-en-corpus.wjfiles.localhost/local--code_/theme%3Apataphysics/1&#39;)">"#,
        ),
    );
}

#[test]
fn leaves_other_wikidot_urls_that_only_resemble_the_page_code_route() {
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    for html in [
        r#"<style>@import url(https://scp-wiki.wikidot.com/theme:al-slop/code);</style>"#,
        r#"<style>@import url(https://scp-wiki.wikidot.com/theme:al-slop/code/1/extra);</style>"#,
        r#"<style>@import url(https://scp-wiki.wikidot.com/theme:al-slop/code/x);</style>"#,
        r#"<a href="https://scp-wiki.wikidot.com/theme:al-slop/code/1">code</a>"#,
        r#"<style>@import url(https://example.test/theme:al-slop/code/1);</style>"#,
        r#"<style>@import url(https://another-site.wikidot.com/theme:x/code/1);</style>"#,
    ] {
        assert_eq!(
            RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
            html,
        );
    }
}

#[test]
fn renders_and_localizes_wikidot_file_attachment_link() {
    let page_info = fallback_test_page_info("scp-2276", "SCP-2276");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let tokens = ftml::tokenize("[[file elements.tsv | Download Catalog]]");
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");

    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    assert_eq!(
        rendered,
        r#"<p><a href="/local--files/scp-2276/elements.tsv">Download Catalog</a></p>"#,
    );

    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();

    assert_eq!(
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            &rendered,
            Some(&site),
            &config,
            true,
            &[],
        ),
        r#"<p><a href="/local--files/scp-2276/elements.tsv">Download Catalog</a></p>"#,
    );
}

#[test]
fn localizes_when_site_slug_is_wikidot_slug() {
    let site = wikidot_site("scp-wiki", None);
    let config = Config::integration_testing();
    let html =
        r#"<img src="http://scp-wiki.wikidot.com/local--files/scp-9506/NFSI.png">"#;

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config,),
        r#"<img src="https://scp-wiki.wjfiles.com/local--files/scp-9506/NFSI.png">"#,
    );
}

#[test]
fn localizes_wikidot_local_file_urls_for_corpus_site_slug() {
    let site = wikidot_site("scp-wiki-en-corpus-scp9506-slice-v2", None);
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html =
        r#"<img src="http://scp-wiki.wikidot.com/local--files/scp-9506/NFSI.png">"#;

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config,),
        r#"<img src="https://scp-wiki-en-corpus-scp9506-slice-v2.wjfiles.localhost/local--files/scp-9506/NFSI.png">"#,
    );
}

#[test]
fn localizes_scp_wiki_source_assets_for_translated_scp_sites() {
    let mut site = wikidot_site(
        "scp-wiki-cn-corpus-scp9506-translation-seed",
        Some("scp-wiki-cn.wikidot.com"),
    );
    site.locale = "cn".to_owned();
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<img src="http://scp-wiki.wikidot.com/local--files/scp-9506/NFSI.png">"#,
        r#"<style>@import "https://scp-wiki.wdfiles.com/local--code/theme%3Abasalt/1";</style>"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config,),
        concat!(
            r#"<img src="https://scp-wiki-cn-corpus-scp9506-translation-seed.wjfiles.localhost/local--files/scp-9506/NFSI.png">"#,
            r#"<style>@import "https://scp-wiki-cn-corpus-scp9506-translation-seed.wjfiles.localhost/local--code/theme%3Abasalt/1";</style>"#,
        ),
    );
}

#[test]
fn localizes_reserved_scp_source_assets_to_read_only_local_lab_mirrors() {
    let mut site = wikidot_site("scpaiueouiuiuiui", None);
    site.from_wikidot = false;
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<style>.en{background:url(https://scp-wiki.wikidot.com/local--files/theme:ashes-to-ashes/parchment.webp)}</style>"#,
        r#"<img src="https://scp-jp.wdfiles.com/local--files/theme:black-highlighter-theme/logo.svg">"#,
        r#"<img src="https://wanderers-library.wikidot.com/local--files/theme/image.png">"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        concat!(
            r#"<style>.en{background:url(https://scp-wiki.wjfiles.localhost/local--files/theme:ashes-to-ashes/parchment.webp)}</style>"#,
            r#"<img src="https://scp-jp.wjfiles.localhost/local--files/theme:black-highlighter-theme/logo.svg">"#,
            r#"<img src="https://wanderers-library.wdfiles.com/local--files/theme/image.png">"#,
        ),
    );
}

#[test]
fn localizes_reserved_scp_source_assets_in_generated_page_styles() {
    let mut site = wikidot_site("scpaiueouiuiuiui", None);
    site.from_wikidot = false;
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let mut styles = vec![
        ":root { --paper: url(https://scp-wiki.wikidot.com/local--files/theme:ashes-to-ashes/parchment.webp); }".to_owned(),
    ];

    RenderService::localize_wikidot_generated_styles(&mut styles, Some(&site), &config);

    assert_eq!(
        styles,
        [
            ":root { --paper: url(https://scp-wiki.wjfiles.localhost/local--files/theme:ashes-to-ashes/parchment.webp); }"
        ],
    );
}

#[test]
fn localizes_cross_site_wdfiles_local_file_urls_for_imported_corpus_files() {
    let mut site = wikidot_site("scp-wiki", Some("scp-wiki.wikidot.com"));
    site.from_wikidot = false;
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<img src="https://scp-sandbox-3.wdfiles.com/local--files/harry-blank-9/Lillihammer_Preview.png">"#,
        r#"<style>.logo{background:url("http://scp-sandbox-3.wdfiles.com/local--files/harry-blank-4/deicidium-logo.svg")}</style>"#,
        r#"<style>@import "https://scp-sandbox-3.wdfiles.com/local--code/theme%3Aforeign/1";</style>"#,
    );
    let mut imported = CrossSiteImportedFiles::default();
    imported.insert("harry-blank-9", "Lillihammer_Preview.png");
    imported.insert("harry-blank-4", "deicidium-logo.svg");
    let _gate = CrossSiteFileGate::install(imported);

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config,),
        concat!(
            r#"<img src="https://scp-wiki.wjfiles.localhost/local--files/harry-blank-9/Lillihammer_Preview.png">"#,
            r#"<style>.logo{background:url("https://scp-wiki.wjfiles.localhost/local--files/harry-blank-4/deicidium-logo.svg")}</style>"#,
            r#"<style>@import "https://scp-sandbox-3.wdfiles.com/local--code/theme%3Aforeign/1";</style>"#,
        ),
    );
}

#[test]
fn keeps_unimported_sister_site_wdfiles_images_on_their_file_host() {
    let mut site = wikidot_site("scp-wiki", Some("scp-wiki.wikidot.com"));
    site.from_wikidot = true;
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<style>.library{background:url("https://wanderers-library.wdfiles.com/local--files/component%3Atheme/wlheader_bg.png");"#,
        r#"-webkit-border-image:url("https://wanderers-library.wdfiles.com/local--files/component%3Adustjacket-theme/wl_border.png")}"#,
        r#"</style>"#,
        r#"<img src="https://wanderers-library.wdfiles.com/local--files/component%3Atheme/wl_logo.png">"#,
        r#"<img src="https://o5command-int.wdfiles.com/local--files/tech-team:graphic-templates/scp-logo-int-full-400.png">"#,
    );
    let mut imported = CrossSiteImportedFiles::default();
    imported.insert("component:theme", "wl_logo.png");
    let _gate = CrossSiteFileGate::install(imported);

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        concat!(
            r#"<style>.library{background:url("https://wanderers-library.wdfiles.com/local--files/component%3Atheme/wlheader_bg.png");"#,
            r#"-webkit-border-image:url("https://wanderers-library.wdfiles.com/local--files/component%3Adustjacket-theme/wl_border.png")}"#,
            r#"</style>"#,
            r#"<img src="https://scp-wiki.wjfiles.localhost/local--files/component%3Atheme/wl_logo.png">"#,
            r#"<img src="https://o5command-int.wdfiles.com/local--files/tech-team:graphic-templates/scp-logo-int-full-400.png">"#,
        ),
    );
}

#[test]
fn final_render_localizes_restored_wdfiles_urls_in_body_and_generated_styles() {
    let site = wikidot_site("scp-wiki", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let mut body = concat!(
        r#"<img src="https://scp-wiki.wdfiles.com/local--files/scp-3922/theend.jpg?download=true#full">"#,
        r#"<img src="https://assets.example.test/local--files/scp-3922/external.png">"#,
    )
    .to_owned();
    let mut styles = vec![
        r#"@import url("https://scp-wiki.wdfiles.com/local--files/component%3Atheme/font-bauhaus.css");"#.to_owned(),
        r#".external{background:url(https://assets.example.test/local--files/file.png)}"#.to_owned(),
    ];

    RenderService::localize_wikidot_render_output_file_urls(
        &mut body,
        &mut styles,
        Some(&site),
        &config,
    );

    assert_eq!(
        body,
        concat!(
            r#"<img src="https://scp-wiki.wjfiles.localhost/local--files/scp-3922/theend.jpg?download=true#full">"#,
            r#"<img src="https://assets.example.test/local--files/scp-3922/external.png">"#,
        ),
    );
    assert_eq!(
        styles,
        [
            r#"@import url("https://scp-wiki.wjfiles.localhost/local--files/component%3Atheme/font-bauhaus.css");"#,
            r#".external{background:url(https://assets.example.test/local--files/file.png)}"#,
        ],
    );
}

#[test]
fn keeps_wikidot_www_site_attachments_on_their_own_host_in_final_output() {
    let site = wikidot_site("scp-wiki", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let mut body = concat!(
        r#"<img src="https://www.wikidot.com/local--files/files/wikidot_logo_100x30.png">"#,
        r#"<img src="https://www.wdfiles.com/local--files/files/wikidot_logo_100x30.png">"#,
        r#"<img src="https://scp-wiki.wdfiles.com/local--files/scp-3922/theend.jpg">"#,
        r#"<img src="https://scp-sandbox-3.wdfiles.com/local--files/harry-blank-9/Lillihammer_Preview.png">"#,
    )
    .to_owned();
    let mut styles = vec![
        r#".logo{background:url(https://www.wikidot.com/local--files/files/wikidot_logo_100x30.png)}"#.to_owned(),
    ];
    let mut imported = CrossSiteImportedFiles::default();
    imported.insert("harry-blank-9", "Lillihammer_Preview.png");
    let _gate = CrossSiteFileGate::install(imported);

    RenderService::localize_wikidot_render_output_file_urls(
        &mut body,
        &mut styles,
        Some(&site),
        &config,
    );

    assert_eq!(
        body,
        concat!(
            r#"<img src="https://www.wikidot.com/local--files/files/wikidot_logo_100x30.png">"#,
            r#"<img src="https://www.wdfiles.com/local--files/files/wikidot_logo_100x30.png">"#,
            r#"<img src="https://scp-wiki.wjfiles.localhost/local--files/scp-3922/theend.jpg">"#,
            r#"<img src="https://scp-wiki.wjfiles.localhost/local--files/harry-blank-9/Lillihammer_Preview.png">"#,
        ),
    );
    assert_eq!(
        styles,
        [
            r#".logo{background:url(https://www.wikidot.com/local--files/files/wikidot_logo_100x30.png)}"#,
        ],
    );
}

#[test]
fn localizes_query_param_asset_urls_in_final_output() {
    let site = wikidot_site("scp-wiki", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let mut body = concat!(
        r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?priority=3&theme=https://scp-wiki.wdfiles.com/local--code/theme%3Abasalt/1&css={$css}" style="display: none"></iframe></p>"#,
        r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?theme=https://scp-wiki.wdfiles.com/local--files/scp-3922/theend.jpg"></iframe></p>"#,
        r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?theme=https://assets.example.test/local--files/scp-3922/external.png"></iframe></p>"#,
        r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?next=https://scp-wiki.wdfiles.com/lily-s-proposal"></iframe></p>"#,
    )
    .to_owned();
    let mut styles: Vec<String> = vec![];

    RenderService::localize_wikidot_render_output_file_urls(
        &mut body,
        &mut styles,
        Some(&site),
        &config,
    );

    assert_eq!(
        body,
        concat!(
            r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?priority=3&theme=https://scp-wiki.wjfiles.localhost/local--code/theme%3Abasalt/1&css={$css}" style="display: none"></iframe></p>"#,
            r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?theme=https://scp-wiki.wjfiles.localhost/local--files/scp-3922/theend.jpg"></iframe></p>"#,
            r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?theme=https://assets.example.test/local--files/scp-3922/external.png"></iframe></p>"#,
            r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?next=https://scp-wiki.wdfiles.com/lily-s-proposal"></iframe></p>"#,
        ),
    );
}

#[test]
fn leaves_urls_nested_in_other_attribute_values_as_authored() {
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();

    // A translated site's theme link: the reference keeps the
    // theme_url value as authored instead of pointing it at the
    // current site's file host. An image proxy's fname parameter is
    // likewise part of the proxy URL, not a file reference of its own.
    let mut site = wikidot_site("scp-wiki-cn", Some("scp-wiki-cn.wikidot.com"));
    site.locale = "zh".to_owned();
    let mut body = concat!(
        r#"<p><a href="/scp-8980?theme_url=https://scp-wiki.wikidot.com/local--files/scp-8980/modeL.css">light</a></p>"#,
        r#"<p><img alt="midautom.png" class="image" src="https://img1.daumcdn.net/thumb/R1280x0/?scode=mtistory2&fname=https://scpko.wdfiles.com/local--files/midnight-club-hub/midautom.png" width="60px"></p>"#,
    )
    .to_owned();
    let mut styles: Vec<String> = vec![];
    RenderService::localize_wikidot_render_output_file_urls(
        &mut body,
        &mut styles,
        Some(&site),
        &config,
    );
    assert_eq!(
        body,
        concat!(
            r#"<p><a href="/scp-8980?theme_url=https://scp-wiki.wikidot.com/local--files/scp-8980/modeL.css">light</a></p>"#,
            r#"<p><img alt="midautom.png" class="image" src="https://img1.daumcdn.net/thumb/R1280x0/?scode=mtistory2&fname=https://scpko.wdfiles.com/local--files/midnight-club-hub/midautom.png" width="60px"></p>"#,
        ),
    );

    // A gallery image's alt text defaults to the file URL. It is
    // display text, not a link, and the reference leaves it as
    // authored even though the src localizes.
    let site = wikidot_site("scpko", Some("scpko.wikidot.com"));
    let mut body = r#"<p><img alt="http://scp-kr.wdfiles.com/local--files/scp-cb/doc714.jpg" src="http://scp-kr.wdfiles.com/local--files/scp-cb/doc714.jpg"></p>"#.to_owned();
    let mut styles: Vec<String> = vec![];
    RenderService::localize_wikidot_render_output_file_urls(
        &mut body,
        &mut styles,
        Some(&site),
        &config,
    );
    assert_eq!(
        body,
        r#"<p><img alt="http://scp-kr.wdfiles.com/local--files/scp-cb/doc714.jpg" src="https://scpko.wjfiles.localhost/local--files/scp-cb/doc714.jpg"></p>"#,
    );
}

#[test]
fn localizes_query_param_file_urls_outside_attribute_values() {
    let site = wikidot_site("scp-wiki", None);
    let config = Config::integration_testing();

    // A file URL given as a bare parameter, as in wikitext or prose,
    // is not nested in an attribute value and keeps localizing.
    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(
            "[[include component:x |audio-file=https://scp-wiki.wdfiles.com/local--files/a/b.mp3]]",
            Some(&site),
            &config,
        ),
        "[[include component:x |audio-file=https://scp-wiki.wjfiles.com/local--files/a/b.mp3]]",
    );

    // The same holds when the only earlier quote belongs to an
    // earlier tag, so the parameter is still in prose, not inside
    // that tag's attribute value.
    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(
            "<p><img src=\"dot.png\"></p>\n|audio-file=https://scp-wiki.wdfiles.com/local--files/a/b.mp3",
            Some(&site),
            &config,
        ),
        "<p><img src=\"dot.png\"></p>\n|audio-file=https://scp-wiki.wjfiles.com/local--files/a/b.mp3",
    );
}

#[test]
fn localizes_entity_quoted_urls_in_style_attributes() {
    let site = wikidot_site("scp-wiki", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let mut body = concat!(
        r#"<div class="masthead" style="--_img: url(&#39;https://scp-wiki.wdfiles.com/local--files/theme%3Aredtape/scp_trans.png&#39;)">"#,
        r#"<div class="masthead" style="--_img: url(&#39;https://www.wdfiles.com/local--files/files/wikidot_logo_100x30.png&#39;)">"#,
    )
    .to_owned();
    let mut styles: Vec<String> = vec![];

    RenderService::localize_wikidot_render_output_file_urls(
        &mut body,
        &mut styles,
        Some(&site),
        &config,
    );

    assert_eq!(
        body,
        concat!(
            r#"<div class="masthead" style="--_img: url(&#39;https://scp-wiki.wjfiles.localhost/local--files/theme%3Aredtape/scp_trans.png&#39;)">"#,
            r#"<div class="masthead" style="--_img: url(&#39;https://www.wdfiles.com/local--files/files/wikidot_logo_100x30.png&#39;)">"#,
        ),
    );
}

#[test]
fn keeps_displayed_code_asset_references_literal() {
    let site = wikidot_site("scp-wiki", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let mut body = r#"<span class="hl-identifier">url(&#39;https://scp-wiki.wdfiles.com/local--files/theme%3Aflopstyle-dark/wl_border.png&#39;)</span>"#
        .to_owned();
    let mut styles: Vec<String> = vec![];

    RenderService::localize_wikidot_render_output_file_urls(
        &mut body,
        &mut styles,
        Some(&site),
        &config,
    );

    assert_eq!(
        body,
        r#"<span class="hl-identifier">url(&#39;https://scp-wiki.wdfiles.com/local--files/theme%3Aflopstyle-dark/wl_border.png&#39;)</span>"#,
    );
}

#[test]
fn sends_cross_site_wikidot_attachments_directly_to_the_file_host() {
    let site = wikidot_site(
        "scp-wiki-en-corpus-scp9506-slice-v2",
        Some("scp-wiki.wikidot.com"),
    );
    let config = Config::integration_testing();
    let html = concat!(
        r#"<img src="https://wanderers-library.wikidot.com/local--files/the-page/image.png">"#,
        r#"<img src="https://wanderers-library.wikidot.com/local--code/theme:basalt/1">"#,
        r#"<style>:root{--logo:url(http://wanderers-library.wikidot.com/local--files/the-page/image.png)}</style>"#,
        r#"<style>@import url(http://wanderers-library.wikidot.com/local--code/the-page/1)</style>"#,
        r#"<img src="https://example.com/local--files/scp-9506/NFSI.png">"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config,),
        concat!(
            r#"<img src="https://wanderers-library.wdfiles.com/local--files/the-page/image.png">"#,
            r#"<img src="https://wanderers-library.wikidot.com/local--code/theme:basalt/1">"#,
            r#"<style>:root{--logo:url(https://wanderers-library.wdfiles.com/local--files/the-page/image.png)}</style>"#,
            r#"<style>@import url(http://wanderers-library.wikidot.com/local--code/the-page/1)</style>"#,
            r#"<img src="https://example.com/local--files/scp-9506/NFSI.png">"#,
        ),
    );
    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, None, &config),
        html,
    );
}

#[test]
fn code_block_compatibility_preserves_external_css_dependencies() {
    let mut site = wikidot_site(
        "scp-wiki-cn-corpus-scp9506-translation-seed",
        Some("scp-wiki-cn.wikidot.com"),
    );
    site.locale = "cn".to_owned();
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let css = concat!(
        "@import url('https://cdn.scpwiki.com/theme/en/basalt/normalize-min.css');\n",
        "@import url('https://fonts.googleapis.com/css2?family=Sofia+Sans:ital,wght@0,100;0,200;1,900&display=swap');\n",
        "@import url('https://fonts.bunny.net/css2?family=Sofia+Sans:wght@400;900&display=swap');\n",
        "@import url(\"https://scp-wiki-cn-corpus-scp9506-translation-seed.wjfiles.localhost/local--code/theme:basalt/1\");\n",
        "@font-face { src: url('https://cdn.jsdelivr.net/font.woff2') format('woff2'); }\n",
        ".arbitrary { background: url(https://assets.example.test/image.png?size=2x); }\n",
        ".protocol-relative { background: url('//static.example.test/image.svg#icon'); }\n",
        ":root { --logo: url('http://scp-wiki.wikidot.com/local--files/scp-9506/NFSI.png'); }\n",
    );

    let restored = RenderService::restore_wikidot_code_block_compatibility(
        css,
        Some(&site),
        &config,
    );

    let expected = concat!(
        "@import url('https://cdn.scpwiki.com/theme/en/basalt/normalize-min.css');\n",
        "@import url('https://fonts.googleapis.com/css2?family=Sofia+Sans:ital,wght@0,100;0,200;1,900&display=swap');\n",
        "@import url('https://fonts.bunny.net/css2?family=Sofia+Sans:wght@400;900&display=swap');\n",
        "@import url(\"https://scp-wiki-cn-corpus-scp9506-translation-seed.wjfiles.localhost/local--code/theme:basalt/1\");\n",
        "@font-face { src: url('https://cdn.jsdelivr.net/font.woff2') format('woff2'); }\n",
        ".arbitrary { background: url(https://assets.example.test/image.png?size=2x); }\n",
        ".protocol-relative { background: url('//static.example.test/image.svg#icon'); }\n",
        ":root { --logo: url('https://scp-wiki-cn-corpus-scp9506-translation-seed.wjfiles.localhost/local--files/scp-9506/NFSI.png'); }\n",
    );
    assert_eq!(restored, expected);
}

#[test]
fn localize_leaves_displayed_code_block_file_urls_literal() {
    // B17: live Wikidot shows [[code]] contents exactly as written, so the
    // rendered code regions must not be localized even though the same URL
    // forms outside them are.
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<p><img src="http://scp-wiki.wdfiles.com/local--files/theme:x/a.png"></p>"#,
        r#"<div class="code">"#,
        "\n<pre><code>.a { background: url(http://scp-wiki.wdfiles.com/local--files/theme:x/a.png); } ",
        r#"http://scp-wiki.wikidot.com/local--code/theme:y/1?theme_url=http://scp-wiki.wdfiles.com/local--files/t/z.css</code></pre></div>"#,
        r#"<div class="code">"#,
        "\n<div class=\"hl-main\">\n<pre>",
        r#"<span class="hl-code"> url(http://scp-wiki.wdfiles.com/local--files/theme:x/a.png)</span>"#,
        "</pre></div>\n</div>",
        r#"<div class="code"><pre><code>[[div style=&quot;background: url(https://kaktuskontainer.wdfiles.com/local--files/format-hell/scp_trans.png)&quot;]]</code></pre></div>"#,
        r#"<wj-code class="wj-code wj-language-css"><pre><code>.a { background: url(http://scp-wiki.wdfiles.com/local--files/theme:x/a.png); }</code></pre></wj-code>"#,
        r#"<p><img src="http://scp-wiki.wdfiles.com/local--files/theme:x/a.png"></p>"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        concat!(
            r#"<p><img src="https://scp-wiki-en-corpus.wjfiles.localhost/local--files/theme:x/a.png"></p>"#,
            r#"<div class="code">"#,
            "\n<pre><code>.a { background: url(http://scp-wiki.wdfiles.com/local--files/theme:x/a.png); } ",
            r#"http://scp-wiki.wikidot.com/local--code/theme:y/1?theme_url=http://scp-wiki.wdfiles.com/local--files/t/z.css</code></pre></div>"#,
            r#"<div class="code">"#,
            "\n<div class=\"hl-main\">\n<pre>",
            r#"<span class="hl-code"> url(http://scp-wiki.wdfiles.com/local--files/theme:x/a.png)</span>"#,
            "</pre></div>\n</div>",
            r#"<div class="code"><pre><code>[[div style=&quot;background: url(https://kaktuskontainer.wdfiles.com/local--files/format-hell/scp_trans.png)&quot;]]</code></pre></div>"#,
            r#"<wj-code class="wj-code wj-language-css"><pre><code>.a { background: url(http://scp-wiki.wdfiles.com/local--files/theme:x/a.png); }</code></pre></wj-code>"#,
            r#"<p><img src="https://scp-wiki-en-corpus.wjfiles.localhost/local--files/theme:x/a.png"></p>"#,
        ),
    );
}

#[test]
fn localize_leaves_raw_text_span_file_urls_literal() {
    // @@ raw text renders as a pre-wrap span holding one literal text node;
    // an = or ? before a file URL inside it is example text, not a link.
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<p><span style="white-space: pre-wrap;">|audio-file=https://scp-wiki.wikidot.com/local--files/component:x/PartyTime.mp3</span></p>"#,
        r#"<p><img src="http://scp-wiki.wdfiles.com/local--files/theme:x/a.png"></p>"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        concat!(
            r#"<p><span style="white-space: pre-wrap;">|audio-file=https://scp-wiki.wikidot.com/local--files/component:x/PartyTime.mp3</span></p>"#,
            r#"<p><img src="https://scp-wiki-en-corpus.wjfiles.localhost/local--files/theme:x/a.png"></p>"#,
        ),
    );
}

#[test]
fn localize_resumes_after_a_code_block_region_ends() {
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<div class="code"><div class="hl-main"><pre>"#,
        r#"<span class="hl-code">url(http://scp-wiki.wdfiles.com/local--files/a/b.png)</span>"#,
        "</pre></div></div>",
        r#"<div style="background: url(http://scp-wiki.wdfiles.com/local--files/a/b.png)"></div>"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        concat!(
            r#"<div class="code"><div class="hl-main"><pre>"#,
            r#"<span class="hl-code">url(http://scp-wiki.wdfiles.com/local--files/a/b.png)</span>"#,
            "</pre></div></div>",
            r#"<div style="background: url(https://scp-wiki-en-corpus.wjfiles.localhost/local--files/a/b.png)"></div>"#,
        ),
    );
}

#[test]
fn localize_returns_page_unchanged_when_only_displayed_code_holds_file_urls() {
    // B17: when every localizable URL sits inside a displayed code block,
    // no segment outside it rewrites, so the page comes back as written.
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<div class="code"><pre><code>"#,
        r#".a { background: url(http://scp-wiki.wdfiles.com/local--files/theme:x/a.png); }"#,
        r#"</code></pre></div>"#,
    );

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        html,
    );
}

#[test]
fn localize_rewrites_urls_in_a_div_with_a_valueless_class_attribute() {
    // A class attribute with no = value cannot name the code class, so the
    // div is ordinary content and its file URLs still localize.
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = r#"<div class><img src="http://scp-wiki.wdfiles.com/local--files/theme:x/a.png"></div>"#;

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        r#"<div class><img src="https://scp-wiki-en-corpus.wjfiles.localhost/local--files/theme:x/a.png"></div>"#,
    );
}

#[test]
fn localize_rewrites_urls_in_a_div_with_an_unquoted_class_value() {
    // An unquoted class value is not the rendered code-block form, so the
    // div is ordinary content and its file URLs still localize.
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = r#"<div class=code><img src="http://scp-wiki.wdfiles.com/local--files/theme:x/a.png"></div>"#;

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        r#"<div class=code><img src="https://scp-wiki-en-corpus.wjfiles.localhost/local--files/theme:x/a.png"></div>"#,
    );
}

#[test]
fn localize_rewrites_urls_after_a_div_with_an_unterminated_class_value() {
    // A class value whose quote never closes cannot name the code class,
    // so nothing here is a displayed code block.
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = r#"<div class="code><img src="http://scp-wiki.wdfiles.com/local--files/theme:x/a.png">"#;

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        r#"<div class="code><img src="https://scp-wiki-en-corpus.wjfiles.localhost/local--files/theme:x/a.png">"#,
    );
}

#[test]
fn localize_rewrites_urls_in_a_div_with_only_a_data_class_attribute() {
    // The class in data-class is part of a longer attribute name, not the
    // class attribute, so the div is ordinary content.
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = r#"<div data-class="code"><img src="http://scp-wiki.wdfiles.com/local--files/theme:x/a.png"></div>"#;

    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        r#"<div data-class="code"><img src="https://scp-wiki-en-corpus.wjfiles.localhost/local--files/theme:x/a.png"></div>"#,
    );
}

#[test]
fn render_compatibility_restore_leaves_displayed_code_block_urls_literal() {
    let site = wikidot_site("scp-wiki-en-corpus", Some("scp-wiki.wikidot.com"));
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = concat!(
        r#"<div class="code"><pre><code>.a { background: url(http://scp-wiki.wdfiles.com/local--files/theme:x/a.png); }</code></pre></div>"#,
        r#"<p><img src="http://scp-wiki.wdfiles.com/local--files/theme:x/a.png"></p>"#,
    );

    assert_eq!(
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            html,
            Some(&site),
            &config,
            true,
            &[],
        ),
        concat!(
            r#"<div class="code"><pre><code>.a { background: url(http://scp-wiki.wdfiles.com/local--files/theme:x/a.png); }</code></pre></div>"#,
            r#"<p><img src="https://scp-wiki-en-corpus.wjfiles.localhost/local--files/theme:x/a.png"></p>"#,
        ),
    );
}

#[test]
fn color_span_bodies_render_nested_inline_syntax_like_wikidot() {
    for (case, source, expected) in [
        (
            "color-sup-italic",
            "##red|^^//a//^^##",
            r#"<span style="color: red"><sup><em>a</em></sup></span>"#,
        ),
        (
            "color-sup-plain",
            "##red|a ^^up^^ b##",
            r#"<span style="color: red">a <sup>up</sup> b</span>"#,
        ),
        (
            "color-sub",
            "##red|a ,,down,, b##",
            r#"<span style="color: red">a <sub>down</sub> b</span>"#,
        ),
        (
            "color-strike",
            "##red|a --gone-- b##",
            r#"<span style="color: red">a <span style="text-decoration: line-through;">gone</span> b</span>"#,
        ),
        (
            "color-mono",
            "##red|a {{mono}} b##",
            r#"<span style="color: red">a <tt>mono</tt> b</span>"#,
        ),
        (
            "color-size",
            "##red|a [[size 80%]]small[[/size]] b##",
            r#"<span style="color: red">a <span style="font-size:80%;">small</span> b</span>"#,
        ),
        (
            "color-link-triple",
            "##red|a [[[scp-173]]] b##",
            r#"<span style="color: red">a <a href="/scp-173">scp-173</a> b</span>"#,
        ),
        (
            "color-italic",
            "##red|a //it// b##",
            r#"<span style="color: red">a <em>it</em> b</span>"#,
        ),
        (
            "color-span-bold",
            "##white|a **bold** c##",
            r#"<span style="color: white">a <strong>bold</strong> c</span>"#,
        ),
    ] {
        assert_eq!(
            render_wikidot_inline_markup_after_protection(&format!("{source}\n\nz")),
            format!("<p>{expected}</p><p>z</p>"),
            "{case}",
        );
    }

    for (case, source, color) in [
        (
            "color-span-footnote-plain",
            "##white|a b[[footnote]]note text[[/footnote]] c##",
            "white",
        ),
        (
            "color-span-footnote-bold",
            "##white|a b[[footnote]]**Bold:** note text[[/footnote]] c##",
            "white",
        ),
        (
            "color-hex-footnote",
            "##ff0000|a b[[footnote]]n[[/footnote]] c##",
            "#ff0000",
        ),
    ] {
        let html =
            render_wikidot_inline_markup_after_protection(&format!("{source}\n\nz"));
        assert!(
            html.starts_with(&format!(
                r#"<p><span style="color: {color}">a b<sup class="footnoteref">"#
            )),
            "{case}: {html}",
        );
        assert!(
            html.contains("</sup> c</span></p><p>z</p>"),
            "{case}: {html}"
        );
        assert!(
            html.contains(r#"<div class="footnotes-footer">"#),
            "{case}: {html}"
        );
        assert!(!html.contains("[[footnote]]"), "{case}: {html}");
    }
}

#[test]
fn color_span_bodies_with_raw_markers_keep_each_span_closed() {
    let html = render_wikidot_inline_markup_after_protection(concat!(
        "it's me, ##transparent|@@@@@@@@@@##. Good thing.\n",
        "\n",
        "**Agent:** ##transparent|@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@##!\n",
    ));

    assert!(!html.contains("WIKIJUMP"), "{html}");
    assert_eq!(
        html.matches(r#"<span style="color: transparent">"#).count(),
        2
    );
    assert!(html.contains("</span>. Good thing.</p>"), "{html}");
    assert!(html.contains("</span>!</p>"), "{html}");
}

#[test]
fn color_span_raw_body_renders_as_raw_span_not_literal_markers() {
    let html = render_wikidot_inline_markup_after_protection("##red|@@hello@@##\n");

    assert!(html.contains("white-space: pre-wrap"), "{html}");
    assert!(html.contains("hello"), "{html}");
    assert!(!html.contains("@@hello@@"), "{html}");
}

fn render_wikidot_inline_markup_after_protection(wikitext: &str) -> String {
    let page_info = fallback_test_page_info("color-span", "Color Span");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let outer = RenderService::prepare_outer_render_wikitext(
        super::super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(wikitext),
            wikidot_compat_text: CompatTextFragments::new(wikitext),
            wikitext: wikitext.to_owned(),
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
    let tokens = ftml::tokenize(&inner.wikitext);
    let (tree, _errors) = ftml::parse(&tokens, &page_info, &settings).into();
    let html = HtmlRender.render(&tree, &page_info, &settings).body;
    inner.protection.restore(|protection| {
        let html = protection.compat_html().restore(&html);
        protection.compat_text().restore(&html)
    })
}

#[test]
fn div_heads_with_arguments_ignore_trailing_spaces_before_the_line_break() {
    let page_info = fallback_test_page_info("div-head-space", "Div head space");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

    for original in [
        "[[div class=\"a\"]]  \nA\n[[/div]]\n\nz",
        "[[div style=\"border: solid 2px #000000;\"]] \nA\n[[/div]]\n\nz",
        "[[div class=\"a\"]] \n\nA\n\n[[/div]]\n\nz",
    ] {
        let mut wikitext = original.to_owned();
        ftml::preprocess_for_layout(&mut wikitext, settings.layout);
        let tokens = ftml::tokenize(&wikitext);
        let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
        assert!(errors.is_empty(), "{original}: {errors:?}");

        let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
        assert!(rendered.starts_with("<div "), "{original}: {rendered}");
        assert!(!rendered.contains("[["), "{original}: {rendered}");
        assert!(!rendered.contains("[[/div]]"), "{original}: {rendered}");
    }
}

#[test]
fn localizes_scp_wiki_theme_code_url_to_the_scp_wiki_mirror_for_a_local_custom_domain_site()
 {
    let mut site = wikidot_site("scp-jp", Some("scp-jp.localhost"));
    site.locale = "ja".to_owned();
    site.from_wikidot = false;
    let mut config = Config::integration_testing();
    config.files_domain = ".wjfiles.localhost".to_owned();
    config.files_domain_no_dot = "wjfiles.localhost".to_owned();
    let html = r#"<style>@import url('https://scp-wiki.wdfiles.com/local--code/theme%3Ajust-girly-things/1');</style>"#;
    assert_eq!(
        RenderService::localize_wikidot_local_file_urls(html, Some(&site), &config),
        r#"<style>@import url('https://scp-wiki.wjfiles.localhost/local--code/theme%3Ajust-girly-things/1');</style>"#,
    );
}

#[test]
fn bold_color_span_renders_nested_size_block() {
    let html = render_wikidot_page_body_with_compat_restore(
        "**##hotpink|[[size x-large]]Homepage[[/size]]##**\n",
    );
    assert!(html.contains(r##"<strong><span style="color: hotpink"><span style="font-size:x-large;">Homepage</span></span></strong>"##), "{html}");
}

#[test]
fn bold_color_protection_does_not_swallow_raw_spans() {
    let html =
        render_wikidot_page_body_with_compat_restore("{{**##c8c7ff|@@--@@title##**}}");
    assert!(!html.contains("@@"), "{html}");
    assert!(
        html.contains("<span style=\"white-space: pre-wrap;\">--</span>title"),
        "{html}",
    );
    assert!(
        !html.contains(WIKIDOT_INLINE_HTML_SENTINEL_PREFIX),
        "{html}",
    );

    let html = render_wikidot_page_body_with_compat_restore("**__@@--@@__**");
    assert!(!html.contains("@@"), "{html}");
    assert!(
        html.contains("<span style=\"white-space: pre-wrap;\">--</span>"),
        "{html}",
    );
    assert!(
        !html.contains(WIKIDOT_INLINE_HTML_SENTINEL_PREFIX),
        "{html}",
    );
}

#[test]
fn functional_color_spans_render() {
    let html = render_wikidot_page_body_with_compat_restore(
        "**##var(--c-keyword)|[[include##**",
    );
    assert_eq!(
        html.trim_end(),
        r#"<p><strong><span style="color: var(--c-keyword)">[[include</span></strong></p>"#,
    );

    // The full first listing line of theme:inkblot-jp, verbatim.
    let html = render_wikidot_page_body_with_compat_restore(
        "**##var(--c-keyword)|[[include##** ##var(--c-symbol)|:scp-wiki:theme:inkblot## ##var(--c-builtin)|accent##**##var(--c-keyword)|=##**##var(--c-string)|transparent##**##var(--c-keyword)|]]##**",
    );
    assert_eq!(
        html.trim_end(),
        concat!(
            r#"<p><strong><span style="color: var(--c-keyword)">[[include</span></strong> "#,
            r#"<span style="color: var(--c-symbol)">:scp-wiki:theme:inkblot</span> "#,
            r#"<span style="color: var(--c-builtin)">accent</span>"#,
            r#"<strong><span style="color: var(--c-keyword)">=</span></strong>"#,
            r#"<span style="color: var(--c-string)">transparent</span>"#,
            r#"<strong><span style="color: var(--c-keyword)">]]</span></strong></p>"#,
        ),
    );

    // Crossed bold close inside the span, and a raw exhibit as the body.
    let html = render_wikidot_page_body_with_compat_restore(
        "**##var(--c-keyword)|[[/module]]##**",
    );
    assert_eq!(
        html.trim_end(),
        r#"<p><strong><span style="color: var(--c-keyword)">[[/module]]</span></strong></p>"#,
    );
    let html = render_wikidot_page_body_with_compat_restore(
        "**##var(--c-keyword)|@@[[/div]]@@##**",
    );
    assert_eq!(
        html.trim_end(),
        concat!(
            r#"<p><strong><span style="color: var(--c-keyword)">"#,
            r#"<span style="white-space: pre-wrap;">[[/div]]</span></span></strong></p>"#,
        ),
    );

    // Plain (non-bold) functional spans, including rgb() and var()
    // fallback descriptors.
    let html = render_wikidot_page_body_with_compat_restore(
        "##var(--c-keyword)|token## ##rgb(255, 0, 0)|x## ##var(--missing, red)|y##",
    );
    assert_eq!(
        html.trim_end(),
        concat!(
            r#"<p><span style="color: var(--c-keyword)">token</span> "#,
            r#"<span style="color: rgb(255, 0, 0)">x</span> "#,
            r#"<span style="color: var(--missing, red)">y</span></p>"#,
        ),
    );
}

#[test]
fn functional_color_spans_reject_unsupported_descriptors() {
    // Forms Wikidot leaves literal: an hsl() descriptor
    // (rejected by the Wikidot color rule's descriptor charset), and an
    // empty body.
    // The empty-body form stays literal, but its -- is rewritten by
    // the dash rule, exactly as bare ftml renders it.
    for (source, literal) in [
        ("##hsl(120, 50%, 25%)|x##", "##hsl(120, 50%, 25%)|x##"),
        ("##var(--x)|##", "##var(&#8212;x)|##"),
    ] {
        let html = render_wikidot_page_body_with_compat_restore(source);
        assert!(
            html.contains(literal),
            "expected literal {literal:?} for {source:?}, got {html}",
        );
        assert!(
            !html.contains("color:"),
            "unexpected span for {source:?}: {html}",
        );
    }
}

#[test]
fn unbound_include_variables_render_without_compat_marker_leaks() {
    fn render(wikitext: &str) -> String {
        let page_info = fallback_test_page_info("unbound-vars", "Unbound Vars");
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let outer = RenderService::prepare_outer_render_wikitext(
            super::super::ExpandedRenderWikitext {
                theme_previewer_blank: false,
                theme_previewer_url: None,
                wikidot_compat_html: CompatHtmlFragments::new(wikitext),
                wikidot_compat_text: CompatTextFragments::new(wikitext),
                wikitext: wikitext.to_owned(),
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
        let tokens = ftml::tokenize(&inner.wikitext);
        let (mut tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        crate::services::render::compat::link_targets::restore_compat_text_in_link_targets(
            &mut tree,
            inner.protection.compat_text(),
        );
        let html = HtmlRender.render(&tree, &page_info, &settings).body;
        inner.protection.restore(|protection| {
            let html = protection.compat_html().restore(&html);
            protection.compat_text().restore(&html)
        })
    }

    let cases = [
        (r#"[[a href="{$l}"]]x[[/a]]"#, r#"<a href="l">x</a>"#),
        (
            r#"[[a class="{$url}" href="{$url}"]]x[[/a]]"#,
            r#"<a class="{$url}" href="url">x</a>"#,
        ),
        (
            concat!(
                "[[div_ class=\"anom-bar-container {$american}\"]]\n",
                "++* [[[{$authorpage}|]]]\n",
                "[[/div]]\n",
            ),
            r#"<div class="anom-bar-container {$american}">"#,
        ),
        ("##{$color}|text##", "##{$color}|text##"),
        (
            "**##var(--c-keyword)||####var(--c-builtin)|containment##**",
            "containment",
        ),
    ];

    for (source, expected) in cases {
        let html = render(source);
        assert!(html.contains(expected), "source={source:?} html={html}");
        assert!(
            !html
                .to_ascii_uppercase()
                .contains(COMPAT_TEXT_MARKER_PREFIX),
            "marker leak for source={source:?}: {html}"
        );
    }

    let div_html = render(concat!(
        "[[div_ class=\"anom-bar-container {$american}\"]]\n",
        "++* [[[{$authorpage}|]]]\n",
        "[[/div]]\n",
    ));
    assert!(
        div_html.contains(r#"<a href="/authorpage">authorpage</a>"#),
        "{div_html}"
    );
}

#[test]
fn color_spans_adjacent_to_emails_do_not_reverse_compat_markers() {
    fn render(wikitext: &str) -> String {
        let page_info = fallback_test_page_info("email-color", "Email Color");
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let outer = RenderService::prepare_outer_render_wikitext(
            super::super::ExpandedRenderWikitext {
                theme_previewer_blank: false,
                theme_previewer_url: None,
                wikidot_compat_html: CompatHtmlFragments::new(wikitext),
                wikidot_compat_text: CompatTextFragments::new(wikitext),
                wikitext: wikitext.to_owned(),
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
        let parsed = crate::services::render::ftml_render::ParsedFtmlRender::parse(
            inner, &page_info, &settings, None,
        );
        let html = HtmlRender.render(&parsed.tree, &page_info, &settings).body;
        parsed.prepared.protection.restore(|protection| {
            let html = protection.compat_html().restore(&html);
            protection.compat_text().restore(&html)
        })
    }

    for (source, expected) in [
        (
            "##red|a@b.c##",
            r#"<span style="color: red"><span class="wiki-email">c.b|a#c.b|a</span></span>"#,
        ),
        (
            "电子邮件：##black|customerservice@scproducts.scp##",
            r#"<span style="color: black"><span class="wiki-email">pcs.stcudorpcs|ecivresremotsuc#pcs.stcudorpcs|ecivresremotsuc</span></span>"#,
        ),
        (
            "email: ##black|customerservice@scproducts.scp##",
            r#"<span style="color: black"><span class="wiki-email">pcs.stcudorpcs|ecivresremotsuc#pcs.stcudorpcs|ecivresremotsuc</span></span>"#,
        ),
    ] {
        let html = render(source);
        assert!(html.contains(expected), "source={source:?} html={html}");
        let upper = html.to_ascii_uppercase();
        assert!(!upper.contains("WIKIJUMPWIKIDOT"), "leak in {html}");
        assert!(
            !upper.contains("TODIKIWPMUJIKIW"),
            "reversed leak in {html}"
        );
    }
}

#[test]
fn color_spans_render_through_ftml_with_exact_wikidot_styles() {
    for (source, expected) in [
        (
            "##red|a\nb##",
            "<p><span style=\"color: red\">a<br />\nb</span></p>",
        ),
        ("## red|a##", r#"<p><span style="color: red">a</span></p>"#),
        (
            "####53a653|a##",
            r#"<p><span style="color: ##53a653">a</span></p>"#,
        ),
        (
            "##button x|a##",
            r#"<p><span style="color: button x">a</span></p>"#,
        ),
        ("##RED|a##", r#"<p><span style="color: red">a</span></p>"#),
        (
            "##8E2C4D|a##",
            r#"<p><span style="color: #8e2c4d">a</span></p>"#,
        ),
        ("##gray|##", "<p>##gray|##</p>"),
        (
            "**##red|**a##",
            r#"<p><span style="color: red">a</span></p>"#,
        ),
    ] {
        let html = render_wikidot_page_body_with_compat_restore(source);
        assert_eq!(html.trim_end(), expected, "{source:?}");
    }

    let html = render_wikidot_page_body_with_compat_restore("##990011|**A##：B**");
    assert!(!html.contains("</strong></span></strong>"), "{html}");
    assert!(!html.contains("##"), "{html}");
}

#[test]
fn bold_color_spans_keep_nested_inline_markup() {
    let html = render_wikidot_page_body_with_compat_restore(
        "**##red|{{t}} a^^b^^ --c-- http://x.com##**",
    );
    assert_eq!(
        html.trim_end(),
        concat!(
            r#"<p><strong><span style="color: red"><tt>t</tt> a<sup>b</sup> "#,
            r#"<span style="text-decoration: line-through;">c</span> "#,
            r#"<a href="http://x.com">http://x.com</a></span></strong></p>"#,
        ),
    );
}

#[test]
fn bold_color_span_footnotes_keep_their_numbers() {
    let html = render_wikidot_page_body_with_compat_restore(
        "**##red|a[[footnote]]n[[/footnote]]##** b[[footnote]]m[[/footnote]]",
    );
    assert!(!html.contains("[[footnote]]"), "{html}");
    let first = html.find("footnoteref-1").expect("first footnote");
    let second = html.find("footnoteref-2").expect("second footnote");
    assert!(first < second, "{html}");
}

#[test]
fn bold_underline_renders_ftml_underline_span() {
    let html = render_wikidot_page_body_with_compat_restore("**__x__**");
    assert_eq!(
        html.trim_end(),
        r#"<p><strong><span style="text-decoration: underline;">x</span></strong></p>"#,
    );

    let html = render_wikidot_page_body_with_compat_restore("__**A**__ (N) __**B**__");
    assert_eq!(
        html.trim_end(),
        concat!(
            r#"<p><span style="text-decoration: underline;"><strong>A</strong></span> (N) "#,
            r#"<span style="text-decoration: underline;"><strong>B</strong></span></p>"#,
        ),
    );
}

#[test]
fn hash_prefixed_hex_colors_render_around_and_inside_inline_containers() {
    for (source, expected) in [
        (
            "**###FF00ff|name:##** text",
            r#"<p><strong><span style="color: #ff00ff">name:</span></strong> text</p>"#,
        ),
        (
            "###ABC |**a**##",
            r#"<p><span style="color: #abc"><strong>a</strong></span></p>"#,
        ),
        (
            "x## **###fff|a##**",
            r#"<p>x## <strong><span style="color: #fff">a</span></strong></p>"#,
        ),
        (
            "##red|**a**###fff|b##",
            r#"<p><span style="color: red"><strong>a</strong></span>#fff|b##</p>"#,
        ),
        (
            "####fff|**a**##",
            r#"<p><span style="color: ##fff"><strong>a</strong></span></p>"#,
        ),
        (
            "@@###fff|**a**##@@",
            r#"<p><span style="white-space: pre-wrap;">###fff|**a**##</span></p>"#,
        ),
    ] {
        let html = render_wikidot_page_body_with_compat_restore(source);
        assert_eq!(html.trim_end(), expected, "{source:?}");
    }
}

#[test]
fn hash_prefixed_hex_colors_stay_literal_inside_links_and_urls() {
    let colored = r#"<span style="color: #ff0000">x</span>"#;
    for (source, expected) in [
        (
            "https://e.com/a###ff0000|x y##",
            r#"<a href="https://e.com/a###ff0000|x">https://e.com/a###ff0000|x</a> y##"#,
        ),
        (
            "[https://e.com ###ff0000|x##]",
            r#"<a href="https://e.com">###ff0000|x##</a>"#,
        ),
        (
            "[/start ###ff0000|x##]",
            r#"<a href="/start">###ff0000|x##</a>"#,
        ),
        (
            "https://e.com/a ###ff0000|x##",
            &format!(r#"<a href="https://e.com/a">https://e.com/a</a> {colored}"#),
        ),
        (
            "[https://e.com t]###ff0000|x##",
            &format!(r#"<a href="https://e.com">t</a>{colored}"#),
        ),
        (
            r#"[[a href="https://e.com"]]###ff0000|x##[[/a]]"#,
            &format!(r#"<a href="https://e.com">{colored}</a>"#),
        ),
        (
            "xhttps://e.com/a###ff0000|x##",
            &format!("xhttps://e.com/a{colored}"),
        ),
    ] {
        let html = render_wikidot_page_body_with_compat_restore(source);
        assert_eq!(html.trim_end(), format!("<p>{expected}</p>"), "{source:?}");
    }
}

#[test]
fn hash_prefixed_hex_normalization_skips_literal_regions() {
    use super::super::super::compat::color_and_inline_protection::normalize_wikidot_hash_prefixed_hex_colors;

    let page = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    for source in [
        "[[code]]\n###fff|**a**##\n[[/code]]",
        "[[html]]\n###fff|**a**##\n[[/html]]",
        "@@###fff|**a**##@@",
        "[!-- ###fff|**a**## --]",
        "[[span data-color=\"###fff|a##\"]]b[[/span]]",
        "####fff|a##",
        "###ggg|a##",
        "###ffff|a##",
        "##red|a###fff|b##",
        "###fff|a\n\nb##",
    ] {
        let mut wikitext = source.to_owned();
        normalize_wikidot_hash_prefixed_hex_colors(&mut wikitext, &page);
        assert_eq!(wikitext, source);
    }

    let mut wikitext = "**###fff|a##** ###00FF00 |b##".to_owned();
    normalize_wikidot_hash_prefixed_hex_colors(&mut wikitext, &page);
    assert_eq!(wikitext, "**##fff|a##** ##00FF00 |b##");

    let mut inline_only = page.clone();
    inline_only.enable_page_syntax = false;
    let mut wikitext = "###fff|a##".to_owned();
    normalize_wikidot_hash_prefixed_hex_colors(&mut wikitext, &inline_only);
    assert_eq!(wikitext, "###fff|a##");
}
