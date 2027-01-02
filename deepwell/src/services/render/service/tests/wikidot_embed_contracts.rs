/*
 * services/render/service/tests/wikidot_embed_contracts.rs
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
use ftml::render::html::HtmlOutput;

fn render_wikidot_embed(source: &str, allow_styleframe: bool) -> HtmlOutput {
    let page_info = fallback_test_page_info("embed-test", "Embed Test");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let tokenization = ftml::tokenize(source);
    let (tree, errors) = ftml::parse(&tokenization, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");
    let handle = DeepwellRenderHandle::new(
        None,
        None,
        None,
        None,
        allow_styleframe,
        false,
        None,
        &[],
    );
    HtmlRender.render_with_handle(&tree, &page_info, &settings, &handle)
}

#[test]
fn renders_wikidot_interwiki_embed_iframe_via_handle() {
    let source = concat!(
        "[[embed]]\n",
        r#"<iframe src="//interwiki.scpwiki.com/interwikiFrame.html?lang=en&community=scp&pagename=scp-9506" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#,
        "\n[[/embed]]",
    );
    let output = render_wikidot_embed(source, true);
    assert_eq!(
        output.body,
        r#"<p><iframe src="/-/wikidot-interwiki/interwikiFrame.html?lang=en&community=scp&pagename=scp-9506" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe></p>"#,
    );
}

#[test]
fn renders_wikidot_jp_interwiki_embed_iframe_via_handle() {
    let source = concat!(
        "[[embed]]\n",
        r#"<iframe src="//interwiki.scp-jp.org/interwikiFrame.html?lang=jp&community=scp&pagename=scp-3000-jp" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#,
        "\n[[/embed]]",
    );
    let output = render_wikidot_embed(source, true);
    assert_eq!(
        output.body,
        r#"<p><iframe src="/-/wikidot-interwiki/interwikiFrame.html?lang=jp&community=scp&pagename=scp-3000-jp" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe></p>"#,
    );
}

#[test]
fn renders_wikidot_styleframe_name_embed_iframe_via_handle() {
    let source = concat!(
        "[[embed]]\n",
        r#"<iframe src="//interwiki.scp-jp.org/styleFrame.html?bhl" name="typeFrame"></iframe>"#,
        "\n[[/embed]]",
    );
    let output = render_wikidot_embed(source, true);
    assert_eq!(
        output.body,
        r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?bhl" name="typeFrame"></iframe></p>"#,
    );
}

#[test]
fn allows_only_inert_name_only_wikidot_embed_iframes() {
    let iframe = r#"<iframe name="isJPExist"></iframe>"#;
    assert_eq!(
        RenderService::allowed_wikidot_embed_iframe(iframe),
        Some(iframe.to_owned()),
    );
    for unsafe_iframe in [
        r#"<iframe name="isJPExist" src="//example.com"></iframe>"#,
        r#"<iframe name="isJPExist" onload="alert(1)"></iframe>"#,
        r#"<iframe name="<invalid>"></iframe>"#,
    ] {
        assert_eq!(
            RenderService::allowed_wikidot_embed_iframe(unsafe_iframe),
            None,
            "{unsafe_iframe}",
        );
    }
}

#[test]
fn renders_wikidot_no_match_error_for_an_unsupported_embed_payload() {
    for (block, payload) in [
        (
            "embed",
            r#"<iframe src="//example.com/widget" style="display: none"></iframe>"#,
        ),
        (
            "embed",
            r#"<div id="doc-embed-probe">DOC_EMBED_PAYLOAD</div>"#,
        ),
        ("embed", "<script>alert(1)</script>"),
        ("embed", ""),
        ("embedaudio", r#"<div id="probe">PAYLOAD</div>"#),
        ("embedaudio", ""),
    ] {
        let source = format!("[[{block}]]\n{payload}\n[[/{block}]]");
        let output = render_wikidot_embed(&source, true);
        assert!(
            output
                .body
                .contains("Sorry, no match for the embedded content."),
            "{source}: {}",
            output.body,
        );
        if !payload.is_empty() {
            assert!(!output.body.contains(payload), "{source}: {}", output.body);
        }
    }

    let typed_source = concat!(
        "[[embedvideo]]\n",
        r#"<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ" width="560""#,
        r#" height="315" frameborder="0" allowfullscreen></iframe>"#,
        "\n[[/embedvideo]]",
    );
    let output = render_wikidot_embed(typed_source, true);
    assert!(
        output
            .body
            .contains("https://www.youtube.com/embed/dQw4w9WgXcQ"),
        "{}",
        output.body,
    );
}

#[test]
fn embed_rejects_whitespace_before_the_iframe_closing_angle_bracket() {
    let output = render_wikidot_embed(
        "[[embed]]\n<iframe src=\"https://example.com/\"></iframe >\n[[/embed]]",
        true,
    );

    assert!(!output.body.contains("<iframe"), "{}", output.body);
    assert!(
        output
            .body
            .contains("Sorry, no match for the embedded content."),
        "{}",
        output.body,
    );
}

#[test]
fn serialized_embed_video_resolves_synchronously_via_handle() {
    use sha2::Digest;

    let payload = concat!(
        "\n",
        r#"<iframe width="560" height="315" src="https://www.youtube.com/embed/dQw4w9WgXcQ" frameborder="0" allowfullscreen></iframe>"#,
        "\n",
    );
    let source = format!("[[embedvideo]]{payload}[[/embedvideo]]");
    let page_info = fallback_test_page_info("embedvideo", "EmbedVideo");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let empty_tokens = ftml::tokenize("");
    let (mut tree, _) = ftml::parse(&empty_tokens, &page_info, &settings).into();
    let digest = hex::encode(sha2::Sha256::digest(source.as_bytes()));
    let embed_video: ftml::tree::EmbedVideo<'static> =
        serde_json::from_value(serde_json::json!({
            "source": source,
            "payload": payload,
            "source-sha256": digest,
        }))
        .expect("valid EmbedVideo payload");
    tree.elements
        .push(ftml::tree::Element::EmbedVideo(Box::new(embed_video)));
    let handle =
        DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[]);
    let output = HtmlRender.render_with_handle(&tree, &page_info, &settings, &handle);
    assert!(output.resource_requirements.is_empty(), "{output:?}");
    assert!(
        output
            .body
            .contains("https://www.youtube.com/embed/dQw4w9WgXcQ"),
        "{}",
        output.body,
    );
    assert!(!output.body.contains("wj-embed-video"), "{}", output.body);
}

#[test]
fn styleframe_embed_respects_allow_styleframe_flag() {
    for (iframe, expected_allowed) in [
        (
            r#"<iframe src="//interwiki.scpwiki.com/styleFrame.html?priority=1&theme=https://cdn.scpwiki.com/theme/en/basalt/normalize-min.css&css={$css}" style="display: none"></iframe>"#,
            r#"<iframe src="/-/wikidot-interwiki/styleFrame.html?priority=1&theme=https://cdn.scpwiki.com/theme/en/basalt/normalize-min.css&css={$css}" style="display: none"></iframe>"#,
        ),
        (
            r#"<iframe src="//interwiki.scp-jp.org/styleFrame.html?bhl" name="typeFrame"></iframe>"#,
            r#"<iframe src="/-/wikidot-interwiki/styleFrame.html?bhl" name="typeFrame"></iframe>"#,
        ),
        (
            r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/styleFrame.html?bhl" name="typeFrame"></iframe>"#,
            r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/styleFrame.html?bhl" name="typeFrame"></iframe>"#,
        ),
        (
            r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/styleFrame.html?%40import%20url(%22https%3A%2F%2Fscp-wiki-cn.wdfiles.com%2Flocal--code%2Ftheme%253Ablack-rain%2F2%22)%3B" name="styleFrame"></iframe>"#,
            r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/styleFrame.html?%40import%20url(%22https%3A%2F%2Fscp-wiki-cn.wdfiles.com%2Flocal--code%2Ftheme%253Ablack-rain%2F2%22)%3B" name="styleFrame"></iframe>"#,
        ),
    ] {
        let source = format!("[[embed]]\n{iframe}\n[[/embed]]");
        let allowed = render_wikidot_embed(&source, true);
        assert!(allowed.body.contains(expected_allowed), "{}", allowed.body);

        let blocked = render_wikidot_embed(&source, false);
        assert!(!blocked.body.contains("<iframe"), "{}", blocked.body);
        assert!(
            blocked
                .body
                .contains("Sorry, no match for the embedded content."),
            "{}",
            blocked.body,
        );
    }
}

#[test]
fn javascript_embed_iframe_is_silently_suppressed() {
    let source = concat!(
        "[[embed]]\n",
        r#"<iframe src="javascript:void(0)"></iframe>"#,
        "\n[[/embed]]",
    );
    let output = render_wikidot_embed(source, true);
    assert!(!output.body.contains("javascript:"), "{}", output.body);
    assert!(!output.body.contains("<iframe"), "{}", output.body);
    assert!(
        !output
            .body
            .contains("Sorry, no match for the embedded content."),
        "{}",
        output.body,
    );
}
