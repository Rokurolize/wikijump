/*
 * services/render/service/tests/parse_eligibility.rs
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
fn standalone_styleframe_embeds_are_neutralized_before_rendering() {
    let mut source = concat!(
        "[[embed]]\n",
        r#"<iframe src="//interwiki.scpwiki.com/styleFrame.html?priority=1&css=.post{display:none}" style="display: none"></iframe>"#,
        "\n[[/embed]]",
    )
    .to_owned();

    RenderService::neutralize_untrusted_wikidot_styleframe_embeds(&mut source);

    assert!(source.contains("data-wikijump-styleframe-suppressed=\"1\""));
    assert_eq!(
        RenderService::allowed_wikidot_embed_iframe(
            r#"<iframe data-wikijump-styleframe-suppressed="1" src="//interwiki.scpwiki.com/styleFrame.html?priority=1&css=.post{display:none}" style="display: none"></iframe>"#,
        ),
        None,
    );
}
#[test]
fn corpus_replay_worker_preparation_uses_production_protection_order() {
    let page_info = fallback_test_page_info("replay", "Replay");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let input = CorpusReplayExpandedWikitext {
        wikitext: concat!(
            "Before\ttext\r\n",
            "**__Label:__** body@<&nbsp;>@\n",
            "[[module css]]\n.x { color: red; }\n[[/module]]\n",
        )
        .to_owned(),
        page_info,
        settings,
        id: PageId {
            site_id: 1,
            category_id: 2,
            page_id: 3,
        },
        included_pages: vec![PageRef::page_only("component:fixture")],
        cumulative_expanded_bytes_charged: 0,
        wikidot_compat_html: CompatHtmlFragments::new(""),
        wikidot_compat_text: CompatTextFragments::new(""),
    };
    let encoded = serde_json::to_string(&input).expect("serialize replay input");
    let decoded = serde_json::from_str(&encoded).expect("deserialize replay input");

    let prepared =
        RenderService::prepare_corpus_replay_wikitext_with_observer(decoded, |_| {});

    assert!(!prepared.compatibility_fallback);
    assert!(prepared.preprocessed);
    assert_eq!(prepared.included_pages.len(), 1);
    assert!(prepared.wikitext.contains("Before text\n"));
    assert!(!prepared.wikitext.contains('\t'));
    assert!(!prepared.wikitext.contains('\r'));
    assert!(prepared.wikitext.contains("**__Label:__**"));
    assert!(prepared.wikitext.contains("@<&nbsp;>@"));
    assert!(!prepared.wikitext.contains("[[module css]]"));
    assert_eq!(prepared.wikidot_css_modules, [".x { color: red; }"]);
    assert!(
        !prepared
            .wikitext
            .contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX)
    );
    assert_eq!(prepared.features.bytes, prepared.wikitext.len());
    assert_eq!(prepared.features.lines, 2);

    let decoded = serde_json::from_str(&encoded).expect("deserialize replay input");
    let mut stages = Vec::new();
    let _ =
        RenderService::prepare_corpus_replay_wikitext_with_observer(decoded, |stage| {
            stages.push(stage)
        });
    assert_eq!(
        stages,
        vec![
            CorpusReplayPreparationStage::Normalization,
            CorpusReplayPreparationStage::OuterProtection,
            CorpusReplayPreparationStage::FallbackCheck,
            CorpusReplayPreparationStage::InnerProtection,
            CorpusReplayPreparationStage::Preprocess,
        ],
    );
}

#[test]
fn corpus_replay_worker_preprocesses_many_flat_collapsibles() {
    let mut wikitext = String::new();
    for index in 0..65 {
        wikitext.push_str(&format!(
            "[[collapsible show=\"+ {index}\" hide=\"- {index}\"]]\nbody\n[[/collapsible]]\n"
        ));
    }
    let input = CorpusReplayExpandedWikitext {
        wikitext,
        page_info: fallback_test_page_info("fallback-replay", "Fallback Replay"),
        settings: WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
        id: PageId {
            site_id: 1,
            category_id: 2,
            page_id: 3,
        },
        included_pages: Vec::new(),
        cumulative_expanded_bytes_charged: 0,
        wikidot_compat_html: CompatHtmlFragments::new(""),
        wikidot_compat_text: CompatTextFragments::new(""),
    };

    let prepared =
        RenderService::prepare_corpus_replay_wikitext_with_observer(input, |_| {});

    assert!(!prepared.compatibility_fallback);
    assert!(prepared.preprocessed);
}

#[test]
fn component_heavy_corpus_page_stays_parse_eligible() {
    const DOM045_EXPANDED_WIKITEXT_BYTES: usize = 507_299;

    const {
        assert!(DOM045_EXPANDED_WIKITEXT_BYTES < MIN_LARGE_FTML_COMPAT_PARSE_BYTES);
        assert!(MIN_LARGE_FTML_COMPAT_PARSE_BYTES < MAX_FTML_COMPAT_PARSE_BYTES);
    };
}

#[test]
fn dense_style_resource_page_has_no_name_gate() {
    let mut source = String::new();
    source.push_str("[[include component:anomaly-class-bar-source]]\n");
    for index in 0..88 {
        source.push_str(&format!("[[include component:example-{index} p=value]]\n"));
    }
    for index in 0..580 {
        source.push_str(&format!(
            ".scp-style-{index} {{ --accent-{index}: #b01; color: #111; }}\n"
        ));
    }
    for index in 0..350 {
        source.push_str(&format!(
            "* [[[style-resource-{index}|Style Resource {index}]]]\n"
        ));
    }
    while source.len() < 105_000 {
        source.push_str("ordinary corpus prose line\n");
    }

    assert!(
        RenderService::wikidot_compat_parse_complexity_score(&source)
            > MAX_FTML_COMPAT_DENSE_PARSE_SCORE
    );
    assert!(!RenderService::should_use_wikidot_compatibility_fallback(
        &source,
        &fallback_test_page_info(
            "vg021-jp-scp-style-resource-769330c42a",
            "[jp] SCPスタイルリソース"
        )
    ));
}
#[test]
fn many_flat_collapsibles_with_images_and_headings_stay_parse_eligible() {
    let mut source = String::new();
    for index in 0..65 {
        source.push_str(&format!(
            "[[collapsible show=\"+ Gallery {index}\" hide=\"- Gallery {index}\"]]\n"
        ));
        source.push_str(&format!("++ Section {index}\n"));
        source.push_str(&format!(
            "[[image https://scp-wiki.wdfiles.com/local--files/gallery/image-{index}.png]]\n"
        ));
        source.push_str("[[/collapsible]]\n");
    }

    assert!(source.len() < MAX_FTML_COMPAT_PARSE_BYTES);
    assert!(!RenderService::should_use_wikidot_compatibility_fallback(
        &source,
        &fallback_test_page_info("the-great-hippo", "Great Hippo's Great Skippos")
    ));
}

#[test]
fn large_tabbed_corpus_page_stays_parse_eligible() {
    let mut source = String::new();
    source.push_str("[[tabview]]\n");
    for index in 0..12 {
        source.push_str(&format!("[[tab Section {index}]]\n"));
        source.push_str("ordinary author page prose\n".repeat(220).as_str());
        source.push_str("[[/tab]]\n");
    }
    source.push_str("[[/tabview]]\n");
    while source.len() < 64_000 {
        source.push_str("ordinary author page prose\n");
    }

    assert!(source.len() < MAX_FTML_COMPAT_PARSE_BYTES);
    assert!(!RenderService::should_use_wikidot_compatibility_fallback(
        &source,
        &fallback_test_page_info(
            "a-plague-of-philosophical-zombies",
            "A Plague of Philosophical Zombies",
        )
    ));
}

fn large_tabbed_gallery_source() -> String {
    let mut source = String::new();
    source.push_str("[[tabview]]\n");
    for tab in 0..14 {
        source.push_str(&format!("[[tab Tab{tab}]]\n"));
        for index in 0..30 {
            source.push_str(&format!(
                "[[collapsible show=\"+ G{tab}-{index}\" hide=\"- G{tab}-{index}\"]]\n"
            ));
            source.push_str(&format!("++ H{tab}-{index}\n"));
            source.push_str(&format!(
                "[[image https://scp-wiki.wdfiles.com/local--files/gallery/image-{tab}-{index}.png]]\n"
            ));
            source.push_str("[[/collapsible]]\n");
        }
        source.push_str("[[/tab]]\n");
    }
    source.push_str("[[/tabview]]\n");
    while source.len() < 64_000 {
        source.push_str("ordinary author page prose\n");
    }
    source
}

#[test]
fn large_tabbed_page_with_collapsible_images_and_headings_stays_parse_eligible() {
    let source = large_tabbed_gallery_source();

    assert!(source.len() < MAX_FTML_COMPAT_PARSE_BYTES);
    assert!(!RenderService::should_use_wikidot_compatibility_fallback(
        &source,
        &fallback_test_page_info(
            "zal-cryptid-s-artwork-hub",
            "Zal Cryptid's Artwork Hub",
        )
    ));

    let input = CorpusReplayExpandedWikitext {
        wikitext: source,
        page_info: fallback_test_page_info(
            "zal-cryptid-s-artwork-hub",
            "Zal Cryptid's Artwork Hub",
        ),
        settings: WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
        id: PageId {
            site_id: 1,
            category_id: 2,
            page_id: 3,
        },
        included_pages: Vec::new(),
        cumulative_expanded_bytes_charged: 0,
        wikidot_compat_html: CompatHtmlFragments::new(""),
        wikidot_compat_text: CompatTextFragments::new(""),
    };

    let prepared =
        RenderService::prepare_corpus_replay_wikitext_with_observer(input, |_| {});

    assert!(!prepared.compatibility_fallback);
    assert!(prepared.preprocessed);
}

#[test]
fn large_tabbed_gallery_renders_every_collapsible_body_and_image() {
    const TABS: usize = 14;
    const COLLAPSIBLES_PER_TAB: usize = 30;
    const BODIES: usize = TABS * COLLAPSIBLES_PER_TAB;

    let source = large_tabbed_gallery_source();
    let page_info =
        fallback_test_page_info("zal-cryptid-s-artwork-hub", "Zal Cryptid's Artwork Hub");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let tokenization = ftml::tokenize(&source);
    let (tree, errors) = ftml::parse(&tokenization, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");
    let html = HtmlRender.render(&tree, &page_info, &settings).body;

    assert!(html.contains(r#"class="yui-navset""#));
    assert!(html.contains("yui-content"));
    for tab in 0..TABS {
        assert!(html.contains(&format!("<em>Tab{tab}</em>")));
    }
    assert_eq!(html.matches("<img").count(), BODIES);
    assert_eq!(html.matches("collapsible-block-folded").count(), BODIES);
    for tab in 0..TABS {
        for index in 0..COLLAPSIBLES_PER_TAB {
            assert!(html.contains(&format!("image-{tab}-{index}.png")));
            assert!(html.contains(&format!("H{tab}-{index}")));
        }
    }
    assert!(!html.contains("wikidot-compat-fallback"));
    assert!(!html.contains("[[tab"));
    assert!(!html.contains("[[collapsible"));
    assert!(!html.contains("[[image"));
}

#[test]
fn large_component_page_under_byte_cap_stays_parse_eligible() {
    let source = "ordinary component prose line\n".repeat(20_000);

    assert!(source.len() < MAX_FTML_COMPAT_PARSE_BYTES);
    assert!(!RenderService::should_use_wikidot_compatibility_fallback(
        &source,
        &fallback_test_page_info("vg021-jp-author-congy-2e28d21069", "[jp] author:congy")
    ));
}

#[test]
fn pinned_ftml_tight_quote_cap_keeps_deepwell_parse_eligible() {
    const DEPTH: usize = 20_000;
    const TIGHT_LINES: usize = 100;
    let mut source = format!("{} quoted header\n", ">".repeat(DEPTH));
    source.push_str(&">x\n".repeat(TIGHT_LINES));
    source.push_str("tail\n");
    let input_len = source.len();

    assert!(input_len < MAX_FTML_COMPAT_PARSE_BYTES);
    ftml::preprocess_for_layout(&mut source, Layout::Wikidot);

    let capped_empty_quote_line = format!("{}\n", ">".repeat(30));
    assert_eq!(
        source.matches(&capped_empty_quote_line).count(),
        TIGHT_LINES
    );
    assert!(source.len() <= input_len + TIGHT_LINES * 30);
    assert!(!RenderService::should_use_wikidot_compatibility_fallback(
        &source,
        &fallback_test_page_info("quote-depth-poc", "Quote Depth PoC")
    ));
}

#[test]
fn expanded_dense_style_resource_stays_parse_eligible() {
    let mut source = String::new();
    for index in 0..180 {
        source.push_str(&format!("[[include component:expanded-{index} p=value]]\n"));
    }
    for index in 0..760 {
        source.push_str(&format!(
            ".expanded-style-{index} {{ --accent-{index}: #b01; color: #111; }}\n"
        ));
    }
    for index in 0..520 {
        source.push_str(&format!(
            "* [[[expanded-style-resource-{index}|Style Resource {index}]]]\n"
        ));
    }
    while source.len() <= 200_000 {
        source.push_str("expanded corpus prose line with no extra parser stress\n");
    }

    assert!(source.len() < MAX_FTML_COMPAT_PARSE_BYTES);
    assert!(!RenderService::should_use_wikidot_compatibility_fallback(
        &source,
        &fallback_test_page_info(
            "vg021-jp-scp-style-resource-769330c42a",
            "[jp] SCPスタイルリソース"
        )
    ));
}

#[test]
fn expanded_dense_non_style_resource_stays_parse_eligible() {
    let mut source = String::new();
    for index in 0..180 {
        source.push_str(&format!("[[include component:expanded-{index} p=value]]\n"));
    }
    for index in 0..760 {
        source.push_str(&format!(
            ".expanded-style-{index} {{ --accent-{index}: #b01; color: #111; }}\n"
        ));
    }
    for index in 0..520 {
        source.push_str(&format!(
            "* [[[expanded-style-resource-{index}|Style Resource {index}]]]\n"
        ));
    }
    while source.len() <= 200_000 {
        source.push_str("expanded corpus prose line with no extra parser stress\n");
    }

    assert!(source.len() < MAX_FTML_COMPAT_PARSE_BYTES);
    assert!(!RenderService::should_use_wikidot_compatibility_fallback(
        &source,
        &fallback_test_page_info("vg021-jp-author-congy-2e28d21069", "[jp] author:congy")
    ));
}

pub(super) fn oversized_multi_include_expansion_source(target_bytes: usize) -> String {
    const FRAGMENTS: usize = 4;

    let prefix = "LV05E_START\n||~ Title ||~ Rating ||\n|| alpha || +1 ||\n";
    let middle =
        "\nLV05E_END\n\nLV05D_START\n||~ Title ||~ Rating ||\n|| alpha || +1 ||\n";
    let suffix = "\nLV05D_END\n";
    let separator_bytes = FRAGMENTS - 1;
    let filler_bytes = target_bytes - prefix.len() - middle.len() - suffix.len();
    let first_section_bytes = filler_bytes / 2;
    let second_section_bytes = filler_bytes - first_section_bytes;
    let filler_sentence = "Padding sentence for fallback threshold. ";
    let filler_seed = filler_sentence.repeat(filler_bytes / filler_sentence.len() + 2);
    let mut source = String::with_capacity(target_bytes);
    let mut seed_offset = 0usize;

    let mut push_section = |source: &mut String, section_bytes: usize| {
        let content_bytes = section_bytes - separator_bytes;
        let mut remaining = content_bytes;
        for fragment in 0..FRAGMENTS {
            let fragments_left = FRAGMENTS - fragment;
            let take = remaining / fragments_left;
            source.push_str(&filler_seed[seed_offset..seed_offset + take]);
            seed_offset += take;
            remaining -= take;
            if fragment + 1 < FRAGMENTS {
                source.push('\n');
            }
        }
        assert_eq!(remaining, 0);
    };

    source.push_str(prefix);
    push_section(&mut source, first_section_bytes);
    source.push_str(middle);
    push_section(&mut source, second_section_bytes);
    source.push_str(suffix);
    assert_eq!(source.len(), target_bytes);
    source
}

#[test]
fn oversized_multi_include_expansion_renders_tables_and_sentinels_through_ftml() {
    const EXPANDED_BYTES: usize = 768_001;

    let source = oversized_multi_include_expansion_source(EXPANDED_BYTES);
    let page_info = fallback_test_page_info("lv05-large", "LV05 Large");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

    assert_eq!(
        RenderService::wikidot_compatibility_fallback_decision(&source, &page_info),
        WikidotCompatibilityFallbackDecision::ParseWithFtml,
    );
    assert!(!RenderService::should_use_wikidot_compatibility_fallback(
        &source, &page_info
    ));

    let outer = RenderService::prepare_outer_render_wikitext(
        super::super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(&source),
            wikidot_compat_text: CompatTextFragments::new(&source),
            wikitext: source,
            included_pages: Vec::new(),
            expanded_include_count: 8,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        &page_info,
        &settings,
    );
    assert!(!outer.compatibility_fallback);

    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let tokens = ftml::tokenize(&inner.wikitext);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    let html = inner
        .protection
        .restore(|protection| protection.compat_text().restore(&rendered));

    assert_eq!(
        html.matches(r#"<table class="wiki-content-table">"#)
            .count(),
        2
    );
    assert_eq!(html.matches("<th>Title</th>").count(), 2);
    assert_eq!(html.matches("<td>+1</td>").count(), 2);
    for sentinel in ["LV05E_START", "LV05E_END", "LV05D_START", "LV05D_END"] {
        assert!(html.contains(sentinel), "missing {sentinel}");
    }
    assert!(!html.contains("wikidot-compat-fallback"));
    assert!(!html.contains("||~ Title"));
}
