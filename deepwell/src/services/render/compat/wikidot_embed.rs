/*
 * services/render/wikidot_embed.rs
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

use super::super::service::RenderService;
use ftml::render::DirectIframe;
use regex::Regex;
use std::sync::LazyLock;

const WIKIDOT_LOCAL_INTERWIKI_BASE: &str = "/-/wikidot-interwiki";

static WIKIDOT_NAME_ONLY_IFRAME_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^<iframe name="[A-Za-z][A-Za-z0-9_:-]{0,127}"></iframe>$"#).unwrap()
});
static LISTPAGES_DYNAMIC_EMBED_OPENER_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
            r#"(?im)^(?P<indent>[ \t>]*)\[\[%%content(?:\{[0-9]+\})?%%(?P<block>embed|embedaudio)\]\][ \t]*$"#,
        )
        .unwrap()
});
static WIKIDOT_STYLEFRAME_IFRAME_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^<iframe src="(?P<src>//interwiki\.(?:scpwiki\.com|scp-jp\.org|scpwikicn\.com)/styleFrame\.html\?[^"]+)" style="display: none"></iframe>$"#,
    )
    .unwrap()
});
static WIKIDOT_STYLEFRAME_NAME_IFRAME_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^<iframe src="(?P<src>//interwiki\.(?:scpwiki\.com|scp-jp\.org|scpwikicn\.com)/styleFrame\.html\?[^"]+)" name="[A-Za-z][A-Za-z0-9_:-]{0,127}"></iframe>$"#,
    )
    .unwrap()
});
static WIKIDOT_WDFILES_STYLEFRAME_NAME_IFRAME_REGEX: LazyLock<Regex> = LazyLock::new(
    || {
        Regex::new(
            r#"^<iframe src="//[A-Za-z0-9-]+\.wdfiles\.com/[^"]*/styleFrame\.html\?[^"]+" name="[A-Za-z][A-Za-z0-9_:-]{0,127}"></iframe>$"#,
        )
        .unwrap()
    },
);
static WIKIDOT_INTERWIKI_FRAME_IFRAME_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^<iframe src="(?P<src>//interwiki\.(?:scpwiki\.com|scp-jp\.org|scpwikicn\.com)/interwikiFrame\.html\?[^"]+)" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>$"#,
    )
    .unwrap()
});
static WIKIDOT_INTERWIKI_SRC_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^(?:https?:)?//interwiki\.(?:scpwiki\.com|scp-jp\.org|scpwikicn\.com)/(?P<file>interwikiFrame|styleFrame)\.html(?:\?(?P<query>[^"]*))?$"#,
    )
    .unwrap()
});

impl RenderService {
    pub(in crate::services::render) fn normalize_list_pages_dynamic_embed_openers(
        wikitext: &mut String,
    ) {
        if wikitext.contains("%%content") {
            *wikitext = LISTPAGES_DYNAMIC_EMBED_OPENER_REGEX
                .replace_all(wikitext, "${indent}[[${block}]]")
                .into_owned();
        }
    }

    pub(in crate::services::render) fn is_wikidot_styleframe_embed_iframe(
        iframe: &str,
    ) -> bool {
        WIKIDOT_STYLEFRAME_IFRAME_REGEX.is_match(iframe)
    }

    pub(in crate::services::render) fn is_wikidot_embed_script_scheme_iframe_body(
        iframe: &str,
    ) -> bool {
        let Some(parsed) = Self::parse_wikidot_html_block_iframe(iframe) else {
            return false;
        };
        parsed.attribute_value("src").is_some_and(|src| {
            src.trim_start()
                .to_ascii_lowercase()
                .starts_with("javascript:")
        })
    }

    pub(in crate::services::render) fn allowed_wikidot_embed_iframe(
        iframe: &str,
    ) -> Option<String> {
        if !iframe
            .get(iframe.len().saturating_sub("</iframe>".len())..)
            .is_some_and(|end| end.eq_ignore_ascii_case("</iframe>"))
        {
            return None;
        }
        if WIKIDOT_NAME_ONLY_IFRAME_REGEX.is_match(iframe) {
            return Some(iframe.to_owned());
        }
        if let Some(captures) = WIKIDOT_STYLEFRAME_IFRAME_REGEX.captures(iframe) {
            return Some(Self::rewrite_wikidot_interwiki_iframe_src(
                iframe,
                &captures["src"],
                "styleFrame.html",
            ));
        }

        if let Some(captures) = WIKIDOT_STYLEFRAME_NAME_IFRAME_REGEX.captures(iframe) {
            return Some(Self::rewrite_wikidot_interwiki_iframe_src(
                iframe,
                &captures["src"],
                "styleFrame.html",
            ));
        }

        if WIKIDOT_WDFILES_STYLEFRAME_NAME_IFRAME_REGEX.is_match(iframe) {
            return Some(iframe.to_owned());
        }

        if let Some(captures) = WIKIDOT_INTERWIKI_FRAME_IFRAME_REGEX.captures(iframe) {
            return Some(Self::add_wikidot_interwiki_iframe_loading_lazy(
                &Self::rewrite_wikidot_interwiki_iframe_src(
                    iframe,
                    &captures["src"],
                    "interwikiFrame.html",
                ),
            ));
        }

        Self::allowed_wikidot_embed_http_iframe(iframe)
    }

    fn allowed_wikidot_embed_http_iframe(iframe: &str) -> Option<String> {
        let parsed = Self::parse_wikidot_html_block_iframe(iframe)?;
        if parsed.attribute_count("src") != 1 {
            return None;
        }
        let src = parsed.attribute_value("src")?.trim().to_ascii_lowercase();
        if !(src.starts_with("https://") || src.starts_with("http://")) {
            return None;
        }
        Some(Self::expand_bare_allowfullscreen(&parsed))
    }

    fn add_wikidot_interwiki_iframe_loading_lazy(iframe: &str) -> String {
        let Some(open_end) = iframe.find('>') else {
            return iframe.to_owned();
        };
        if iframe[..open_end].contains("loading=") {
            return iframe.to_owned();
        }

        let mut output = String::with_capacity(iframe.len() + r#" loading="lazy""#.len());
        output.push_str(&iframe[..open_end]);
        output.push_str(r#" loading="lazy""#);
        output.push_str(&iframe[open_end..]);
        output
    }

    fn rewrite_wikidot_interwiki_iframe_src(
        iframe: &str,
        original_src: &str,
        local_file_name: &str,
    ) -> String {
        let query = original_src.split_once('?').map_or("", |(_, query)| query);
        let local_src =
            format!("{WIKIDOT_LOCAL_INTERWIKI_BASE}/{local_file_name}?{query}");

        iframe.replace(original_src, &local_src)
    }

    fn wikidot_html_block_interwiki_target(
        parsed: &super::super::service::WikidotHtmlBlockIframe<'_>,
        src: &str,
        root_page_full_slug: &str,
        page_language: &str,
    ) -> Option<(String, bool)> {
        if let Some(captures) = WIKIDOT_INTERWIKI_SRC_REGEX.captures(src) {
            let file = captures
                .name("file")
                .expect("interwiki source capture has file")
                .as_str();
            if file == "interwikiFrame" {
                let local_src = Self::wikidot_interwiki_frame_src(
                    captures.name("query").map(|query| query.as_str()),
                    root_page_full_slug,
                );
                return Some((local_src, true));
            }
            let query = captures
                .name("query")
                .map(|query| format!("?{}", query.as_str()))
                .unwrap_or_default();
            return Some((
                format!("{WIKIDOT_LOCAL_INTERWIKI_BASE}/styleFrame.html{query}"),
                false,
            ));
        }

        if !src.to_ascii_lowercase().starts_with("data:") {
            return None;
        }

        let class = parsed.attribute_value("class").unwrap_or("");
        if class
            .split_whitespace()
            .any(|token| token == "scpnet-interwiki-frame")
        {
            let query = format!(
                "lang={}&community=scp&pagename={}",
                Self::wikidot_interwiki_language(page_language),
                Self::escape_wikidot_interwiki_pagename(root_page_full_slug),
            );
            return Some((
                format!("{WIKIDOT_LOCAL_INTERWIKI_BASE}/interwikiFrame.html?{query}"),
                true,
            ));
        }

        let style = parsed.attribute_value("style")?;
        let compact_style: String = style
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        if parsed.attributes.len() == 2
            && parsed.attribute_value("class").is_none()
            && compact_style.to_ascii_lowercase().contains("display:none")
        {
            return Some((
                format!("{WIKIDOT_LOCAL_INTERWIKI_BASE}/styleFrame.html"),
                false,
            ));
        }

        None
    }

    pub(in crate::services::render) fn wikidot_html_block_interwiki_iframe(
        html_block: &str,
        root_page_full_slug: &str,
        page_language: &str,
    ) -> Option<String> {
        let parsed = Self::parse_wikidot_html_block_iframe(html_block)?;
        if parsed.attribute_count("src") != 1 {
            return None;
        }
        let src = parsed.attribute_value("src")?;
        let decoded_src = super::wikidot_embed_video::decode_html_attribute_entities(src);
        let (local_src, add_lazy) = Self::wikidot_html_block_interwiki_target(
            &parsed,
            &decoded_src,
            root_page_full_slug,
            page_language,
        )?;
        let rewritten = parsed
            .iframe
            .replace(src, &escape_html_attribute_value(&local_src));
        Some(if add_lazy {
            Self::add_wikidot_interwiki_iframe_loading_lazy(&rewritten)
        } else {
            rewritten
        })
    }

    pub(in crate::services::render) fn wikidot_html_block_interwiki_direct_iframe(
        html_block: &str,
        root_page_full_slug: &str,
        page_language: &str,
    ) -> Option<DirectIframe> {
        let parsed = Self::parse_wikidot_html_block_iframe(html_block)?;
        if parsed.attribute_count("src") != 1 {
            return None;
        }
        let src = parsed.attribute_value("src")?;
        let decoded_src = super::wikidot_embed_video::decode_html_attribute_entities(src);
        let (local_src, add_lazy) = Self::wikidot_html_block_interwiki_target(
            &parsed,
            &decoded_src,
            root_page_full_slug,
            page_language,
        )?;
        let mut attributes = Vec::with_capacity(parsed.attributes.len() + 1);
        for attribute in &parsed.attributes {
            let value = if attribute.name == "src" {
                Some(local_src.clone())
            } else {
                attribute
                    .value
                    .map(super::wikidot_embed_video::decode_html_attribute_entities)
                    .map(|value| value.into_owned())
            };
            attributes.push((attribute.name.clone(), value));
        }
        if add_lazy && !attributes.iter().any(|(name, _)| name == "loading") {
            attributes.push(("loading".to_owned(), Some("lazy".to_owned())));
        }
        Some(DirectIframe {
            src: None,
            attributes,
        })
    }

    fn wikidot_interwiki_frame_src(
        query: Option<&str>,
        root_page_full_slug: &str,
    ) -> String {
        let pagename = Self::escape_wikidot_interwiki_pagename(root_page_full_slug);
        let mut parameters: Vec<String> = query
            .unwrap_or("")
            .split('&')
            .filter(|parameter| !parameter.is_empty())
            .map(str::to_owned)
            .collect();
        let mut bound = false;
        for parameter in &mut parameters {
            if parameter == "pagename" || parameter.starts_with("pagename=") {
                *parameter = format!("pagename={pagename}");
                bound = true;
            }
        }
        if !bound {
            parameters.push(format!("pagename={pagename}"));
        }
        format!(
            "{WIKIDOT_LOCAL_INTERWIKI_BASE}/interwikiFrame.html?{}",
            parameters.join("&"),
        )
    }

    fn wikidot_interwiki_language(page_language: &str) -> &str {
        match page_language {
            "ja" => "jp",
            "zh" => "cn",
            "vi" => "vn",
            "pt-BR" | "pt-br" => "ptbr",
            language => language,
        }
    }

    fn escape_wikidot_interwiki_pagename(slug: &str) -> String {
        let mut encoded = String::with_capacity(slug.len());
        for byte in slug.bytes() {
            match byte {
                b'A'..=b'Z'
                | b'a'..=b'z'
                | b'0'..=b'9'
                | b'-'
                | b'.'
                | b'_'
                | b'~'
                | b':' => {
                    encoded.push(byte as char);
                }
                _ => {
                    encoded.push_str(&format!("%{byte:02X}"));
                }
            }
        }
        encoded
    }
}

fn escape_html_attribute_value(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('\'', "&#39;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_interwiki_styleframe_embed_iframe_with_name() {
        // The BHL style-frame embed carried by theme:dream-of-the-stars-jp
        // and theme:dustframe-jp: an interwiki styleFrame src with a name
        // attribute instead of style="display: none". Live Wikidot renders
        // the iframe; the src is localized like the style form.
        let iframe = r#"<iframe src="//interwiki.scp-jp.org/styleFrame.html?bhl" name="typeFrame"></iframe>"#;
        assert_eq!(
            RenderService::allowed_wikidot_embed_iframe(iframe),
            Some(
                r#"<iframe src="/-/wikidot-interwiki/styleFrame.html?bhl" name="typeFrame"></iframe>"#
                    .to_owned(),
            ),
        );
    }

    #[test]
    fn allows_wdfiles_styleframe_embed_iframe_with_name() {
        // theme:black-rain: a styleFrame.html file served from the
        // branch's own wdfiles host, with a name attribute. Live Wikidot
        // renders the iframe verbatim.
        let iframe = r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/styleFrame.html?bhl" name="typeFrame"></iframe>"#;
        assert_eq!(
            RenderService::allowed_wikidot_embed_iframe(iframe),
            Some(iframe.to_owned()),
        );
        let import_iframe = r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/styleFrame.html?%40import%20url(%22https%3A%2F%2Fscp-wiki-cn.wdfiles.com%2Flocal--code%2Ftheme%253Ablack-rain%2F2%22)%3B" name="styleFrame"></iframe>"#;
        assert_eq!(
            RenderService::allowed_wikidot_embed_iframe(import_iframe),
            Some(import_iframe.to_owned()),
        );
    }

    #[test]
    fn rejects_named_embed_iframes_outside_the_styleframe_shapes() {
        for iframe in [
            // name form but not a styleFrame src
            r#"<iframe src="https://example.com/x" name="foo"></iframe>"#,
            r#"<iframe src="//interwiki.scp-jp.org/other.html?bhl" name="typeFrame"></iframe>"#,
            r#"<iframe src="//scp-wiki-cn.wdfiles.com/local--files/nav%3Aside/other.html?bhl" name="typeFrame"></iframe>"#,
            // attributes beyond src + name
            r#"<iframe src="//interwiki.scp-jp.org/styleFrame.html?bhl" name="typeFrame" onload="alert(1)"></iframe>"#,
            r#"<iframe src="//interwiki.scp-jp.org/styleFrame.html?bhl" name="typeFrame" style="display: none"></iframe>"#,
        ] {
            assert_eq!(
                RenderService::allowed_wikidot_embed_iframe(iframe),
                None,
                "{iframe}",
            );
        }
    }

    #[test]
    fn embed_iframe_closing_tag_rejects_whitespace_before_angle_bracket() {
        let iframe = r#"<iframe src="https://example.com/"></iframe >"#;
        assert_eq!(RenderService::allowed_wikidot_embed_iframe(iframe), None);
    }

    #[test]
    fn interwiki_embed_iframe_defers_loading_before_the_tag_end() {
        let iframe = r#"<iframe src="//interwiki.scpwiki.com/interwikiFrame.html?lang=en&community=scp&pagename=scp-9506" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#;
        let localized = RenderService::allowed_wikidot_embed_iframe(iframe).unwrap();

        assert_eq!(
            localized,
            r#"<iframe src="/-/wikidot-interwiki/interwikiFrame.html?lang=en&community=scp&pagename=scp-9506" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe>"#,
        );
        assert_eq!(localized.matches(r#"loading="lazy""#).count(), 1);
    }

    #[test]
    fn interwiki_html_block_iframe_defers_loading_without_duplicating_author_loading() {
        let iframe = r#"<iframe src="//interwiki.scpwiki.com/interwikiFrame.html?lang=en&community=scp&pagename=scp-9506" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#;
        let localized =
            RenderService::wikidot_html_block_interwiki_iframe(iframe, "scp-9506", "en")
                .unwrap();
        assert!(localized.ends_with(
            r#"class="html-block-iframe scpnet-interwiki-frame" loading="lazy"></iframe>"#,
        ));

        let eager = r#"<iframe src="//interwiki.scpwiki.com/interwikiFrame.html?lang=en&community=scp&pagename=scp-9506" loading="eager"></iframe>"#;
        let preserved =
            RenderService::wikidot_html_block_interwiki_iframe(eager, "scp-9506", "en")
                .unwrap();
        assert!(preserved.contains(r#"loading="eager""#));
        assert!(!preserved.contains(r#"loading="lazy""#));

        assert_eq!(
            RenderService::wikidot_html_block_interwiki_iframe(
                r#"<iframe allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#,
                "scp-9506",
                "en",
            ),
            None,
        );
        assert_eq!(
            RenderService::wikidot_html_block_interwiki_iframe(
                r#"<iframe src="//interwiki.scpwiki.com/interwikiFrame.html?lang=en&community=scp" src="//interwiki.scpwiki.com/interwikiFrame.html?dup=1" allowtransparency="true" class="html-block-iframe scpnet-interwiki-frame"></iframe>"#,
                "scp-9506",
                "en",
            ),
            None,
        );
    }

    #[test]
    fn interwiki_html_block_iframe_escapes_decoded_single_quotes_in_src() {
        let iframe = "<iframe src='//interwiki.scpwiki.com/interwikiFrame.html?lang=en&amp;community=scp&amp;value=&#39; onload=alert(1)' allowtransparency='true' class='html-block-iframe scpnet-interwiki-frame'></iframe>";
        let localized =
            RenderService::wikidot_html_block_interwiki_iframe(iframe, "scp-9506", "en")
                .expect("interwiki iframe should be localized");

        assert!(
            localized.contains("value=&#39; onload=alert(1)&amp;pagename=scp-9506"),
            "{localized}"
        );
        assert!(!localized.contains("' onload=alert(1)"), "{localized}");
    }

    #[test]
    fn styleframe_embeds_keep_their_loading_attribute() {
        let iframe = r#"<iframe src="//interwiki.scpwiki.com/styleFrame.html?priority=1" style="display: none"></iframe>"#;
        let localized = RenderService::allowed_wikidot_embed_iframe(iframe).unwrap();

        assert!(localized.contains("/-/wikidot-interwiki/styleFrame.html?priority=1"));
        assert!(!localized.contains("loading="));
    }

    #[test]
    fn allows_wdfiles_local_html_embed_iframe_verbatim() {
        let iframe = r#"<iframe src="https://scp-sandbox-3.wdfiles.com/local--html/demo%3Acountdown-timer/2f51a331ec18aba963d57dd2a1cea2f7065d0298-686842511317953009/scp-sandbox-3.wikidot.com/" allowtransparency="true" class="html-block-iframe" style="height: 3rem"></iframe>"#;

        assert_eq!(
            RenderService::allowed_wikidot_embed_iframe(iframe),
            Some(iframe.to_owned()),
        );
    }

    #[test]
    fn allows_plain_http_and_https_embed_iframes() {
        for iframe in [
            r#"<iframe src="http://e.com"></iframe>"#,
            r#"<iframe src="https://example.com/lv06c"></iframe>"#,
        ] {
            assert_eq!(
                RenderService::allowed_wikidot_embed_iframe(iframe),
                Some(iframe.to_owned()),
                "{iframe}",
            );
        }
    }

    #[test]
    fn embed_iframe_bare_allowfullscreen_expands_like_live() {
        let iframe = r#"<iframe src="https://www.youtube.com/embed/If1JJB6pM_o" title="ねこ" width="100%" height="100%" frameborder="0" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share" allowfullscreen></iframe>"#;
        assert_eq!(
            RenderService::allowed_wikidot_embed_iframe(iframe).as_deref(),
            Some(
                r#"<iframe src="https://www.youtube.com/embed/If1JJB6pM_o" title="ねこ" width="100%" height="100%" frameborder="0" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share" allowfullscreen="allowfullscreen"></iframe>"#
            ),
        );

        let explicit = r#"<iframe src="https://example.com/widget" title="allowfullscreen" allowfullscreen="allowfullscreen"></iframe>"#;
        assert_eq!(
            RenderService::allowed_wikidot_embed_iframe(explicit).as_deref(),
            Some(explicit),
        );
    }

    #[test]
    fn rejects_embed_iframes_with_non_http_sources_or_unsafe_attributes() {
        for iframe in [
            r#"<iframe src="//example.com/widget"></iframe>"#,
            r#"<iframe src="data:text/html,<b>x</b>"></iframe>"#,
            r#"<iframe src="javascript:void(0)"></iframe>"#,
            r#"<iframe src="https://example.com/x" onload="alert(1)"></iframe>"#,
            r#"<iframe src="https://example.com/x" name="foo"></iframe>"#,
            r#"<iframe src="https://example.com/x" srcdoc="<b>x</b>"></iframe>"#,
        ] {
            assert_eq!(
                RenderService::allowed_wikidot_embed_iframe(iframe),
                None,
                "{iframe}",
            );
        }
    }

    #[test]
    fn list_pages_embeds_opened_by_a_content_variable_are_normalized() {
        let mut wikitext = concat!(
            "> [[%%content{1}%%embed]]\n<iframe name=\"frame\"></iframe>\n[[/embed]]\n",
            "[[embed]]nothing[[/embed]]",
        )
        .to_owned();
        RenderService::normalize_list_pages_dynamic_embed_openers(&mut wikitext);
        assert_eq!(
            wikitext,
            concat!(
                "> [[embed]]\n<iframe name=\"frame\"></iframe>\n[[/embed]]\n",
                "[[embed]]nothing[[/embed]]",
            ),
        );
    }

    #[test]
    fn script_scheme_embed_body_and_styleframe_detection() {
        assert!(RenderService::is_wikidot_embed_script_scheme_iframe_body(
            r#"<iframe src="javascript:void(0)"></iframe>"#,
        ));
        assert!(!RenderService::is_wikidot_embed_script_scheme_iframe_body(
            r#"<iframe src="https://example.com"></iframe>"#,
        ));
        assert!(!RenderService::is_wikidot_embed_script_scheme_iframe_body(
            "not an iframe",
        ));
        assert!(RenderService::is_wikidot_styleframe_embed_iframe(
            r#"<iframe src="//interwiki.scpwiki.com/styleFrame.html?x=1" style="display: none"></iframe>"#,
        ));
        assert!(!RenderService::is_wikidot_styleframe_embed_iframe(
            r#"<iframe src="https://example.com/"></iframe>"#,
        ));
    }

    #[test]
    fn an_iframe_without_one_source_is_not_embedded() {
        for iframe in [
            "<iframe title=\"x\"></iframe>",
            "<iframe src=\"/local\"></iframe>",
        ] {
            assert_eq!(
                RenderService::allowed_wikidot_embed_iframe(iframe),
                None,
                "{iframe}",
            );
        }
        assert_eq!(
            RenderService::add_wikidot_interwiki_iframe_loading_lazy("<iframe"),
            "<iframe",
        );
    }

    #[test]
    fn inline_interwiki_frames_name_the_language_and_page() {
        for (language, code) in [
            ("ja", "jp"),
            ("zh", "cn"),
            ("vi", "vn"),
            ("pt-BR", "ptbr"),
            ("pt-br", "ptbr"),
            ("ko", "ko"),
        ] {
            assert_eq!(
                RenderService::wikidot_html_block_interwiki_iframe(
                    r#"<iframe src="data:text/html,x" class="scpnet-interwiki-frame"></iframe>"#,
                    "box:a b/\u{e9}",
                    language,
                ),
                Some(format!(
                    r#"<iframe src="{WIKIDOT_LOCAL_INTERWIKI_BASE}/interwikiFrame.html?lang={code}&amp;community=scp&amp;pagename=box:a%20b%2F%C3%A9" class="scpnet-interwiki-frame" loading="lazy"></iframe>"#
                )),
                "{language}",
            );
        }
        let inline = |style: &str| {
            RenderService::wikidot_html_block_interwiki_iframe(
                &format!(r#"<iframe src="data:text/html,x" style="{style}"></iframe>"#),
                "sample",
                "en",
            )
        };
        assert_eq!(
            inline("Display : none"),
            Some(format!(
                r#"<iframe src="{WIKIDOT_LOCAL_INTERWIKI_BASE}/styleFrame.html" style="Display : none"></iframe>"#
            )),
        );
        assert_eq!(inline("color: red"), None);
    }
}
