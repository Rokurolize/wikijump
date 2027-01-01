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

#[test]
fn protects_wikidot_interwiki_embed_iframe_before_ftml() {
    let mut wikitext = concat!(
        "[[embed]]\n",
        r#"<iframe src="//interwiki.scpwiki.com/interwikiFrame.html?lang=en&community=scp&pagename=scp-9506" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#,
        "\n[[/embed]]",
    )
    .to_owned();

    let iframes = RenderService::protect_wikidot_embed_iframes(&mut wikitext);
    assert_eq!(wikitext, "WIKIJUMPWIKIDOTEMBEDIFRAME0X");
    assert_eq!(
        iframes,
        vec![
            r#"<iframe src="/-/wikidot-interwiki/interwikiFrame.html?lang=en&community=scp&pagename=scp-9506" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe>"#
                .to_owned()
        ],
    );
    assert_eq!(
        RenderService::restore_protected_wikidot_embed_iframes(
            "<p>WIKIJUMPWIKIDOTEMBEDIFRAME0X</p>".to_owned(),
            &iframes,
        ),
        r#"<p><iframe src="/-/wikidot-interwiki/interwikiFrame.html?lang=en&community=scp&pagename=scp-9506" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe></p>"#,
    );
}

#[test]
fn protects_wikidot_jp_interwiki_embed_iframe_before_ftml() {
    let mut wikitext = concat!(
        "[[embed]]\n",
        r#"<iframe src="//interwiki.scp-jp.org/interwikiFrame.html?lang=jp&community=scp&pagename=scp-3000-jp" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#,
        "\n[[/embed]]",
    )
    .to_owned();

    let iframes = RenderService::protect_wikidot_embed_iframes(&mut wikitext);
    assert_eq!(wikitext, "WIKIJUMPWIKIDOTEMBEDIFRAME0X");
    assert_eq!(
        iframes,
        vec![
            r#"<iframe src="/-/wikidot-interwiki/interwikiFrame.html?lang=jp&community=scp&pagename=scp-3000-jp" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe>"#
                .to_owned()
        ],
    );
}

#[test]
fn protects_wikidot_styleframe_name_embed_iframe_before_ftml() {
    let mut wikitext = concat!(
        "[[embed]]\n",
        r#"<iframe src="//interwiki.scp-jp.org/styleFrame.html?bhl" name="typeFrame"></iframe>"#,
        "\n[[/embed]]",
    )
    .to_owned();

    let iframes = RenderService::protect_wikidot_embed_iframes(&mut wikitext);
    assert_eq!(wikitext, "WIKIJUMPWIKIDOTEMBEDIFRAME0X");
    assert_eq!(
        iframes,
        vec![
            r#"<iframe src="/-/wikidot-interwiki/styleFrame.html?bhl" name="typeFrame"></iframe>"#
                .to_owned()
        ],
    );
    assert_eq!(
        RenderService::restore_protected_wikidot_embed_iframes(
            "<p>WIKIJUMPWIKIDOTEMBEDIFRAME0X</p>".to_owned(),
            &iframes,
        ),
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
        let mut wikitext = format!("[[{block}]]\n{payload}\n[[/{block}]]");

        let embeds = RenderService::protect_wikidot_embed_iframes(&mut wikitext);
        assert_eq!(
            embeds,
            vec![
                r#"<div class="error-block">Sorry, no match for the embedded content.</div>"#
                    .to_owned(),
            ],
        );
        assert!(!wikitext.contains(payload) || payload.is_empty());
    }

    let typed_source = concat!(
        "[[embedvideo]]\n",
        r#"<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ"></iframe>"#,
        "\n[[/embedvideo]]",
    );
    let mut typed_wikitext = typed_source.to_owned();
    assert!(RenderService::protect_wikidot_embed_iframes(&mut typed_wikitext).is_empty());
    assert_eq!(typed_wikitext, typed_source);
}

#[test]
fn typed_embedvideo_markers_must_match_requirements_exactly_once() {
    use sha2::Digest;

    let payload = concat!(
        "\n",
        r#"<iframe width="560" height="315" src="https://www.youtube.com/embed/dQw4w9WgXcQ" frameborder="0" allowfullscreen></iframe>"#,
        "\n",
    );
    let source = format!("[[embedvideo]]{payload}[[/embedvideo]]");
    let page_info = fallback_test_page_info("embedvideo", "EmbedVideo");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let tokenization = ftml::tokenize(&source);
    let (parsed_tree, errors) = ftml::parse(&tokenization, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");
    let parsed_output = HtmlRender.render(&parsed_tree, &page_info, &settings);
    assert!(
        parsed_output
            .body
            .contains("https://www.youtube.com/embed/dQw4w9WgXcQ"),
        "{}",
        parsed_output.body
    );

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
    let output = HtmlRender.render(&tree, &page_info, &settings);
    let id = output
        .resource_requirements
        .iter()
        .find_map(|requirement| requirement.embed_video_requirement())
        .expect("typed embedvideo requirement")
        .id()
        .to_owned();
    let marker = format!(r#"<div class="wj-embed-video" id="{id}"></div>"#);
    assert_eq!(output.body, marker);

    let mut authored_text = output.clone();
    authored_text.resource_requirements.clear();
    authored_text.body =
        "<p>The text wj-embed-video names no typed marker.</p>".to_owned();
    assert!(RenderService::resolve_wikidot_embed_video_requirements(
        &mut authored_text
    ));

    let mut missing = output.clone();
    missing.body.clear();
    assert!(!RenderService::resolve_wikidot_embed_video_requirements(
        &mut missing
    ));

    let mut duplicate = output.clone();
    duplicate.body.push_str(&marker);
    assert!(!RenderService::resolve_wikidot_embed_video_requirements(
        &mut duplicate
    ));

    let mut foreign = output;
    foreign.body.push_str(
        r#"<div class="wj-embed-video" id="wj-embed-video-ffffffffffffffffffffffffffffffff"></div>"#,
    );
    assert!(!RenderService::resolve_wikidot_embed_video_requirements(
        &mut foreign
    ));
}

#[test]
fn restores_wikidot_styleframe_embed_iframe() {
    let html = concat!(
        r#"<p>[[embed]]<br/>"#,
        r#"&lt;iframe src="//interwiki.scpwiki.com/styleFrame.html?priority=1<br/>"#,
        r#"&amp;theme=<a href="https://cdn.scpwiki.com/theme/en/basalt/normalize-min.css">"#,
        r#"https://cdn.scpwiki.com/theme/en/basalt/normalize-min.css</a><br/>"#,
        r#"&amp;css={$css}" style="display: none"&gt;&lt;/iframe&gt;"#,
        r#"<br/>[[/embed]]</p>"#,
    );

    assert_eq!(
        RenderService::restore_wikidot_rendered_embed_iframes_for_context(html, true),
        concat!(
            r#"<p><iframe src="/-/wikidot-interwiki/styleFrame.html?priority=1"#,
            r#"&theme=https://cdn.scpwiki.com/theme/en/basalt/normalize-min.css"#,
            r#"&css={$css}" style="display: none"></iframe></p>"#,
        ),
    );
}

#[test]
fn standalone_render_does_not_activate_rendered_styleframe_embeds() {
    let html = concat!(
        r#"<p>[[embed]]<br/>"#,
        r#"&lt;iframe src="//interwiki.scpwiki.com/styleFrame.html?priority=1&amp;css=.post%7Bdisplay%3Anone%7D" style="display: none"&gt;&lt;/iframe&gt;"#,
        r#"<br/>[[/embed]]</p>"#,
    );
    let config = Config::integration_testing();

    assert_eq!(
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            html,
            None,
            &config,
            false,
            &[],
        ),
        html,
    );
}

#[test]
fn restores_wikidot_interwiki_rendered_embed_iframe() {
    let html = concat!(
        r#"<p>[[embed]]<br/>"#,
        r#"&lt;iframe src="//interwiki.scpwiki.com/interwikiFrame.html?lang=en&amp;community=scp&amp;pagename=scp-9506" "#,
        r#"allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"&gt;&lt;/iframe&gt;"#,
        r#"<br/>[[/embed]]</p>"#,
    );

    assert_eq!(
        RenderService::restore_wikidot_rendered_embed_iframes_for_context(html, true),
        r#"<p><iframe src="/-/wikidot-interwiki/interwikiFrame.html?lang=en&community=scp&pagename=scp-9506" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe></p>"#,
    );
}

#[test]
fn leaves_bare_embed_and_non_styleframe_embed_literal() {
    let bare = "<p>[[embed]]</p>";
    assert_eq!(
        RenderService::restore_wikidot_rendered_embed_iframes_for_context(bare, true),
        bare
    );

    let non_styleframe = concat!(
        r#"<p>[[embed]]<br/>"#,
        r#"&lt;iframe src="//example.com/widget" style="display: none"&gt;&lt;/iframe&gt;"#,
        r#"<br/>[[/embed]]</p>"#,
    );
    assert_eq!(
        RenderService::restore_wikidot_rendered_embed_iframes_for_context(
            non_styleframe,
            true,
        ),
        non_styleframe,
    );
}
