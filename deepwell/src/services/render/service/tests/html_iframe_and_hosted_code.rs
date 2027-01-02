/*
 * services/render/service/tests/html_iframe_and_hosted_code.rs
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

use super::*;
use crate::services::render::resource_handle::DeepwellRenderHandle;
use ftml::data::PageInfo;

pub(super) const NEUTRALIZED_INTERWIKI_FRAME: &str = r#"<iframe src="data:text/html,%3C!doctype%20html%3E%3Chtml%20lang=ja%3E%3Cbody%3E%3C/body%3E%3C/html%3E" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#;
pub(super) const NEUTRALIZED_STYLE_FRAME: &str = r#"<iframe src="data:text/html,%3C!doctype%20html%3E%3Chtml%20lang=ja%3E%3Cbody%3E%3C/body%3E%3C/html%3E" style="display: none"></iframe>"#;

fn render_html_blocks(
    page_info: &PageInfo<'_>,
    html_blocks: &[String],
    owner_slug: Option<&str>,
) -> String {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let source = html_blocks
        .iter()
        .map(|block| format!("[[html]]\n{block}\n[[/html]]"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let tokens = ftml::tokenize(&source);
    let (tree, _errors) = ftml::parse(&tokens, page_info, &settings).into();
    let handle = DeepwellRenderHandle::new(
        None,
        None,
        None,
        None,
        true,
        false,
        owner_slug,
        html_blocks,
    );
    HtmlRender
        .render_with_handle(&tree, page_info, &settings, &handle)
        .body
}

#[test]
fn html_block_with_intact_interwiki_frame_rewrites_to_local_frame() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="//interwiki.scp-jp.org/interwikiFrame.html?lang=jp&community=scp&pagename=%%name%%" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#,
    );

    assert!(rewritten.contains(
        r#"<iframe src="/-/wikidot-interwiki/interwikiFrame.html?lang=jp&amp;community=scp&amp;pagename=replay" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe>"#
    ), "{rewritten}");
    assert!(!rewritten.contains("/replay/html/1"));
    assert!(!rewritten.contains("%%name%%"));
}

#[test]
fn direct_html_iframe_decodes_authored_attribute_entities_once() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="https://example.com/?a=1&amp;b=2&c=3"></iframe>"#,
    );

    assert!(
        rewritten.contains(
            r#"<iframe src="https://example.com/?a=1&amp;b=2&amp;c=3"></iframe>"#
        ),
        "{rewritten}"
    );
    assert!(!rewritten.contains("&amp;amp;"), "{rewritten}");
}

#[test]
fn interwiki_direct_iframe_decodes_authored_query_entities_once() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="//interwiki.scpwiki.com/interwikiFrame.html?lang=en&amp;community=scp" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#,
    );

    assert!(
        rewritten.contains(
            r#"src="/-/wikidot-interwiki/interwikiFrame.html?lang=en&amp;community=scp&amp;"#
        ),
        "{rewritten}"
    );
    assert!(!rewritten.contains("&amp;amp;"), "{rewritten}");
}

#[test]
fn html_block_with_intact_style_frame_rewrites_to_local_frame() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="//interwiki.scp-jp.org/styleFrame.html?priority=0&theme=https://example.test/sigma.min.css" style="display: none"></iframe>"#,
    );

    assert!(rewritten.contains(
        r#"<iframe src="/-/wikidot-interwiki/styleFrame.html?priority=0&amp;theme=https://example.test/sigma.min.css" style="display: none"></iframe>"#
    ), "{rewritten}");
    assert!(!rewritten.contains("/replay/html/1"));
}

#[test]
fn html_block_with_neutralized_interwiki_frame_rebuilds_the_local_frame() {
    let mut page_info = fallback_test_page_info("replay", "Replay");
    page_info.language = Cow::Borrowed("ja");
    let rewritten =
        render_html_blocks(&page_info, &[NEUTRALIZED_INTERWIKI_FRAME.to_owned()], None);

    assert!(rewritten.contains(
        r#"<iframe src="/-/wikidot-interwiki/interwikiFrame.html?lang=jp&amp;community=scp&amp;pagename=replay" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe>"#
    ), "{rewritten}");
    assert!(!rewritten.contains("data:text/html"));
    assert!(!rewritten.contains("/replay/html/1"));
}

#[test]
fn html_block_with_neutralized_style_frame_rebuilds_the_local_frame() {
    let rewritten = rewrite_single_html_block_body(NEUTRALIZED_STYLE_FRAME);

    assert!(rewritten.contains(
        r#"<iframe src="/-/wikidot-interwiki/styleFrame.html" style="display: none"></iframe>"#
    ), "{rewritten}");
    assert!(!rewritten.contains("data:text/html"));
    assert!(!rewritten.contains("/replay/html/1"));
}

#[test]
fn html_block_rewrite_keys_hosted_blocks_to_the_owner_page() {
    let page_info = fallback_test_page_info("main", "Main");
    let html_blocks = vec![
        r#"<iframe src="//interwiki.scpwiki.com/interwikiFrame.html?lang=en&community=scp" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#
            .to_owned(),
        "<b>hosted</b>".to_owned(),
    ];
    let rewritten = render_html_blocks(&page_info, &html_blocks, Some("nav:side"));

    assert!(rewritten.contains("pagename=main"), "{rewritten}");
    assert!(
        rewritten.contains(r#"src="/nav:side/html/2""#),
        "{rewritten}"
    );
    assert!(!rewritten.contains("/main/html/"), "{rewritten}");
}

#[test]
fn html_block_with_unrecognized_attribute_stays_hosted() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="data:text/html,%3Chtml%3E" class="html-block-iframe scpnet-interwiki-frame" onload="alert(1)"></iframe>"#,
    );

    assert!(rewritten.contains(r#"src="/replay/html/1""#));
    assert!(!rewritten.contains("wikidot-interwiki"));
    assert!(!rewritten.contains("onload"));
}

#[test]
fn preview_html_blocks_stay_literal_while_saved_pages_host_them() {
    let source = "[[html]]\n<b>preview</b>\n[[/html]]";
    let page_info = fallback_test_page_info("preview-page", "Preview Page");
    let mut preview_settings =
        WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    preview_settings.enable_html_blocks = false;
    let mut preview_source = source.to_owned();
    ftml::preprocess_for_layout_with_html_blocks(
        &mut preview_source,
        preview_settings.layout,
        preview_settings.enable_html_blocks,
    );
    let preview_tokens = ftml::tokenize(&preview_source);
    let (preview_tree, _) =
        ftml::parse(&preview_tokens, &page_info, &preview_settings).into();
    let preview = HtmlRender
        .render(&preview_tree, &page_info, &preview_settings)
        .body;

    assert!(preview.contains("[[html]]"), "{preview}");
    assert!(preview.contains("&lt;b&gt;preview&lt;/b&gt;"));
    assert!(!preview.contains("<iframe"));

    let mut saved_settings =
        WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    saved_settings.enable_html_blocks = true;
    let mut saved_source = source.to_owned();
    ftml::preprocess_for_layout_with_html_blocks(
        &mut saved_source,
        saved_settings.layout,
        saved_settings.enable_html_blocks,
    );
    let saved_tokens = ftml::tokenize(&saved_source);
    let (saved_tree, _) = ftml::parse(&saved_tokens, &page_info, &saved_settings).into();
    let saved = HtmlRender
        .render(&saved_tree, &page_info, &saved_settings)
        .body;

    assert!(saved.contains("html-block-iframe"), "{saved}");
    assert!(!saved.contains("[[html]]"));
}
fn rewrite_single_html_block_body(html_block: &str) -> String {
    let page_info = fallback_test_page_info("replay", "Replay");
    render_html_blocks(&page_info, &[html_block.to_owned()], None)
}

#[test]
fn direct_html_iframe_with_javascript_src_falls_back_to_hosted_frame() {
    let rewritten =
        rewrite_single_html_block_body(r#"<iframe src="javascript:alert(1)"></iframe>"#);

    assert_eq!(
        rewritten,
        concat!(
            "<p>",
            r#"<iframe src="/replay/html/1" allowtransparency="true" frameborder="0" class="html-block-iframe"></iframe>"#,
            "</p>",
        ),
    );
    assert!(!rewritten.contains("javascript:"));
}

#[test]
fn direct_html_iframe_with_data_src_falls_back_to_hosted_frame() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="data:text/html,<script>alert(1)</script>"></iframe>"#,
    );

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
    assert!(!rewritten.contains("data:text/html"));
}

#[test]
fn direct_html_iframe_with_relative_src_falls_back_to_hosted_frame() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="/local/path" sandbox="allow-scripts allow-same-origin"></iframe>"#,
    );

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
    assert!(!rewritten.contains("allow-scripts"));
}

#[test]
fn direct_html_iframe_without_src_passes_through_verbatim() {
    let block = r#"<iframe title="probe"></iframe>"#;
    let rewritten = rewrite_single_html_block_body(block);

    assert!(rewritten.contains(block));
    assert!(!rewritten.contains("/replay/html/1"));
}

#[test]
fn direct_html_iframe_without_any_attribute_falls_back_to_hosted_frame() {
    let rewritten = rewrite_single_html_block_body("<iframe></iframe>");

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
}

#[test]
fn direct_html_iframe_with_bare_src_falls_back_to_hosted_frame() {
    let rewritten = rewrite_single_html_block_body("<iframe src></iframe>");

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
}

#[test]
fn direct_html_iframe_with_repeated_src_falls_back_to_hosted_frame() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="https://example.com/a" src="javascript:alert(1)"></iframe>"#,
    );

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
    assert!(!rewritten.contains("javascript:"));
}

#[test]
fn direct_html_iframe_with_uppercase_scheme_falls_back_to_hosted_frame() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="HTTPS://example.com/a"></iframe>"#,
    );

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
}

#[test]
fn direct_html_iframe_with_uppercase_src_name_is_still_gated() {
    let rewritten =
        rewrite_single_html_block_body(r#"<iframe SRC="javascript:alert(1)"></iframe>"#);

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
    assert!(!rewritten.contains("javascript:"));
}

#[test]
fn direct_html_iframe_with_https_src_and_sandbox_passes_through_verbatim() {
    let block = r#"<iframe src="https://example.com/embed" width="500" sandbox="allow-scripts" allowfullscreen></iframe>"#;
    let rewritten = rewrite_single_html_block_body(block);

    assert!(rewritten.contains(
        r#"<iframe src="https://example.com/embed" width="500" sandbox="allow-scripts" allowfullscreen="allowfullscreen"></iframe>"#
    ));
    assert!(!rewritten.contains("/replay/html/1"));
}

#[test]
fn direct_html_iframe_with_space_before_opening_tag_close_stays_hosted() {
    let block = r#"<iframe src="https://discord.com/widget?id=1159843118674358295&theme=dark" width="350" height="500" allowtransparency="true" frameborder="0" ></iframe>"#;
    let rewritten = rewrite_single_html_block_body(block);

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
    assert!(!rewritten.contains("discord.com/widget"));

    let direct = block.replace(r#"frameborder="0" >"#, r#"frameborder="0">"#);
    let rewritten = rewrite_single_html_block_body(&direct);

    assert!(
        rewritten.contains(&direct.replace('&', "&amp;")),
        "{rewritten}"
    );
    assert!(!rewritten.contains("/replay/html/1"));
}

#[test]
fn direct_html_iframe_with_http_src_passes_through_verbatim() {
    let block = r#"<iframe src='http://example.com/embed'></iframe>"#;
    let rewritten = rewrite_single_html_block_body(block);

    assert!(
        rewritten.contains(r#"<iframe src="http://example.com/embed"></iframe>"#),
        "{rewritten}",
    );
    assert!(!rewritten.contains("/replay/html/1"));
}

#[test]
fn direct_html_iframe_with_embedded_allowlisted_scheme_falls_back_to_hosted_frame() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="javascript:http://example.com/x"></iframe>"#,
    );

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
    assert!(!rewritten.contains("javascript:"));
}

#[test]
fn direct_html_iframe_with_padded_dangerous_src_falls_back_to_hosted_frame() {
    let rewritten =
        rewrite_single_html_block_body(r#"<iframe src=" //evil/x"></iframe>"#);

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
    assert!(!rewritten.contains("//evil/x"));
}

#[test]
fn direct_html_iframe_with_padded_legitimate_src_falls_back_to_hosted_frame() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src=" https://example.com/a"></iframe>"#,
    );

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
}

#[test]
fn direct_html_iframe_with_entity_encoded_scheme_falls_back_to_hosted_frame() {
    let rewritten = rewrite_single_html_block_body(
        r#"<iframe src="&#106;avascript:alert(1)"></iframe>"#,
    );

    assert!(rewritten.contains(r#"<iframe src="/replay/html/1""#));
    assert!(!rewritten.contains("&#106;"));
}

#[test]
fn direct_html_iframe_with_scheme_free_src_forms_falls_back_to_hosted_frame() {
    for block in [
        r#"<iframe src="//evil/x"></iframe>"#,
        r#"<iframe src=""></iframe>"#,
        r#"<iframe src=javascript:alert(1)></iframe>"#,
    ] {
        let rewritten = rewrite_single_html_block_body(block);

        assert!(
            rewritten.contains(r#"<iframe src="/replay/html/1""#),
            "scheme-free src must stay hosted: {block}"
        );
    }
    assert!(
        !rewrite_single_html_block_body(r#"<iframe src=javascript:alert(1)></iframe>"#)
            .contains("javascript:")
    );
}
