use super::html_iframe_and_hosted_code::{
    NEUTRALIZED_INTERWIKI_FRAME, NEUTRALIZED_STYLE_FRAME,
};
use super::*;

#[test]
fn wikidot_compatibility_fallback_keeps_arbitrary_html_escaped() {
    let rendered = render_wikidot_fallback_after_generated_compat_restore(
        r#"<div class="pager" data-wikijump-compat-pager="1"><img src=x onerror="alert(1)"></div>"#,
    );

    assert!(rendered.contains("&lt;div"));
    assert!(rendered.contains("&lt;img"));
    assert!(rendered.contains("onerror=&quot;alert(1)&quot;"));
    assert!(!rendered.contains(r#"<div class="pager""#));
    assert!(!rendered.contains("<img"));
    assert!(!rendered.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
}
#[test]
fn wikidot_compatibility_fallback_preserves_code_blocks() {
    let source = concat!(
        "Before\n",
        "[[code type=\"css\"]]\n",
        ".x { color: red; }\n",
        "[[/code]]\n",
        "After\n",
    );

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);

    assert!(html.contains(r#"<div class="wikidot-compat-fallback">"#));
    assert!(html.contains(
        r#"<div class="code"><pre><code>.x { color: red; }</code></pre></div>"#
    ));
    assert!(html.contains("<pre>Before</pre>"));
    assert!(html.contains("<pre>After</pre>"));
    assert!(!html.contains("[[code"));
    assert!(!html.contains("[[/code]]"));
}

#[test]
fn wikidot_compatibility_fallback_preserves_hosted_code_block_metadata() {
    let source = concat!(
        "[[code type=\"css\" name=\"theme\"]]\n",
        ".x { color: red; }\n",
        "[[/code]]\n",
    );

    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        source, None, None, None,
    );

    assert_eq!(
        output.code_blocks,
        [CodeBlock {
            contents: Cow::Borrowed(".x { color: red; }"),
            language: Some(Cow::Borrowed("css")),
            name: Some(Cow::Borrowed("theme")),
            ..CodeBlock::default()
        }],
    );
}

#[test]
fn wikidot_compatibility_fallback_keeps_unclosed_code_literal() {
    let source = concat!("Before\n", "[[code]]\n", ".x { color: red; }\n", "After\n",);

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);

    assert!(html.contains("code"));
    assert!(html.contains("color: red"));
    assert!(!html.contains(r#"<div class="code">"#));
}

fn assert_invalid_code_with_collapsible_fails_closed(source: &str) {
    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        source, None, None, None,
    );

    assert_eq!(
        output.body,
        format!("<div class=\"wikidot-compat-fallback\"><pre>{source}</pre></div>"),
    );
    assert!(output.code_blocks.is_empty());
    assert!(output.html_block_texts.is_empty());
    assert!(!output.body.contains(r#"<div class="code">"#));
    assert!(!output.body.contains(r#"<div class="collapsible-block">"#));
}

#[test]
fn unclosed_code_cannot_activate_contained_collapsible_markers() {
    assert_invalid_code_with_collapsible_fails_closed(concat!(
        "before unclosed\n",
        "[[code]]\n",
        "[[collapsible]]\n",
        "unclosed body\n",
        "[[/collapsible]]\n",
        "after unclosed\n",
    ));
}

#[test]
fn nested_code_cannot_activate_contained_collapsible_markers() {
    assert_invalid_code_with_collapsible_fails_closed(concat!(
        "before nested\n",
        "[[code]]\n",
        "outer body\n",
        "[[code]]\n",
        "[[collapsible]]\n",
        "nested body\n",
        "[[/collapsible]]\n",
        "[[/code]]\n",
        "[[/code]]\n",
        "after nested\n",
    ));
}

#[test]
fn unmatched_code_close_cannot_activate_following_collapsible_markers() {
    assert_invalid_code_with_collapsible_fails_closed(concat!(
        "before unmatched\n",
        "[[/code]]\n",
        "[[collapsible]]\n",
        "unmatched body\n",
        "[[/collapsible]]\n",
        "after unmatched\n",
    ));
}

#[test]
fn malformed_code_open_cannot_activate_contained_collapsible_markers() {
    assert_invalid_code_with_collapsible_fails_closed(concat!(
        "before malformed\n",
        "[[code type=css]]\n",
        "[[collapsible]]\n",
        "malformed body\n",
        "[[/collapsible]]\n",
        "[[/code]]\n",
        "after malformed\n",
    ));
}

#[test]
fn wikidot_compatibility_fallback_preserves_collapsible_code_blocks() {
    let source = concat!(
        "Before\n",
        "[[collapsible show=\"+ open\" hide=\"- close\" folded=\"no\"]]\n",
        "[[code]]\n",
        ".x { color: red; }\n",
        "[[/code]]\n",
        "[[/collapsible]]\n",
        "After\n",
    );

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);

    assert!(html.contains(r#"<div class="collapsible-block">"#));
    assert!(
        html.contains(r#"<div class="collapsible-block-folded" style="display:none">"#)
    );
    assert!(html.contains(r#"<div class="collapsible-block-unfolded">"#));
    assert!(html.contains(r#"<div class="collapsible-block-content">"#));
    assert!(html.contains("+ open"));
    assert!(html.contains("- close"));
    assert!(html.contains(
        r#"<div class="code"><pre><code>.x { color: red; }</code></pre></div>"#
    ));
    assert!(!html.contains("[[collapsible"));
    assert!(!html.contains("[[/collapsible]]"));
}

#[test]
fn wikidot_compatibility_fallback_leaves_quoted_collapsible_literal() {
    let source = concat!(
        "> @@[[collapsible]]@@\n",
        "> quoted body\n",
        "> @@[[/collapsible]]@@\n",
    );

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);

    assert!(html.contains("collapsible"));
    assert!(!html.contains(r#"<div class="collapsible-block">"#));
}

#[test]
fn wikidot_compatibility_fallback_renders_generated_listpages_divs() {
    let source = concat!(
        "[[div class=\"list-pages-box\"]]\n",
        "[[div_]]\n",
        "[[div class=\"list-pages-item\"]]\n",
        "**<span class=\"odate time_123 format_%25e%20%25b%20%25Y%20%25H%3A%25M\">9 Aug 2017 13:06</span> <span style=\"color: green\">+3034</span>**\n",
        "[[/div]]\n",
        "[[/div]]\n",
        "[[/div]]\n",
    );

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);

    assert!(html.contains(r#"<div class="list-pages-box">"#));
    assert!(html.contains(r#"<div><div class="list-pages-item">"#));
    assert!(html.contains(r#"<div class="list-pages-item">"#));
    assert!(html.contains("<strong>"));
    assert!(html.contains(
        r#"<span class="odate time_123 format_%25e%20%25b%20%25Y%20%25H%3A%25M">"#
    ));
    assert!(html.contains(r#"<span style="color: green">+3034</span>"#));
    assert!(html.contains("9 Aug 2017 13:06"));
    assert!(html.contains("+3034"));
    assert!(!html.contains("[[div"));
    assert!(!html.contains("[[/div]]"));
}

#[test]
fn wikidot_compatibility_fallback_strips_visible_comment_blocks() {
    let source = concat!(
        "[[module CSS]]\n",
        ".theme { display: block; }\n",
        "[[/module]]\n",
        "[[div_]]\n",
        "[!--\n",
        "Usage:\n",
        " [[include :scp-wiki:component:interwiki-style\n",
        "| priority=X\n",
        "]]\n",
        "--]\n",
        "Visible body\n",
        "[[/div]]\n",
    );
    let (html, styles) = render_wikidot_css_after_extraction(source, true);

    assert!(html.contains(r#"<div class="wikidot-compat-fallback">"#));
    assert!(html.contains(r#"<div><p>Visible body</p></div>"#));
    assert_eq!(styles, [".theme { display: block; }"]);
    assert!(!html.contains("Usage:"));
    assert!(!html.contains("[[include :scp-wiki:component:interwiki-style"));
    assert!(!html.contains("[!--"));
    assert!(!html.contains("[[div_]]"));
}

#[test]
fn wikidot_compatibility_fallback_renders_page_body_block_markers() {
    let source = concat!(
        "[[=]]\n",
        "Centered body\n",
        "[[/=]]\n",
        "////\n",
        "[[div class=\"city-block\"]]\n",
        "-----\n",
        "[[/div]]\n",
    );

    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        source,
        Some("scp-anthology-2024"),
        Some("scp-wiki"),
        None,
    );

    assert!(output.body.contains(r#"<div style="text-align: center;">"#));
    assert!(output.body.contains("<p>Centered body</p></div>"));
    assert!(output.body.contains("<br>"));
    assert!(
        output
            .body
            .contains(r#"<div class="city-block"><hr></div>"#)
    );
    assert!(output.html_block_texts.is_empty());
    assert!(!output.body.contains("[[=]]"));
    assert!(!output.body.contains("[[/=]]"));
    assert!(!output.body.contains("////"));
    assert!(!output.body.contains("-----"));
}

#[test]
fn wikidot_compatibility_fallback_collects_html_blocks_as_iframes() {
    let source = concat!(
        "[[div_ class=\"audio_iframe INTRO\"]]\n",
        "[[html]]\n",
        "<html>\n",
        "<body><script src=\"https://example.test/audio.js\"></script></body>\n",
        "</html>\n",
        "[[/html]]\n",
        "[[/div]]\n",
    );

    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        source,
        Some("scp-anthology-2024"),
        Some("scp-wiki"),
        None,
    );

    assert_eq!(output.html_block_texts.len(), 1);
    assert_eq!(
        output.html_block_texts[0],
        concat!(
            "\n",
            "<html>\n",
            "<body><script src=\"https://example.test/audio.js\"></script></body>\n",
            "</html>\n",
        ),
    );
    assert!(output.body.contains(r#"<div class="audio_iframe INTRO"><p><iframe src="/scp-anthology-2024/html/1" allowtransparency="true" frameborder="0" class="html-block-iframe"></iframe></p></div>"#));
    assert!(!output.body.contains("&lt;script"));
    assert!(!output.body.contains("[[html]]"));
    assert!(!output.body.contains("[[/html]]"));
}

#[test]
fn wikidot_compatibility_fallback_keeps_preview_html_blocks_literal() {
    let source = "[[html]]\n<b>preview</b>\n[[/html]]";

    let preview = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        source,
        None,
        Some("scp-wiki"),
        None,
    );
    let saved = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        source,
        Some("saved-page"),
        Some("scp-wiki"),
        None,
    );

    assert!(preview.html_block_texts.is_empty());
    assert!(preview.body.contains("[[html]]"), "{}", preview.body);
    assert!(preview.body.contains("&lt;b&gt;preview&lt;/b&gt;"));
    assert!(!preview.body.contains("<iframe"));
    assert_eq!(saved.html_block_texts, vec!["\n<b>preview</b>\n"]);
    assert!(saved.body.contains(r#"src="/saved-page/html/1""#));
}

#[test]
fn wikidot_compatibility_fallback_starts_a_paragraph_at_html_blocks() {
    let source = concat!(
        "raw-math}\n",
        "[[/math]]\n",
        "[[html]]\n",
        "<b>guarded</b>\n",
        "[[/html]]\n",
        "[[/iftags]]\n",
        "visible",
    );

    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        source,
        Some("runtime-case"),
        Some("scp-wiki"),
        None,
    );

    assert_eq!(
        output.body,
        concat!(
            "<div class=\"wikidot-compat-fallback\">",
            "<p>raw-math}\n[[/math]]</p>",
            "<p><iframe src=\"/runtime-case/html/1\" allowtransparency=\"true\" frameborder=\"0\" class=\"html-block-iframe\"></iframe>",
            "[[/iftags]]\n",
            "visible</p>",
            "</div>",
        ),
    );
}

#[test]
fn wikidot_compatibility_fallback_applies_typography_to_recovered_text() {
    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        concat!(
            "raw-comment --] <a href=\"/local--files/runtime-case/file.txt\">visible -- dash</a>\n",
            "[[html]]\n",
            "<b>guarded</b>\n",
            "[[/html]]\n",
        ),
        Some("runtime-case"),
        Some("scp-wiki"),
        None,
    );

    assert!(output.body.contains("raw-comment —]"), "{}", output.body);
    assert!(output.body.contains("visible — dash"), "{}", output.body);
    assert!(
        output
            .body
            .contains(r#"href="/local--files/runtime-case/file.txt""#),
        "{}",
        output.body,
    );
}

#[test]
fn wikidot_compatibility_fallback_keeps_raw_script_and_unclosed_html_literal() {
    let source = concat!(
        "<script>alert(1)</script>\n",
        "[[html]]\n",
        "<span>unfinished</span>\n",
    );

    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        source,
        Some("scp-anthology-2024"),
        Some("scp-wiki"),
        None,
    );

    assert!(output.html_block_texts.is_empty());
    assert!(
        output
            .body
            .contains("&lt;script&gt;alert(1)&lt;/script&gt;")
    );
    assert!(output.body.contains("[[html]]"));
    assert!(
        !output
            .body
            .contains(r#"<iframe src="/scp-anthology-2024/html/1""#)
    );
}

#[test]
fn wikidot_compatibility_fallback_leaves_markers_inside_code_blocks_literal() {
    let source = concat!(
        "[[code]]\n",
        "[[=]]\n",
        "////\n",
        "[[html]]\n",
        "[[/code]]\n",
    );

    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        source,
        Some("scp-anthology-2024"),
        Some("scp-wiki"),
        None,
    );

    assert!(output.html_block_texts.is_empty());
    assert!(output.body.contains("[[=]]"));
    assert!(output.body.contains("////"));
    assert!(output.body.contains("[[html]]"));
    assert!(!output.body.contains(r#"<div style="text-align: center;">"#));
    assert!(
        !output
            .body
            .contains(r#"<iframe src="/scp-anthology-2024/html/1""#)
    );
}

#[test]
fn wikidot_compatibility_fallback_preserves_comments_inside_code_blocks() {
    let source = concat!(
        "[[code]]\n",
        "[!-- kept as code --]\n",
        "[[/code]]\n",
        "[!-- hidden prose --]\n",
        "Visible prose\n",
    );

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);

    assert!(html.contains("[!-- kept as code --]"));
    assert!(html.contains("Visible prose"));
    assert!(!html.contains("hidden prose"));
}

#[test]
fn wikidot_compatibility_fallback_renders_inline_markers() {
    let source = concat!(
        "**##ce005c|I am... I //should// be...##**\n",
        "__10 October 2022__\n",
        "Plain URL http://example.com/a/b stays plain.\n",
    );

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);

    assert!(html.contains(
        r#"<strong><span style="color: #ce005c">I am... I <em>should</em> be...</span></strong>"#
    ));
    assert!(
        html.contains(
            r#"<span style="text-decoration: underline;">10 October 2022</span>"#
        )
    );
    assert!(html.contains("http://example.com/a/b"));
    assert!(!html.contains("##ce005c"));
    assert!(!html.contains("//should//"));
    assert!(!html.contains("__10 October"));
}

#[test]
fn wikidot_compatibility_fallback_scans_dense_inline_markers_once() {
    let mut source = String::from("**");
    for _ in 0..2_000 {
        source.push_str("//x//");
    }
    source.push_str("##not-a-color##");
    for _ in 0..2_000 {
        source.push_str("__y__");
    }

    let html = RenderService::render_wikidot_compat_fallback_inline_markup(&source, None);

    assert_eq!(html.matches("<em>x</em>").count(), 2_000);
    assert_eq!(
        html.matches(r#"<span style="text-decoration: underline;">y</span>"#)
            .count(),
        2_000,
    );
    assert!(html.contains("##not-a-color##"));
}

#[test]
fn wikidot_compatibility_fallback_sanitizes_preserved_inline_tags() {
    let source = concat!(
        "[[collapsible show=\"+ open\" hide=\"- close\"]]\n",
        "**<span class=\"safe\" onclick=\"alert(1)\">safe</span>**\n",
        "**<a href=\"javascript:alert(1)\" title=\"kept\" onmouseover=\"alert(2)\">bad link</a>**\n",
        "**<img src=\"https://example.com/image.png\" alt=\"kept\" onerror=\"alert(3)\">**\n",
        "**<img src=\"data:text/html,<script>alert(4)</script>\">**\n",
        "[[/collapsible]]\n",
    );

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);

    assert!(html.contains(r#"<span class="safe">safe</span>"#));
    assert!(html.contains(r#"<a title="kept">bad link</a>"#));
    assert!(html.contains(r#"<img src="https://example.com/image.png" alt="kept">"#));
    assert!(html.contains("<img>"));
    assert!(!html.contains("onclick"));
    assert!(!html.contains("onmouseover"));
    assert!(!html.contains("onerror"));
    assert!(!html.contains("javascript:alert"));
    assert!(!html.contains("data:text/html"));
    assert!(!html.contains("<script>"));
}

#[test]
fn wikidot_compatibility_fallback_separates_css_modules_and_renders_style_divs() {
    let source = concat!(
        "[[module CSS]]\n",
        ".scp-pride { display: block; }\n",
        "[[/module]]\n",
        "[[div style=\"font-weight: bold; text-align: center;\"]]\n",
        "[https://example.com keep coming]\n",
        "[[/div]]\n",
    );
    let (html, styles) = render_wikidot_css_after_extraction(source, true);

    assert!(
        !html.contains("<style>"),
        "unexpected fallback HTML: {html:?}"
    );
    assert_eq!(styles, [".scp-pride { display: block; }"]);
    assert!(html.contains(r#"<div style="font-weight: bold; text-align: center;">"#));
    assert!(!html.contains("[[module CSS"));
    assert!(!html.contains("[[/module]]"));
    assert!(!html.contains("[[div"));
}

#[test]
fn wikidot_compatibility_fallback_escapes_css_module_style_end_tags() {
    let source = concat!(
        "[[module CSS]]\n",
        "</style><img src=x onerror=alert(1)><style>\n",
        "[[/module]]\n",
        "[[collapsible]]\n",
        "body\n",
        "[[/collapsible]]\n",
    );
    let (html, styles) = render_wikidot_css_after_extraction(source, true);

    assert!(!html.contains("<style>"));
    assert!(styles[0].contains(r"\3C /style>\3C img"));
    assert!(!html.contains("</style><img"));
    assert!(!html.contains("<img src=x"));
}

#[test]
fn wikidot_compatibility_fallback_renders_tabs_size_and_page_images() {
    let source = concat!(
        "[[tabview]]\n",
        "[[tab SCPs]]\n",
        "[[size 75%]]\n",
        "[[=image hippo2.jpg size=\"small\"]]\n",
        "caption [[/size]][[size 75%]] tail\n",
        "[[/size]]\n",
        "[[/tab]]\n",
        "[[/tabview]]\n",
    );

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks_for_context(
            source,
            Some("the-great-hippo"),
            Some("scp-wiki"),
        );

    assert!(html.contains(r#"<div class="yui-navset wikidot-compat-tabview">"#));
    assert!(html.contains(r#"<ul class="yui-nav">"#));
    assert!(html.contains(
        r#"<li class="selected"><a href="javascript:;"><em>SCPs</em></a></li>"#
    ));
    assert!(html.contains(r#"<div style="display: block;">"#));
    assert!(html.contains(r#"<span style="font-size: 75%;">"#));
    assert!(html.contains(r#"<div class="image-container aligncenter">"#));
    assert!(html.contains(
        r#"src="https://scp-wiki.wdfiles.com/local--files/the-great-hippo/hippo2.jpg""#
    ));
    assert!(html.contains(r#"class="image image-size-small""#));
    assert!(!html.contains(r#"<div class="wikidot-compat-tab"><h3>"#));
    assert!(!html.contains("[[tabview"));
    assert!(!html.contains("[[tab"));
    assert!(!html.contains("[[size"));
    assert!(!html.contains("[[=image"));
}

#[test]
fn wikidot_compatibility_fallback_renders_empty_tabview() {
    let html = RenderService::render_wikidot_compatibility_fallback_with_code_blocks(
        "[[tabview]]\n[[/tabview]]\n",
    );
    assert!(html.contains(r#"<div class="yui-navset wikidot-compat-tabview">"#));
    assert!(
        html.contains(
            r#"<ul class="yui-nav"></ul><div class="yui-content"></div></div>"#
        )
    );
    assert!(!html.contains("[[tabview]]"));
    assert!(!html.contains("[[/tabview]]"));
}

#[test]
fn wikidot_compatibility_fallback_renders_raw_space_markers_as_spacers() {
    let html = RenderService::render_wikidot_compatibility_fallback_with_code_blocks(
        "before\n@@ @@\nafter\ninline @@ @@ stays\n",
    );

    assert!(html.contains(r#"<span style="white-space: pre-wrap;"> </span><br>"#));
    assert!(!html.contains("<p>@@ @@</p>"));
    assert!(html.contains("inline @@ @@ stays"));
}

#[test]
fn wikidot_compatibility_fallback_preserves_tabview_bodies_in_hidden_panels() {
    let source = concat!(
        "[[div class=\"closable-tab\"]]\n",
        "[[tabview]]\n",
        "[[tab X]]\n",
        "[[/tab]]\n",
        "[[tab One]]\n",
        "first body\n",
        "[[div id=\"newest\"]]\n",
        "[[/div]]\n",
        "[[/tab]]\n",
        "[[tab Two]]\n",
        "second body\n",
        "[[/tab]]\n",
        "[[/tabview]]\n",
        "[[/div]]\n",
    );

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);

    assert!(html.contains(r#"<div class="closable-tab">"#));
    assert!(html.contains(r#"<div class="yui-navset wikidot-compat-tabview">"#));
    assert!(html.contains(r#"<ul class="yui-nav">"#));
    assert!(
        html.contains(
            r#"<li class="selected"><a href="javascript:;"><em>X</em></a></li>"#
        )
    );
    assert!(html.contains(r#"<li><a href="javascript:;"><em>One</em></a></li>"#));
    assert!(html.contains(r#"<li><a href="javascript:;"><em>Two</em></a></li>"#));
    assert!(html.contains(r#"<div style="display: block;"></div>"#));
    assert!(html.contains(
        r#"<div style="display:none"><p>first body</p><div id="u-newest"></div></div>"#
    ));
    assert!(html.contains(r#"<div style="display:none"><p>second body</p></div>"#));
    assert!(!html.contains(r#"<div class="wikidot-compat-tab"><h3>"#));
    assert!(!html.contains("[[tabview"));
    assert!(!html.contains("[[tab "));
}

#[test]
fn oversized_hard_byte_ceiling_is_explicit_caller_budget_policy() {
    let source = "x".repeat(MAX_FTML_COMPAT_PARSE_BYTES + 1);
    let page_info = fallback_test_page_info("oversized-budget", "Oversized Budget");

    let decision =
        RenderService::wikidot_compatibility_fallback_decision(&source, &page_info);
    let WikidotCompatibilityFallbackDecision::CallerByteBudget {
        expanded_bytes,
        maximum_bytes,
    } = decision
    else {
        panic!("hard ceiling must be a caller byte-budget decision: {decision:?}");
    };
    assert_eq!(expanded_bytes, MAX_FTML_COMPAT_PARSE_BYTES + 1);
    assert_eq!(maximum_bytes, MAX_FTML_COMPAT_PARSE_BYTES);
    assert!(RenderService::should_use_wikidot_compatibility_fallback(
        &source, &page_info
    ));
}
#[test]
fn oversized_fallback_keeps_code_block_file_urls_literal() {
    let site = wikidot_site("scp-wiki", None);
    let config = Config::integration_testing();
    let wikitext = concat!(
        "[[a href=\"https://scp-wiki.wdfiles.com/local--files/a/b.png\"]]\n",
        "[[code]]\n",
        "[[a href=\"https://scp-wiki.wdfiles.com/local--files/a/b.png\"]]\n",
        "[[/code]]\n",
    );
    assert_eq!(
        RenderService::localize_wikidot_fallback_wikitext(wikitext, Some(&site), &config,),
        concat!(
            "[[a href=\"https://scp-wiki.wjfiles.com/local--files/a/b.png\"]]\n",
            "[[code]]\n",
            "[[a href=\"https://scp-wiki.wdfiles.com/local--files/a/b.png\"]]\n",
            "[[/code]]\n",
        ),
    );
}

#[test]
fn oversized_fallback_localizes_whole_text_without_code_blocks() {
    let site = wikidot_site("scp-wiki", None);
    let config = Config::integration_testing();
    let wikitext = "[[a href=\"https://scp-wiki.wdfiles.com/local--files/a/b.png\"]]\n";
    assert_eq!(
        RenderService::localize_wikidot_fallback_wikitext(wikitext, Some(&site), &config,),
        "[[a href=\"https://scp-wiki.wjfiles.com/local--files/a/b.png\"]]\n",
    );
}

#[test]
fn oversized_fallback_localizes_whole_text_when_code_scan_fails() {
    let site = wikidot_site("scp-wiki", None);
    let config = Config::integration_testing();
    let wikitext = concat!(
        "[[code]]\n",
        "[[a href=\"https://scp-wiki.wdfiles.com/local--files/a/b.png\"]]\n",
    );
    assert_eq!(
        RenderService::localize_wikidot_fallback_wikitext(wikitext, Some(&site), &config,),
        concat!(
            "[[code]]\n",
            "[[a href=\"https://scp-wiki.wjfiles.com/local--files/a/b.png\"]]\n",
        ),
    );
}

#[test]
fn oversized_fallback_leaves_text_untouched_without_localizable_urls() {
    let site = wikidot_site("scp-wiki", None);
    let config = Config::integration_testing();
    let wikitext = concat!(
        "plain text\n",
        "[[code]]\n",
        "[[a href=\"https://scp-wiki.wdfiles.com/local--files/a/b.png\"]]\n",
        "[[/code]]",
    );
    let localized =
        RenderService::localize_wikidot_fallback_wikitext(wikitext, Some(&site), &config);
    assert!(matches!(localized, std::borrow::Cow::Borrowed(_)));
    assert_eq!(localized, wikitext);
}

#[test]
fn renders_wikidot_styleframe_embed_in_compat_fallback() {
    let rendered = RenderService::render_wikidot_compatibility_fallback_with_code_blocks(
        concat!(
            "[[embed]]\n",
            r#"<iframe src="//interwiki.scpwiki.com/styleFrame.html?priority=1&theme=https://scp-wiki.wdfiles.com/local--code/theme%3Asunside/1&css={$css}" style="display: none"></iframe>"#,
            "\n[[/embed]]",
        ),
    );

    assert_eq!(
        rendered,
        concat!(
            r#"<div class="wikidot-compat-fallback"><div>"#,
            r#"<iframe src="/-/wikidot-interwiki/styleFrame.html?priority=1&theme=https://scp-wiki.wdfiles.com/local--code/theme%3Asunside/1&css={$css}" style="display: none"></iframe>"#,
            r#"</div></div>"#,
        ),
    );
}

#[test]
fn renders_wikidot_interwiki_embed_in_compat_fallback() {
    let rendered = RenderService::render_wikidot_compatibility_fallback_with_code_blocks(
        concat!(
            "[[embed]]\n",
            r#"<iframe src="//interwiki.scpwiki.com/interwikiFrame.html?lang=en&community=scp&pagename=scp-anthology-2024" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#,
            "\n[[/embed]]",
        ),
    );

    assert_eq!(
        rendered,
        concat!(
            r#"<div class="wikidot-compat-fallback"><div>"#,
            r#"<iframe src="/-/wikidot-interwiki/interwikiFrame.html?lang=en&community=scp&pagename=scp-anthology-2024" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe>"#,
            r#"</div></div>"#,
        ),
    );
}
#[test]
fn wikidot_compatibility_fallback_rewrites_intact_interwiki_html_block() {
    let source = concat!(
        "[[html]]\n",
        r#"<iframe src="//interwiki.scp-jp.org/interwikiFrame.html?lang=jp&community=scp&pagename=%%name%%" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#,
        "\n[[/html]]",
    );

    let output = RenderService::render_wikidot_compatibility_fallback_output_for_context(
        source,
        Some("scp-002"),
        Some("scp-jp"),
        None,
    );

    assert_eq!(output.html_block_texts.len(), 1);
    assert!(output.body.contains(
        r#"src="/-/wikidot-interwiki/interwikiFrame.html?lang=jp&community=scp&pagename=scp-002""#
    ));
    assert!(!output.body.contains("/scp-002/html/1"));
}

#[test]
fn wikidot_compatibility_fallback_keys_nav_html_blocks_to_the_nav_page() {
    let source = format!(
        "[[div class=\"scpnet-interwiki-wrapper interwiki-stylable\"]]\n\
         [[html]]\n{frame}\n[[/html]]\n[[/div]]\n\
         [[html]]\n{style}\n[[/html]]\n\
         [[html]]\n<b>hosted</b>\n[[/html]]\n",
        frame = NEUTRALIZED_INTERWIKI_FRAME,
        style = NEUTRALIZED_STYLE_FRAME,
    );

    let output = RenderService::render_wikidot_compatibility_fallback_output_for_emission(
        &source,
        Some("main"),
        Some("scp-jp"),
        None,
        crate::services::render::service::WikidotHtmlBlockEmission {
            owner_page_slug: Some("nav:side"),
            root_page_slug: Some("main"),
            page_language: Some("ja"),
        },
    );

    assert_eq!(output.html_block_texts.len(), 3);
    assert!(output.body.contains(
        r#"src="/-/wikidot-interwiki/interwikiFrame.html?lang=jp&community=scp&pagename=main""#
    ));
    assert!(
        output
            .body
            .contains(r#"src="/-/wikidot-interwiki/styleFrame.html""#)
    );
    assert!(output.body.contains(r#"src="/nav:side/html/3""#));
    assert!(!output.body.contains("/main/html/"));
    assert!(!output.body.contains("data:text/html"));
}

#[test]
fn leaves_unsupported_embed_literal_in_compat_fallback() {
    let rendered =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(concat!(
            "[[embed]]\n",
            r#"<iframe src="//example.com/widget" style="display: none"></iframe>"#,
            "\n[[/embed]]",
        ));

    assert!(rendered.contains("[[embed]]"));
    assert!(rendered.contains(
        r#"&lt;iframe src="//example.com/widget" style="display: none"&gt;&lt;/iframe&gt;"#
    ));
    assert!(!rendered.contains(r#"<iframe src="//example.com/widget""#));
}
#[test]
fn compatibility_fallback_still_protects_unbound_include_variables() {
    let mut source = "[[div class=\"anom-bar {$american}\"]]body[[/div]]\n".to_owned();
    source.push_str(&"x".repeat(MAX_FTML_COMPAT_PARSE_BYTES));
    let page_info = fallback_test_page_info("fallback-unbound", "Fallback Unbound");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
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

    assert!(outer.compatibility_fallback);
    assert!(outer.wikitext.contains(COMPAT_TEXT_MARKER_PREFIX));
    let restored = outer
        .protection
        .restore(|protection| protection.compat_text().restore(&outer.wikitext));
    assert!(
        restored.contains(r#"class="anom-bar {$american}""#),
        "{restored}"
    );
}

#[test]
fn wikidot_compatibility_fallback_matches_ftml_underline_and_color_output() {
    let source = concat!(
        "**gate**\n",
        "__10 October 2022__\n",
        "##C5000B|That might be the reason.##\n",
        "##RED|named upper##\n",
        "##rgb(10, 12, 14)|rgb value##\n",
        "##dark red|spaced name##\n",
    );
    let fragments = [
        r#"<span style="text-decoration: underline;">10 October 2022</span>"#,
        r#"<span style="color: #c5000b">That might be the reason.</span>"#,
        r#"<span style="color: red">named upper</span>"#,
        r#"<span style="color: rgb(10, 12, 14)">rgb value</span>"#,
        r#"<span style="color: dark red">spaced name</span>"#,
    ];

    let ftml_html = render_wikidot_page_body_with_compat_restore(source);
    let fallback_html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(source);

    for fragment in fragments {
        assert!(ftml_html.contains(fragment), "ftml: {ftml_html}");
        assert!(
            fallback_html.contains(fragment),
            "fallback: {fallback_html}",
        );
    }
    assert!(!fallback_html.contains("<u>"), "{fallback_html}");
    assert!(
        !fallback_html.contains(r#"style="color: #C5000B""#),
        "{fallback_html}",
    );
}

#[test]
fn wikidot_compatibility_fallback_oversized_page_uses_ftml_styles() {
    let mut source = String::new();
    while source.len() <= MAX_FTML_COMPAT_PARSE_BYTES {
        source.push_str("Filler line with **bold** text.\n");
    }
    source.push_str("__10 October 2022__\n");
    source.push_str("##C5000B|That might be the reason.##\n");

    let page_info = fallback_test_page_info("oversized-styles", "Oversized Styles");
    assert!(RenderService::should_use_wikidot_compatibility_fallback(
        &source, &page_info,
    ));

    let html =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(&source);
    assert!(
        html.contains(
            r#"<span style="text-decoration: underline;">10 October 2022</span>"#
        ),
        "oversized fallback underline diverged from ftml",
    );
    assert!(
        html.contains(r#"<span style="color: #c5000b">That might be the reason.</span>"#),
        "oversized fallback color diverged from ftml",
    );
    assert!(!html.contains("<u>"));
    assert!(!html.contains(r#"style="color: #C5000B;"#));
}
